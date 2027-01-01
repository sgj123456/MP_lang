use std::cell::RefCell;
use std::rc::Rc;

use mp_lang::{
    lexer::tokenize_with_errors,
    runtime::{
        environment::value::{Number, Value},
        eval::eval,
    },
};

fn eval_source(source: &str) -> Result<Value, mp_lang::InterpreterError> {
    let (tokens, errors) = tokenize_with_errors(source);
    assert!(errors.is_empty(), "lexer errors: {errors:?}");
    let (ast, errors) = mp_lang::parser::parse_with_errors(tokens);
    assert!(errors.is_empty(), "parser errors: {errors:?}");
    eval(ast)
}

fn int(n: i128) -> Value {
    Value::Number(Number::Int(n))
}

#[test]
fn mixed_int_float_arithmetic_does_not_panic() {
    assert_eq!(
        eval_source("1 + 2.5").unwrap(),
        Value::Number(Number::Float(3.5))
    );
    assert_eq!(
        eval_source("2.5 * 2").unwrap(),
        Value::Number(Number::Float(5.0))
    );
    assert_eq!(eval_source("1 == 1.0").unwrap(), Value::Boolean(true));
    assert_eq!(eval_source("2.5 > 2").unwrap(), Value::Boolean(true));
}

#[test]
fn arithmetic_errors_become_runtime_errors() {
    assert!(eval_source("1 / 0").is_err());
    assert!(eval_source("1 % 0").is_err());
    assert!(eval_source("1.0 / 0.0").is_err());
}

#[test]
fn nil_equality_works() {
    assert_eq!(eval_source("nil == nil").unwrap(), Value::Boolean(true));
    assert_eq!(eval_source("nil != 1").unwrap(), Value::Boolean(true));
    assert_eq!(eval_source("1 == \"1\"").unwrap(), Value::Boolean(false));
}

#[test]
fn unicode_len_and_indexing() {
    assert_eq!(eval_source("len(\"你好\")").unwrap(), int(2));
    assert_eq!(
        eval_source("\"你好\"[1]").unwrap(),
        Value::String("好".to_string())
    );
    assert_eq!(
        eval_source("\"hello\"[-1]").unwrap(),
        Value::String("o".to_string())
    );
    assert_eq!(
        eval_source("let s = \"你好\"; s[1] = \"x\"; s").unwrap(),
        Value::String("你x".to_string())
    );
}

#[test]
fn negative_array_indices() {
    assert_eq!(eval_source("let a = [1, 2]; a[-1]").unwrap(), int(2));
    let value = eval_source("let a = [1, 2]; a[-1] = 9; a").unwrap();
    assert_eq!(
        value,
        Value::Array(Rc::new(RefCell::new(vec![int(1), int(9)])))
    );
    assert!(eval_source("let a = [1]; a[5]").is_err());
}

#[test]
fn object_and_struct_mutation() {
    let obj =
        eval_source("let o = {\"a\": 1}; o:a = 2; o.b = 3; o[\"c\"] = 4; [o:a, o.b, o.c]").unwrap();
    assert_eq!(
        obj,
        Value::Array(Rc::new(RefCell::new(vec![int(2), int(3), int(4)])))
    );

    assert_eq!(eval_source("len({})").unwrap(), int(0));
    assert_eq!(
        eval_source("type({})").unwrap(),
        Value::String("object".to_string())
    );

    assert_eq!(
        eval_source("struct S { x }; let s = S(1); s.x = 5; s.x").unwrap(),
        int(5)
    );
    assert_eq!(
        eval_source("struct S { x }; let s = S(1); s[\"x\"] = 7; s:x").unwrap(),
        int(7)
    );
    assert!(eval_source("struct S { x }; let s = S(1); s.y = 1").is_err());
}

#[test]
fn struct_array_defaults_are_not_shared() {
    assert_eq!(
        eval_source("struct S { a = [] }; let p = S(); let q = S(); push(p:a, 1); len(q:a)")
            .unwrap(),
        int(0)
    );
    assert_eq!(
        eval_source("struct S { a = [] }; let p = S(); let q = S(); push(p:a, 1); len(p:a)")
            .unwrap(),
        int(1)
    );
}

