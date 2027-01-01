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

#[test]
fn format_rewrites_file_in_place() {
    let path = temp_file("let x=1+2\nprint(x)\n");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg("--format")
        .arg("--inplace")
        .arg(&path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    let formatted = fs::read_to_string(&path).unwrap();
    let _ = fs::remove_file(&path);
    assert_eq!(formatted, "let x = 1 + 2;\nprint(x)\n");
}

#[test]
fn format_reads_stdin_and_rejects_inplace_stdin() {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = Command::new(env!("CARGO_BIN_EXE_mp"))
        .args(["--format", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"fn add(a,b){return a+b}\nprint(add(1,2))\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "fn add(a, b) {\n    return a + b\n}\nprint(add(1, 2))\n"
    );

    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .args(["--format", "-w", "-"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--inplace"));
}

#[test]
fn format_check_reports_unformatted_input() {
    let formatted = temp_file("let x = 1 + 2;\nprint(x)\n");
    let status = Command::new(env!("CARGO_BIN_EXE_mp"))
        .args(["--format", "--check"])
        .arg(&formatted)
        .status()
        .unwrap();
    assert!(status.success());

    let unformatted = temp_file("let x=1+2;\nprint(x)\n");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .args(["--format", "--check"])
        .arg(&unformatted)
        .output()
        .unwrap();
    let _ = fs::remove_file(&formatted);
    let _ = fs::remove_file(&unformatted);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("would be reformatted"), "{stderr}");
    assert!(output.stdout.is_empty());

    let conflict = Command::new(env!("CARGO_BIN_EXE_mp"))
        .args(["--format", "--check", "--inplace", "missing.mp"])
        .output()
        .unwrap();
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("cannot be used together"));
}

#[test]
fn lint_reports_static_diagnostics_without_running() {
    let clean = temp_file("let value = 1;\nprint(value);\n");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .args(["--lint"])
        .arg(&clean)
        .output()
        .unwrap();
    let _ = fs::remove_file(&clean);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());

    let path = temp_file("let unused = 1;\n");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg("--lint")
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("warning: [MP016] Variable 'unused' is never used"),
        "{stderr}"
    );
    assert!(stderr.contains("1 | let unused = 1;"), "{stderr}");
    assert!(stderr.contains("|     ^"), "{stderr}");

    let syntax = temp_file("let x = ;\n");
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg("--lint")
        .arg(&syntax)
        .output()
        .unwrap();
    let _ = fs::remove_file(&syntax);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error: [MP002]"), "{stderr}");
}

#[test]
fn cli_run_resolves_relative_imports_from_script_directory() {
    let dir = std::env::temp_dir().join(format!("mp_cli_import_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("lib.mp"),
        "fn greet(name) { return \"hi \" + name }\n",
    )
    .unwrap();
    let script = dir.join("main.mp");
    fs::write(
        &script,
        "import \"lib.mp\" as lib\nprint(lib.greet(\"mp\"))\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg(&script)
        .output()
        .unwrap();
    let result = output.status.success();
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let _ = fs::remove_dir_all(&dir);
    assert!(result, "stderr: {stderr}");
    assert_eq!(stdout.trim(), "hi mp");
}

#[test]
fn lint_checks_relative_import_paths_for_files_but_not_stdin() {
    let dir = std::env::temp_dir().join(format!("mp_cli_lint_import_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("main.mp");
    fs::write(&script, "import \"missing.mp\" as lib\nlib.value\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg("--lint")
        .arg(&script)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let failed = !output.status.success();
    let _ = fs::remove_dir_all(&dir);
    assert!(failed);
    assert!(
        stderr.contains("error: [MP017] Cannot resolve import 'missing.mp'"),
        "{stderr}"
    );

    let mut child = Command::new(env!("CARGO_BIN_EXE_mp"))
        .args(["--lint", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"import \"missing.mp\" as lib\nlib.value\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(output.status.success(), "{stderr}");
    assert!(!stderr.contains("MP017"), "{stderr}");
}

#[test]
fn lint_batch_shares_module_context_between_files() {
    let dir = std::env::temp_dir().join(format!("mp_cli_lint_batch_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let lib = dir.join("lib.mp");
    let main = dir.join("main.mp");
    fs::write(&lib, "let version = \"1.0\"\n").unwrap();
    fs::write(&main, "import \"lib.mp\" as lib\nlib.version\n").unwrap();

    let lib_only = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg("--lint")
        .arg(&lib)
        .output()
        .unwrap();
    assert!(!lib_only.status.success());
    assert!(
        String::from_utf8_lossy(&lib_only.stderr).contains("MP016"),
        "{lib_only:?}"
    );

    let batch = Command::new(env!("CARGO_BIN_EXE_mp"))
        .arg("--lint")
        .arg(&main)
        .arg(&lib)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&batch.stderr).to_string();
    let ok = batch.status.success();
    let _ = fs::remove_dir_all(&dir);
    assert!(ok, "{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
}
