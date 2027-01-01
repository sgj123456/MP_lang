use mp_cli::{format_repl_error, format_repl_lexer_error, format_repl_parser_error, run_file};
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

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();

    if args.len() > 1 {
        if args[1] == "--format" || args[1] == "-f" {
            if args.len() > 2 {
                let source = match fs::read_to_string(&args[2]) {
                    Ok(source) => source,
                    Err(error) => {
                        eprintln!("error: {}: {error}", args[2]);
                        return ExitCode::FAILURE;
                    }
                };
                match format_code(&source) {
                    Ok(formatted) => print!("{formatted}"),
                    Err(error) => {
                        eprintln!("Format error:\n{error}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                eprintln!("Usage: mp --format <file>");
                return ExitCode::FAILURE;
            }
            return ExitCode::SUCCESS;
        }
        return match run_file(&args[1]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }

    match run_repl() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

pub fn handle_command(cmd: &str, env: &Rc<RefCell<Environment>>) -> bool {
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
            match mp_lang::runtime::eval::eval_with_env(ast, env) {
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

    loop {
        let readline = rl.readline(">> ");
        match readline {
            Ok(line) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                rl.add_history_entry(trimmed)?;
                if !handle_command(trimmed, &env) {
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