#[test]
fn assigning_undefined_or_non_variable_is_an_error() {
    assert!(eval_source("x = 1").is_err());
    assert!(eval_source("fn f() { 1 }; f = 2").is_err());
    assert!(eval_source("struct S { x }; S = 2").is_err());
}

#[test]
fn control_flow_outside_context_is_rejected() {
    assert!(eval_source("break").is_err());
    assert!(eval_source("continue").is_err());
    assert!(eval_source("return 1").is_err());
    // `break` inside a function must not escape into the caller's loop.
    assert!(eval_source("let n = 0; fn f() { break }; while n < 3 { n = n + 1; f() }").is_err());
}

#[test]
fn logical_operators_short_circuit_and_use_truthiness() {
    assert_eq!(
        eval_source("fn boom() { return 1 / 0 }; false && boom()").unwrap(),
        Value::Boolean(false)
    );
    assert_eq!(
        eval_source("fn boom() { return 1 / 0 }; true || boom()").unwrap(),
        Value::Boolean(true)
    );
    assert_eq!(eval_source("0 || 5").unwrap(), Value::Boolean(true));
    assert_eq!(eval_source("\"\" && true").unwrap(), Value::Boolean(false));
    assert_eq!(eval_source("if 1 { 2 } else { 3 }").unwrap(), int(2));
    assert_eq!(eval_source("if nil { 2 } else { 3 }").unwrap(), int(3));
}

#[test]
fn functions_use_lexical_scoping() {
    assert_eq!(
        eval_source("let x = 1; fn f() { return x }; fn g() { let x = 2; return f() }; g()")
            .unwrap(),
        int(1)
    );
}

#[test]
fn function_arity_and_recursion_limit_are_checked() {
    assert!(eval_source("fn f(a) { return a }; f()").is_err());
    assert!(eval_source("fn f(a) { return a }; f(1, 2)").is_err());
    assert!(eval_source("fn f(n) { return f(n) }; f(0)").is_err());
}

#[test]
fn property_dot_syntax_is_supported() {
    assert_eq!(eval_source("let o = {\"a\": 1}; o.a").unwrap(), int(1));
    assert_eq!(
        eval_source("struct S { x }; let s = S(2); s.x").unwrap(),
        int(2)
    );
}

#[test]
fn functions_are_first_class_and_lambdas_work() {
    assert_eq!(eval_source("let f = fn(x) x + 1; f(2)").unwrap(), int(3));
    assert_eq!(
        eval_source("fn apply(f, x) { return f(x) }; apply(fn(y) y * 2, 3)").unwrap(),
        int(6)
    );
    assert_eq!(
        eval_source("let add = fn(a, b) { return a + b }; add(4, 5)").unwrap(),
        int(9)
    );
    assert_eq!(
        eval_source("let p = print; type(p)").unwrap(),
        Value::String("function".to_string())
    );
}

#[test]
fn top_level_functions_and_structs_are_hoisted() {
    assert_eq!(
        eval_source("let r = add(1, 2); fn add(a, b) { return a + b }; r").unwrap(),
        int(3)
    );
    assert_eq!(
        eval_source("let p = Point(1, 2); struct Point { x, y }; p.x + p.y").unwrap(),
        int(3)
    );
}

#[test]
fn struct_defaults_are_evaluated_at_instantiation_and_required_fields_checked() {
    assert_eq!(
        eval_source("struct S { x = 1 + 2 }; let a = S(); let b = S(); a.x + b.x").unwrap(),
        int(6)
    );
    assert_eq!(
        eval_source("struct S { x = 1 }; let a = S(); a.x = 5; let b = S(); b.x").unwrap(),
        int(1)
    );
    assert!(eval_source("struct S { x }; S()").is_err());
}

#[test]
fn object_preserves_insertion_order() {
    let value = eval_source("let o = {\"b\": 1, \"a\": 2}; o[\"c\"] = 3; o").unwrap();
    assert_eq!(value.to_string(), "{b: 1, a: 2, c: 3}");
}

