//! `ddd`: the command-line client. Its state is in a directory (`--dir`,
//! see [`state`]); chats there have local names.
//!
//! Randomness (keys, seeds, nonces) is the operating system's; time is the
//! system clock.

mod chat;
mod diagnostics;
mod show;
mod state;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand};
use ddd_client::http::{Http, MAX_BODY};
use ddd_client::patterns::Operation;
use ddd_client::patterns::read_sharing::{Link, valid_server};
use ddd_client::proto;
use ddd_core::encoding::b64url_encode;
use ddd_dto::Capabilities;

use state::{Dir, name};

#[derive(Parser)]
#[command(version, about = "DDD, a digital dead drop: command-line client")]
struct Cli {
    /// Directory for the identity and chats [default: ~/.ddd].
    #[arg(long, env = "DDD_DIR")]
    dir: Option<PathBuf>,
    /// Server for new chats and default share routing.
    #[arg(long, env = "DDD_SERVER")]
    server: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Your identity: a long-lived key pair, known only to those you tell.
    #[command(subcommand)]
    Id(IdCmd),
    /// Chats: each member writes a pointer to their newest message, under
    /// a shared seed.
    #[command(subcommand)]
    Chat(Box<ChatCmd>),
    /// Compare the local build with the selected server builds.
    Server(diagnostics::Servers),
}

#[derive(Subcommand)]
enum IdCmd {
    /// Make your identity; prints its id (verifying key).
    New,
    /// Print your id.
    Show,
}

/// A message: text, or a UTF-8 file.
#[derive(Args)]
struct Content {
    #[arg(required_unless_present = "file", conflicts_with = "file")]
    text: Option<String>,
    /// Use this file instead (`-` for stdin).
    #[arg(long)]
    file: Option<PathBuf>,
}

impl Content {
    fn text(self) -> Result<String> {
        match (self.text, self.file) {
            (Some(text), _) => Ok(text),
            (None, Some(file)) => {
                String::from_utf8(read_input(&file)?).map_err(|_| anyhow!("not UTF-8 text"))
            }
            (None, None) => unreachable!("clap requires one"),
        }
    }
}

/// How to poll.
#[derive(Args)]
struct Polling {
    /// Poll once and exit; the exit status is non-zero if a member sent bad
    /// data or couldn't be read.
    #[arg(long)]
    once: bool,
    /// Seconds between polls.
    #[arg(long, default_value_t = 10)]
    interval: u64,
    /// Most messages fetched per member per poll.
    #[arg(long, default_value_t = 1000)]
    limit: usize,
}

#[derive(Subcommand)]
enum ChatCmd {
    /// Start a local chat (defaults to http://127.0.0.1:8080).
    Start {
        #[arg(value_parser = name)]
        name: String,
    },
    /// Publish a new invitation and print its read share code.
    Invite {
        #[arg(value_parser = name)]
        name: String,
        #[arg(long)]
        share_server: Option<String>,
        /// Disclose the accepted roster alongside your certificate.
        #[arg(long)]
        roster: bool,
    },
    /// Publish a fresh reply share for a chat you have already joined.
    Reply {
        #[arg(value_parser = name)]
        name: String,
        #[arg(long)]
        share_server: Option<String>,
    },
    /// Fetch an invite, accept the inviter, and print your reply share code.
    Join {
        #[arg(value_parser = name)]
        name: String,
        code: Link,
        /// Fallback when the code does not specify a share server.
        #[arg(long)]
        share_server: Option<String>,
        /// Verify that the inviter matches this known verifying identity.
        #[arg(long)]
        expect_id: Option<String>,
        /// Accept all valid optional roster entries.
        #[arg(long)]
        accept_roster: bool,
        /// Accept an optional roster entry by verifying identity (repeatable).
        #[arg(long)]
        roster_id: Vec<String>,
    },
    /// Fetch and explicitly accept a certificate reply.
    AcceptReply {
        #[arg(value_parser = name)]
        name: String,
        code: Link,
        #[arg(long)]
        share_server: Option<String>,
        #[arg(long)]
        expect_id: Option<String>,
    },
    /// Accept the certificate printed for an introduction during a poll.
    AcceptIntro {
        #[arg(value_parser = name)]
        name: String,
        certificate: String,
    },
    /// Introduce a member you already accepted, by chat author.
    Intro {
        #[arg(value_parser = name)]
        name: String,
        author: String,
    },
    /// Print the members' ids.
    Members {
        #[arg(value_parser = name)]
        name: String,
    },
    /// Send a message (Markdown).
    Send {
        #[arg(value_parser = name)]
        name: String,
        #[command(flatten)]
        content: Content,
    },
    /// Print new messages as `<id> <text>`, by time; poll until
    /// interrupted. On stderr: bad data from a member (forged or altered:
    /// ignored), or a member who can't be read, as errors; missing data,
    /// messages missed and a member who restarted as notes.
    Poll {
        #[arg(value_parser = name)]
        name: String,
        #[command(flatten)]
        polling: Polling,
    },
}

