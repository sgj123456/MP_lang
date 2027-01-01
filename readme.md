# MP Programming Language

[中文版](./README_zh.md)

## Overview

MP is a simple, dynamically-typed programming language designed for ease of learning and use. It features clean syntax,
straightforward semantics, and includes IDE support via LSP.

## Features

- **Dynamic Typing**: No type declarations required
- **Built-in Types**: Numbers (Int/Float), Strings, Booleans, Arrays, Objects, Functions, Nil
- **Control Flow**: If/else conditionals, while loops, break/continue
- **Functions**: User-defined functions, lexical closures and first-class functions
- **Lambdas**: Anonymous functions with `fn(params) expression` syntax
- **Block Expressions**: Code blocks whose last expression is the result
- **Structs**: User-defined compound types with defaults and required fields
- **Hoisting**: Top-level functions and structs are visible before their definition
- **Modules**: `import "path" as alias` loads files relative to the script with caching and cycle-safe exports
- **REPL**: Interactive programming environment
- **Formatter**: Built-in code formatter
- **LSP Support**: Full Language Server Protocol implementation for IDE integration

## Syntax

### Keywords

| Keyword    | Description                |
|------------|----------------------------|
| `if`       | Conditional statement      |
| `else`     | Alternative branch         |
| `while`    | Loop statement             |
| `let`      | Variable declaration       |
| `fn`       | Function definition        |
| `struct`   | Structure definition       |
| `import`   | Import a module file       |
| `as`       | Import alias               |
| `break`    | Exit loop early            |
| `continue` | Skip to next iteration     |
| `return`   | Return value from function |

### Data Types

| Type     | Description               | Example                       |
|----------|---------------------------|-------------------------------|
| Number   | Integer or floating-point | `42`, `3.14`                  |
| String   | Text sequence             | `"hello"`                     |
| Boolean  | True or false             | `true`, `false`               |
| Array    | Ordered collection        | `[1, 2, 3]`                   |
| Object   | Key-value pairs           | `{"key": "value"}`            |
| Function | Callable function         | `fn add(a, b) { ... }`, `fn(x) x + 1` |
| Struct   | User-defined type         | `struct Person { name, age }` |
| Nil      | Empty value               | `nil`                         |

### Operators

| Operator | Description                     |
|----------|---------------------------------|
| `+`      | Addition / String concatenation |
| `-`      | Subtraction                     |
| `*`      | Multiplication                  |
| `/`      | Division                        |
| `==`     | Equal                           |
| `!=`     | Not equal                       |
| `>`      | Greater than                    |
| `<`      | Less than                       |
| `>=`     | Greater than or equal           |
| `<=`     | Less than or equal              |

### Built-in Functions

| Function             | Description                       |
|----------------------|-----------------------------------|
| `print(expr)`        | Print value to console            |
| `input()`            | Read string from console          |
| `int(value)`         | Convert to integer                |
| `float(value)`       | Convert to float                  |
| `str(value)`         | Convert to string                 |
| `len(collection)`    | Get length of string/array/object |
| `type(expr)`         | Get type of expression            |
| `random([min, max])` | Generate random number            |
| `push(array, item)`  | Add item to array                 |
| `pop(array)`         | Remove last item from array       |
| `time()`             | Get current timestamp             |
| `slice(x, start[, end])` | Slice string or array (negative indices allowed) |
| `split(str, sep)`    | Split string into array           |
| `join(array, sep)`   | Join array elements into string   |
| `keys(collection)`   | Field names of object/struct      |
| `abs(x)` / `floor(x)` / `ceil(x)` / `sqrt(x)` | Math helpers        |
| `min(a, b)` / `max(a, b)` | Smaller/larger of two numbers |
| `args()`             | Script command-line arguments as string array |
| `trim(s)` / `upper(s)` / `lower(s)` | String whitespace/case helpers |
| `replace(s, old, new)` | Replace all occurrences in a string |
| `contains(collection, value)` | Check substring or array element |
| `reverse(x)`         | Reverse a string or array |
| `map(array, fn)` / `filter(array, fn)` | Transform or filter array elements |
| `reduce(array, fn, initial)` | Fold array with `fn(accumulator, item)` |
| `sort(array)`        | Sorted copy of a number or string array |

## Usage

### Running MP Programs