#[test]
fn multiline_expressions_are_allowed() {
    assert_eq!(eval_source("let x =\n  1 +\n  2\nx").unwrap(), int(3));
    assert_eq!(
        eval_source("fn add(a, b) { return a + b };\nadd(\n 1,\n 2\n)").unwrap(),
        int(3)
    );
}

#[test]
fn runtime_errors_include_source_span() {
    let error = eval_source("let x = 1;\nlet y = missing;").unwrap_err();
    assert!(
        error.to_string().contains("Error at 2:9:"),
        "error was: {error}"
    );
    assert_eq!(
        error.source_span(),
        Some(mp_lang::lexer::Span { line: 2, column: 9 })
    );
}

#[test]
fn cyclic_values_print_and_compare_safely() {
    let value = eval_source("let a = []; push(a, a); a").unwrap();
    assert_eq!(value.to_string(), "[[<cycle>]]");
    assert_eq!(
        eval_source("let a = []; push(a, a); a == a").unwrap(),
        Value::Boolean(true)
    );
}

#[test]
fn struct_constructors_are_first_class_values() {
    assert_eq!(
        eval_source("struct Point { x, y }; let mk = Point; let p = mk(3, 4); p.x").unwrap(),
        int(3)
    );
    assert_eq!(
        eval_source(
            "struct Point { x, y }; fn build(f) { let p = f(2, 5); return p.y }; build(Point)"
        )
        .unwrap(),
        int(5)
    );
    assert_eq!(
        eval_source("struct S { x = 7 }; let ctor = S; let a = ctor(); let b = ctor(9); a.x + b.x")
            .unwrap(),
        int(16)
    );
    assert_eq!(
        eval_source("struct S { x }; let c = S; type(c)").unwrap(),
        Value::String("function".to_string())
    );
    assert!(eval_source("struct S { x }; let c = S; c()").is_err());
}

#[test]
fn recursive_struct_defaults_report_error_instead_of_overflowing() {
    let error = eval_source("struct S { x = S() }; S()").unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Maximum struct construction depth"),
        "{error}"
    );
}

#[test]
fn builtin_functions_enforce_argument_counts_at_runtime() {
    for source in [
        "len(1, 2)",
        "type()",
        "str()",
        "str(1, 2)",
        "int(1, 2)",
        "float(1, 2)",
        "time(1)",
        "input(1)",
    ] {
        let error = eval_source(source).unwrap_err();
        assert!(error.to_string().contains("expects"), "{source}: {error}");
    }
}

