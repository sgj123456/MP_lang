# MP 语言规范与语义

本文描述当前实现的实际行为。示例默认以 `;` 或换行分隔语句。

## 1. 词法

- 空白：空格、制表符等被跳过；换行成为 `Newline` token，用于分隔语句。
- 标识符：字母、数字、下划线及 Unicode 字母数字组合，首字符规则见 `lexer::read_identifier`；用于变量、函数、结构体、字段和属性名。
- 数字：
  - 整数解析为 `i128`；
  - 含小数点且合法的小数解析为 `f64`；
  - 形如 `12.34.56` 的非法数字产生 `InvalidNumber` 词法错误。
- 字符串：双引号包裹，支持 `\n`、`\t`、`\r`、`\"`、`\\` 等转义；未知转义产生 `InvalidEscape`；未闭合字符串产生词法错误。
- 注释：
  - 行注释 `// ...`；
  - 块注释 `/* ... */`，支持嵌套；
  - 注释在 parser 中忽略，格式化器保留。
- 关键字：`let`、`fn`、`if`、`else`、`while`、`return`、`break`、`continue`、`true`、`false`、`nil`、`struct`、`import`、`as`。
- 位置：`Span.line`/`Span.column` 从 1 开始；列号按 UTF-16 code unit 计数（与 LSP 一致）。

## 2. 语法摘要

```text
program      := statement*
statement    := letStmt | fnStmt | structStmt | importStmt | returnStmt
              | breakStmt | continueStmt | exprStmt
letStmt      := "let" IDENT "=" expression
importStmt   := "import" STRING "as" IDENT
fnStmt       := "fn" IDENT "(" params? ")" expression
structStmt   := "struct" IDENT "{" field ("," field)* "}"
field        := IDENT ("=" expression)?
returnStmt   := "return" expression?
exprStmt     := expression  (语句结尾可为 ; / 换行 / } / EOF)

expression   := "if" expression expression ("else" expression)?
              | "while" expression expression
              | lambda
              | assignment
lambda       := "fn" "(" params? ")" expression
assignment   := equality ("=" assignment)?        // 右结合；目标为变量/索引/属性
equality     := comparison (("==" | "!=") comparison)*
comparison   := logical_or ((">" | ">=" | "<" | "<=") logical_or)*
logical_or   := logical_and ("||" logical_and)*
logical_and  := term ("&&" term)*
term         := factor (("+" | "-") factor)*
factor       := unary (("*" | "/" | "%") unary)*
unary        := ("-" | "!") unary | postfix
postfix      := primary ( "(" args? ")" | "[" expression "]" | ("." | ":") IDENT )*
primary      := NUMBER | STRING | BOOLEAN | "nil" | IDENT
              | "(" expression ")"
              | array | objectOrBlock
array        := "[" (expression ("," expression)*)? "]"
objectOrBlock:= "{}" | "{" STRING ":" expression ("," ...)* "}" | "{" statement* "}"
```

解析要点：

- 表达式可在运算符两侧、`=` 后、调用/数组/对象逗号两侧、`if`/`while` 条件前后、函数与 Lambda 的体前跨行。
- 命名函数调用（如 `f()`）也是 primary，可继续后缀链：`f().x`、`f()[0]`、`f()(1)`。
- 非表达式语句仍需 `;` 或换行终止；表达式语句结尾的 `;` 不影响其作为块结果。
- `{}` 为空对象。对象字面量的键必须是字符串字面量；其他 `{ ... }` 解析为块表达式。
- `.` 是规范的属性访问语法；`:` 作为兼容别名仍可解析，但格式化器只输出 `.`。
- 顶层 `fn` / `struct` 支持在定义前调用/构造（运行时提升）。
- `import "<path>" as <alias>` 导入模块并绑定为当前作用域的变量；模块语义见第 7 节。
- 结构体构造器是一等可调用值（如 `let make = Point; make(1, 2)`），缺失的默认字段在定义作用域中延迟求值；默认值递归构造超过 128 层时报运行时错误。