```bash
# Run a file
mp filename.mp

# Start REPL
mp
```

### REPL Commands

| Command | Description             |
|---------|-------------------------|
| `exit`  | Exit the REPL           |
| `help`  | Show available commands |
| `clear` | Clear the environment   |

## Examples

### Hello World

```
print("Hello, World!");
```

### Variables

```
let name = "Alice";
let age = 25;
let score = 98.5;
```

### Functions

```
fn add(a, b) {
    return a + b;
}

let result = add(1, 2);
```

### Conditionals

```
if (age >= 18) {
    print("Adult");
} else {
    print("Minor");
}
```

### Loops

```
let i = 0;
while (i < 5) {
    print(i);
    i = i + 1;
}
```

### Break and Continue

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

### Arrays

```
let arr = [1, 2, 3, 4, 5];
print(len(arr));
push(arr, 6);
let last = pop(arr);
```

### Objects

```
let person = {
    "name": "Bob",
    "age": 30
};
print(person["name"]);   // or person.name
```

### Modules

Use `import "path" as alias` to load another MP file relative to the current script directory:

```mp
import "lib_math.mp" as math

let p = math.Point(3, 4)
print(math.add(p.x, p.y))
```

Exports are the module's top-level non-builtin bindings (`let`, `fn`, `struct`). Modules are cached per canonical path and circular imports share placeholder objects.

### Structs

```
struct Point {
    x,
    y
}

let p = Point(10, 20);
print(p.x);
```

### Type Checking

```
let num = 42;
print(type(num));  // int

let text = "hello";
print(type(text));  // string
```

### Type Conversion

```
let strNum = "123";
let num = int(strNum);

let floatNum = float("3.14");
let strVal = str(42);
```

### Random Numbers

```
let dice = random(1, 7);
let randomFloat = random(10.0);
```

### Comments

```
// Single-line comment

/*
Multi-line
comment
*/
```

The formatter preserves comments and blank lines.

## Project Structure

```
mp_lang/
├── crates/
│   ├── mp-lang/            # Core language library (lexer, parser, runtime)
│   │   ├── src/
│   │   └── tests/
│   ├── mp-lang-formatter/  # Standalone formatter crate
│   │   ├── src/
│   │   └── tests/
│   ├── mp-lang-lsp/        # Standalone LSP server crate
│   │   ├── src/
│   │   └── tests/
│   └── mp-cli/             # CLI and REPL (mp binary)
├── [examples](./examples)  # Sample MP programs
└── vscode-extension/   # VS Code plugin
```

## Building

```bash
# Build the project
cargo build --release

# Run tests
cargo test
```

## IDE Support

The workspace separates peripheral tools from the core language library:
`mp-lang-formatter` formats MP source, `mp-lang-lsp` implements the LSP server,
and `mp-cli` provides the `mp` binary and REPL. Build the tools with:

```bash
cargo build -p mp-lang-formatter -p mp-lang-lsp -p mp-cli
```

MP includes full LSP implementation with:

- **Autocompletion**: Intelligent code suggestions, including object/struct field completion, module export completion after `alias.`, and argument hints
- **Hover**: Display type information, builtin documentation, and module import/member origins on hover
- **Go to Definition / Find References**: Navigate definitions and usages locally or across open documents, including `import "path"` targets and module members across importers
- **Rename**: Scope-aware symbol rename with cross-document workspace support
- **Document Highlights**: Highlight local bindings and module member accesses in the current document
- **Document Links**: Clickable links on resolvable `import` paths opening module files
- **Code Folding**: Fold multi-line brace blocks and functions
- **Signature Help**: Parameter hints for functions, struct constructors, builtins and qualified module calls (`alias.func(`)
- **Code Actions**: Quick fixes for unused variables (`_` prefix), unused imports, unreachable block statements, misspelled module export members, and creating missing imported module files
- **Diagnostics**: Real-time static analysis (MP001–MP018), including unresolved imports, unknown module exports, unreachable code and unused variables; watched module changes revalidate open files
- **Inlay Hints**: Show variable types inline
- **Workspace Symbols**: Search across open files
- **Code Formatting**: Automatic code styling for whole documents and selected ranges
- **Incremental Sync**: Efficient range-based document updates

Install the VS Code extension from `vscode-extension/` for the best development experience.