#[test]
fn string_collection_and_math_builtins_work() {
    assert_eq!(
        eval_source("slice(\"héllo\", 1, 3)").unwrap(),
        Value::String("él".to_string())
    );
    assert_eq!(
        eval_source("slice(\"abcdef\", -3)").unwrap(),
        Value::String("def".to_string())
    );
    assert_eq!(
        eval_source("str(slice([1, 2, 3, 4], 1, 3))").unwrap(),
        Value::String("[2, 3]".to_string())
    );
    assert_eq!(
        eval_source("let parts = split(\"a,b,c\", \",\"); len(parts) * 10 + len(parts[1])")
            .unwrap(),
        int(31)
    );
    assert_eq!(
        eval_source("join([1, \"x\", true], \"-\")").unwrap(),
        Value::String("1-x-true".to_string())
    );
    assert_eq!(
        eval_source("str(keys({\"b\": 1, \"a\": 2}))").unwrap(),
        Value::String("[b, a]".to_string())
    );
    assert_eq!(
        eval_source("struct S { first, second }; str(keys(S(1, 2)))").unwrap(),
        Value::String("[first, second]".to_string())
    );
    assert_eq!(eval_source("abs(-5)").unwrap(), int(5));
    assert_eq!(
        eval_source("abs(-2.5)").unwrap(),
        Value::Number(mp_lang::Number::Float(2.5))
    );
    assert_eq!(
        eval_source("floor(1.7)").unwrap(),
        Value::Number(mp_lang::Number::Float(1.0))
    );
    assert_eq!(
        eval_source("ceil(1.2)").unwrap(),
        Value::Number(mp_lang::Number::Float(2.0))
    );
    assert_eq!(
        eval_source("sqrt(9)").unwrap(),
        Value::Number(mp_lang::Number::Float(3.0))
    );
    assert_eq!(eval_source("min(3, -2)").unwrap(), int(-2));
    assert_eq!(eval_source("max(3, 2.5)").unwrap(), int(3));
    assert_eq!(
        eval_source("min(2.5, 3)").unwrap(),
        Value::Number(mp_lang::Number::Float(2.5))
    );
    assert_eq!(
        eval_source("trim(\"  hi  \")").unwrap(),
        Value::String("hi".to_string())
    );
    assert_eq!(
        eval_source("upper(\"héllo\")").unwrap(),
        Value::String("HÉLLO".to_string())
    );
    assert_eq!(
        eval_source("lower(\"AbC\")").unwrap(),
        Value::String("abc".to_string())
    );
    assert_eq!(
        eval_source("replace(\"a-b-a\", \"a\", \"xy\")").unwrap(),
        Value::String("xy-b-xy".to_string())
    );
    assert_eq!(
        eval_source("contains(\"hello\", \"ell\")").unwrap(),
        Value::Boolean(true)
    );
    assert_eq!(
        eval_source("contains([1, 2, 3], 2)").unwrap(),
        Value::Boolean(true)
    );
    assert_eq!(
        eval_source("contains([1, 2, 3], 4)").unwrap(),
        Value::Boolean(false)
    );
    assert_eq!(
        eval_source("reverse(\"héllo\")").unwrap(),
        Value::String("olléh".to_string())
    );
    assert_eq!(
        eval_source("str(reverse([1, 2, 3]))").unwrap(),
        Value::String("[3, 2, 1]".to_string())
    );
    assert_eq!(
        eval_source("str(map([1, 2, 3], fn(x) x * 2))").unwrap(),
        Value::String("[2, 4, 6]".to_string())
    );
    assert_eq!(
        eval_source("str(filter([1, 2, 3, 4], fn(x) x % 2 == 0))").unwrap(),
        Value::String("[2, 4]".to_string())
    );
    assert_eq!(
        eval_source("reduce([1, 2, 3, 4], fn(acc, x) acc + x, 0)").unwrap(),
        int(10)
    );
    assert_eq!(
        eval_source("fn double(x) { return x * 2 }; str(map([3, 4], double))").unwrap(),
        Value::String("[6, 8]".to_string())
    );
    assert_eq!(
        eval_source("str(sort([3, 1.5, 2]))").unwrap(),
        Value::String("[1.5, 2, 3]".to_string())
    );
    assert_eq!(
        eval_source("str(sort([\"b\", \"a\", \"c\"]))").unwrap(),
        Value::String("[a, b, c]".to_string())
    );
    assert_eq!(
        eval_source(
            "let original = [3, 1]; let sorted = sort(original); str(original) + str(sorted)"
        )
        .unwrap(),
        Value::String("[3, 1][1, 3]".to_string())
    );

    for source in [
        "slice(1, 0)",
        "slice(\"a\", \"x\")",
        "split(\"a\", \"\")",
        "split(1, \",\")",
        "join(1, \",\")",
        "keys(1)",
        "abs(\"x\")",
        "floor(\"x\")",
        "ceil(\"x\")",
        "sqrt(-1)",
        "min(1)",
        "max(1, \"x\")",
        "slice(\"abc\", 0, 1, 2)",
        "trim(1)",
        "upper(1)",
        "lower(1)",
        "replace(\"a\", \"\", \"b\")",
        "replace(\"a\", \"a\")",
        "contains(1, 2)",
        "contains(\"a\", 1)",
        "reverse(1)",
        "trim(\"a\", \"b\")",
        "map([1], 1)",
        "map(1, fn(x) x)",
        "map([1], fn(x) x + 1, 2)",
        "filter([1], \"nope\")",
        "reduce([1], fn(a, b) a + b)",
        "reduce([1], 1, 0)",
        "map([1], fn(a, b) a)",
        "sort(1)",
        "sort([1, \"a\"])",
        "sort([true])",
        "sort([1], [2])",
    ] {
        assert!(eval_source(source).is_err(), "{source}");
    }
}

