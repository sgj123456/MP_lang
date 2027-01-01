# 开发指南

## 1. 环境与命令

需要 Rust nightly/新版 stable（edition 2024）。

```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --lib
cargo run -p mp-cli --bin mp -- examples/01_basics.mp
cargo run -p mp-cli --bin mp -- --format path/to/file.mp
cargo run -p mp-cli --bin mp -- --format --inplace path/to/file.mp
cargo run -p mp-cli --bin mp -- --format --check path/to/file.mp
cargo run -p mp-cli --bin mp -- --lint path/to/file.mp
cargo build -p mp-lang-lsp
```

只跑核心测试：`cargo test -p mp_lang`；格式化：`cargo test -p mp-lang-formatter`；LSP：`cargo test -p mp-lang-lsp`。

提交前建议运行与 CI 相同的门禁：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --all-targets
for f in examples/*.mp; do cargo run -q -p mp-cli --bin mp -- "$f" >/dev/null; done
```

CI 配置位于 `.github/workflows/ci.yml`，会在 push / pull request 时执行上述检查并验证全部示例可运行、可格式化。

VS Code 扩展（`vscode-extension/`）构建与打包：

```bash
cd vscode-extension
npm ci
npm run lint
npm run compile
npm run package   # 生成 mp-lang-lsp-0.1.0.vsix（esbuild 打包 + vsce，首次会通过 npx 获取 @vscode/vsce）
```

## 2. 新增或修改变量/表达式/语句

推荐阅读与修改顺序：

1. `crates/mp-lang/src/lexer/token.rs`（如同步需要新 token/关键字，注意 `width()` 的 UTF-16 宽度）
2. `crates/mp-lang/src/parser/ast.rs`：新增 `ExprKind`/`StmtKind`，更新 `Expr::children()`
3. `crates/mp-lang/src/parser/mod.rs`：解析与容错；表达式跨行时在操作符/分隔符后调用 `delete_empty_lines()`
4. `crates/mp-lang/src/runtime/eval.rs`：求值；新分支尽量做成 `#[inline(never)]` 辅助函数控制栈帧
5. `crates/mp-lang-formatter/src/lib.rs`：AST 输出格式；注意 `ExprKind`/`StmtKind` 全覆盖，新增容器/语法分支时保持注释位置与格式化幂等（`format(format(s)) == format(s)`）
6. `crates/mp-lang-lsp/src/shared.rs`：`infer_type_with_vars` 返回类型
7. `crates/mp-lang-lsp/src/diagnostics.rs`：声明收集、使用检查、作用域与循环/函数深度
8. `crates/mp-lang-lsp/src/inlay_hint.rs`、`completion.rs`、`definition.rs`、`hover.rs`、`rename.rs`、`signature_help.rs`、`symbols.rs`、`code_actions.rs`、`folding.rs`、`formatting.rs`、`modules.rs`（跨文件模块解析/引用/重命名）
9. 补测试与文档（本目录 + 根 README 中英文）

## 3. 新增内置函数

在 `crates/mp-lang/src/runtime/environment/function/builtin.rs`：

1. 在 `BuiltinFunction` 枚举添加变体；
2. 在 `ALL` 注册；
3. 实现 `call`、`name()` 及需要的参数检查；
4. 若可作为一等值/显示/比较，确认 `Function::PartialEq` 与 `type_of` 正确处理。

在 `crates/mp-lang-lsp/src/shared.rs`：

1. 向 `BUILTINS` 添加 `BuiltinSpec`（名称、min/max 参数、返回类型、文档）；
2. `completion.rs` 的 `get_function_argument_completions` 可补充参数提示；
3. 补诊断/补全/悬停测试。

## 4. 修改 LSP 协议相关功能

- 定位/范围统一使用 `shared::{start_position, name_range, single_char_range, utf16_column_to_char_index}`。
- 不要直接在各模块调用 `tokenize_with_errors`/`parse_with_errors`，统一用 `shared::parse_document`。
- 任何位置判断都禁止按字节或 Unicode 字符数当 UTF-16 列。
- `server.rs` 的 URI 解析使用 `Uri::from_str`，避免 `expect` 导致 panic。
- LSP 功能回归放 `crates/mp-lang-lsp/tests/lsp_regression.rs`，JSON-RPC 集成测试放 `crates/mp-lang-lsp/tests/lsp_integration.rs`；核心纯语言回归放 `crates/mp-lang/tests/regression_test.rs`；格式化回归放 `crates/mp-lang-formatter/tests/formatter_regression.rs`。

## 5. 样式与健壮性

- 用户输入相关的边界（索引、除零、溢出、参数数量、递归深度、未知字段）全部返回错误而非 panic。
- 保持错误信息清晰且包含上下文；运行时错误由语句层统一附加 `WithSpan`。
- 遍历 AST 时使用 `Expr::children()` 作为 fallback，但特殊作用域节点（If/While/Block/Lambda/函数）需显式处理。
- 注释、变量名、文档以中文为主，代码标识符保持英文原样。
- 提交前运行 `cargo test --workspace`；如改动库代码建议再跑 `cargo clippy --workspace --lib` 确认无新增告警。

## 6. 常见坑

- **测试工作目录**：crate 级测试工作目录在 `crates/<name>`，访问根目录 `examples/` 需基于 `env!("CARGO_MANIFEST_DIR")` 计算。
- **递归上限**：不要盲目提高 `MAX_CALL_DEPTH`；调试模式栈帧较大，测试默认线程 2MB 栈。改动求值器结构后可用 `fn f(n) { return f(n) }; f(0)` 实测；`regression_test` 中包含 2MB 栈下深度递归、结构体递归限制与循环/调用性能回归测试。
- **循环内函数调用**：`UserFunction::call` 需保存并重置 `loop_depth`，避免调用者循环捕获函数体内的 `break`。
- **结构体默认值**：不要改回创建时求值/深拷贝；默认值是 `Expr`，实例化时在定义闭包中执行。
- **对象顺序**：保持 `ObjectData` 的插入顺序和 `iter()` 用法，测试会断言打印顺序。
- **格式化器块结束位置**：`ExprKind::Block` 的 `span` 指向闭合 `}`，用于输出块内尾部注释；不要误改为起始行。
- **LSP 缓存测试**：`parse_document` 同内容应返回同一个 `Arc`；缓存上限 32，超限会整体清空。
