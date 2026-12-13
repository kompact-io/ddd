//! `ddd`: the command-line client. Its state is in a directory (`--dir`,
//! see [`state`]); chats there have local names.
//!
//! Randomness (keys, seeds, nonces) is the operating system's; time is the
//! system clock.

mod chat;
mod show;
mod state;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand};
use ddd_client::http::{Http, MAX_BODY};
use ddd_client::patterns::Operation;
use ddd_client::patterns::chat::Setup;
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
    /// Server base URL for new chats (a chat keeps its own).
    #[arg(long, env = "DDD_SERVER", default_value = "http://127.0.0.1:8080")]
    server: String,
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
    /// Start a chat on `--server`; prints your setup, to show a new member.
    Start {
        #[arg(value_parser = name)]
        name: String,
    },
    /// Join a chat from a member's setup; prints yours, to show them back.
    Join {
        #[arg(value_parser = name)]
        name: String,
        setup: Setup,
    },
    /// Add a member from their setup.
    Add {
        #[arg(value_parser = name)]
        name: String,
        setup: Setup,
    },
    /// Print your setup.
    Setup {
        #[arg(value_parser = name)]
        name: String,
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
    server: String,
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
