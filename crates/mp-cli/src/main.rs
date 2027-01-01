use mp_cli::{
    format_diagnostic_with_severity, format_repl_error, format_repl_lexer_error,
    format_repl_parser_error, run_file_with_args,
};
use mp_lang::Environment;
use mp_lang_formatter::format_code;
use rustyline::{
    Completer, Config, Editor, Helper, Highlighter, Hinter, Validator, error::ReadlineError,
    highlight::MatchingBracketHighlighter, history::FileHistory,
    validate::MatchingBracketValidator,
};
use std::cell::RefCell;
use std::env;
use std::fs;
use std::process::ExitCode;
use std::rc::Rc;

fn print_usage() {
    println!(
        "MP Language {}\n\nUsage:\n  mp                              Start the interactive REPL\n  mp <file> [args...]             Run an MP source file with args() values\n  mp --format [-w|--inplace|--check] <file|->  Format a file, rewrite in place, check, or read stdin (-f)\n  mp --lint <file|->...           Report static diagnostics without running (-l)\n  mp --version                    Print version (-V)\n  mp --help                       Print this help (-h)",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();

    if args.len() > 1 {
        match args[1].as_str() {
            "--format" | "-f" => {
                return run_format(&args[2..]);
            }
            "--lint" | "-l" => {
                return run_lint(&args[2..]);
            }
            "--version" | "-V" => {
                println!("mp {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            option if option.starts_with('-') => {
                eprintln!("error: unknown option '{option}'\nTry 'mp --help' for usage.");
                return ExitCode::FAILURE;
            }
            file => {
                let script_args = args[2..].to_vec();
                return match run_file_with_args(file, script_args) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => {
                        eprintln!("{error}");
                        ExitCode::FAILURE
                    }
                };
            }
        }
    }

    match run_repl() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_format(args: &[String]) -> ExitCode {
    let mut inplace = false;
    let mut check = false;
    let mut file: Option<&str> = None;
    let mut options_ended = false;
    for arg in args {
        if !options_ended {
            match arg.as_str() {
                "--" => {
                    options_ended = true;
                    continue;
                }
                "-w" | "--inplace" => {
                    inplace = true;
                    continue;
                }
                "-c" | "--check" => {
                    check = true;
                    continue;
                }
                "-" => {}
                option if option.starts_with('-') => {
                    eprintln!(
                        "error: unknown format option '{option}'\nTry 'mp --help' for usage."
                    );
                    return ExitCode::FAILURE;
                }
                _ => {}
            }
        }
        if file.replace(arg.as_str()).is_some() {
            eprintln!("Usage: mp --format [-w|--inplace|--check] <file|->");
            return ExitCode::FAILURE;
        }
    }
    let Some(file) = file else {
        eprintln!("Usage: mp --format [-w|--inplace|--check] <file|->");
        return ExitCode::FAILURE;
    };
    if inplace && check {
        eprintln!("error: --inplace and --check cannot be used together");
        return ExitCode::FAILURE;
    }
    if inplace && file == "-" {
        eprintln!("error: --inplace cannot be used with stdin");
        return ExitCode::FAILURE;
    }
    let source = if file == "-" {
        match std::io::read_to_string(std::io::stdin()) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("error: stdin: {error}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        match fs::read_to_string(file) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("error: {file}: {error}");
                return ExitCode::FAILURE;
            }
        }
    };
    match format_code(&source) {
        Ok(formatted) => {
            if check {
                if formatted == source {
                    return ExitCode::SUCCESS;
                }
                let name = if file == "-" { "stdin" } else { file };
                eprintln!("{name}: would be reformatted");
                return ExitCode::FAILURE;
            }
            if inplace {
                if let Err(error) = fs::write(file, &formatted) {
                    eprintln!("error: {file}: {error}");
                    return ExitCode::FAILURE;
                }
            } else {
                print!("{formatted}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Format error:\n{error}");
            ExitCode::FAILURE
        }
    }
}

fn run_lint(args: &[String]) -> ExitCode {
    if args.is_empty() {
        eprintln!("Usage: mp --lint <file|->...");
        return ExitCode::FAILURE;
    }
    let mut inputs: Vec<(String, Option<std::path::PathBuf>, String)> = Vec::new();
    for file in args {
        let source = if file == "-" {
            match std::io::read_to_string(std::io::stdin()) {
                Ok(source) => source,
                Err(error) => {
                    eprintln!("error: stdin: {error}");
                    return ExitCode::FAILURE;
                }
            }
        } else {
            match fs::read_to_string(file) {
                Ok(source) => source,
                Err(error) => {
                    eprintln!("error: {file}: {error}");
                    return ExitCode::FAILURE;
                }
            }
        };
        let path = (file != "-").then(|| std::path::PathBuf::from(file));
        inputs.push((file.clone(), path, source));
    }
    let sources: Vec<(Option<&std::path::Path>, &str)> = inputs
        .iter()
        .map(|(_, path, source)| (path.as_deref(), source.as_str()))
        .collect();
    let results = mp_lang_lsp::diagnostics::lint_sources(&sources);
    let mut found = false;
    for ((file, _, source), diagnostics) in inputs.iter().zip(results) {
        for diagnostic in diagnostics {
            found = true;
            let message = match diagnostic.code {
                Some(code) => format!("[{code}] {}", diagnostic.message),
                None => diagnostic.message,
            };
            eprintln!(
                "{}",
                format_diagnostic_with_severity(
                    diagnostic.severity,
                    source,
                    file,
                    diagnostic.line,
                    diagnostic.column,
                    &message,
                )
            );
        }
    }
    if found {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

pub fn handle_command(cmd: &str, env: &Rc<RefCell<Environment>>) -> bool {
    let mut ctx = mp_lang::runtime::eval::EvalContext::default();
    handle_command_with_context(cmd, env, &mut ctx)
}

pub fn handle_command_with_context(
    cmd: &str,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut mp_lang::runtime::eval::EvalContext,
) -> bool {
    match cmd {
        "exit" => return false,
        "help" => {
            println!("Available commands:");
            println!("  exit     - exit the program");
            println!("  help     - display this help message");
            println!("  clear    - clear the environment");
        }
        "clear" => {
            *env.borrow_mut() = mp_lang::Environment::new_root();
            ctx.module_cache.clear();
            ctx.call_depth = 0;
            ctx.function_depth = 0;
            ctx.loop_depth = 0;
            ctx.struct_depth = 0;
            println!("Environment cleared.");
        }
        _ => {
            let (tokens, lexer_errors) = mp_lang::lexer::tokenize_with_errors(cmd);
            if !lexer_errors.is_empty() {
                for error in lexer_errors {
                    eprintln!("{}", format_repl_lexer_error(cmd, &error));
                }
                return true;
            }
            let (ast, parser_errors) = mp_lang::parser::parse_with_errors(tokens);
            if !parser_errors.is_empty() {
                for error in parser_errors {
                    eprintln!("{}", format_repl_parser_error(cmd, &error));
                }
                return true;
            }
            match mp_lang::runtime::eval::eval_with_env_and_ctx(ast, env, ctx) {
                Ok(mp_lang::Value::Nil) => {}
                Ok(result) => println!("=> {result}"),
                Err(e) => eprintln!("{}", format_repl_error(cmd, &e)),
            }
        }
    }
    true
}

#[derive(Helper, Completer, Highlighter, Validator, Hinter)]
struct InputValidator {
    #[rustyline(Validator)]
    brackets: MatchingBracketValidator,
    #[rustyline(Highlighter)]
    highlighter: MatchingBracketHighlighter,
}

pub fn run_repl() -> Result<(), Box<dyn std::error::Error>> {
    println!("Welcome to Mp Lang! (type 'help' for help)");
    let config = Config::builder().auto_add_history(false).build();
    let mut rl: Editor<InputValidator, FileHistory> = Editor::with_config(config)?;
    rl.set_helper(Some(InputValidator {
        brackets: MatchingBracketValidator::new(),
        highlighter: MatchingBracketHighlighter::new(),
    }));
    let env = Rc::new(RefCell::new(mp_lang::Environment::new_root()));
    let mut ctx = mp_lang::runtime::eval::EvalContext {
        module_base_dir: std::env::current_dir().ok(),
        ..Default::default()
    };

    loop {
        let readline = rl.readline(">> ");
        match readline {
            Ok(line) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                rl.add_history_entry(trimmed)?;
                if !handle_command_with_context(trimmed, &env, &mut ctx) {
                    break;
                }
            }
            Err(ReadlineError::Interrupted) => {
                println!("Using `Ctrl-D` to exit.");
            }
            Err(ReadlineError::Eof) => {
                println!("Goodbye!");
                break;
            }
            Err(err) => {
                eprintln!("Read error: {err:?}");
                break;
            }
        }
    }

    Ok(())
}
