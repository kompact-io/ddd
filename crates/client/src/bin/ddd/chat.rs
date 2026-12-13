//! `ddd chat`: chats in `chats/<name>.chat`. Network I/O runs on a copy;
//! what a poll read is recorded under the lock, and only for members no
//! other `ddd` read meanwhile.

use anyhow::Result;
use ddd_client::patterns::capability::Seed;
use ddd_client::patterns::chat::{Chat, Fetched, Missing};
use ddd_core::VerifyingKey;
use ddd_core::encoding::b64url_encode;

use crate::{ChatCmd, Ctx, connect, now, random, run, show};

pub fn chat(ctx: &Ctx, cmd: ChatCmd) -> Result<()> {
    let (dir, id) = (&ctx.dir, ctx.dir.id()?);
    match cmd {
        ChatCmd::Start { name } => {
            let chat = Chat::start(&id, Seed(random()), ctx.server.clone());
            dir.locked(|| dir.create_chat(&name, &chat))?;
            println!("{}", chat.setup());
        }
        ChatCmd::Join { name, setup } => {
            let who = setup.cert.id;
            let chat = Chat::join(&id, setup)?;
            dir.locked(|| dir.create_chat(&name, &chat))?;
            seen_in(ctx, &id, &name, &who);
            println!("{}", chat.setup());
        }
        ChatCmd::Add { name, setup } => {
            let who = setup.cert.id;
            dir.locked(|| {
                let mut chat = dir.chat(&id, &name)?;
                chat.add(setup)?;
                dir.save_chat(&name, &chat)
            })?;
            seen_in(ctx, &id, &name, &who);
        }
        ChatCmd::Setup { name } => println!("{}", dir.chat(&id, &name)?.setup()),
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
            dir.locked(|| {
                let mut chat = dir.chat(&id, &name)?;
                chat.record_sent(&sent);
                dir.save_chat(&name, &chat)
            })?;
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
                    show(&chat, &got);
                    Ok(())
                })?;
                Ok(ok)
            })?;
        }
    }
    Ok(())
}

/// Say on stderr what happened (bad data loudly, missing data as a note),
/// and print the new messages by time, then as received.
fn show(chat: &Chat, got: &[Fetched]) {
    let who = |f: &Fetched| {
        let m = chat.member(&f.author).expect("recorded");
        b64url_encode(m.cert.id.as_bytes())
    };
    let mut all = Vec::new();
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
        all.extend(f.messages.iter().map(|m| (m.time, who.clone(), m.text())));
    }
    all.sort_by_key(|(time, ..)| *time);
    for (_, who, text) in all {
        println!("{who} {}", show::message(&text));
    }
}

/// Say on stderr whether a new member's id is in other chats here: if so,
/// it is the same person; if not, trust them because they showed you their
/// setup.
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
