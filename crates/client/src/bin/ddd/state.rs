//! The state directory (`--dir`): files readable only by their owner,
//! replaced atomically, changed under one advisory lock (`lock`).
//!
//! - `id`: the identity's signing key, base64url;
//! - `chats/<name>.chat`: a chat, as the library's bytes
//!   ([`Chat::to_bytes`]): its seed, server, your newest message sent, and members with the newest
//!   message held from each. The write cap and certificate are derived
//!   from the identity and the seed, so aren't stored.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use ddd_client::patterns::capability::Seed;
use ddd_client::patterns::chat::Chat;
use ddd_client::patterns::identity::Id;
use ddd_core::SigningKey;
use ddd_core::encoding::{b64url_decode_32, b64url_encode};

/// A local name: letters, digits, `-` and `_`, so it is a safe file name.
pub fn name(s: &str) -> Result<String, String> {
    let ok = (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(s.into())
    } else {
        Err("1 to 64 of A-Z, a-z, 0-9, `-` and `_`".into())
    }
}

/// The state directory.
pub struct Dir(pub PathBuf);

impl Dir {
    pub fn chats(&self) -> PathBuf {
        self.0.join("chats")
    }

    pub fn chat_path(&self, name: &str) -> PathBuf {
        self.chats().join(format!("{name}.chat"))
    }

    /// A seed identifies the same chat regardless of its routing URL.
    pub fn name_for_seed(&self, id: &Id, seed: &Seed) -> Result<Option<String>> {
        let entries = match fs::read_dir(self.chats()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let path = entry?.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("chat") {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if self.chat(id, name).is_ok_and(|chat| chat.me.seed == *seed) {
                return Ok(Some(name.into()));
            }
        }
        Ok(None)
    }

    /// The chat `name`, as `id` sees it.
    pub fn chat(&self, id: &Id, name: &str) -> Result<Chat> {
        let path = self.chat_path(name);
        let bytes = load(&path)?.with_context(|| format!("no chat `{name}` here"))?;
        Chat::from_bytes(id, &bytes).with_context(|| format!("{}: not a chat", path.display()))
    }

    /// Replace the chat `name`.
    pub fn save_chat(&self, name: &str, chat: &Chat) -> Result<()> {
        save(&self.chat_path(name), &chat.to_bytes())
    }

    /// Make the chat `name`; fails if it exists.
    pub fn create_chat(&self, name: &str, chat: &Chat) -> Result<()> {
        create(&self.chat_path(name), &chat.to_bytes())
    }

    /// Run `f` holding the directory's lock.
    pub fn locked<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        mkdir(&self.0)?;
        let path = self.0.join("lock");
        let lock = fs::File::create(&path)
            .and_then(|f| f.lock().map(|()| f))
            .with_context(|| format!("locking {}", path.display()))?;
        let t = f();
        drop(lock);
        t
    }

    /// The identity.
    pub fn id(&self) -> Result<Id> {
        let path = self.0.join("id");
        let text = (load(&path)?).context("no identity: make one with `ddd id new`")?;
        let key = std::str::from_utf8(&text).ok().map(str::trim);
        let key = (key.and_then(|k| b64url_decode_32(k).ok()))
            .with_context(|| format!("{}: not a signing key", path.display()))?;
        Ok(Id {
            key: SigningKey::from_bytes(&key),
        })
    }

    /// Make the identity, once.
    pub fn new_id(&self, key: [u8; 32]) -> Result<Id> {
        let path = self.0.join("id");
        self.locked(|| {
            create(&path, format!("{}\n", b64url_encode(&key)).as_bytes())?;
            self.id()
        })
    }
}

/// Create a directory (and parents) only its owner can read.
fn mkdir(path: &Path) -> Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(path)
        .with_context(|| format!("creating {}", path.display()))
}

/// A file's bytes, if it exists.
pub fn load(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// Write a file only its owner can read, replacing it atomically.
fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    create(&tmp, bytes)?;
    fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))
}

/// Write a new file only its owner can read; fails if it exists.
fn create(path: &Path, bytes: &[u8]) -> Result<()> {
    mkdir(path.parent().expect("a file in a directory"))?;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut file = match opts.open(path) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => bail!("{} exists", path.display()),
        f => f.with_context(|| format!("creating {}", path.display()))?,
    };
    file.write_all(bytes)?;
    Ok(file.sync_all()?)
}
