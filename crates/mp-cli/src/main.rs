use mp_lang::Environment;
use mp_lang_formatter::format_code;
use std::env;
use std::fs;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();

    if args.len() > 1 {
        if args[1] == "--format" || args[1] == "-f" {
            if args.len() > 2 {
                let source = fs::read_to_string(&args[2])?;
                match format_code(&source) {
                    Ok(formatted) => print!("{}", formatted),
                    Err(e) => {
                        eprintln!("Format error: {}", e);
                        return Err(e.into());
                    }
                }
            } else {
                eprintln!("Usage: mp --format <file>");
            }
            return Ok(());
        }
        run_file(&args[1])?;
        return Ok(());
    }

    run_repl()
}

use rustyline::{
    Completer, Config, Editor, Helper, Highlighter, Hinter, Validator, error::ReadlineError,
    highlight::MatchingBracketHighlighter, history::FileHistory,
    validate::MatchingBracketValidator,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::result::Result;

pub fn run_file(filename: &str) -> Result<(), Box<dyn std::error::Error>> {
    let content = fs::read_to_string(filename)?;
    let (tokens, lexer_errors) = mp_lang::lexer::tokenize_with_errors(&content);
    if !lexer_errors.is_empty() {
        let error_messages: Vec<String> = lexer_errors.iter().map(|e| e.to_string()).collect();
        return Err(error_messages.join("\n").into());
    }
    let (stmts, errors) = mp_lang::parser::parse_with_errors(tokens);
    if !errors.is_empty() {
        let error_messages: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
        return Err(error_messages.join("\n").into());
    }

    let result = mp_lang::runtime::eval::eval(stmts);
    match result {
        Ok(_) => Ok(()),
        Err(e) => Err(Box::new(e)),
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
                    eprintln!("Lexical error: {error}");
                }
                return true;
            }
            let (ast, parser_errors) = mp_lang::parser::parse_with_errors(tokens);
            if !parser_errors.is_empty() {
                for error in parser_errors {
                    eprintln!("Parser error: {error}");
                }
                return true;
            }
            match mp_lang::runtime::eval::eval_with_env(ast, env) {
                Ok(mp_lang::Value::Nil) => {}
                Ok(result) => println!("=> {result}"),
                Err(e) => eprintln!("Execution error: {e}"),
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
