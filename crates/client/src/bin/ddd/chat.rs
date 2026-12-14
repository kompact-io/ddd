//! `ddd chat`: chats in `chats/<name>.chat`. Network I/O runs on a copy;
//! what a poll read is recorded under the lock, and only for members no
//! other `ddd` read meanwhile.

use anyhow::{Context, Result, bail};
use data_encoding::BASE64URL_NOPAD;
use ddd_client::patterns::capability::{Seed, WriteCap};
use ddd_client::patterns::chat::{
    Body, Chat, ChatCert, Fetched, INVITE_HINT, Invite, Missing, REPLY_HINT, Sent,
};
use ddd_client::patterns::read_sharing::{self, Link};
use ddd_core::encoding::{b64url_decode_32, b64url_encode};
use ddd_core::{SigningKey, VerifyingKey, refs};

use crate::{ChatCmd, Ctx, connect, now, random, run, show};

pub fn chat(ctx: &Ctx, cmd: ChatCmd) -> Result<()> {
    let (dir, id) = (&ctx.dir, ctx.dir.id()?);
    match cmd {
        ChatCmd::Start { name } => {
            let server = ctx.server.as_deref().unwrap_or("http://127.0.0.1:8080");
            if !read_sharing::valid_server(server) {
                bail!("not an HTTP(S) base URL");
            }
            let chat = Chat::start(&id, Seed(random()), server.into());
            dir.locked(|| dir.create_chat(&name, &chat))?;
        }
        ChatCmd::Invite {
            name,
            share_server,
            roster,
        } => {
            let chat = dir.chat(&id, &name)?;
            let server = publish_route(ctx, &chat, share_server.as_deref());
            println!(
                "{}",
                publish(server, INVITE_HINT, &chat.invite(roster).to_cbor())?
            );
        }
        ChatCmd::Reply { name, share_server } => {
            let chat = dir.chat(&id, &name)?;
            let server = publish_route(ctx, &chat, share_server.as_deref());
            println!("{}", publish(server, REPLY_HINT, &chat.cert.to_bytes())?);
        }
        ChatCmd::Join {
            name,
            code,
            share_server,
            expect_id,
            accept_roster,
            roster_id,
        } => {
            let expected = expect_id.as_deref().map(key).transpose()?;
            let selected = roster_id
                .iter()
                .map(|s| key(s))
                .collect::<Result<Vec<_>>>()?;
            let server = share_route(ctx, &code, share_server.as_deref())?;
            let bytes = fetch(server, code.cap.clone())?;
            let checked = Invite::from_cbor(&bytes)?;
            let invite = checked.invite;
            if checked.bad_roster != 0 {
                eprintln!(
                    "ddd: BAD DATA: ignored {} invalid optional roster entries",
                    checked.bad_roster
                );
            }
            let existing = || -> Result<Option<Chat>> {
                let Some(bytes) = crate::state::load(&dir.chat_path(&name))? else {
                    if let Some(other) = dir.name_for_seed(&id, &invite.seed)? {
                        bail!("this chat is already saved as `{other}`; use that name");
                    }
                    return Ok(None);
                };
                Ok(Some(Chat::from_bytes(&id, &bytes).context("not a chat")?))
            };
            let join = |existing: Option<Chat>| -> Result<Chat> {
                match existing {
                    Some(mut chat) => {
                        chat.accept_inviter(&invite, expected.as_ref())?;
                        Ok(chat)
                    }
                    None => {
                        if !read_sharing::valid_server(&invite.server) {
                            bail!("invite suggests an invalid chat server");
                        }
                        Ok(Chat::join(
                            &id,
                            &invite,
                            invite.server.clone(),
                            expected.as_ref(),
                        )?)
                    }
                }
            };
            // Reapply against the latest roster after network I/O.
            let joined = join(existing()?)?;
            let reply = publish(server, REPLY_HINT, &joined.cert.to_bytes())?;
            dir.locked(|| {
                let old = existing()?;
                let present = old.is_some();
                let mut joined = join(old)?;
                for &cert in &invite.roster {
                    let who = b64url_encode(cert.id.as_bytes());
                    match joined.check_member(&cert) {
                        Err(e) => eprintln!("ddd: BAD DATA: ignored roster entry {who}: {e}"),
                        Ok(true) if accept_roster || selected.contains(&cert.id) => {
                            joined.accept(cert)?;
                        }
                        Ok(true) => {
                            eprintln!("ddd: optional member {who} (use --roster-id to accept)")
                        }
                        Ok(false) => {}
                    }
                }
                if present {
                    dir.save_chat(&name, &joined)
                } else {
                    dir.create_chat(&name, &joined)
                }
            })?;
            seen_in(ctx, &id, &name, &invite.inviter.id);
            println!("{reply}");
        }
        ChatCmd::AcceptReply {
            name,
            code,
            share_server,
            expect_id,
        } => {
            let expected = expect_id.as_deref().map(key).transpose()?;
            let server = share_route(ctx, &code, share_server.as_deref())?;
            let cert = parse_cert(&fetch(server, code.cap.clone())?)?;
            if expected.is_some_and(|id| id != cert.id) {
                bail!("the identity doesn't match");
            }
            dir.locked(|| {
                let mut chat = dir.chat(&id, &name)?;
                chat.accept(cert)?;
                dir.save_chat(&name, &chat)
            })?;
            seen_in(ctx, &id, &name, &cert.id);
            eprintln!(
                "To introduce this member: ddd chat intro {name} {}",
                b64url_encode(cert.author.as_bytes())
            );
        }
        ChatCmd::AcceptIntro { name, certificate } => {
            let bytes = BASE64URL_NOPAD
                .decode(certificate.as_bytes())
                .ok()
                .context("not a chat certificate")?;
            let cert = parse_cert(&bytes)?;
            dir.locked(|| {
                let mut chat = dir.chat(&id, &name)?;
                chat.accept(cert)?;
                dir.save_chat(&name, &chat)
            })?;
        }
        ChatCmd::Intro { name, author } => {
            let chat = dir.chat(&id, &name)?;
            let cert = chat
                .member(&key(&author)?)
                .context("not an accepted member")?
                .cert;
            let (http, caps) = connect(&chat.server)?;
            let sent = run(
                &http,
                chat.send_body(caps, Body::intro(cert), now(), [random(), random()])?,
            )?;
            record_sent(ctx, &id, &name, &sent)?;
        }
        ChatCmd::Members { name } => {
            for m in dir.chat(&id, &name)?.members {
                println!("{}", b64url_encode(m.cert.id.as_bytes()));
            }
        }
        ChatCmd::Send { name, content } => {
            let text = content.text()?;
            let chat = dir.chat(&id, &name)?;
            let (http, caps) = connect(&chat.server)?;
            let sent = run(&http, chat.send(caps, &text, now(), [random(), random()])?)?;
            record_sent(ctx, &id, &name, &sent)?;
        }
        ChatCmd::Poll { name, polling } => {
            let (http, caps) = connect(&dir.chat(&id, &name)?.server)?;
            polling.repeat(|limit| {
                let chat = dir.chat(&id, &name)?;
                let mut ok = true;
                let mut got: Vec<Fetched> = Vec::new();
                for m in &chat.members {
                    let op = chat.fetch(&m.cert.author, caps, now(), limit);
                    match run(&http, op.expect("a member")) {
                        Ok(f) => {
                            ok &= f.bad.is_none();
                            got.push(f);
                        }
                        Err(e) => {
                            eprintln!("ddd: {}: {e:#}", b64url_encode(m.cert.id.as_bytes()));
                            ok = false;
                        }
                    }
                }
                dir.locked(|| {
                    let mut chat = dir.chat(&id, &name)?;
                    got.retain(|f| chat.record(f));
                    dir.save_chat(&name, &chat)?;
                    ok &= show(&name, &chat, &got);
                    Ok(())
                })?;
                Ok(ok)
            })?;
        }
    }
    Ok(())
}

