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

#[test]
fn check_localizes_capability_privacy_sql_and_lex_diagnostics_with_stable_spans() {
    let directory = std::env::temp_dir().join(format!(
        "zelyra-error-language-catalog-{}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();

    let cases = [
        (
            "cap.zyl",
            "fn fetch() -> String { return http_get(\"https://example.com/\") }\nfn main() {}\n",
            "E-CAP-001",
            "uses network access",
            "nutzt network access",
        ),
        (
            "privacy.zyl",
            "fn leak(secret_token: String @secret) { print(secret_token) }\nfn main() {}\n",
            "E-PRIVACY-001",
            "cannot pass `@secret` value into `print`",
            "darf nicht an `print` übergeben werden",
        ),
        (
            "tenant_sql.zyl",
            "table invoices scoped by tenant_id: Id { id: Id primary auto tenant_id: Id required }\nfn list_all() -> Int uses Database(read: [invoices]) {\n    rows = sql<invoices[]> { SELECT id FROM invoices }\n    return len(rows)\n}\nfn main() {}\n",
            "E-TENANT-003",
            "missing required conjunctive",
            "benötigt den verbindlichen Filter",
        ),
        (
            "bad_sql.zyl",
            "table items { id: Id primary auto name: String(50) }\nfn q() -> Int uses Database {\n    rows = sql<items[]> { SELECT missing_col FROM items }\n    return len(rows)\n}\nfn main() {}\n",
            "E-SQL-004",
            "does not exist in the referenced tables",
            "existiert nicht in den referenzierten Tabellen",
        ),
        (
            "lex.zyl",
            "fn main() { text = \"unclosed }\n",
            "E-LEX-001",
            "unterminated literal",
            "Nicht geschlossenes Zeichenketten- oder Zeichenliteral",
        ),
    ];

    for (filename, body, expected_code, en_fragment, de_fragment) in cases {
        let file = directory.join(filename);
        fs::write(&file, body).unwrap();
        let path = file.to_str().unwrap();

        let en_json = run(&["check", path, "--format=json"]);
        let de_json = run(&["check", path, "--format=json", "--error-language=de"]);
        assert!(!en_json.status.success(), "{filename} should fail");
        assert!(!de_json.status.success(), "{filename} should fail in de");

        let en_doc: serde_json::Value = serde_json::from_slice(&en_json.stdout).unwrap();
        let de_doc: serde_json::Value = serde_json::from_slice(&de_json.stdout).unwrap();
        let en_diag = &en_doc["diagnostics"][0];
        let de_diag = &de_doc["diagnostics"][0];

        assert_eq!(en_diag["code"], expected_code, "{filename}: {en_diag}");
        assert_eq!(de_diag["code"], expected_code, "{filename}: {de_diag}");
        assert_eq!(en_diag["file"], de_diag["file"], "{filename}");
        assert_eq!(en_diag["span"], de_diag["span"], "{filename}");

        let en_msg = en_diag["message"].as_str().unwrap();
        let de_msg = de_diag["message"].as_str().unwrap();
        assert!(en_msg.contains(en_fragment), "{filename}: {en_msg}");
        assert!(de_msg.contains(de_fragment), "{filename}: {de_msg}");

        let en_remedy = en_diag["remedy"].as_str().unwrap();
        let de_remedy = de_diag["remedy"].as_str().unwrap();
        assert!(!en_remedy.is_empty(), "{filename} missing en remedy");
        assert!(!de_remedy.is_empty(), "{filename} missing de remedy");
        assert_ne!(en_remedy, de_remedy, "{filename} remedies must localize");

        let de_human = run(&["--error-language=de", "check", path]);
        assert!(!de_human.status.success());
        let de_stderr = String::from_utf8_lossy(&de_human.stderr);
        assert!(de_stderr.contains(expected_code), "{de_stderr}");
        assert!(de_stderr.contains(de_fragment), "{de_stderr}");
        assert!(de_stderr.contains("Lösung:"), "{de_stderr}");

        fs::remove_file(&file).unwrap();
    }

    fs::remove_dir(directory).unwrap();
}

#[test]
fn runtime_division_by_zero_is_equivalent_across_backends_and_languages() {
    let directory = std::env::temp_dir().join(format!(
        "zelyra-error-language-runtime-parity-{}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let file = directory.join("div_zero.zyl");
    fs::write(&file, "fn main() {\n    _ = 10 / 0\n}\n").unwrap();
    let path = file.to_str().unwrap();

    for backend in ["ast", "mir", "bytecode"] {
        let en = run(&["run", path, "--backend", backend]);
        assert!(!en.status.success(), "{backend} en should fail");
        let en_stderr = String::from_utf8_lossy(&en.stderr);
        assert!(
            en_stderr.contains("error[E-RUNTIME-001]: division by zero"),
            "{backend}: {en_stderr}"
        );
        assert!(
            en_stderr.contains("div_zero.zyl:2:9"),
            "{backend}: {en_stderr}"
        );
        assert!(
            en_stderr.contains("Solution: Ensure the divisor is non-zero"),
            "{backend}: {en_stderr}"
        );

        let de = run(&["--error-language=de", "run", path, "--backend", backend]);
        assert!(!de.status.success(), "{backend} de should fail");
        let de_stderr = String::from_utf8_lossy(&de.stderr);
        assert!(
            de_stderr.contains("error[E-RUNTIME-001]: Division durch Null"),
            "{backend}: {de_stderr}"
        );
        assert!(
            de_stderr.contains("div_zero.zyl:2:9"),
            "{backend}: {de_stderr}"
        );
        assert!(
            de_stderr.contains(
                "Lösung: Stelle vor der Division sicher, dass der Divisor ungleich Null ist"
            ),
            "{backend}: {de_stderr}"
        );
    }

    fs::remove_file(&file).unwrap();
    fs::remove_dir(directory).unwrap();
}
