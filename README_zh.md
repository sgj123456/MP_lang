# MP 编程语言

[English Version](./readme.md)

## 简介

MP 是一种简单易学的动态类型编程语言。它语法简洁、语义清晰，并提供完整的 IDE 支持（通过 LSP）。

## 特性

- **动态类型**：无需声明变量类型
- **内置类型**：数字（整数/浮点）、字符串、布尔值、数组、对象、函数、Nil
- **控制流**：if/else 条件语句、while 循环、break/continue
- **函数**：支持用户自定义函数、词法闭包与一等函数
- **Lambda**：匿名函数 `fn(params) expression`
- **代码块**：块中最后一个表达式即为块的结果
- **结构体**：支持默认值与必填字段的用户自定义复合类型
- **声明提升**：顶层函数与结构体可在定义前使用
- **模块**：`import "path" as alias` 按相对脚本/模块目录加载文件，带路径缓存与循环导入支持
- **REPL**：交互式编程环境
- **格式化工具**：内置代码格式化器
- **LSP 支持**：完整的语言服务器协议实现，支持 IDE 集成

## 语法

### 关键字

| 关键字 | 说明 |
|--------|------|
| `if`   | 条件语句 |
| `else` | 备选分支 |
| `while`| 循环语句 |
| `let`  | 变量声明 |
| `fn`   | 函数定义 |
| `struct`| 结构体定义 |
| `import`| 导入模块文件 |
| `as` | 模块别名 |
| `break` | 提前退出循环 |
| `continue` | 跳到下一次循环 |
| `return` | 函数返回值 |

### 数据类型

| 类型 | 说明 | 示例 |
|------|------|------|
| Number | 整数或浮点数 | `42`, `3.14` |
| String | 文本序列 | `"hello"` |
| Boolean | 布尔值 | `true`, `false` |
| Array | 有序集合 | `[1, 2, 3]` |
| Object | 键值对 | `{"key": "value"}` |
| Function | 可调用函数 | `fn add(a, b) { ... }`, `fn(x) x + 1` |
| Struct | 用户定义类型 | `struct Person { name, age }` |
| Nil | 空值 | `nil` |

### 运算符

| 运算符 | 说明 |
|--------|------|
| `+` | 加法 / 字符串连接 |
| `-` | 减法 |
| `*` | 乘法 |
| `/` | 除法 |
| `==` | 等于 |
| `!=` | 不等于 |
| `>` | 大于 |
| `<` | 小于 |
| `>=` | 大于等于 |
| `<=` | 小于等于 |

### 内置函数

| 函数 | 说明 |
|------|------|
| `print(expr)` | 在控制台打印值 |
| `input()` | 从控制台读取字符串 |
| `int(value)` | 转换为整数 |
| `float(value)` | 转换为浮点数 |
| `str(value)` | 转换为字符串 |
| `len(collection)` | 获取字符串/数组/对象的长度 |
| `type(expr)` | 获取表达式的类型 |
| `random([min, max])` | 生成随机数 |
| `push(array, item)` | 向数组添加元素 |
| `pop(array)` | 移除数组最后一个元素 |
| `time()` | 获取当前时间戳 |
| `slice(x, start[, end])` | 截取字符串或数组（支持负索引） |
| `split(str, sep)` | 按分隔符拆分字符串 |
| `join(array, sep)` | 拼接数组元素为字符串 |
| `keys(collection)` | 获取对象/结构体字段名数组 |
| `abs(x)` / `floor(x)` / `ceil(x)` / `sqrt(x)` | 数学函数 |
| `min(a, b)` / `max(a, b)` | 两数最小值/最大值 |
| `args()` | 获取脚本命令行参数数组 |
| `trim(s)` / `upper(s)` / `lower(s)` | 去除首尾空白 / 大小写转换 |
| `replace(s, old, new)` | 替换字符串中所有匹配 |
| `contains(collection, value)` | 检查子串或数组元素是否存在 |
| `reverse(x)` | 反转字符串或数组 |
| `map(array, fn)` / `filter(array, fn)` | 映射或筛选数组元素 |
| `reduce(array, fn, initial)` | 用 `fn(accumulator, item)` 归约数组 |
| `sort(array)` | 返回数字或字符串数组的排序副本 |

### 属性访问

使用 `object.property` 读取或写入对象和结构体属性。`:` 写法仍被解析器接受（兼容别名），
但格式化器统一输出 `.`。

### 语义说明

- **数字**：整数（`i128`）与浮点数（`f64`）。混合运算时提升为浮点数；整数除法与取模
  向零截断；除零、取模零和整数溢出均为运行时错误。
- **真值**：`false`、`0`、`0.0`、`""`、`nil`、空数组和空对象为假；其余（包括函数）
  为真。`&&`/`||` 短路求值并返回布尔值。
- **块结果**：块中最后一个表达式语句即为块的结果，与结尾是否有分号无关。`while`
  是语句，始终返回 `nil`。
- **对象与块**：`{}` 是空对象；`{ "key": value, ... }`（键必须是字符串字面量）是对象；
  其他 `{ ... }` 均为块表达式。
- **结构体**：没有默认值的字段为必填字段，构造时缺少必填字段会报错；默认值表达式在每次
  实例化时于定义作用域中求值。静态分析将缺少必填字段报告为错误（`MP014`）。
- **一等函数**：函数和 Lambda 都是值（`type(f)` 为 `"function"`），可存入变量、作为参数
  传递并通过表达式调用；`print` 等内置函数同样是值。
