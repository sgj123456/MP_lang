# Changelog

## 0.1.0

### Core language (`mp-lang`)
- Lexer with UTF-16 columns, comment tokens and recoverable lexer errors.
- Recursive-descent parser with error recovery, postfix chains after calls, hoisted top-level `fn`/`struct`, and deferred struct default evaluation.
- Tree-walking runtime with lexical closures, first-class functions/lambdas/struct constructors, reference semantics with insertion-ordered objects, cycle-safe equality/printing/deep clone, checked arithmetic, recursion/struct depth limits and expression-level error spans with call stacks.
- Modules via `import "path" as alias`: relative module resolution from the script/module directory, per-canonical-path cache, ordered exported object of top-level bindings, and cycle-safe placeholder objects.
- Builtins: `print`, `input`, `int`, `float`, `str`, `len`, `type`, `random`, `push`, `pop`, `time`, `slice`, `split`, `join`, `keys`, `abs`, `floor`, `ceil`, `sqrt`, `min`, `max`, `args`, `trim`, `upper`, `lower`, `replace`, `contains`, `reverse`, `map`, `filter`, `reduce`, `sort`, with runtime argument-count validation.

### Formatter (`mp-lang-formatter`)
- AST-based formatter preserving comments, blank lines, postfix `.` property access and trailing newline.

### LSP (`mp-lang-lsp`)
- Diagnostics MP001–MP018 (including unreachable code, unused variables with deferred closure awareness, unresolved import paths, and unknown module export members when a file URI/path is known).
- Completion (members/fields, argument hints), hover, go-to-definition, references, scope-aware rename with cross-document workspace symbols, workspace/document symbols, signature help, code actions (unused variable `_` prefix, unreachable block removal), inlay hints, incremental document sync, bounded content-keyed LRU parse cache, document and range formatting.

### CLI (`mp-cli`)
- `mp` REPL and script runner with `args()`, source-snippet errors with call stacks, `--help`/`--version`, and `--format` with `--inplace`, `--check` and stdin `-` support, plus `--lint` static diagnostics.

### Editor integration
- VS Code extension with syntax highlighting, language client wiring and server lifecycle commands; `npm run package` bundles the client with esbuild and produces a self-contained VSIX (~86 KB) in `vscode-extension/`.