## 3. 值与类型

| 类型 | 运行时表示 | 说明 |
|------|------------|------|
| `int` | `Number::Int(i128)` | 整数 |
| `float` | `Number::Float(f64)` | 浮点数 |
| `boolean` | `Value::Boolean(bool)` | `true` / `false` |
| `string` | `String` | Unicode 字符串，按字符索引 |
| `array` | `Rc<RefCell<Vec<Value>>>` | 有序、可变、引用语义 |
| `object` | `Rc<RefCell<ObjectData>>` | 插入有序键值对，引用语义 |
| `struct` | `StructInstance { name, fields: Rc<RefCell<ObjectData>> }` | 用户定义实例，引用语义 |
| `function` | `Function::Builtin` / `Function::User` | 一等值，显示为 `<function>` |
| `nil` | `Value::Nil` | 空值 |

`type(value)` 对结构体实例返回结构体名，对函数返回 `"function"`。

## 4. 运算语义

- 算术 `+ - * / %`：
  - 同类型整数使用 checked 运算，溢出报运行时错误；
  - 整数与浮点混合时提升为浮点；
  - 除以零、取模零为运行时错误；浮点结果非有限（NaN/Inf）视为溢出错误；
  - 字符串支持 `+` 拼接与 `< <= > >=` 比较。
- 比较：`==` / `!=` 支持跨类型（如 `nil != 1`），数组/对象/结构体按内容比较并防止循环引用；数字 `1 == 1.0` 为真。
- 逻辑：`&&`、`||` 短路并返回布尔值。
- 真值：`false`、`0`、`0.0`、`""`、`nil`、空数组、空对象为假；其余（包括函数）为真。
- 数字与字符串/数组索引支持负索引（`-1` 表示倒数第一个）。
- `while` 是语句表达式，执行结束后返回 `nil`；块表达式返回最后一条表达式语句的值。

## 5. 函数、Lambda 与作用域

- `fn name(params) body` 定义命名函数；`fn(params) body` 是 Lambda 表达式。
- 函数与 Lambda 捕获定义时的词法环境（闭包），支持递归与高阶使用。
- 函数/ Lambda/内置函数均可作为值：`let f = fn(x) x + 1; f(1)`、`let p = print; p("hi")`。
- 参数个数不匹配、递归超过 `EvalContext::MAX_CALL_DEPTH`（128）报运行时错误。
- 赋值给未定义变量、函数名或结构体名报运行时错误；重复定义同名变量在静态诊断中报告 `MP003`，运行时也会报 `RedefinedVariable`。
- 顶层函数/结构体提升到根环境；块内声明按块作用域生效。

## 6. 结构体

```mp
struct Person {
    name,             // 必填
    age = 18          // 默认值在实例化时于定义作用域求值
}

let p = Person("Alice");
let q = Person("Bob", 30);
```

- 构造参数按字段顺序绑定，可少于总字段数（使用默认值），不能多于总字段数。
- 缺少无默认值的字段：运行时错误；静态诊断 `MP014`（ERROR）。
- 默认值表达式每次实例化重新求值，不共享可变默认值。
- 字段赋值只能修改已存在字段；访问不存在的属性报运行时错误。

## 7. 模块与导入

```mp
// main.mp
import "lib/math.mp" as math

math.add(1, 2)
```

