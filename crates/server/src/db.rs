//! Storage: blobs and refs in redb. An object expired at `now` counts as
//! absent; [`Db::sweep`] deletes them.

use ddd_core::{Digest, Ref, VerifyingKey};
use ddd_dto::Error;
use ddd_dto::header::Precondition;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};

/// Blobs: digest → (`expire_at`, body).
const BLOBS: TableDefinition<[u8; 32], (u64, &[u8])> = TableDefinition::new("blobs");
/// Refs: author → (`expire_at`, `seq`, body).
const REFS: TableDefinition<[u8; 32], (u64, u64, &[u8])> = TableDefinition::new("refs");

type Result<T, E = redb::Error> = std::result::Result<T, E>;

/// The blob and ref tables of one redb database.
pub(crate) struct Db(Database);

impl Db {
    /// Open `db`, creating the tables if missing.
    pub(crate) fn new(db: Database) -> Result<Db> {
        let txn = db.begin_write()?;
        txn.open_table(BLOBS)?;
        txn.open_table(REFS)?;
        txn.commit()?;
        Ok(Db(db))
    }

    /// Delete every blob and ref expired at `now`.
    pub(crate) fn sweep(&self, now: u64) -> Result<()> {
        let txn = self.0.begin_write()?;
        txn.open_table(BLOBS)?.retain(|_, (exp, _)| exp > now)?;
        txn.open_table(REFS)?.retain(|_, (exp, _, _)| exp > now)?;
        Ok(txn.commit()?)
    }

    /// A live blob: (`expire_at`, body).
    pub(crate) fn get_blob(&self, digest: Digest, now: u64) -> Result<Option<(u64, Vec<u8>)>> {
        let txn = self.0.begin_read()?;
        let table = txn.open_table(BLOBS)?;
        let found = table.get(digest.0)?.map(|g| {
            let (exp, body) = g.value();
            (exp, body.to_vec())
        });
        Ok(found.filter(|(exp, _)| *exp > now))
    }

    /// Store a blob, or keep the later expiry if it's already stored.
    pub(crate) fn put_blob(&self, digest: Digest, expire_at: u64, body: &[u8]) -> Result<()> {
        let txn = self.0.begin_write()?;
        {
            let mut table = txn.open_table(BLOBS)?;
            let stored = table.get(digest.0)?.map(|g| g.value().0);
            let exp = stored.map_or(expire_at, |s| s.max(expire_at));
            if stored != Some(exp) {
                table.insert(digest.0, (exp, body))?;
            }
        }
        Ok(txn.commit()?)
    }

    /// A live ref: (`expire_at`, `seq`, body).
    pub(crate) fn get_ref(
        &self,
        author: &VerifyingKey,
        now: u64,
    ) -> Result<Option<(u64, u64, Vec<u8>)>> {
        let txn = self.0.begin_read()?;
        let table = txn.open_table(REFS)?;
        let found = table.get(author.to_bytes())?.map(|g| {
            let (exp, seq, body) = g.value();
            (exp, seq, body.to_vec())
        });
        Ok(found.filter(|(exp, ..)| *exp > now))
    }

    /// Check 4 and the preconditions, then store, in one transaction. A
    /// byte-identical re-`PUT` succeeds first; an expired stored ref counts
    /// as absent. The inner error is the request's fault.
    pub(crate) fn put_ref(
        &self,
        r: &Ref,
        body: &[u8],
        pre: Option<Precondition>,
        now: u64,
    ) -> Result<Result<(), Error>> {
        let txn = self.0.begin_write()?;
        {
            let mut table = txn.open_table(REFS)?;
            let stored = table.get(r.author.to_bytes())?.and_then(|g| {
                let (exp, seq, bytes) = g.value();
                (exp > now).then(|| (seq, bytes == body))
            });
            match stored {
                Some((_, true)) => return Ok(Ok(())),
                Some((seq, _)) if r.seq <= seq => return Ok(Err(Error::Seq)),
                _ => {}
            }
            if pre.is_some_and(|p| !p.holds(stored.map(|s| s.0))) {
                return Ok(Err(Error::Precondition));
            }
            table.insert(r.author.to_bytes(), (r.expire_at, r.seq, body))?;
        }
        txn.commit()?;
        Ok(Ok(()))
    }
}
