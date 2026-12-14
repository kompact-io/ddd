//! Operational build metadata, separate from the DDD protocol.

use minicbor::Decoder;

/// Append this path to the selected base URL.
pub const PATH: &str = "/info";
/// Cap the diagnostic response independently of protocol blob limits.
pub const MAX_BODY: usize = 1024;

/// A build's package version and full Git revision.
#[derive(Clone, Copy)]
pub struct Build<'a> {
    /// Cargo package version.
    pub version: &'a str,
    /// Full revision, optionally with `-dirty`, or `unknown`.
    pub revision: &'a str,
}

/// Read build metadata; an unavailable or malformed response is not verified.
pub fn read<'a>(status: u16, content_type: &str, body: &'a [u8]) -> Option<Build<'a>> {
    if status != 200
        || !content_type.eq_ignore_ascii_case("application/cbor")
        || body.len() > MAX_BODY
    {
        return None;
    }
    let mut decoder = Decoder::new(body);
    if decoder.array().ok()? != Some(2) {
        return None;
    }
    let version = decoder.str().ok()?;
    let revision = decoder.str().ok()?;
    (decoder.position() == body.len()
        && !version.is_empty()
        && (revision == "unknown" || known_revision(revision)))
    .then_some(Build { version, revision })
}

fn known_revision(revision: &str) -> bool {
    let hash = revision.strip_suffix("-dirty").unwrap_or(revision);
    matches!(hash.len(), 40 | 64) && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Known differences and whether both revisions could be compared.
pub struct Comparison<'a> {
    /// Local and server versions, only if different.
    pub version: Option<(&'a str, &'a str)>,
    /// Local and server revisions, only if both known and different.
    pub revision: Option<(&'a str, &'a str)>,
    /// Both revisions were known, whether they matched or not.
    pub revision_verified: bool,
}

/// Compare the full build values, without treating an unknown revision as a difference.
pub fn compare<'a>(local: Build<'a>, server: Build<'a>) -> Comparison<'a> {
    let revision_verified = known_revision(local.revision) && known_revision(server.revision);
    Comparison {
        version: (local.version != server.version).then_some((local.version, server.version)),
        revision: (revision_verified && local.revision != server.revision)
            .then_some((local.revision, server.revision)),
        revision_verified,
    }
}
