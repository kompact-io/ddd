//! The `ddd` binary against a real server: each client its own process and
//! state directory. The binary uses the system clock, so these servers
//! start at it.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use ddd_client::patterns::capability::{Seed, WriteCap};
use ddd_client::patterns::chat::{Body, Chat, Sending};
use ddd_client::patterns::identity::Id;
use ddd_client::patterns::read_sharing::{Link, Publish};
use ddd_core::encoding::{b64url_decode_32, b64url_encode};
use ddd_core::{PAYLOAD_LEN, RefSigned, SigningKey};
use ddd_dto::Capabilities;

use super::patterns::nonce;
use super::{LIFE, Server, caps, key};

/// The `ddd` binary: `$DDD_BIN`, or else in the closest directory above
/// this test's executable that holds one (`target/<profile>/`). It is
/// another package's target, which cargo builds for a workspace build
/// (`cargo nextest run --workspace`) but not for `-p ddd-e2e` alone.
fn ddd_bin() -> PathBuf {
    if let Some(bin) = std::env::var_os("DDD_BIN") {
        return bin.into();
    }
    let exe = std::env::current_exe().unwrap();
    (exe.ancestors().skip(1))
        .map(|d| d.join("ddd"))
        .find(|p| p.is_file())
        .expect("no `ddd` binary: build it (cargo build -p ddd-client) or set DDD_BIN")
}

