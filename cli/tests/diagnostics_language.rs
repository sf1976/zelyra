use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_zelyra")
}

fn temporary_directory() -> PathBuf {
    std::env::temp_dir().join(format!("zelyra-error-language-{}", std::process::id()))
}

fn run(arguments: &[&str]) -> Output {
    Command::new(binary()).args(arguments).output().unwrap()
}

#[test]
fn check_localizes_supported_names_and_preserves_structured_identity() {
    let directory = temporary_directory();
    fs::create_dir_all(&directory).unwrap();
    let source = directory.join("unknown.zyl");
    fs::write(&source, "fn main() { unknown_name() }\n").unwrap();
    let path = source.to_str().unwrap();

    let english = run(&["check", path]);
    assert!(!english.status.success());
    let english_stderr = String::from_utf8_lossy(&english.stderr);
    assert!(
        english_stderr.contains("error[E-NAME-001]"),
        "{english_stderr}"
    );
    assert!(english_stderr.contains("unknown function `unknown_name`"));
    assert!(english_stderr.contains("unknown.zyl:1:13"));
    assert!(english_stderr
        .contains("Solution: Check the function name and define or import it in this project."));

    let german = run(&["--error-language", "de", "check", path]);
    assert!(!german.status.success());
    let german_stderr = String::from_utf8_lossy(&german.stderr);
    assert!(
        german_stderr.contains("error[E-NAME-001]"),
        "{german_stderr}"
    );
    assert!(german_stderr.contains("unbekannte Funktion `unknown_name`"));
    assert!(german_stderr.contains("unknown.zyl:1:13"));
    assert!(german_stderr.contains(
        "Lösung: Prüfe den Funktionsnamen und definiere oder importiere die Funktion im Projekt."
    ));

    let machine = run(&["check", path, "--format=json", "--error-language=de"]);
    assert!(!machine.status.success());
    let document: serde_json::Value =
        serde_json::from_slice(&machine.stdout).expect("check JSON must be valid");
    let diagnostic = &document["diagnostics"][0];
    assert_eq!(diagnostic["code"], "E-NAME-001");
    assert_eq!(diagnostic["message"], "unbekannte Funktion `unknown_name`");
    assert_eq!(diagnostic["span"]["start"]["line"], 1);
    assert_eq!(diagnostic["span"]["start"]["column"], 13);
    assert_eq!(diagnostic["file"], path);
    assert_eq!(
        diagnostic["remedy"],
        "Prüfe den Funktionsnamen und definiere oder importiere die Funktion im Projekt."
    );

    let typed_source = directory.join("type-mismatch.zyl");
    fs::write(
        &typed_source,
        "fn needs_int(value: Int) {}\nfn main() { needs_int(\"wrong\") }\n",
    )
    .unwrap();
    let typed_path = typed_source.to_str().unwrap();
    let english = run(&["check", typed_path, "--format=json"]);
    let german = run(&["check", typed_path, "--format=json", "--error-language=de"]);
    assert!(!english.status.success());
    assert!(!german.status.success());
    let english: serde_json::Value = serde_json::from_slice(&english.stdout).unwrap();
    let german: serde_json::Value = serde_json::from_slice(&german.stdout).unwrap();
    let english_diagnostic = &english["diagnostics"][0];
    let german_diagnostic = &german["diagnostics"][0];
    assert_eq!(english_diagnostic["code"], "E-TYPE-001");
    assert_eq!(german_diagnostic["code"], "E-TYPE-001");
    assert_eq!(
        english_diagnostic["message"],
        "type mismatch: expected `Int`, found `String`"
    );
    assert_eq!(
        german_diagnostic["message"],
        "Typkonflikt: erwartet `Int`, gefunden `String`"
    );
    assert!(english_diagnostic["remedy"].as_str().is_some());
    assert!(german_diagnostic["remedy"].as_str().is_some());
    assert_ne!(english_diagnostic["remedy"], german_diagnostic["remedy"]);
    assert_eq!(english_diagnostic["span"], german_diagnostic["span"]);
    assert_eq!(english_diagnostic["file"], german_diagnostic["file"]);

    let syntax_source = directory.join("syntax-error.zyl");
    fs::write(
        &syntax_source,
        "fn main() { if true {} else if false print(\"x\") }\n",
    )
    .unwrap();
    let syntax_path = syntax_source.to_str().unwrap();
    let english = run(&["check", syntax_path, "--format=json"]);
    let german = run(&["check", syntax_path, "--format=json", "--error-language=de"]);
    assert!(!english.status.success());
    assert!(!german.status.success());
    let english: serde_json::Value = serde_json::from_slice(&english.stdout).unwrap();
    let german: serde_json::Value = serde_json::from_slice(&german.stdout).unwrap();
    let english_diagnostic = &english["diagnostics"][0];
    let german_diagnostic = &german["diagnostics"][0];
    assert_eq!(english_diagnostic["code"], "E-PARSE-001");
    assert_eq!(german_diagnostic["code"], "E-PARSE-001");
    assert_eq!(
        english_diagnostic["message"],
        "expected a block after `else if`; use `else if condition { ... }`"
    );
    assert_eq!(
        german_diagnostic["message"],
        "Nach `else if` wird ein Block erwartet; schreibe `else if Bedingung { ... }`"
    );
    assert!(english_diagnostic["remedy"].as_str().is_some());
    assert!(german_diagnostic["remedy"].as_str().is_some());
    assert_eq!(english_diagnostic["span"], german_diagnostic["span"]);
    assert_eq!(english_diagnostic["file"], german_diagnostic["file"]);

    fs::remove_file(source).unwrap();
    fs::remove_file(typed_source).unwrap();
    fs::remove_file(syntax_source).unwrap();
    fs::remove_dir(directory).unwrap();
}

#[test]
fn unsupported_or_ambiguous_language_selection_fails_closed() {
    let unsupported = run(&["--error-language", "fr\u{001b}[31m", "--version"]);
    assert_eq!(unsupported.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&unsupported.stderr);
    assert!(stderr.contains("E-CLI-002"), "{stderr}");
    assert!(stderr.contains("expected `en` or `de`"));
    assert!(
        !stderr.contains("fr\u{001b}"),
        "invalid user input must not be echoed: {stderr}"
    );

    let missing = run(&["--version", "--error-language"]);
    assert_eq!(missing.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&missing.stderr);
    assert!(stderr.contains("requires `en` or `de`"), "{stderr}");

    let duplicate = run(&[
        "check",
        "unused.zyl",
        "--error-language=en",
        "--error-language=de",
    ]);
    assert_eq!(duplicate.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("specified only once"));

    let duplicate_after_german = run(&["--error-language=de", "--error-language=en", "--version"]);
    assert_eq!(duplicate_after_german.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&duplicate_after_german.stderr)
        .contains("darf nur einmal angegeben werden"));
}

#[test]
fn unrecognized_diagnostics_do_not_get_speculative_remedies() {
    let directory = std::env::temp_dir().join(format!(
        "zelyra-error-language-unrecognized-{}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let source = directory.join("invalid-token.zyl");
    fs::write(&source, "fn main() { @ }\n").unwrap();
    let path = source.to_str().unwrap();
    let output = run(&["check", path, "--format=json"]);
    assert!(!output.status.success());
    let document: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let diagnostics = document["diagnostics"].as_array().unwrap();
    assert!(!diagnostics.is_empty());
    assert!(diagnostics[0].get("remedy").is_none());
    fs::remove_file(source).unwrap();
    fs::remove_dir(directory).unwrap();
}
