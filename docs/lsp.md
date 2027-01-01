# LSP 实现说明（独立 crate `mp-lang-lsp`）

## 1. 定位与入口

- crate：`crates/mp-lang-lsp`，`lib` 名称 `mp_lang_lsp`，二进制 `mp-lang-lsp`。
- 依赖：`mp_lang = { path = "../mp-lang" }`、`mp-lang-formatter = { path = "../mp-lang-formatter" }`、`tower-lsp-server`、`tokio`。核心语言库不感知 LSP 与格式化器。
- 入口 `src/main.rs`：通过 stdio 启动 `LspService::build(MpLanguageServer::new).finish()`。
- 公共模块：`MpLanguageServer`、`diagnostics`、`code_actions`、`completion`、`definition`、`folding`、`formatting`、`hover`、`inlay_hint`、`modules`、`rename`、`signature_help`、`symbols`、`shared`。

## 2. 解析缓存（`shared::parse_document`）

- 以完整内容字符串为键做有界 LRU 缓存（上限 32 份），避免哈希碰撞与满时清空抖动；缓存 `Arc<ParsedDocument>`（包含 `tokens`、`lexer_errors`、`ast`、`parser_errors`）。
- `diagnostics`、`inlay_hint`、`completion`、`definition`、`hover`、`symbols` 都通过它取解析结果，避免同一文档重复词法/语法分析。
- `ParserError` 已从 `mp_lang::parser` 重新导出，缓存可直接保存错误列表。

## 3. UTF-16 坐标约定

LSP `Position.character` 使用 UTF-16 code unit，而 lexer 的 `Span.column`（1 起始）已按 UTF-16 计数：

- `start_position(span)`：转换为 0 起始 `Position`。
- `name_range(span, name)`：结束列为 `start + name.encode_utf16().count()`。
- `single_char_range(span)`：单字符 token 宽度为 1。
- `utf16_column_to_char_index(line, utf16_col)`：供补全把光标列转换为字符索引，再安全切分 UTF-8 字符串。
- `definition::find_identifier_at` 用 `encode_utf16().count()` 判断命中范围。
- `inlay_hint::end_of_name_position` 同样使用 UTF-16 宽度。

注意：禁止用 `chars().count()` 计算 LSP 宽度；UTF-8 字符串切片必须基于字符索引/边界。

## 4. 各功能模块

### diagnostics（静态分析器）

- `MpDiagnostics::analyze_with_ast(content)` 使用缓存解析，一次遍历收集声明、一次遍历检查使用，返回诊断、变量类型列表与 AST。
- 声明预扫描 `decl_scopes` 用于重复定义与初始化表达式类型推断；检查阶段 `scopes` 用于变量使用与类型。
- 函数/结构体绑定同样按作用域管理（`decl_callables`/`callables`）：顶层声明预先提升到根作用域，嵌套声明仅在所在块内、且在其定义语句之后可见；同作用域内与变量重名或重复参数会报告诊断，嵌套声明允许遮蔽外层函数/内置函数。
- `import "path" as alias` 将 `alias` 声明为 `object` 类型变量：参与 `MP003` 重复定义、未定义检查与 `MP016` 未使用变量提示；当文档具有 `file://` URI（或 CLI `--lint` 提供文件路径）时，额外按导入方目录解析模块路径，无法解析时在路径字符串处报告 `MP017`（ERROR）；无文件路径时跳过存在性检查。模块文件可正常解析时，`alias.member` 访问未导出的 `member` 会在成员位置报告 `MP018`（ERROR）；若别名在局部作用域被同名 `let`/函数参数/`fn`/`struct`/Lambda 参数遮蔽，则不会误报；嵌套作用域中以同名别名导入其它模块时按最内层导入的导出集合检查；服务器发布诊断时传入打开文档集合，若被导入模块也在打开文档中则优先使用其未保存内容分析导出成员；收到 `workspace/didChangeWatchedFiles` 且变更路径以 `.mp` 结尾时，会为所有打开文档重新计算并发布诊断（例如磁盘上的模块文件补全导出后清除 `MP018`）。若当前文档是其它打开文档导入的模块，则其顶层 `let`/`import` 绑定均视为潜在导出，不报告 `MP016` 未使用警告。
- 函数/Lambda 检查时推入参数作用域、递增 `function_depth`、重置 `loop_depth`，保证 `return/break/continue` 合法性一致。
- 函数、Lambda 与结构体默认值等延迟求值闭包可通过 `deferred_depth` 引用文本顺序之后声明的顶层 `let`（与运行时闭包捕获环境一致）；普通顶层语句仍按顺序解析，后续 `let` 不提前可见。被延迟闭包引用的顶层变量不会误报 `MP016`。
- 调用检查：
  - builtin 参数个数来自 `shared::BUILTINS`；
  - 用户函数按参数数量检查（`MP008`）；
  - 结构体检查最多参数（`MP006`）与最少必填参数（`MP014` ERROR）；最少参数按最后一个无默认值字段的位置计算，因为位置参数按声明顺序依次填充；
  - 变量中保存的可调用值按推断类型允许，已知非函数类型报 `MP007`。