fn system_now() -> u64 {
    (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
        .unwrap()
        .as_secs()
}

/// The `ddd` binary, with its own state directory, against a server.
struct Cli {
    /// Its state directory, `root/state`, and files to send in `root`.
    root: PathBuf,
    dir: PathBuf,
    server: String,
}

impl Cli {
    /// A client with a fresh, empty state directory.
    fn new(s: &Server, name: &str) -> Cli {
        let root = std::env::temp_dir().join(format!("ddd-e2e-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Cli {
            dir: root.join("state"),
            root,
            server: s.base.clone(),
        }
    }

    /// Run `ddd <args>`.
    fn output(&self, args: &[&[u8]]) -> Output {
        Command::new(ddd_bin())
            .arg("--server")
            .arg(&self.server)
            .arg("--dir")
            .arg(&self.dir)
            .args(args.iter().map(|a| OsStr::from_bytes(a)))
            .output()
            .unwrap()
    }

    /// Run `ddd <args>`: (success, stdout, stderr).
    fn try_run(&self, args: &[&[u8]]) -> (bool, String, String) {
        let out = self.output(args);
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (out.status.success(), text(out.stdout), text(out.stderr))
    }

    /// Run `ddd <args>`, which must succeed: (stdout, stderr).
    fn run2(&self, args: &[&str]) -> (String, String) {
        let args: Vec<&[u8]> = args.iter().map(|a| a.as_bytes()).collect();
        let (ok, out, err) = self.try_run(&args);
        assert!(ok, "ddd {args:?}: {err}");
        (out, err)
    }

    /// Run `ddd <args>`, which must succeed: its stdout.
    fn run(&self, args: &[&str]) -> String {
        self.run2(args).0
    }

    /// Run `ddd <args>`, which must fail: its stderr.
    fn fail(&self, args: &[&str]) -> String {
        let args: Vec<&[u8]> = args.iter().map(|a| a.as_bytes()).collect();
        let (ok, _, err) = self.try_run(&args);
        assert!(!ok, "ddd {args:?} succeeded");
        err
    }

    /// Write a file to send; its path.
    fn file(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.root.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().into()
    }

    fn chat(&self, name: &str) -> Chat {
        let key = std::fs::read_to_string(self.dir.join("id")).unwrap();
        let id = Id {
            key: SigningKey::from_bytes(&b64url_decode_32(key.trim()).unwrap()),
        };
        let bytes = std::fs::read(self.dir.join(format!("chats/{name}.chat"))).unwrap();
        Chat::from_bytes(&id, &bytes).unwrap()
    }
}

#[test]
fn server_diagnostics_keep_chat_and_share_routes_separate() {
    let chat = Server::start_at(system_now());
    let share = Server::start_at(system_now());
    let cli = Cli::new(&chat, "diagnostics");
    cli.run(&["id", "new"]);
    cli.run(&["chat", "start", "local"]);

    // A base with a path prefix must not accidentally check the root /info.
    let missing = format!("{}/missing/", share.base);
    let out = cli.run(&["server", "--chat", "local", "--share-server", &missing]);
    assert!(
        out.starts_with("Chat server: build matches\n")
            || out.starts_with("Chat server: build not verified (unknown revision)\n"),
        "{out}"
    );
    assert!(out.ends_with("Share server: build not verified (build info unavailable)\n"));
    assert_eq!(cli.chat("local").server, chat.base);
    assert!(
        !cli.run(&["chat", "invite", "local", "--share-server", &share.base])
            .is_empty()
    );
}

fn reply_code(s: &Server, bytes: &[u8], k: u8) -> String {
    let write = WriteCap {
        key: key(k),
        seed: Seed([k + 1; 32]),
    };
    s.http
        .run(Publish::new(write, caps(), bytes, s.now(), [nonce(), nonce()]).unwrap())
        .unwrap()
        .to_base64()
}

impl Drop for Cli {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Two clients chat: start, join, add, send from each, poll on each.
#[test]
fn cli_chat() {
    let s = Server::start_at(system_now());
    let (alice, bob) = (Cli::new(&s, "alice"), Cli::new(&s, "bob"));
    assert!(
        alice
            .fail(&["chat", "start", "talk"])
            .contains("ddd id new")
    );
    let alice_id = alice.run(&["id", "new"]).trim().to_string();
    let bob_id = bob.run(&["id", "new"]).trim().to_string();
    assert_eq!(alice.run(&["id", "show"]).trim(), alice_id);
    assert!(alice.fail(&["id", "new"]).contains("exists"));

    alice.run(&["chat", "start", "talk"]);
    let alice_link = alice.run(&["chat", "invite", "talk"]);
    assert!(alice_link.starts_with("ddd:v1:read:"));
    let link: Link = alice_link.trim().parse().unwrap();
    assert_eq!(link.server(), Some(s.base.as_str()));
    assert_eq!(alice.run(&["chat", "members", "talk"]), "");
    assert!(
        bob.fail(&[
            "chat",
            "join",
            "talk",
            alice_link.trim(),
            "--expect-id",
            &bob_id
        ])
        .contains("identity")
    );
    let (bob_reply, err) = bob.run2(&[
        "chat",
        "join",
        "talk",
        &link.cap.to_base64(),
        "--expect-id",
        &alice_id,
    ]);
    assert!(err.contains("in no other chat"), "{err}");
    assert_eq!(alice.run(&["chat", "members", "talk"]), "");
    alice.run(&["chat", "accept-reply", "talk", bob_reply.trim()]);
    bob.run(&["chat", "join", "talk", alice_link.trim()]);
    assert!(
        bob.fail(&["chat", "join", "duplicate", alice_link.trim()])
            .contains("already saved")
    );
    let fresh_reply = bob.run(&["chat", "reply", "talk"]);
    assert_ne!(fresh_reply, bob_reply);
    alice.run(&["chat", "accept-reply", "talk", fresh_reply.trim()]);
    assert_eq!(
        alice.run(&["chat", "members", "talk"]),
        format!("{bob_id}\n")
    );
    assert_eq!(
        bob.run(&["chat", "members", "talk"]),
        format!("{alice_id}\n")
    );
    // Another chat's reply, a forged one, and a name that isn't a plain
    // file name are refused.
    alice.run(&["chat", "start", "other"]);
    let other = alice.run(&["chat", "invite", "other"]);
    assert!(
        bob.fail(&["chat", "join", "talk", other.trim()])
            .contains("another chat")
    );
    let mut forged = bob.chat("talk").cert.to_bytes();
    forged[191] ^= 1;
    let forged = reply_code(&s, &forged, 55);
    assert!(
        alice
            .fail(&["chat", "accept-reply", "talk", &forged])
            .contains("certificate")
    );
    alice.fail(&["chat", "start", "../talk"]);
    alice.fail(&["chat", "accept-reply", "talk", "ddd:v1:read:x"]);
    // In a second chat, each is known from the first.
    let (bob_other, err) = bob.run2(&["chat", "join", "other", other.trim()]);
    assert!(err.contains(&format!("{alice_id}: also in talk")), "{err}");
    assert!(
        alice
            .fail(&["chat", "accept-reply", "talk", bob_other.trim()])
            .contains("certificate")
    );
    let (_, err) = alice.run2(&["chat", "accept-reply", "other", bob_other.trim()]);
    assert!(err.contains(&format!("{bob_id}: also in talk")), "{err}");

    let poll = ["chat", "poll", "talk", "--once"];
    assert_eq!(bob.run(&poll), "");
    alice.run(&["chat", "send", "talk", "hi bob"]);
    alice.run(&["chat", "send", "talk", "*you* there?"]);
    bob.run(&["chat", "send", "talk", "**yes**"]);
    assert_eq!(
        bob.run(&poll),
        format!("{alice_id} hi bob\n{alice_id} *you* there?\n")
    );
    assert_eq!(alice.run(&poll), format!("{bob_id} **yes**\n"));
    assert_eq!(bob.run(&poll), "");
    // Piped, text is printed as is, control characters and all.
    alice.run(&["chat", "send", "talk", "a\x1b[31mb\nc"]);
    assert_eq!(bob.run(&poll), format!("{alice_id} a\x1b[31mb\nc\n"));
    // From a file; not UTF-8 is refused.
    let file = alice.file("msg", b"# from a file\n");
    alice.run(&["chat", "send", "talk", "--file", &file]);
    assert_eq!(bob.run(&poll), format!("{alice_id} # from a file\n\n"));
    let file = alice.file("bad", b"caf\xe9");
    assert!(
        alice
            .fail(&["chat", "send", "talk", "--file", &file])
            .contains("not UTF-8")
    );
    alice.fail(&["chat", "send", "talk"]);
}

/// `ddd chat poll` reports a member's bad data loudly on stderr, still
/// prints the others, and exits non-zero; what it read is kept.
#[test]
fn cli_chat_poll_failure() {
    let s = Server::start_at(system_now());
    let (alice, dave) = (Cli::new(&s, "alice2"), Cli::new(&s, "dave"));
    let alice_id = alice.run(&["id", "new"]).trim().to_string();
    dave.run(&["id", "new"]);
    dave.run(&["chat", "start", "talk"]);
    let dave_invite = dave.run(&["chat", "invite", "talk"]);
    let alice_reply = alice.run(&["chat", "join", "talk", dave_invite.trim()]);
    dave.run(&["chat", "accept-reply", "talk", alice_reply.trim()]);

    // Mallory joins too, but her ref in the chat isn't a feed.
    let mallory = Id { key: key(9) };
    let seed = dave.chat("talk").me.seed;
    let chat = Chat::start(&mallory, seed, s.base.clone());
    let reply = reply_code(&s, &chat.cert.to_bytes(), 56);
    dave.run(&["chat", "accept-reply", "talk", &reply]);
    let r = RefSigned {
        seq: 0,
        expire_at: system_now() + 100,
        payload: [0; PAYLOAD_LEN],
    };
    s.put_ref(&r.sign(&chat.me.key), None).unwrap();

    alice.run(&["chat", "send", "talk", "hi"]);
    let poll: [&[u8]; 4] = [b"chat", b"poll", b"talk", b"--once"];
    let (ok, out, err) = dave.try_run(&poll);
    assert!(!ok, "a member failed");
    assert_eq!(out, format!("{alice_id} hi\n"));
    let mallory_id = b64url_encode(mallory.key.verifying_key().as_bytes());
    assert!(
        err.contains(&format!("ddd: {mallory_id}: BAD DATA")),
        "{err}"
    );
    // Alice's feed was read and kept; Mallory's still fails.
    let (ok, out, err) = dave.try_run(&poll);
    assert!(
        !ok && out.is_empty() && err.contains(&mallory_id),
        "{out} {err}"
    );
}

/// `ddd chat poll` says when messages were missed (past `--limit`), and
/// when a member restarted (their ref expired and they began again).
#[test]
fn cli_chat_missed_and_restarted() {
    let s = Server::start_at(system_now());
    let (alice, bob) = (Cli::new(&s, "alice3"), Cli::new(&s, "bob3"));
    let alice_id = alice.run(&["id", "new"]).trim().to_string();
    bob.run(&["id", "new"]);
    alice.run(&["chat", "start", "talk"]);
    let alice_invite = alice.run(&["chat", "invite", "talk"]);
    bob.run(&["chat", "join", "talk", alice_invite.trim()]);
    for m in ["one", "two", "three"] {
        alice.run(&["chat", "send", "talk", m]);
    }
    let (out, err) = bob.run2(&["chat", "poll", "talk", "--once", "--limit", "1"]);
    assert_eq!(out, format!("{alice_id} three\n"));
    assert!(
        err.contains(&format!("{alice_id}: missed 2 messages")),
        "{err}"
    );

    // Alice's ref expires; another device of hers begins again at 0. Its
    // ref is short-lived, so Bob, on the system clock, accepts its expiry.
    // Past the old ref's expiry (sent at or before now, for LIFE - 60 s).
    let now = system_now() + LIFE - 59;
    s.set_now(now);
    // Meanwhile, Bob is told quietly that her ref is gone.
    let (out, err) = bob.run2(&["chat", "poll", "talk", "--once"]);
    assert!(
        out.is_empty() && err.contains(&format!("{alice_id}: note: no ref")),
        "{err}"
    );
    let key = std::fs::read_to_string(alice.dir.join("id")).unwrap();
    let id = Id {
        key: SigningKey::from_bytes(&b64url_decode_32(key.trim()).unwrap()),
    };
    let seed = alice.chat("talk").me.seed;
    let short = Capabilities {
        max_ref_lifetime: 100,
        ..caps()
    };
    let nonces = [[1; 24], [2; 24]];
    let op = Sending::new(
        id.write_cap(seed),
        short,
        None,
        Body::Text(b"again".into()),
        now,
        nonces,
    );
    assert_eq!(s.http.run(op.unwrap()).unwrap().message.n, 0);
    let (out, err) = bob.run2(&["chat", "poll", "talk", "--once"]);
    assert_eq!(out, format!("{alice_id} again\n"));
    assert!(err.contains(&format!("{alice_id}: restarted")), "{err}");
}
