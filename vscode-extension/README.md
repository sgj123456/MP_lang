# MP Language LSP (VS Code Extension)

Provides syntax highlighting, diagnostics, completion, hover, go-to-definition,
references, document highlights, rename, signature help, code actions, inlay
hints, document links, folding ranges, workspace symbols and document/range
formatting for MP (`.mp`) files via `mp-lang-lsp`.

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
npm ci
npm run lint
npm run compile
```

Package a VSIX into `vscode-extension/mp-lang-lsp-0.1.0.vsix`:

```bash
npm run package
```

The `package` script runs `tsc`, bundles `out/extension.js` with esbuild
(including `vscode-languageclient`, excluding `vscode`), and invokes
`npx --yes @vscode/vsce package` (requires network access the first time
`@vscode/vsce` is fetched). Install the result locally with
`code --install-extension mp-lang-lsp-0.1.0.vsix`.