诊断码：

| 码 | 级别 | 含义 |
|----|------|------|
| `MP001` | ERROR | 词法错误 |
| `MP002` | ERROR | 语法错误 |
| `MP003` | ERROR | 同作用域变量重复定义 |
| `MP004` | WARNING | 函数重复定义 |
| `MP005` | ERROR | 未定义变量/函数引用 |
| `MP006` | ERROR/WARNING | builtin 参数越界或结构体参数过多 |
| `MP007` | ERROR | 未定义函数或变量不可调用 |
| `MP008` | ERROR/WARNING | 用户函数参数个数不匹配（少报 ERROR，多报 WARNING） |
| `MP009` | WARNING | 结构体重复定义 |
| `MP011` | ERROR | 循环外 `break` |
| `MP012` | ERROR | 循环外 `continue` |
| `MP013` | ERROR | 函数外 `return` |
| `MP014` | ERROR | 结构体缺少必填字段 |
| `MP015` | WARNING | 控制流语句之后的不可达代码（每段只报告一次） |
| `MP016` | WARNING | 声明后从未使用的 `let` 变量（参数与 `_` 开头的变量不报告） |
| `MP017` | ERROR | `import` 路径无法解析到存在的文件（仅在有文件路径/URI 时检查） |
| `MP018` | ERROR | 通过模块别名访问了模块文件未导出的成员（模块文件可解析时检查） |

（`MP010` 当前未使用。）

### completion

- 关键字（含 `import`/`as`）、builtin（来自 `shared::BUILTINS`，被当前作用域变量/函数补全项遮蔽的同名 builtin 不再重复列出）、变量/函数/结构体补全；支持调用参数上下文提示（被局部绑定遮蔽或带 `alias.`/`obj.` 限定接收者的 builtin 名称不显示 builtin 参数提示）；在 `import ... as alias` 后输入 `alias.` 时，若文档为 `file://` URI，则读取并解析对应模块文件（若模块也在打开文档中则优先使用未保存内容），补全其顶层导出绑定（标记 `module export`）；光标位于 `alias["` 字符串下标内部（无论字符串是否已闭合）时，同样按模块导出名前缀过滤并以 `text_edit` 替换已输入键名；若接收者在该位置被局部 `let`、函数参数或 Lambda 参数遮蔽，或接收者是嵌套属性（`obj.lib.`），则不回退到模块导出。光标位于 `import "` 路径字符串内部时，若文档为 `file://` URI，则按已输入目录前缀（支持同目录、`./`、`../` 与子目录）列出匹配的子目录（标记 `Module directory`，显示为 `dir/`）与 `.mp` 模块文件（标记 `MP module`）；候选项通过 `text_edit` 替换从路径起始到光标的整段输入以正确插入相对路径。
- 光标位于行首/空白（包括文件末尾换行后的空行）或 `.`/`:` 后时展示全部候选；当接收者是光标位置可见作用域内已知对象字面量/结构体构造器（含一层变量别名）绑定的变量时，`.`/`:` 后只补全其可点访问的字段名（函数与 Lambda 参数无论块体还是表达式体都会遮蔽外层同名绑定，其字段类型未知时不回退到外层字段）；否则按前缀过滤。
- 收集变量时按源码位置与语句/块作用域边界过滤：顶层与函数声明按 `defined_before` 可见，函数参数只在所在函数体内可见（块体依据闭合 `}` 判断光标是否位于体内，声明结束后不向后续空行/外层泄漏），块局部变量与 Lambda 参数不会泄漏到作用域之外；共享的 `shared::visible_local_bindings_tolerant` 同样在函数/Lambda 块体结束后停止报告参数，供 hover、signature_help、definition 与补全统一使用；文档存在语法错误（例如尚未输入闭合 `}`）时按语句边界容错保留块内参数可见性，避免正在输入时不出现补全/签名/悬停；`let` 初始化表达式求值期间新绑定尚不可见（`let len = len(...)` 中的 `len(` 仍按内置函数处理，变量/字段补全也不会在初始化器内提前提供该绑定），但初始化值为 Lambda/函数体时允许延迟闭包按词法捕获引用该绑定；共享判定为 `shared::let_binding_visible_in_initializer`，且用分号紧随其后的同语句后续语句边界（`within_stmt`）可让分号后的同名引用立即看到该绑定；`import ... as alias` 的别名以 `object` 类型纳入变量表。
- 光标列先经 `utf16_column_to_char_index` 转换，兼容中文/emoji 源码。

