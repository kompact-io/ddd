use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use ddd_core::ed25519_dalek::Signer;
use ddd_core::{Signature, VerifyingKey, hash, refs};
use minicbor::{Decoder, Encoder};

use super::{Id, Seed, WriteCap};

pub const CERT_LEN: usize = 192;
pub const INVITE_HINT: &str = "chat.invite";
pub const REPLY_HINT: &str = "chat.reply";

/// A locally derived identifier, not a read cap or a wire field.
pub type ChatId = [u8; 32];

pub fn chat_id(seed: &Seed) -> ChatId {
    hash::hash("ddd/v1/chat/id", &[&seed.0])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatCert {
    pub id: VerifyingKey,
    pub author: VerifyingKey,
    pub id_sig: Signature,
    pub author_sig: Signature,
}

impl ChatCert {
    pub(super) fn new(id: &Id, cap: &WriteCap) -> Self {
        let identity = id.key.verifying_key();
        let author = cap.author();
        let chat = chat_id(&cap.seed);
        let id_sig = id.key.sign(&id_signed(&chat, &author));
        let author_sig = cap
            .key
            .sign(&author_signed(&chat, &identity, &author, &id_sig));
        Self {
            id: identity,
            author,
            id_sig,
            author_sig,
        }
    }

    pub fn verify(&self, chat: &ChatId) -> bool {
        [self.id, self.author]
            .iter()
            .all(|key| refs::author(key.as_bytes()).is_ok() && !key.is_weak())
            && self
                .id
                .verify_strict(&id_signed(chat, &self.author), &self.id_sig)
                .is_ok()
            && self
                .author
                .verify_strict(
                    &author_signed(chat, &self.id, &self.author, &self.id_sig),
                    &self.author_sig,
                )
                .is_ok()
    }

    pub fn to_bytes(&self) -> [u8; CERT_LEN] {
        [
            &self.id.as_bytes()[..],
            self.author.as_bytes(),
            &self.id_sig.to_bytes(),
            &self.author_sig.to_bytes(),
        ]
        .concat()
        .try_into()
        .expect("192 bytes")
    }

    /// Parse the fixed representation; verification still needs a chat ID.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; CERT_LEN] = bytes.try_into().ok()?;
        let (id, rest) = bytes.split_first_chunk::<32>()?;
        let (author, rest) = rest.split_first_chunk::<32>()?;
        let (id_sig, author_sig) = rest.split_first_chunk::<64>()?;
        Some(Self {
            id: refs::author(id).ok().filter(|key| !key.is_weak())?,
            author: refs::author(author).ok().filter(|key| !key.is_weak())?,
            id_sig: Signature::from_bytes(id_sig),
            author_sig: Signature::from_bytes(author_sig.try_into().ok()?),
        })
    }
}

fn id_signed(chat: &ChatId, author: &VerifyingKey) -> Vec<u8> {
    [b"ddd/v1/chat/cert".as_slice(), chat, author.as_bytes()].concat()
}

fn author_signed(
    chat: &ChatId,
    id: &VerifyingKey,
    author: &VerifyingKey,
    sig: &Signature,
) -> Vec<u8> {
    [
        b"ddd/v1/chat/cert/author".as_slice(),
        chat,
        id.as_bytes(),
        author.as_bytes(),
        &sig.to_bytes(),
    ]
    .concat()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MembershipError {
    Invite,
    Cert,
    Identity,
    Chat,
    Binding,
}

impl fmt::Display for MembershipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Invite => "not a chat invite",
            Self::Cert => "the chat certificate doesn't check",
            Self::Identity => "the identity doesn't match",
            Self::Chat => "an invite for another chat",
            Self::Binding => "this author already has a different identity",
        })
    }
}

impl core::error::Error for MembershipError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    pub seed: Seed,
    pub server: String,
    pub inviter: ChatCert,
    pub roster: Vec<ChatCert>,
}

#[derive(Debug, Clone)]
pub struct CheckedInvite {
    pub invite: Invite,
    /// Optional certificates that failed to decode or verify, and were skipped.
    pub bad_roster: usize,
}

impl Invite {
    pub fn to_cbor(&self) -> Vec<u8> {
        let mut e = Encoder::new(Vec::new());
        e.array(4)
            .and_then(|e| e.bytes(&self.seed.0))
            .and_then(|e| e.str(&self.server))
            .and_then(|e| e.bytes(&self.inviter.to_bytes()))
            .and_then(|e| e.array(self.roster.len() as u64))
            .expect("writing to a Vec doesn't fail");
        for cert in &self.roster {
            e.bytes(&cert.to_bytes())
                .expect("writing to a Vec doesn't fail");
        }
        e.into_writer()
    }

    /// Decode and verify an invitation. The receiving client chooses
    /// what to accept, which chat server to use, and any expected identity.
    pub fn from_cbor(bytes: &[u8]) -> Result<CheckedInvite, MembershipError> {
        let mut d = Decoder::new(bytes);
        let format = |_| MembershipError::Invite;
        if d.array().map_err(format)? != Some(4) {
            return Err(MembershipError::Invite);
        }
        let seed = Seed(
            d.bytes()
                .map_err(format)?
                .try_into()
                .map_err(|_| MembershipError::Invite)?,
        );
        let chat = chat_id(&seed);
        let server = d.str().map_err(format)?.into();
        let inviter = d
            .bytes()
            .map_err(format)
            .ok()
            .and_then(ChatCert::from_bytes)
            .filter(|cert| cert.verify(&chat))
            .ok_or(MembershipError::Cert)?;
        let count = d.array().map_err(format)?.ok_or(MembershipError::Invite)?;
        let mut roster = Vec::new();
        let mut bad_roster = 0;
        for _ in 0..count {
            let mut item = d.clone();
            let cert = item
                .bytes()
                .ok()
                .and_then(ChatCert::from_bytes)
                .filter(|c| c.verify(&chat));
            if let Some(cert) = cert {
                d = item;
                roster.push(cert);
            } else {
                d.skip().map_err(format)?;
                bad_roster += 1;
            }
        }
        if d.position() != bytes.len() {
            return Err(MembershipError::Invite);
        }
        Ok(CheckedInvite {
            invite: Invite {
                seed,
                server,
                inviter,
                roster,
            },
            bad_roster,
        })
    }
}
