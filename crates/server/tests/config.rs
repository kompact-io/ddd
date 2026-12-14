use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = loop {
            let dir = std::env::temp_dir().join(format!(
                "ddd-config-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&dir) {
                Ok(()) => break dir,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("{}: {e}", dir.display()),
            }
        };
        Self(dir)
    }

    fn config(&self, text: &str) {
        fs::write(self.0.join("server.toml"), text).unwrap();
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ddd-server"));
        command.current_dir(&self.0);
        for key in [
            "DDD_LISTEN",
            "DDD_DATA",
            "DDD_MAX_BLOB_SIZE",
            "DDD_MAX_BLOB_LIFETIME",
            "DDD_MAX_REF_LIFETIME",
            "DDD_SWEEP_INTERVAL",
        ] {
            command.env_remove(key);
        }
        command
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_error(output: Output, message: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(message), "{stderr}");
}

#[test]
fn flags_then_env_then_file_then_defaults() {
    let fixture = Fixture::new();
    // Hold the port so that a valid configuration reaches bind and exits.
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = occupied.local_addr().unwrap().to_string();
    fixture.config(
        r#"
listen = "127.0.0.1:8080"
data = "from-file.redb"
max_blob_size = 1024
max_blob_lifetime = 40
max_ref_lifetime = 70
sweep_interval = 10
"#,
    );

    for (args, env_data, env_lifetime, data_file) in [
        (&[][..], None, "75", "from-file.redb"),
        (&[][..], Some("from-env.redb"), "75", "from-env.redb"),
        (
            &["--data", "from-flag.redb", "--max-blob-lifetime", "80"][..],
            Some("ignored-env.redb"),
            "60",
            "from-flag.redb",
        ),
    ] {
        let mut command = fixture.command();
        command
            .args(["--config", "server.toml", "--listen", &addr])
            .args(args)
            .env("DDD_MAX_BLOB_LIFETIME", env_lifetime);
        if let Some(data) = env_data {
            command.env("DDD_DATA", data);
        }
        assert_error(command.output().unwrap(), &addr);
        assert!(fixture.0.join(data_file).is_file());
    }
    assert!(!fixture.0.join("ignored-env.redb").exists());

    assert_error(
        fixture
            .command()
            .args(["--listen", &addr])
            .output()
            .unwrap(),
        &addr,
    );
    assert!(fixture.0.join("ddd.redb").is_file());
}

#[test]
fn invalid_config_does_not_open_database() {
    let fixture = Fixture::new();
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = occupied.local_addr().unwrap().to_string();
    for (text, message) in [
        ("data = [", "server.toml"),
        ("extra_key = 1", "unknown field"),
        ("listen = \"localhost:8080\"", "socket address"),
        ("max_blob_size = -1", "max_blob_size"),
        (
            "max_blob_lifetime = 12",
            "the maximum blob lifetime must be at least the maximum ref lifetime",
        ),
    ] {
        fixture.config(text);
        let output = fixture
            .command()
            .args(["--config", "server.toml", "--data", "untouched.redb"])
            .args(["--listen", &addr])
            .output()
            .unwrap();
        assert_error(output, message);
        assert!(!fixture.0.join("untouched.redb").exists());
    }

    assert_error(
        fixture
            .command()
            .args(["--config", "missing.toml", "--listen", &addr])
            .output()
            .unwrap(),
        "missing.toml",
    );
    assert!(!fixture.0.join("ddd.redb").exists());
}
