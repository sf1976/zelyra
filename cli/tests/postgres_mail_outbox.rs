use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn binary() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_zelyra"))
}

fn run(arguments: &[&str], database_url: &str) -> Output {
    Command::new(binary())
        .args(arguments)
        .env("ZELYRA_DATABASE_MAIN_URL", database_url)
        .output()
        .unwrap()
}

fn temporary_directory() -> PathBuf {
    std::env::temp_dir().join(format!("zelyra-postgres-mail-{}", std::process::id()))
}

#[test]
#[ignore = "requires ZELYRA_TEST_DATABASE_URL pointing to disposable /zelyra_mail197_test"]
fn postgres_mail_queue_and_operator_outbox_use_the_native_backend() {
    let database_url =
        std::env::var("ZELYRA_TEST_DATABASE_URL").expect("set disposable PostgreSQL outbox URL");
    let parsed = url::Url::parse(&database_url).unwrap();
    assert!(matches!(parsed.scheme(), "postgres" | "postgresql"));
    assert_eq!(parsed.path(), "/zelyra_mail197_test");

    let directory = temporary_directory();
    fs::create_dir_all(&directory).unwrap();
    let source = directory.join("main.zyl");
    fs::write(
        &source,
        r#"
database main { engine: postgres database: "zelyra_mail197_test" }

fn main() uses Email, Database(write: [_zelyra_outbox]) {
    transaction {
        mail_queue("recipient@example.test", "PostgreSQL outbox", "Queued transactionally")
    }
}
"#,
    )
    .unwrap();
    let source_path = source.to_str().unwrap();

    let setup = run(&["outbox", "setup", source_path], &database_url);
    assert!(
        setup.status.success(),
        "{}",
        String::from_utf8_lossy(&setup.stderr)
    );
    assert!(String::from_utf8_lossy(&setup.stdout).contains("Database outbox is ready"));

    let queued = run(&["run", source_path], &database_url);
    assert!(
        queued.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&queued.stdout),
        String::from_utf8_lossy(&queued.stderr)
    );

    let listed = run(
        &["outbox", "list", source_path, "--format", "json"],
        &database_url,
    );
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let document: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let events = document["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event_type"], "zelyra.mail.send");
    assert_eq!(events[0]["status"], "pending");

    fs::remove_file(source).unwrap();
    fs::remove_dir(directory).unwrap();
}
