# MP 文档

这里是 MP 语言的内部与使用文档索引。入门与示例见仓库根目录的 [README_zh.md](../README_zh.md) / [readme.md](../readme.md)。

- [language-spec.md](language-spec.md)：词法、语法、运算优先级、运行时语义与错误规则
- [architecture.md](architecture.md)：workspace 结构、核心 crate 模块、值模型、环境与求值器设计
- [lsp.md](lsp.md)：独立 LSP crate 的功能、诊断码、UTF-16 约定与解析缓存
- [development.md](development.md)：构建测试、调试技巧、新增语法/内置函数/LSP 功能的步骤

## 快速参考

| 包 | 用途 | 主要入口 |
|----|------|----------|
| `crates/mp-lang` (`mp_lang`) | 核心语言库（纯语言能力） | `lexer`, `parser`, `runtime::eval`, `Value`, `Environment` |
| `crates/mp-lang-formatter` (`mp_lang_formatter`) | 独立格式化器 | `format_code`, `Formatter` |
| `crates/mp-lang-lsp` (`mp_lang_lsp`) | 独立 LSP 服务器 | `MpLanguageServer`, `diagnostics`, `completion`, `inlay_hint` 等 |
| `crates/mp-cli` (`mp-cli`) | 命令行与 REPL | `mp` 二进制：运行文件、`--format`（支持 `-w/--inplace`、`-c/--check` 与 `-` 标准输入）、`--lint` 静态检查（多文件共享模块上下文）、REPL、`--version`、`--help`、脚本参数 |
| `examples/` | 示例程序 | `cargo run -p mp-cli --bin mp -- examples/01_basics.mp` |

## 架构依赖方向

```
mp-lang-formatter ──依赖──▶ mp_lang (核心语言库)
        ▲
mp-lang-lsp ────────┘──▶ tower-lsp-server / tokio

mp-cli ──依赖──▶ mp_lang + mp-lang-formatter + rustyline
```

核心 `mp_lang` 不依赖 formatter、CLI、LSP 或异步服务器库；格式化、编辑器能力和 REPL 均在独立 crate 中实现。
