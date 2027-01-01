# 架构说明

## 1. Workspace 与 crate 边界

```
Cargo.toml (workspace)
├── crates/mp-lang            # lib mp_lang（纯核心语言库）
│   ├── src/lexer             # 词法分析与错误
│   ├── src/parser            # AST、递归下降解析器、ParserError
│   ├── src/runtime           # Environment / Value / Function / eval
│   ├── src/number.rs         # Int(i128)/Float(f64) 及比较转换
│   └── src/lib.rs            # 核心库导出
├── crates/mp-lang-formatter  # lib mp_lang_formatter
│   └── src/lib.rs            # AST 格式化器
├── crates/mp-lang-lsp        # lib mp_lang_lsp + bin mp-lang-lsp
│   ├── src/shared.rs         # builtin 表、类型推断、解析缓存、UTF-16 与模块路径工具
│   ├── src/diagnostics.rs / code_actions.rs
│   ├── src/completion.rs / definition.rs / hover.rs / signature_help.rs
│   ├── src/formatting.rs / rename.rs / modules.rs
│   ├── src/inlay_hint.rs / symbols.rs / server.rs
│   └── src/main.rs           # LSP stdio 入口
└── crates/mp-cli             # bin mp
    └── src/main.rs           # 文件执行、--format、REPL
```

设计原则：核心 crate 只负责语言本身（解析、求值），不依赖格式化器、CLI/REPL、tower-lsp/tokio/rustyline；格式化 crate 依赖核心 AST；LSP crate 消费核心库与格式化器；CLI crate 汇聚核心库、格式化器与 REPL。

## 2. 处理管线

```
源码
  │ tokenize_with_errors
  ▼
Vec<Token> + Vec<LexerError>   （包含 Comment/Newline token）
  │ Parser::parse / parse_with_errors
  ▼
Vec<Stmt>（AST，忽略注释）+ Vec<ParserError>
  ├─▶ eval / eval_file_with_args ──▶ Result<Value, InterpreterError>（含 import 模块加载）
  ├─▶ Formatter ──▶ 规范源码（保留注释/空行）
  └─▶ LSP shared::parse_document（缓存 tokens/AST/错误）
        ├─ diagnostics / inlay / completion
        └─ hover / definition / symbols
```

## 3. AST（`parser/ast.rs`）

- 顶层 `StmtKind`：`Import { path, path_span, alias, alias_span }`、`Let { name, name_span, value }`、`Function { name, name_span, params, body }`、`Struct { name, name_span, fields }`、`Expr`、`Result`、`Return`、`Break`、`Continue`。
- `Result` 表示块尾/程序尾表达式值；parser 在语句序列结束时把最后一条 `Expr` 替换为 `Result`，与是否有分号无关。
- `ExprKind` 包含：字面量、`Variable`、`BinaryOp`、`UnaryOp`、`FunctionCall { name, args }`（直接按名调用）、`Call { callee, args }`（任意表达式调用）、`Lambda { params, body }`、`If`、`While`、`Block`、`Array`、`Object`、`Index`、`GetProperty`、`Parenthesized`。
- `Expr::children()` 是通用遍历入口；新增 AST 变体时必须同步更新它以及各遍历实现。

## 4. 词法与位置

- `Cursor` 以 `Vec<char>` 遍历源码；`Span { line, column }` 从 1 开始，`column` 累加 `c.len_utf16()`，供 LSP 直接复用。
- `Token::width()` 同样返回 UTF-16 code unit 宽度。
- 注释作为 `TokenKind::Comment(String)` 产生，parser 在 `parse()` 开头过滤掉；formatter 直接读取注释 token 保留输出。
- 词法错误收集到 `Vec<LexerError>` 而非 panic；数字/字符串/注释解析失败也尽量产生单一清晰错误。

## 5. 值模型（`runtime/environment/value.rs`）

- `Number` 由 `number.rs` 提供，`PartialEq`/`PartialOrd` 处理 int/float 混合提升；checked 算术在 `eval.rs` 执行。
- `ObjectData` 是插入有序的字段容器，提供 `get/insert/contains_key/len/is_empty/iter`，替代旧 `HashMap` 保证字段顺序可预测。
- `Value`：
  - `Array(Rc<RefCell<Vec<Value>>>)`
  - `Object(Rc<RefCell<ObjectData>>)`
  - `StructInstance { name, fields: Rc<RefCell<ObjectData>> }`
  - `Function(Function)`、`Nil`、`Number`、`Boolean`、`String`
- 手动实现 `PartialEq`、`Display` 与 `deep_clone`，使用指针集合检测循环引用；打印输出 `<cycle>`，比较与克隆不会无限递归。
- `is_truthy` 统一真值规则。

## 6. 环境与函数

- `Environment { locals: HashMap<String, EnvironmentValue>, parent: Option<Rc<RefCell<Environment>>> }`。
- `EnvironmentValue` 区分 `Variable(Value)`、`Function(Function)`、`Struct(StructDef)`：
  - `get()` 递归查找；
  - `get_value()` 让函数成为一等值；
  - `assign()` 仅允许已存在的 `Variable`，禁止赋值给函数/结构体；
  - `define_*` 拒绝同作用域重复定义。