- **作用域与提升**：函数捕获定义时的词法环境。顶层 `fn`/`struct` 声明会被提升，可在定义
  之前调用。
- **引用语义**：数组、对象和结构体实例赋值时共享引用；相等比较与打印对循环引用安全。
- **换行**：表达式可在运算符两侧、`=` 之后、函数调用/数组/对象的逗号两侧以及 `if`/`while`
  条件前后跨行。块内语句以换行或分号分隔。
- **错误**：运行时错误附带源码位置（`Error at 行:列`）。
- **格式化器**：保留注释与空行，并将属性访问规范为 `.`。

### 函数作为值

```
fn apply(f, x) {
    return f(x);
}

let double = fn(x) x * 2;
print(apply(double, 21));  // 42
```


## 使用方法

### 运行 MP 程序

```bash
# 运行文件
mp filename.mp

# 启动 REPL
mp
```

### REPL 命令

| 命令 | 说明 |
|------|------|
| `exit` | 退出 REPL |
| `help` | 显示可用命令 |
| `clear` | 清除环境与模块缓存 |

## 示例

### Hello World
```
print("你好，世界！");
```

### 变量
```
let name = "张三";
let age = 25;
let score = 98.5;
```

### 函数
```
fn add(a, b) {
    return a + b;
}

let result = add(1, 2);
```

### 条件语句
```
if (age >= 18) {
    print("成年人");
} else {
    print("未成年人");
}
```

### 循环
```
let i = 0;
while (i < 5) {
    print(i);
    i = i + 1;
}
```

### Break 和 Continue
```
let j = 0;
while (j < 10) {
    j = j + 1;
    if (j == 3) {
        continue;
    }
    if (j == 7) {
        break;
    }
    print(j);
}
```

### 数组
```
let arr = [1, 2, 3, 4, 5];
print(len(arr));
push(arr, 6);
let last = pop(arr);
```

### 对象
```
let person = {
    "name": "李四",
    "age": 30
};
print(person["name"]);   // 或 person.name
```

### 模块

使用 `import "path" as alias` 导入相对当前脚本目录的 MP 文件：

```mp
import "lib_math.mp" as math

let p = math.Point(3, 4)
print(math.add(p.x, p.y))
```

模块导出其顶层非内置绑定（`let`、`fn`、`struct`），按规范化路径缓存；循环导入共享占位对象。

### 结构体
```
struct Point {
    x,
    y
}

let p = Point(10, 20);
print(p.x);
```

### 类型检查
```
let num = 42;
print(type(num));  // int

let text = "hello";
print(type(text));  // string
```

### 类型转换
```
let strNum = "123";
let num = int(strNum);

let floatNum = float("3.14");
let strVal = str(42);
```

### 随机数
```
let dice = random(1, 7);
let randomFloat = random(10.0);
```

### 注释

```
// 单行注释

/*
多行
注释
*/
```

格式化器会保留注释与空行。

## 项目结构

```
mp_lang/
├── crates/
│   ├── mp-lang/            # 核心语言库（词法、语法、运行时）
│   │   ├── src/
│   │   └── tests/
│   ├── mp-lang-formatter/  # 独立格式化器 crate
│   │   ├── src/
│   │   └── tests/
│   ├── mp-lang-lsp/        # 独立 LSP 服务器 crate
│   │   ├── src/
│   │   └── tests/
│   └── mp-cli/             # 命令行与 REPL（mp 二进制）
├── [examples](./examples)  # 示例程序
└── vscode-extension/   # VS Code 插件
```

## 构建

```bash
# 构建项目
cargo build --release

# 运行测试
cargo test
```

## IDE 支持

workspace 将外围工具与核心语言库解耦：`mp-lang-formatter` 负责格式化，`mp-lang-lsp` 实现 LSP 服务器，`mp-cli` 提供 `mp` 二进制与 REPL。构建这些工具：

```bash
cargo build -p mp-lang-formatter -p mp-lang-lsp -p mp-cli
```

MP 实现了完整的 LSP，支持以下功能：

- **自动补全**：智能代码提示，支持对象/结构体字段补全、`alias.` 模块导出补全与参数提示
- **悬停提示**：鼠标悬停显示类型信息、内置函数文档与模块导入/成员来源
- **跳转到定义 / 查找引用**：在当前文件或已打开文档间导航定义与引用，支持 `import "path"` 模块文件与跨导入方的模块成员
- **重命名**：作用域感知的符号重命名，支持跨文档工作区符号
- **文档高亮**：高亮当前文档内的局部绑定与模块成员访问
- **文档链接**：为可解析的 `import` 路径生成可点击链接，直接打开模块文件
- **代码折叠**：折叠多行花括号块与函数体
- **签名帮助**：函数、结构体构造器、内置函数与模块限定调用（`alias.func(`）的参数提示
- **代码操作**：未使用变量自动加 `_` 前缀、删除未使用导入、删除块尾不可达代码、模块导出成员拼写修正、创建缺失导入模块文件的快速修复
- **诊断信息**：实时静态分析（MP001–MP018），包含无法解析的导入、未知模块导出、不可达代码与未使用变量；监听的模块文件变化会重新校验打开文档
- **内联提示**：显示变量内联类型
- **工作区符号**：跨打开文件与工作区 `.mp` 文件搜索
- **代码格式化**：支持整篇文档与选中范围的自动代码风格调整
- **增量同步**：基于范围的文档增量更新

建议安装 `vscode-extension/` 目录下的 VS Code 插件以获得最佳开发体验。