#[test]
fn call_expressions_support_postfix_chaining() {
    assert_eq!(
        eval_source("fn make() { return {\"a\": 3} }; make().a").unwrap(),
        int(3)
    );
    assert_eq!(
        eval_source("fn list() { return [4, 5] }; list()[1]").unwrap(),
        int(5)
    );
    assert_eq!(
        eval_source("fn make() { return fn(x) x + 1 }; make()(4)").unwrap(),
        int(5)
    );
    assert_eq!(
        eval_source("struct Point { x }; fn build() { return Point(7) }; build().x").unwrap(),
        int(7)
    );
}

#[test]
fn script_arguments_are_available_via_args_builtin() {
    fn eval_args(source: &str, script_args: Vec<String>) -> Value {
        let (tokens, lexer_errors) = mp_lang::lexer::tokenize_with_errors(source);
        assert!(lexer_errors.is_empty(), "{lexer_errors:?}");
        let (ast, parser_errors) = mp_lang::parser::parse_with_errors(tokens);
        assert!(parser_errors.is_empty(), "{parser_errors:?}");
        mp_lang::runtime::eval::eval_with_args(ast, script_args).unwrap()
    }
    assert_eq!(
        eval_args("args()", vec!["one".to_string(), "two".to_string()]).to_string(),
        "[one, two]"
    );
    assert_eq!(eval_args("len(args())", vec![]), int(0));
    assert_eq!(
        eval_args("args()[1]", vec!["a".to_string(), "b".to_string()]),
        Value::String("b".to_string())
    );
    assert!(eval_source("args(1)").is_err());
}

#[test]
fn runtime_errors_track_expression_span_and_call_stack() {
    let error =
        eval_source("fn inner() { return missing }\nfn outer() { return inner() }\nouter()")
            .unwrap_err();
    assert_eq!(
        error.source_span(),
        Some(mp_lang::lexer::Span {
            line: 1,
            column: 21
        })
    );
    let stack: Vec<_> = error
        .call_stack()
        .iter()
        .map(|frame| (frame.function.as_str(), frame.span.line))
        .collect();
    assert_eq!(stack, vec![("outer", 3), ("inner", 2)]);
    assert!(error.to_string().contains("in outer"), "{error}");

    let arity = eval_source("fn f(a) { a }\nf(1, 2)").unwrap_err();
    assert_eq!(
        arity.source_span(),
        Some(mp_lang::lexer::Span { line: 2, column: 1 })
    );
    assert_eq!(arity.call_stack().len(), 1);
    assert_eq!(arity.call_stack()[0].function, "f");
}

#[test]
fn recursion_and_recursive_struct_limits_are_safe_on_two_megabyte_stack() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            assert_eq!(
                eval_source(
                    "fn f(n) { if n == 0 { return 0 } else { return 1 + f(n - 1) } }; f(127)"
                )
                .unwrap(),
                int(127)
            );
            let error = eval_source(
                "fn f(n) { if n == 0 { return 0 } else { return 1 + f(n - 1) } }; f(128)",
            )
            .unwrap_err();
            assert!(error.to_string().contains("Maximum call depth"), "{error}");
            let struct_error = eval_source("struct S { x = S() }; S()").unwrap_err();
            assert!(
                struct_error
                    .to_string()
                    .contains("Maximum struct construction depth"),
                "{struct_error}"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn interpreter_loop_and_call_workload_stays_fast() {
    let start = std::time::Instant::now();
    assert_eq!(
        eval_source("let i = 0; let sum = 0; while i < 20000 { sum = sum + i; i = i + 1 }; sum")
            .unwrap(),
        int(199990000)
    );
    assert_eq!(
        eval_source(
            "fn add(a, b) { return a + b }; let i = 0; let total = 0; while i < 5000 { total = add(total, i); i = i + 1 }; total"
        )
        .unwrap(),
        int(12497500)
    );
    let elapsed = start.elapsed();
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "workload took too long: {elapsed:?}"
    );
}