- 根环境由 `BuiltinFunction::ALL` 注册所有 builtin（作为 `Function::Builtin`）。
- `Function`：`Builtin(BuiltinFunction)` 或 `User(UserFunction { params, body, closure })`；`Fun::call(&self, args, caller_env, ctx)`。
- `UserFunction::call`：检查参数数量与 `MAX_CALL_DEPTH`；创建以定义闭包为父的子环境绑定参数；保存并重置 `loop_depth`，在函数边界捕获 `Return` 转为正常值；恢复深度计数。
- `StructDef { name, fields: Vec<(String, Option<Expr>)>, closure }`：默认值保留为 AST 表达式，实例化时在定义闭包中求值。

## 7. 求值器（`runtime/eval.rs`）

- `EvalContext { call_depth, loop_depth, function_depth, script_args, module_base_dir, module_cache }`，`MAX_CALL_DEPTH = 128`。
- 模块导入：`eval_file_with_args` 接收脚本目录作为 `module_base_dir`；`load_module` 将相对路径解析为 canonical 路径并查 `module_cache`，未命中时先插入共享空对象占位再在独立根环境执行模块，完成后用 `Environment::exported_values()` 填充导出字段，失败则移除缓存并包装为含模块路径的 `InvalidOperation` 错误；循环导入因占位对象而共享引用。
- `eval_program` 预注册所有顶层 `Function`/`Struct` 实现声明提升，执行阶段跳过其重复定义；与 LSP 静态分析的前向可见性一致。
- `eval_stmt_ctx` 调用 `eval_stmt_inner`，对非 `Return/Break/Continue` 且未被包装的错误附加语句 `span`（`WithSpan`）。
- 为降低调试模式栈帧，`eval_expr_ctx` 是轻量分发函数，各复杂分支拆分到 `#[inline(never)]` 辅助函数（`eval_binary_op`、`eval_named_call`、`eval_dynamic_call`、`eval_index`、`eval_get_property`、`eval_while`、`eval_if`、`eval_block_expr`、`eval_array`、`eval_object`）。提高递归上限前必须验证测试默认 2MB 栈不溢出（256 曾溢栈）。
- `eval_named_call` 支持按名查找 Struct（构造）、函数、变量中的函数值；`eval_dynamic_call` 对 `Call` 求值 callee 后调用。
- 赋值与索引/属性写入支持数组、字符串索引、对象与结构体，并检查越界/未知字段。

## 8. Formatter（`mp-lang-formatter` crate）

- 先用 `tokenize_with_errors` 收集注释 token 为 `CommentItem { line, column, end_line, text }`，再解析 AST 输出；判定 `//` 行注释时把 UTF-16 列换算得到的字符索引再转为字节索引，避免非 ASCII 前缀导致越界或切片 panic。
- 通过 `flush_comments_before` 在语句、块（块 `span` 位于闭合 `}`）、多行容器（数组/对象/调用）及表达式节点边界按源码位置输出注释；按 `last_emitted_line` 与目标行差保留语句间空行，块内与容器内避免空行累积，保证格式化幂等。
- 当 `[...]`、`{...}`、`name(...)` 或动态调用参数列表内部存在注释时，切换为多行输出并保持注释与对应元素/参数在容器内部；块/多行表达式内部注释不再被移动到语句末尾。
- 数组/对象表达式的 `span` 指向起始分隔符，动态 `Call` span 指向闭合 `)`；`Expr::start_span()` 提供表达式起始位置供语句/诊断使用。
- 输出规范：4 空格缩进、属性访问输出 `.`、空对象 `"{}"`、字符串 key 转义、Lambda `fn(params) body`、Call `callee(args)`。
- 解析/词法错误时返回错误文本汇总，不输出半成品。
- 可复用的 `Formatter` 在每次 `format` 开始时重置输出缓冲、缩进、空行抑制计数与分隔符映射，连续格式化多个源文件不会累积上次结果。

## 9. REPL 与 CLI（`mp-cli` crate）

- CLI crate 拆分为库 `crates/mp-cli/src/lib.rs` 与入口 `src/main.rs`：`run_file` 依次检查词法/语法/运行时错误并以 `format_diagnostic` 输出带 `文件:行:列`、源码行与 `^` 指示符的错误（运行时错误定位到表达式并在 `WithCallStack` 中附带外层到内层调用帧，CLI 追加 `in <function> (called at file:line:col)` 调用栈），CLI 以非零状态码退出；`--format/-f` 调用 `mp_lang_formatter::format_code`（`-w/--inplace` 原地写回，`-c/--check` 仅检查是否已格式化并以非零状态码报告，`-` 从标准输入读取并输出到标准输出）；`--lint/-l` 复用 `mp_lang_lsp::diagnostics::lint_sources` 输出静态诊断且不执行程序（多文件批次共享打开文档映射以识别模块导入关系；存在诊断时返回非零状态码）；`--version/-V` 输出版本，`--help/-h` 输出用法；运行文件时 `mp file.mp a b` 的额外参数通过核心 `eval_with_args` 传入，由 `args()` 内置函数读取，未知 `-` 选项报错并以非零状态码退出。
- REPL 错误同样使用 `format_repl_*` 输出带 `<repl>` 位置的源码片段。
- `handle_command` 处理 `exit/help/clear`，`clear` 重置为 `Environment::new_root()`；运行时错误不再退出 REPL；仅打印非 `Nil` 结果。
- rustyline 配置 `auto_add_history(false)` 并手动加入非空历史；默认实现括号校验/高亮。