### definition / references

- `goto_definition_workspace` 先在当前文档解析，未命中时仅对当前文档中的未解析自由引用（`MpRename::unresolved_reference_name`，排除已解析绑定、属性名、对象键与结构体字段）按同名在其它打开文档的声明符号中查找，供 `server` 的 `textDocument/definition` 使用。
- 局部变量、函数/结构体名、参数与导入别名复用 rename 的作用域索引（`MpRename::binding_definition`），按最内层绑定与遮蔽关系跳转到准确声明（包括与 builtin 同名的局部绑定、函数参数遮蔽外层变量、延迟闭包中对后续顶层 `let` 的前向引用）；对象属性/字符串下标之外的属性名、对象键与结构体字段名不会被当作变量定义跳转；`import ... as alias` 的定义位于别名声明的 `alias_span`；光标位于 `import "path"` 的路径字符串上时，相对当前文件路径解析并跳转到对应的模块文件（仅文件存在且源 URI 为 `file://` 时生效）；光标位于 `alias.member` 的成员名或 `alias["member"]` 的字符串键上时，若别名未被局部绑定遮蔽，则解析模块文件（若模块也在打开文档中则优先使用未保存内容）并跳转到其顶层定义位置；多个作用域中声明同名导入别名时，`shared::find_import_path_for_alias_at` 按光标所在最内层作用域且在光标之前声明的 `import` 解析（同样用于 completion、hover、signature_help、code_actions 与模块成员引用），表达式体函数/Lambda 的参数在语句范围内同样视为遮蔽。
- `references` 与 `references_workspace` 使用与 rename 相同的 AST 作用域索引（`references` 仅使用当前文档）：顶层绑定在打开文档间视为 workspace 全局符号，跨文档收集定义与未解析引用；局部遮蔽、属性字段名与对象键不会被混入，范围使用 UTF-16 `name_range`。
- 对 `alias.member` 模块成员引用，`references_workspace` 与 `workspace_occurrences`/rename 会通过 `modules` 解析对应模块文件（若模块也在打开文档中则优先使用其未保存内容）：使用作用域感知索引收集模块源文件中该顶层导出绑定的声明/引用（不会误改同名局部遮蔽变量），以及当前与其它打开文档中导入同一 canonical 模块的 `alias.member` 与 `alias["member"]` 访问（支持跨文件重命名）；导入方中若别名被局部 `let`/参数/`fn`/`struct`/Lambda 参数遮蔽，或嵌套作用域以同名别名重新导入了其它模块，则不收集该处访问；从被遮蔽的成员访问位置发起引用或重命名时也不会解析到模块成员。

### document_highlight

- `document_highlights` 对当前文档光标处符号返回 `DocumentHighlight`：模块成员访问（`alias.member` / `alias["member"]`）复用 `modules::module_member_occurrences` 的作用域与遮蔽判断，只高亮当前文档中的对应访问；普通符号复用 rename 的 AST 作用域绑定索引；范围均为 UTF-16。
- `server` 声明 `document_highlight_provider` 并实现 `textDocument/documentHighlight`。

### document_link

- `modules::document_links` 为可解析的 `import "path"` 路径字符串生成 `DocumentLink`（UTF-16 范围包含引号，目标为 canonical 模块文件 URI，tooltip 为 `Open module "<path>"`）；无法解析的导入不生成链接。
- `server` 声明 `document_link_provider`（`resolve_provider: false`）并实现 `textDocument/documentLink`。

