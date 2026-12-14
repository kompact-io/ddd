use anyhow::Result;
use clap::Args;
use ddd_client::build_info::{self, Build, Comparison};
use ddd_client::http::Http;
use ddd_client::patterns::read_sharing::valid_server;

use crate::{Ctx, chat::publish_route, name};

#[derive(Args)]
pub struct Servers {
    /// Check a saved chat's server and the server used to publish its links.
    #[arg(long, value_parser = name)]
    chat: Option<String>,
    /// Share server to check (with --chat, overrides the usual publishing route).
    #[arg(long)]
    share_server: Option<String>,
}

const LOCAL: Build<'_> = Build {
    version: env!("CARGO_PKG_VERSION"),
    revision: match option_env!("DDD_GIT_REF") {
        Some(revision) => revision,
        None => "unknown",
    },
};

pub fn check(ctx: &Ctx, args: Servers) -> Result<()> {
    let share = args.share_server.as_deref();
    if let Some(name) = args.chat {
        let chat = ctx.dir.chat(&ctx.dir.id()?, &name)?;
        let routes = [
            ("Chat server", chat.server.as_str()),
            ("Share server", publish_route(ctx, &chat, share)),
        ];
        for (label, server) in routes {
            report(label, Some(server));
        }
    } else if share.is_some() {
        report("Share server", share);
    } else {
        report("Default server", ctx.server.as_deref());
    }
    Ok(())
}

fn report(label: &str, server: Option<&str>) {
    let response = server
        .filter(|s| valid_server(s))
        .and_then(|s| Http::new(s).ok()?.info().ok());
    let comparison = response.as_ref().and_then(|r| {
        let remote = build_info::read(r.status, r.header("content-type")?, &r.body)?;
        Some(build_info::compare(LOCAL, remote))
    });
    println!("{label}: {}", summary(comparison.as_ref()));
    if let Some(c) = comparison {
        for (field, values) in [("Version", c.version), ("Git revision", c.revision)] {
            if let Some((local, server)) = values {
                // Quote the server's text so it can't inject terminal controls or new lines.
                println!("  {field}: local {local:?}, server {server:?}");
            }
        }
        if !c.revision_verified && c.version.is_some() {
            println!("  Git revision not verified (unknown revision).");
        }
    }
}

fn summary(comparison: Option<&Comparison<'_>>) -> &'static str {
    match comparison {
        Some(c) if c.version.is_some() || c.revision.is_some() => "warning: different build",
        Some(c) if c.revision_verified => "build matches",
        Some(_) => "build not verified (unknown revision)",
        None => "build not verified (build info unavailable)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_status_distinguishes_differences_from_unknown_revisions() {
        let a = "a".repeat(40);
        let b = format!("{}b", "a".repeat(39));
        let build = |version, revision| Build { version, revision };
        let local = build("0.1.0", &a);

        let matched = build_info::compare(local, local);
        assert_eq!(summary(Some(&matched)), "build matches");
        assert_eq!((matched.version, matched.revision), (None, None));

        let version = build_info::compare(local, build("0.2.0", &a));
        assert_eq!(summary(Some(&version)), "warning: different build");
        assert_eq!(version.version, Some(("0.1.0", "0.2.0")));
        assert_eq!(version.revision, None);

        let revision = build_info::compare(local, build("0.1.0", &b));
        assert_eq!(summary(Some(&revision)), "warning: different build");
        assert_eq!(revision.version, None);
        assert_eq!(revision.revision, Some((a.as_str(), b.as_str())));

        let unknown = build_info::compare(build("0.1.0", "unknown"), local);
        assert_eq!(
            summary(Some(&unknown)),
            "build not verified (unknown revision)"
        );
        assert_eq!(unknown.revision, None);

        let partial = build_info::compare(local, build("0.2.0", "unknown"));
        assert_eq!(summary(Some(&partial)), "warning: different build");
        assert_eq!(partial.version, Some(("0.1.0", "0.2.0")));
        assert!(!partial.revision_verified);
        assert_eq!(summary(None), "build not verified (build info unavailable)");
    }
}