pub struct Ctx {
    dir: Dir,
    server: Option<String>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let dir = match cli.dir {
        Some(d) => d,
        None => PathBuf::from(std::env::var_os("HOME").context("HOME not set; pass --dir")?)
            .join(".ddd"),
    };
    let ctx = Ctx {
        dir: Dir(dir),
        server: cli.server,
    };
    match cli.cmd {
        Cmd::Id(cmd) => {
            let id = match cmd {
                IdCmd::New => ctx.dir.new_id(random())?,
                IdCmd::Show => ctx.dir.id()?,
            };
            println!("{}", b64url_encode(id.key.verifying_key().as_bytes()));
        }
        Cmd::Chat(cmd) => chat::chat(&ctx, *cmd)?,
        Cmd::Server(args) => diagnostics::check(&ctx, args)?,
    }
    Ok(())
}

impl Polling {
    /// Run `poll` once, or every `interval` until interrupted (reporting
    /// errors and going on). `poll` is `false` if a member couldn't be
    /// read.
    fn repeat(&self, mut poll: impl FnMut(usize) -> Result<bool>) -> Result<()> {
        loop {
            match poll(self.limit) {
                Ok(false) if self.once => bail!("some members sent bad data or couldn't be read"),
                Err(e) if self.once => return Err(e),
                Err(e) => eprintln!("ddd: {e:#}"),
                Ok(_) => {}
            }
            if self.once {
                return Ok(());
            }
            std::thread::sleep(Duration::from_secs(self.interval));
        }
    }
}

/// A transport to `server`, and its capabilities.
fn connect(server: &str) -> Result<(Http, Capabilities)> {
    if !valid_server(server) {
        bail!("use an HTTP(S) base URL without credentials, query or fragment");
    }
    let mut http = Http::new(server)?;
    let resp = http.send(proto::caps()).map_err(|e| anyhow!(e))?;
    let caps = proto::read_caps(&resp).with_context(|| format!("{server}: capabilities"))?;
    http.max_body = MAX_BODY.max(caps.max_blob_size);
    Ok((http, caps))
}

fn run<O: Operation>(http: &Http, op: O) -> Result<O::Output> {
    http.run(op).map_err(|e| anyhow!(e))
}

fn now() -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH))
        .expect("clock after 1970")
        .as_secs()
}

/// Fresh random bytes: keys, seeds, nonces.
fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("the OS's randomness");
    b
}

fn read_input(path: &Path) -> Result<Vec<u8>> {
    if path == Path::new("-") {
        let mut buf = Vec::new();
        std::io::stdin().read_to_end(&mut buf)?;
        Ok(buf)
    } else {
        std::fs::read(path).with_context(|| format!("reading {}", path.display()))
    }
}