fn key(text: &str) -> Result<VerifyingKey> {
    let b = b64url_decode_32(text).ok().context("not a verifying key")?;
    refs::author(&b)
        .ok()
        .filter(|k| !k.is_weak())
        .context("not a verifying key")
}

fn parse_cert(bytes: &[u8]) -> Result<ChatCert> {
    ChatCert::from_bytes(bytes).context("not a chat certificate")
}

pub(super) fn publish_route<'a>(
    ctx: &'a Ctx,
    chat: &'a Chat,
    preferred: Option<&'a str>,
) -> &'a str {
    preferred.or(ctx.server.as_deref()).unwrap_or(&chat.server)
}

fn share_route<'a>(ctx: &'a Ctx, link: &'a Link, fallback: Option<&'a str>) -> Result<&'a str> {
    link.server()
        .or(fallback)
        .or(ctx.server.as_deref())
        .context("specify the share server with --share-server")
}

fn publish(server: &str, hint: &str, bytes: &[u8]) -> Result<Link> {
    let (http, caps) = connect(server)?;
    let write = WriteCap {
        key: SigningKey::from_bytes(&random()),
        seed: Seed(random()),
    };
    let cap = run(
        &http,
        read_sharing::Publish::new(write, caps, bytes, now(), [random(), random()])?,
    )?;
    Ok(Link::new(cap, Some(server.into()), Some(hint.into()))?)
}

