# MP Language LSP (VS Code Extension)

Provides syntax highlighting, diagnostics, completion, hover, go-to-definition,
references, rename, signature help, code actions, inlay hints, workspace symbols
and document/range formatting for MP (`.mp`) files via `mp-lang-lsp`.

## Requirements

Build the language server and make `mp-lang-lsp` available on `PATH`:

```bash
cargo build -p mp-lang-lsp
```

## Configuration

- `mp-lang.lsp.server`: absolute path to the `mp-lang-lsp` executable (leave empty to use `PATH`).
- `mp-lang.trace.server`: LSP trace level (`off`, `messages`, `verbose`).

## Build

```bash
cd vscode-extension
npm install
npm run compile
```

Package a VSIX with `npm run package` when `@vscode/vsce` is installed.