### folding_range

- `MpFoldingRanges::folding_ranges` 基于 token 流匹配 `{`/`}`，为跨多行的花括号区域生成 `FoldingRange`（kind 为 `Region`），并为跨多行的块注释生成 `Comment` 折叠范围，按起始行与结束行排序；单行区域不折叠。
- `server` 声明 `folding_range_provider` 并实现 `textDocument/foldingRange`。

### hover

- 关键字与字面量显示基础说明；`import ... as alias` 的别名悬停显示导入路径，`import "path"` 的路径字符串在 `file://` 文档下显示解析后的模块绝对路径或未找到提示；`alias.member` 的成员名或 `alias["member"]` 的字符串键悬停显示其导出来源模块（若别名在该位置被局部绑定遮蔽，则不显示模块来源）；builtin 名称未被局部绑定遮蔽时显示 builtin 文档，被遮蔽时仅显示普通符号名；属性访问名（`.`/`:` 后）与结构体字段声明名只显示普通符号名，不解析为 builtin 或 import 别名；`let`/`fn`/`struct` 等常规符号显示名称。

- 按 token 的 UTF-16 宽度定位光标；显示 builtin 文档、类型、关键字与运算符说明、`.`/`:` 属性访问提示。

### inlay_hint

- 维护作用域栈 `Vec<HashMap<String, String>>`，逐个语句处理：先推断并输出 `: type`，再写入当前作用域；块/if/while/函数/Lambda 正确 push/pop，避免同名遮蔽串类型；函数声明名在分析函数体前写入当前作用域，使函数递归引用及同名遮蔽内置函数按普通函数处理；`+` 在任一侧推断为 `string` 时推断为 `string`，被局部变量遮蔽的 builtin 调用不再套用 builtin 返回类型；`if` 表达式在存在 `else` 且两分支推断为同一已知类型时采用该类型，否则为 `unknown`。
- 函数签名输出 `(_ , ...)` 或带返回类型 `(...) -> type`。
- 位置由 `end_of_name_position`（UTF-16）计算。

### symbols

- 提取顶层函数、变量、结构体 `DocumentSymbol`，范围基于 `name_range`；变量根据表达式推断 FUNCTION/ARRAY/OBJECT 等类型；Lambda/Call 识别为函数类型。
- `workspace_symbols` 汇总所有打开文档的符号为 `SymbolInformation`（`workspace_symbols_in_roots` 还会扫描初始化时 `workspace_folders`/`root_uri` 根目录下的 `.mp` 文件，跳过符号链接、隐藏目录、`target` 与 `node_modules`，最多 1000 个文件；同一路径的打开文档未保存内容优先于磁盘内容），支持大小写不敏感的子串查询，按名称、URI 与行号排序。

### signature_help

- 通过 token 回溯定位光标所在最内层未闭合 `(`，跳过注释/换行并处理嵌套括号，按顶层逗号计算 `active_parameter`。
- 从 AST 收集函数参数与结构体字段作为签名；内置函数在被局部绑定遮蔽时不再提示内置签名，否则使用 `shared::BUILTINS` 的文档首段作为标签；对 `alias.func(`、`alias.Type(` 或 `alias["func"](` 形式，在文档为 `file://` URI 且别名未被局部绑定遮蔽时读取模块文件（若模块也在打开文档中则优先使用未保存内容），分别以 `alias.func(...)` 或 `alias["func"](...)` 标签展示模块导出函数或结构体构造器签名参数；带限定接收者的调用不会误用内置函数签名；嵌套属性接收者（`obj.lib.func()`）或被局部绑定遮蔽的接收者不会回退为普通函数签名。
- `server` 声明 `signature_help_provider`，触发字符为 `(` 与 `,`。

### code_actions