fn fetch(server: &str, cap: ddd_client::patterns::capability::ReadCap) -> Result<Vec<u8>> {
    let (http, caps) = connect(server)?;
    run(&http, read_sharing::Fetch::new(cap, caps, now()))?
        .context("share unavailable (missing or expired)")
}

fn record_sent(
    ctx: &Ctx,
    id: &ddd_client::patterns::identity::Id,
    name: &str,
    sent: &Sent,
) -> Result<()> {
    ctx.dir.locked(|| {
        let mut chat = ctx.dir.chat(id, name)?;
        chat.record_sent(sent);
        ctx.dir.save_chat(name, &chat)
    })
}

/// Say on stderr what happened (bad data loudly, missing data as a note),
/// and print the new messages by time, then as received.
fn show(name: &str, chat: &Chat, got: &[Fetched]) -> bool {
    let who = |f: &Fetched| {
        let m = chat.member(&f.author).expect("recorded");
        b64url_encode(m.cert.id.as_bytes())
    };
    let mut all = Vec::new();
    let mut ok = true;
    for f in got {
        let who = who(f);
        if let Some(e) = &f.bad {
            eprintln!("ddd: {who}: BAD DATA, ignored (forged or altered): {e}");
        }
        match f.missing {
            // Never heard from: nothing to say.
            Some(Missing::Ref) if f.from.is_none() => {}
            Some(Missing::Ref) => eprintln!("ddd: {who}: note: no ref (expired or dropped)"),
            Some(Missing::Newest(_)) => eprintln!("ddd: {who}: note: newest message missing"),
            Some(Missing::Stale) => eprintln!("ddd: {who}: note: stale ref (old or replayed)"),
            None => {}
        }
        if f.restarted {
            eprintln!("ddd: {who}: restarted: they lost their state or began again");
        }
        if f.missed > 0 {
            eprintln!("ddd: {who}: missed {} messages", f.missed);
        }
        all.extend(f.messages.iter().map(|m| (m.time, who.clone(), m)));
    }
    all.sort_by_key(|(time, ..)| *time);
    for (_, who, message) in all {
        if let Some(text) = message.text() {
            println!("{who} {}", show::message(&text));
        } else if let Body::Intro(cert) = &message.body {
            match chat.check_member(cert) {
                Ok(true) => {
                    let id = b64url_encode(cert.id.as_bytes());
                    let code = BASE64URL_NOPAD.encode(&cert.to_bytes());
                    println!(
                        "{who} introduced {id}. To accept: ddd chat accept-intro {name} {code}"
                    );
                }
                Ok(false) => {}
                Err(e) => {
                    eprintln!("ddd: {who}: BAD DATA, ignored introduction: {e}");
                    ok = false;
                }
            }
        }
    }
    ok
}

/// Say on stderr whether a new member's id is in other chats here: if so,
/// it is the same person; if not, trust them because they showed you their
/// share.
fn seen_in(ctx: &Ctx, id: &ddd_client::patterns::identity::Id, this: &str, who: &VerifyingKey) {
    let Ok(entries) = std::fs::read_dir(ctx.dir.chats()) else {
        return;
    };
    let mut names: Vec<String> = (entries.flatten())
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_stem()?.to_str()?.to_owned();
            if path.extension()? != "chat" || name == this {
                return None;
            }
            let chat = ctx.dir.chat(id, &name).ok()?;
            (chat.members.iter())
                .any(|m| m.cert.id == *who)
                .then_some(name)
        })
        .collect();
    names.sort();
    let who = b64url_encode(who.as_bytes());
    if names.is_empty() {
        eprintln!("ddd: {who}: an id in no other chat here");
    } else {
        eprintln!("ddd: {who}: also in {}", names.join(", "));
    }
}
