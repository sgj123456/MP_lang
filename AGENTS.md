# AGENTS.md

本仓库是 MP 动态类型语言及其独立 LSP 实现的 Rust workspace。本文件面向在该仓库中工作的编码代理与贡献者。

## 仓库布局

- `crates/mp-lang`：核心语言库 crate `mp_lang`（纯语言能力，不包含 CLI、格式化与 LSP）
  - `src/lexer/`：词法分析，UTF-16 列号，注释 token，错误收集
  - `src/parser/`：AST 与递归下降解析器，容错解析
  - `src/runtime/`：环境、值模型、内置/用户函数、求值器
  - `tests/`：lexer、parser、runtime、核心语义回归测试
- `crates/mp-lang-formatter`：独立格式化 crate `mp_lang_formatter`，依赖核心库
  - `src/lib.rs`：基于 AST 的格式化器，保留注释与空行
  - `tests/`：格式化回归测试
- `crates/mp-cli`：命令行 crate `mp-cli`，提供 `mp` 二进制（运行文件、`--format`、REPL），依赖核心库与格式化 crate
- `crates/mp-lang-lsp`：独立 LSP crate `mp_lang_lsp` 与 `mp-lang-lsp` 二进制
  - `src/shared.rs`：builtin 元数据、类型推断、文档解析缓存、UTF-16 工具
  - `src/diagnostics.rs`：静态分析器与诊断码
  - 其余：completion、definition、hover、inlay_hint、symbols、server
  - `tests/`：LSP 功能与回归测试
- `examples/`：可运行的 MP 示例程序
- `vscode-extension/`：VS Code 客户端
- `docs/`：语言规范、架构、LSP 与开发文档，见 `docs/README.md`

## 常用命令

```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --lib --all-targets
cargo run -p mp-cli --bin mp -- examples/01_basics.mp
cargo run -p mp-cli --bin mp -- --format file.mp
cargo build -p mp-lang-lsp
```

核心库测试：`cargo test -p mp_lang`；格式化测试：`cargo test -p mp-lang-formatter`；LSP 测试：`cargo test -p mp-lang-lsp`。

## 必须遵守的约定

1. **外围能力与核心语言解耦**：核心 `mp_lang` 只暴露 lexer、parser、runtime，不依赖 formatter、CLI、LSP 或 rustyline。格式化器位于 `mp-lang-formatter`，编辑器能力位于 `mp-lang-lsp`，命令行/REPL 位于 `mp-cli`。
2. **只改必要范围**：修改核心动态行为时同步检查 parser、eval、formatter、LSP（类型推断、诊断、补全、符号）与 README/docs 的一致性。
3. **不要引入运行时 panic**：用户输入导致的错误必须转为 `InterpreterError` / `LexerError` / `ParserError` / LSP diagnostic；数组/字符串/对象访问、除零、溢出、参数个数、递归深度都需要显式检查。
4. **UTF-16 是 LSP 边界单位**：lexer 的 `Span.column` 与 `Token::width()` 以 UTF-16 code unit 计数。任何 LSP 范围、`name_range`、字符宽度计算以及 `Position.character -> 字符索引` 换算必须保持 UTF-16 语义，禁止用 `chars().count()` 直接计算 LSP 宽度。
5. **解析必须容错并复用**：LSP 路径统一使用 `mp_lang_lsp::shared::parse_document`，不要在各功能中重复 `tokenize_with_errors` + `parse_with_errors`。
6. **求值器限制**：`EvalContext::MAX_CALL_DEPTH = 128`；`eval_expr_ctx` 通过 `#[inline(never)]` 辅助函数保持小栈帧，若要提高上限需实测默认测试线程 2MB 栈不溢出。函数调用必须重置 `loop_depth`，控制流错误不附加调用点 span。
7. **运行时报错带位置**：普通运行时错误在语句层包装为 `InterpreterError::WithSpan`，不要包装 `Return`/`Break`/`Continue`。
8. **值与引用语义**：`Array`、`Object`、`StructInstance` 使用 `Rc<RefCell<...>>` 共享引用；对象与结构体字段使用插入有序的 `ObjectData`，不要改回 `HashMap`。相等比较、打印、`deep_clone` 必须对循环引用安全。
9. **顶层声明提升**：运行时 `eval_program` 预先注册顶层 `fn`/`struct`，静态分析与内联提示需保持一致的前向可见性。
10. **结构体默认值延迟求值**：`StructDef` 保存默认值 `Expr` 与定义作用域闭包，实例化时求值；缺失无默认值字段是运行时错误，静态对应 `MP014`（ERROR）。
11. **格式化器规范**：属性访问只输出 `.`（`:` 仅作为解析兼容别名）；保留注释和空行；输出末尾以换行结束。
12. **简洁清晰优于技巧**：优先复用 `shared.rs` / `value.rs` 的既有抽象；新增 AST 变体时更新 `Expr::children` 以及全部遍历点（eval、formatter、diagnostics、inlay、definition、completion、symbols）。

## 语言语义速查

- 数字：整数 `i128` / 浮点 `f64`，混合运算提升为浮点；整数除法/取模向零截断；除零/取模零/溢出为运行时错误。
- 真值：`false`、`0`、`0.0`、`""`、`nil`、空数组、空对象为假，其余（含函数）为真；`&&`/`||` 短路并返回布尔。
- 块结果：块内最后一条表达式语句是结果，与分号无关；`while` 是语句，始终返回 `nil`。
- 对象/块：`{}` 是空对象；`{ "key": value, ... }`（键只能字符串字面量）是对象；其他 `{ ... }` 是块表达式。
- 函数/Lambda：`fn name(params) body` 与 `fn(params) body`；函数/ Lambda/内置函数均为一等值；词法闭包。
- 语句分隔：换行或分号；表达式可在运算符两侧、`=` 后、逗号两侧、`if`/`while` 条件前后跨行。

## Git 提交约定

- **每完成一个任务必须提交（commit）**：完成一个独立任务（bug 修复、功能、重构、测试、文档或配置变更）后立即执行 git commit，不要把已完成的任务改动留到后续任务中混合提交。
- **一个提交对应一个逻辑任务**：提交范围应聚焦且自洽；若同时完成了多个互不相关的任务，拆分为多个提交。
- **提交前验证**：代码改动在提交前运行 `cargo test --workspace`（至少运行受影响的 crate 测试）及相关 `cargo fmt --all -- --check` / `cargo clippy --workspace --all-targets -- -D warnings`；纯文档改动确认相关命令/路径无误。
- **提交信息**：使用英文简短祈使句描述变更目的，例如 `Fix division by zero handling`、`Split formatter into its own crate`、`Add AGENTS.md and docs`；需要在正文说明背景或验证结果时可另起一行。
- **只提交相关文件**：提交前检查 `git status` 与暂存区内容，不要提交构建产物、临时文件、编辑器缓存或密钥（`target/` 等已由 `.gitignore` 忽略）。
- **提交后保持工作区干净**：提交完成后确认 `git status` 无本任务遗留改动；除非用户明确要求，不自动 push 到远端。

## 测试要求

- Bug 修复必须添加回归测试：核心语义放 `crates/mp-lang/tests/regression_test.rs`，格式化放 `crates/mp-lang-formatter/tests/formatter_regression.rs`，LSP 功能放 `crates/mp-lang-lsp/tests/lsp_regression.rs`。
- 修改语义时同步检查 `examples/*.mp` 可运行以及两份 README 与 `docs/` 的描述。
- 提交前至少运行 `cargo test --workspace`；涉及代码质量时运行 `cargo clippy --workspace --lib`。
