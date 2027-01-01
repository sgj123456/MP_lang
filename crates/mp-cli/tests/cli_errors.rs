use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use mp_cli::format_diagnostic;

fn temp_file(contents: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("mp_cli_test_{}_{}.mp", std::process::id(), nanos));
    fs::write(&path, contents).unwrap();
    path
}

#[test]
fn diagnostic_shows_line_column_source_and_caret() {
    let text = format_diagnostic(
        "let x = 1;\nlet y = missing;",
        "demo.mp",
        2,
        9,
        "Undefined variable: missing",
    );
    assert!(
        text.contains("error: Undefined variable: missing"),
        "{text}"
    );
    assert!(text.contains("--> demo.mp:2:9"), "{text}");
    assert!(text.contains("2 | let y = missing;"), "{text}");
    assert!(text.contains("|         ^"), "{text}");
}

#[test]
fn runtime_error_cli_output_contains_source_snippet() {
    let path = temp_file("let a = 1;\nlet b = missing;\n");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("error: Undefined variable: missing"),
        "{stderr}"
    );
    assert!(stderr.contains(":2:9"), "{stderr}");
    assert!(stderr.contains("2 | let b = missing;"), "{stderr}");
    assert!(stderr.contains("|         ^"), "{stderr}");
}

#[test]
fn parser_error_cli_output_contains_source_snippet() {
    let path = temp_file("let x = ;\n");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error:"), "{stderr}");
    assert!(stderr.contains("1 | let x = ;"), "{stderr}");
    assert!(stderr.contains('^'), "{stderr}");
}

#[test]
fn lexer_error_cli_output_contains_source_snippet() {
    let path = temp_file("let x = \"unterminated");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error:"), "{stderr}");
    assert!(stderr.contains("1 | let x = "), "{stderr}");
}

#[test]
fn valid_program_exits_successfully() {
    let path = temp_file("let x = 1 + 2;\nprint(x);\n");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "3");
}

#[test]
fn cli_help_and_version_flags() {
    let version = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        format!("mp {}", env!("CARGO_PKG_VERSION"))
    );

    let help = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("Usage:"), "{stdout}");
    assert!(stdout.contains("--format"), "{stdout}");
    assert!(stdout.contains("--version"), "{stdout}");

    let unknown = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg("--does-not-exist")
        .output()
        .unwrap();
    assert!(!unknown.status.success());
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("unknown option"), "{stderr}");
    assert!(stderr.contains("--help"), "{stderr}");
}

#[test]
fn cli_passes_script_arguments_to_args_builtin() {
    let path = temp_file("print(args());\n");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg(&path)
        .arg("first")
        .arg("second")
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "[first, second]"
    );
}

#[test]
fn runtime_error_cli_output_includes_call_stack() {
    let path = temp_file("fn inner() { return missing }\nfn outer() { return inner() }\nouter()\n");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("error: Undefined variable: missing"),
        "{stderr}"
    );
    assert!(stderr.contains("in outer"), "{stderr}");
    assert!(stderr.contains("in inner"), "{stderr}");
    assert!(
        stderr.contains("1 | fn inner() { return missing }"),
        "{stderr}"
    );
}