fn temp_module_dir(name: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("mp-lang-{name}-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn eval_file_in(dir: &std::path::Path, source: &str) -> Result<Value, mp_lang::InterpreterError> {
    let (tokens, errors) = tokenize_with_errors(source);
    assert!(errors.is_empty(), "lexer errors: {errors:?}");
    let (ast, errors) = mp_lang::parser::parse_with_errors(tokens);
    assert!(errors.is_empty(), "parser errors: {errors:?}");
    mp_lang::runtime::eval::eval_file_with_args(ast, Vec::new(), Some(dir.to_path_buf()))
}

#[test]
fn modules_export_functions_structs_and_values_with_relative_imports() {
    let dir = temp_module_dir("exports");
    std::fs::create_dir_all(dir.join("nested")).unwrap();
    std::fs::write(
        dir.join("nested/value.mp"),
        "let base = 10\nfn double(x) { return x * 2 }\nstruct Point { x = 0, y = 0 }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib.mp"),
        "import \"nested/value.mp\" as value\nfn make(x, y) { return value.Point(x, y) }\nlet answer = value.base + 32\n",
    )
    .unwrap();
    let result = eval_file_in(
        &dir,
        "import \"lib.mp\" as lib\nlet p = lib.make(2, 3)\np.x + p.y + lib.answer + lib.value.double(4)",
    )
    .unwrap();
    assert_eq!(result, int(55));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn importing_same_module_reuses_shared_module_object() {
    let dir = temp_module_dir("cache");
    std::fs::write(
        dir.join("state.mp"),
        "let shared = {}\nlet count = 0\nfn bump() { count = count + 1\n return count }\n",
    )
    .unwrap();
    let result = eval_file_in(
        &dir,
        "import \"state.mp\" as a\nimport \"state.mp\" as b\na.shared[\"n\"] = 7\nlet first = a.bump()\nlet second = b.bump()\na.shared[\"n\"] + first + second",
    )
    .unwrap();
    assert_eq!(result, int(10));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn circular_imports_share_placeholder_module_objects() {
    let dir = temp_module_dir("cycle");
    std::fs::write(
        dir.join("a.mp"),
        "import \"b.mp\" as b\nlet name = \"a\"\nfn b_name() { return b.name }\nfn b_aname() { return b.a_name() }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.mp"),
        "import \"a.mp\" as a\nlet name = \"b\"\nfn a_name() { return a.name }\n",
    )
    .unwrap();
    let result = eval_file_in(
        &dir,
        "import \"a.mp\" as a\nimport \"b.mp\" as b\na.b_name() + b.a_name() + a.b_aname()",
    )
    .unwrap();
    assert_eq!(result, Value::String("baa".to_string()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_load_errors_are_reported_without_panics() {
    let dir = temp_module_dir("errors");
    let missing = eval_file_in(&dir, "import \"missing.mp\" as m\nm").unwrap_err();
    assert!(
        missing.to_string().contains("Cannot resolve import"),
        "{missing}"
    );

    std::fs::write(dir.join("bad_syntax.mp"), "let x = ").unwrap();
    let syntax = eval_file_in(&dir, "import \"bad_syntax.mp\" as bad\n1").unwrap_err();
    assert!(
        syntax.to_string().contains("Parser error in module"),
        "{syntax}"
    );

    std::fs::write(dir.join("bad_runtime.mp"), "missing_name + 1").unwrap();
    let runtime = eval_file_in(&dir, "import \"bad_runtime.mp\" as bad\n1").unwrap_err();
    assert!(runtime.to_string().contains("Error in module"), "{runtime}");
    std::fs::remove_dir_all(&dir).unwrap();
}