- 语法固定为 `import "<path>" as <alias>`；`alias` 在当前位置声明为变量（对象），遵循普通变量作用域与重复定义规则（静态诊断 `MP003`）。
- 相对路径以当前文件所在目录解析（CLI 运行脚本时为脚本目录，模块内导入为该模块所在目录）；绝对路径直接使用，路径必须指向已存在的文件。
- 模块在全新的根环境中执行，拥有独立的顶层 `fn`/`struct` 提升与全局状态，不继承导入方的局部变量；模块作为独立程序执行，顶层 `return`/`break`/`continue` 始终按非法控制流报错，不受导入方所在函数或循环影响。
- 模块完成后，其顶层非内置绑定（变量、函数、结构体构造器）以插入有序对象的形式导出；导入方通过 `alias.name` 访问。顶层值在模块结束时快照，但对象、数组、函数闭包等仍共享引用。
- 模块按规范化（canonical）路径缓存：重复导入同一路径返回同一个模块对象，模块只执行一次；REPL 会话跨行共享缓存与当前目录模块基目录，`clear` 同时清空环境与模块缓存。
- 支持循环导入：加载中的模块先获得共享的空占位对象，模块完成后原地填充导出字段；循环引用中延迟调用的函数可以看到填充后的字段。
- 模块读取/词法/语法/运行时错误包装为运行时错误并包含模块路径；加载失败的模块不会留在缓存中。

## 8. 内置函数

`print(...values)`、`input()`、`len(x)`、`type(x)`、`str(x)`、`int(x)`、`float(x)`、`random([max])` / `random(min, max)`、`push(array, item)`、`pop(array)`、`time()`、`slice(value, start[, end])`、`split(string, separator)`、`join(array, separator)`、`keys(collection)`、`abs(x)`、`floor(x)`、`ceil(x)`、`sqrt(x)`、`min(a, b)`、`max(a, b)`、`args()`、`trim(string)`、`upper(string)`、`lower(string)`、`replace(string, old, new)`、`contains(collection, value)`、`reverse(string_or_array)`、`map(array, function)`、`filter(array, function)`、`reduce(array, function, initial)`、`sort(array)`。

- `args()` 返回命令行传递给脚本的参数数组（字符串）；`mp script.mp a b` 时结果为 `["a", "b"]`，REPL 中为空数组。

- 内置函数在运行时同样校验参数个数，不允许忽略多余参数。
- `slice` 支持字符串（按字符）与数组，负索引从末尾计数并截断到边界；`keys` 保持对象/结构体字段插入顺序。
- `sort` 返回排序后的新数组，不接受原地修改；支持全为数字或全为字符串的数组，混合或其他元素类型报类型错误。
- `map`/`filter` 对数组元素调用单参数回调函数（`filter` 按真值保留元素），`reduce` 以 `fn(accumulator, item)` 从左到右归约数组并返回最终累积值；回调可以是函数名或 Lambda，参数个数错误按普通函数调用报错。
- `trim`/`upper`/`lower` 逐字符处理字符串；`replace` 要求搜索串非空并替换全部匹配；`contains` 检查字符串子串或数组元素（使用值相等）；`reverse` 反转字符串字符顺序或生成逆序数组。

- `len` 支持字符串（字符数）、数组、对象、结构体。
- `random` 校验范围与正数/有限性。
- 内置函数元数据（参数范围、返回类型、文档）由 LSP crate 的 `shared::BUILTINS` 统一提供，核心函数注册表与之一致。

## 9. 错误

- 词法错误：未知字符、非法数字、非法转义、未闭合字符串/注释。
- 语法错误：解析器容错继续并收集多个 `ParserError`。
- 运行时错误：未定义变量、重定义、类型不匹配、越界、除零、参数数量、缺少必填字段、递归过深、非法赋值目标、控制流越界（顶层 `return`、循环外 `break/continue`）。
- 普通运行时错误优先定位到出错表达式（变量、属性、调用表达式等），无表达式位置时回退到语句位置，显示为 `Error at line:column: ...`；`Return`/`Break`/`Continue` 作为内部控制流不附加 span。
- 函数调用错误附加 `WithCallStack` 调用帧（外层到内层），帧记录函数/结构体名与调用点 span；CLI 与错误 `Display` 展示 `in <function> at line:column`。
- CLI 运行/REPL 错误额外输出 `error: ...`、`--> 文件:行:列`、对应源码行与 `^` 列指示符；有调用栈时追加 `in <function> (called at 文件:行:列)` 行。