- `MP016` 未使用 `let` 变量（名称不以 `_` 开头）提供 `QUICKFIX`：使用作用域感知 `rename` 将变量及引用统一改为 `_<name>`，并作为 preferred action；未使用 `import` 别名若独占一行（`import "..." as alias`）则提供 `Remove unused import '<alias>'` 删除整行，若同一行还有其它语句或尾随注释则只删除该 `import` 语句文本（含可选分号），保留同行其余代码与注释。
- `MP015` 不可达代码提供 `QUICKFIX`：当首个不可达语句位于新行且其后所有语句均在同一声明块尾部时，删除该行到块右花括号之前的不可达语句；与可达代码同处一行或顶层语句不提供修复。
- `MP017` 无法解析的导入路径提供 `QUICKFIX`：若目标词法规范化后不存在且所在父目录存在，则通过 `WorkspaceEdit.document_changes` 的 `create` 资源操作创建该模块文件（标题 `Create module "<path>"`）。
- `MP018` 模块成员拼写错误提供 `QUICKFIX`：当 `alias.member` 的 `member` 或 `alias["member"]` 的字符串键与模块某个导出名的编辑距离不超过 `max(1, len/2)` 时，建议替换为最接近的导出名（相同距离按字典序取小；字符串下标保留引号）；模块源码优先使用服务器打开文档中的未保存内容。
- `server` 声明 `code_action_provider`，按请求 range 重叠行筛选诊断后返回 `CodeAction`。

### rename

- `rename`/`prepare_rename` 基于 AST 做词法作用域解析：顶层 `fn`/`struct` 预先提升，`let`、函数参数、块与 Lambda 作用域内的遮蔽互不串联；`import ... as alias` 的别名是文档局部绑定，重命名只在当前文档内传播，不会误改其它文档中的同名别名。
- `server` 使用 `rename_workspace`/`prepare_rename_workspace`：局部绑定只改写当前文档；顶层绑定在不同文档中同名时逐文档收集顶层定义与未解析引用，合并到多 URI 的 `WorkspaceEdit`；从其它文档的未解析引用发起重命名同样解析到 workspace 顶层定义。
- `document_highlights` 复用同一作用域索引，返回当前文档内绑定的全部出现位置；延迟闭包中指向后续顶层 `let` 的未解析引用会与声明及其它引用一并高亮，模块成员则高亮当前文档中对应成员访问。
- 只重命名可解析的变量/函数/结构体绑定及其引用；内置函数、对象/结构体字段名和属性名不会被改写；Lambda 参数目前仅作为遮蔽绑定，不可重命名。
- 校验新名称必须为合法单个标识符，返回基于 UTF-16 `name_range` 的 `WorkspaceEdit`；解析存在错误时拒绝重命名。

### server

- `did_change` 按顺序应用增量或全量内容变更（UTF-16 范围换算为字节偏移），`did_close` 清理诊断并解析 URI。`did_open`/`did_change` 在发布当前文档诊断后，通过 `modules::document_import_paths` 找出当前打开文档中直接导入该模块的文档并重新发布其诊断（使未保存模块内容变化即时刷新导入方 MP018）；`did_close` 清除当前文档诊断后同样刷新其导入方，使其回退到磁盘模块内容。
- `formatting` 声明 `documentFormattingProvider`，调用 `MpFormatting::document_formatting`。
- `range_formatting` 声明 `documentRangeFormattingProvider`：按行范围截取完整行，剥离公共缩进后由 `mp_lang_formatter::format_code` 格式化并恢复缩进；选区无法独立解析时返回空结果，不产生破坏性编辑。
- 实现 `workspace/symbol`（trait 方法名 `symbol`），跨所有打开的文档及工作区根目录下的 `.mp` 文件搜索符号，并声明 `rename_provider` 支持 `prepareRename`。
- `document_link` 声明 `document_link_provider` 并返回可解析导入路径的文档链接；`folding_range` 声明 `folding_range_provider` 并返回多行花括号折叠范围；声明 `workspace.workspaceFolders` 支持（`supported: true`、`changeNotifications: true`），处理 `workspace/didChangeWorkspaceFolders` 动态增删工作区根目录，供 `workspace/symbol` 磁盘扫描使用。

## 5. 与核心库的一致性清单

修改核心语法/语义时，LSP crate 至少检查：

1. `shared::infer_type_with_vars` 对新表达式/语句的类型推断；
2. `diagnostics` 的声明收集与使用检查（含新 AST 变体遍历）；
3. `inlay_hint` 的提示提取与作用域；
4. `completion` 的变量收集与关键字列表；
5. `definition`/`symbols`/`hover` 的 AST/token 遍历；
6. `shared::BUILTINS` 与核心 `BuiltinFunction::ALL` 的参数/返回类型/文档；
7. `crates/mp-lang-lsp/tests/` 下回归测试；JSON-RPC 端到端集成测试位于 `lsp_integration.rs`（通过 `LspService` 驱动 initialize、文档打开与各请求）。
