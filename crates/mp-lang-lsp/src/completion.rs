use std::collections::{HashMap, HashSet};

use tower_lsp_server::ls_types::*;

use crate::shared::{
    BUILTINS, builtin, infer_type_with_vars, parse_document, resolve_import_path,
    utf16_column_to_char_index,
};
use mp_lang::lexer::TokenKind;
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};

#[derive(Debug)]
pub struct MpCompleter {
    keywords: Vec<&'static str>,
}

impl Default for MpCompleter {
    fn default() -> Self {
        Self::new()
    }
}

impl MpCompleter {
    pub fn new() -> Self {
        Self {
            keywords: vec![
                "let", "fn", "if", "else", "while", "return", "break", "continue", "true", "false",
                "nil", "struct", "import", "as",
            ],
        }
    }

    pub fn complete(&self, content: &str, position: Position) -> Vec<CompletionItem> {
        self.complete_with_uri(content, position, None)
    }

    /// Like `complete`, but resolves module aliases from `import "path" as alias`
    /// against the importing document's `file://` URI to suggest exported names.
    pub fn complete_with_uri(
        &self,
        content: &str,
        position: Position,
        uri: Option<&str>,
    ) -> Vec<CompletionItem> {
        let mut items = Vec::new();
        let lines: Vec<&str> = content.lines().collect();

        if content.is_empty() {
            items.extend(self.get_keyword_completions());
            items.extend(self.get_builtin_function_completions());
            return items;
        }

        if position.line as usize >= lines.len() {
            return items;
        }

        let current_line = lines[position.line as usize];
        let char_index = utf16_column_to_char_index(current_line, position.character);

        if char_index == 0 || current_line.is_empty() {
            items.extend(self.get_keyword_completions());
            items.extend(self.get_builtin_function_completions());
            items.extend(self.get_variable_completions(content, position));
            return items;
        }

        // Work with character indices; slicing UTF-8 strings by byte offsets
        // panics on non-ASCII source such as Chinese identifiers/comments.
        let before_cursor: String = current_line.chars().take(char_index).collect();

        let trimmed = before_cursor.trim_end();
        if trimmed.ends_with('.') || trimmed.ends_with(':') {
            let receiver: String = trimmed[..trimmed.len() - 1]
                .chars()
                .rev()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            if !receiver.is_empty() {
                let fields = self.get_property_completions(content, position, &receiver, uri);
                if !fields.is_empty() {
                    return fields;
                }
            }
        }

        let document = parse_document(content);
        if let Some(func_name) = self.find_enclosing_call(&document.tokens, position) {
            items.extend(self.get_function_argument_completions(&func_name));
        }

        let word_start = before_cursor
            .char_indices()
            .rev()
            .find(|(_, c)| !c.is_alphanumeric() && *c != '_' && *c != ':' && *c != '.')
            .map(|(i, c)| i + c.len_utf8())
            .unwrap_or(0);

        let current_word = &before_cursor[word_start..];

        if current_word.is_empty() || current_word.ends_with(':') || current_word.ends_with('.') {
            items.extend(self.get_keyword_completions());
            items.extend(self.get_builtin_function_completions());
            items.extend(self.get_variable_completions(content, position));
        } else {
            let current_word_lower = current_word.to_lowercase();

            for keyword in &self.keywords {
                if keyword.to_lowercase().starts_with(&current_word_lower) {
                    items.push(CompletionItem {
                        label: keyword.to_string(),
                        kind: Some(CompletionItemKind::KEYWORD),
                        detail: Some("Keyword".to_string()),
                        ..Default::default()
                    });
                }
            }

            for spec in BUILTINS {
                if spec.name.starts_with(&current_word_lower)
                    || spec.name.to_lowercase().starts_with(&current_word_lower)
                {
                    items.push(CompletionItem {
                        label: spec.name.to_string(),
                        kind: Some(CompletionItemKind::FUNCTION),
                        detail: Some("Built-in function".to_string()),
                        documentation: Some(Documentation::String(spec.doc.to_string())),
                        ..Default::default()
                    });
                }
            }
            for item in self.get_variable_completions(content, position) {
                if item.label.to_lowercase().starts_with(&current_word_lower) {
                    items.push(item);
                }
            }
        }

        items
    }

    /// Find the builtin/user function whose argument list the cursor is in.
    fn find_enclosing_call(
        &self,
        tokens: &[mp_lang::lexer::Token],
        position: Position,
    ) -> Option<String> {
        let target_line = position.line as usize + 1;
        let target_col = position.character as usize + 1;

        let before: Vec<&mp_lang::lexer::Token> = tokens
            .iter()
            .filter(|t| {
                t.span.line < target_line
                    || (t.span.line == target_line && t.span.column < target_col)
            })
            .collect();

        let mut depth: usize = 0;
        let mut idx = before.len();
        while idx > 0 {
            idx -= 1;
            match &before[idx].kind {
                TokenKind::RightParen => depth += 1,
                TokenKind::LeftParen => {
                    if depth == 0 {
                        if idx > 0
                            && let TokenKind::Identifier(name) = &before[idx - 1].kind
                        {
                            return Some(name.clone());
                        }
                        return None;
                    }
                    depth -= 1;
                }
                TokenKind::Semicolon | TokenKind::Newline if depth == 0 => return None,
                _ => {}
            }
        }
        None
    }

    fn get_keyword_completions(&self) -> Vec<CompletionItem> {
        self.keywords
            .iter()
            .map(|kw| {
                let detail = match *kw {
                    "let" => "Variable declaration",
                    "fn" => "Function definition",
                    "if" => "Conditional statement",
                    "else" => "Else branch",
                    "while" => "Loop statement",
                    "return" => "Return from function",
                    "break" => "Break from loop",
                    "continue" => "Continue to next iteration",
                    "true" => "Boolean true",
                    "false" => "Boolean false",
                    "nil" => "Nil value",
                    "struct" => "Struct definition",
                    "import" => "Import module",
                    "as" => "Import alias",
                    _ => "Keyword",
                };
                CompletionItem {
                    label: kw.to_string(),
                    kind: Some(CompletionItemKind::KEYWORD),
                    detail: Some(detail.to_string()),
                    ..Default::default()
                }
            })
            .collect()
    }

    fn get_builtin_function_completions(&self) -> Vec<CompletionItem> {
        BUILTINS
            .iter()
            .map(|spec| CompletionItem {
                label: spec.name.to_string(),
                kind: Some(CompletionItemKind::FUNCTION),
                detail: Some("Built-in function".to_string()),
                documentation: Some(Documentation::String(spec.doc.to_string())),
                ..Default::default()
            })
            .collect()
    }

    fn get_variable_completions(&self, content: &str, position: Position) -> Vec<CompletionItem> {
        let document = parse_document(content);
        if !document.lexer_errors.is_empty() {
            return Vec::new();
        }
        let mut variables: HashMap<String, String> = HashMap::new();
        collect_variables(&document.ast, position, &mut variables);

        let mut names: Vec<String> = variables.keys().cloned().collect();
        names.sort();
        names
            .into_iter()
            .map(|var| {
                let var_type = variables[&var].clone();
                let kind = if var_type.starts_with("fn(") {
                    Some(CompletionItemKind::FUNCTION)
                } else if var_type.starts_with("struct {") {
                    Some(CompletionItemKind::CLASS)
                } else {
                    Some(CompletionItemKind::VARIABLE)
                };
                CompletionItem {
                    label: var,
                    kind,
                    detail: Some(var_type),
                    ..Default::default()
                }
            })
            .collect()
    }

    fn get_property_completions(
        &self,
        content: &str,
        position: Position,
        receiver: &str,
        uri: Option<&str>,
    ) -> Vec<CompletionItem> {
        let document = parse_document(content);
        if !document.lexer_errors.is_empty() {
            return Vec::new();
        }
        let mut structs: HashMap<String, Vec<String>> = HashMap::new();
        collect_struct_fields(&document.ast, &mut structs);
        let mut bindings: HashMap<String, Vec<String>> = HashMap::new();
        collect_binding_fields(&document.ast, position, &structs, &mut bindings);
        if let Some(fields) = bindings.get(receiver) {
            return fields
                .iter()
                .map(|field| CompletionItem {
                    label: field.clone(),
                    kind: Some(CompletionItemKind::FIELD),
                    detail: Some("field".to_string()),
                    ..Default::default()
                })
                .collect();
        }
        let Some(import_path) = find_import_path_for_alias(&document.ast, receiver) else {
            return Vec::new();
        };
        let Some(uri) = uri else {
            return Vec::new();
        };
        let Some(resolved) = resolve_import_path(&import_path, uri) else {
            return Vec::new();
        };
        let Ok(source) = std::fs::read_to_string(resolved) else {
            return Vec::new();
        };
        let module_document = parse_document(&source);
        module_export_completions(&module_document.ast)
    }

    fn get_function_argument_completions(&self, func_name: &str) -> Vec<CompletionItem> {
        let (label, detail) = match func_name {
            "print" => ("values", "Any values to print"),
            "len" => ("collection", "String, array, object or struct"),
            "type" => ("value", "Any value"),
            "str" | "int" | "float" => ("value", "Value to convert"),
            "push" => ("array, item", "Array and the item to append"),
            "pop" => ("array", "Array to pop from"),
            "random" => ("min, max", "Optional bounds"),
            "slice" => ("value, start[, end]", "String or array and slice bounds"),
            "split" => ("string, separator", "String and non-empty separator"),
            "join" => ("array, separator", "Array and separator string"),
            "keys" => ("collection", "Object or struct"),
            "abs" | "floor" | "ceil" | "sqrt" => ("number", "Numeric input"),
            "min" | "max" => ("a, b", "Two numbers"),
            "trim" | "upper" | "lower" => ("string", "Input string"),
            "replace" => (
                "string, old, new",
                "String and non-empty search/replacement",
            ),
            "contains" => (
                "collection, value",
                "String and substring or array and item",
            ),
            "reverse" => ("value", "String or array"),
            "map" | "filter" => ("array, function", "Array and callback function"),
            "reduce" => (
                "array, function, initial",
                "Array, callback and initial accumulator",
            ),
            _ => return Vec::new(),
        };
        let doc = builtin(func_name).map(|s| s.doc.to_string());
        vec![CompletionItem {
            label: label.to_string(),
            kind: Some(CompletionItemKind::VARIABLE),
            detail: Some(detail.to_string()),
            documentation: doc.map(Documentation::String),
            ..Default::default()
        }]
    }
}

fn defined_before(span: mp_lang::lexer::Span, position: Position) -> bool {
    let def_line = span.line;
    let cursor_line = position.line as usize + 1;
    if def_line != cursor_line {
        return def_line < cursor_line;
    }
    span.column.saturating_sub(1) <= position.character as usize
}

fn collect_variables(ast: &[Stmt], position: Position, variables: &mut HashMap<String, String>) {
    for stmt in ast {
        match &stmt.kind {
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                if !defined_before(*name_span, position) {
                    continue;
                }
                let var_type = infer_type_with_vars(value, &|n| variables.get(n).cloned());
                variables.insert(name.clone(), var_type);
                collect_expr_variables(value, position, variables);
            }
            StmtKind::Function {
                name,
                name_span,
                params,
                body,
            } => {
                if defined_before(*name_span, position) {
                    variables.insert(name.clone(), format!("fn({})", params.join(", ")));
                }
                collect_expr_variables(body, position, variables);
            }
            StmtKind::Import {
                alias, alias_span, ..
            } => {
                if defined_before(*alias_span, position) {
                    variables.insert(alias.clone(), "object".to_string());
                }
            }
            StmtKind::Struct {
                name,
                name_span,
                fields,
            } => {
                if defined_before(*name_span, position) {
                    let fields_str: Vec<String> = fields.iter().map(|(f, _)| f.clone()).collect();
                    variables.insert(
                        name.clone(),
                        format!("struct {{ {} }}", fields_str.join(", ")),
                    );
                }
                for (_, default) in fields {
                    if let Some(expr) = default {
                        collect_expr_variables(expr, position, variables);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) => {
                collect_expr_variables(expr, position, variables);
            }
            StmtKind::Return(Some(expr)) => collect_expr_variables(expr, position, variables),
            StmtKind::Break | StmtKind::Continue | StmtKind::Return(None) => {}
        }
    }
}

fn collect_expr_variables(
    expr: &Expr,
    position: Position,
    variables: &mut HashMap<String, String>,
) {
    match &expr.kind {
        ExprKind::Block(stmts) => collect_variables(stmts, position, variables),
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr_variables(condition, position, variables);
            collect_expr_variables(then_branch, position, variables);
            if let Some(else_b) = else_branch {
                collect_expr_variables(else_b, position, variables);
            }
        }
        ExprKind::While { condition, body } => {
            collect_expr_variables(condition, position, variables);
            collect_expr_variables(body, position, variables);
        }
        ExprKind::Lambda { params, body } => {
            for param in params {
                variables.insert(param.clone(), "unknown".to_string());
            }
            collect_expr_variables(body, position, variables);
        }
        _ => {
            for child in expr.children() {
                collect_expr_variables(child, position, variables);
            }
        }
    }
}

fn is_identifier_text(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_alphabetic() || first == '_') && chars.all(|c| c.is_alphanumeric() || c == '_')
}

fn collect_struct_fields(stmts: &[Stmt], structs: &mut HashMap<String, Vec<String>>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Struct { name, fields, .. } => {
                let names = fields.iter().map(|(field, _)| field.clone()).collect();
                structs.entry(name.clone()).or_insert(names);
                for (_, default) in fields {
                    if let Some(expr) = default {
                        collect_struct_fields_expr(expr, structs);
                    }
                }
            }
            StmtKind::Function { body, .. } => collect_struct_fields_expr(body, structs),
            StmtKind::Let { value, .. } => collect_struct_fields_expr(value, structs),
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                collect_struct_fields_expr(expr, structs);
            }
            StmtKind::Import { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return(None) => {}
        }
    }
}

fn collect_struct_fields_expr(expr: &Expr, structs: &mut HashMap<String, Vec<String>>) {
    match &expr.kind {
        ExprKind::Block(stmts) => collect_struct_fields(stmts, structs),
        _ => {
            for child in expr.children() {
                collect_struct_fields_expr(child, structs);
            }
        }
    }
}

fn infer_field_names(
    value: &Expr,
    structs: &HashMap<String, Vec<String>>,
    bindings: &HashMap<String, Vec<String>>,
) -> Option<Vec<String>> {
    match &value.kind {
        ExprKind::Parenthesized(inner) => infer_field_names(inner, structs, bindings),
        ExprKind::Object(properties) => {
            let fields: Vec<String> = properties
                .iter()
                .map(|(key, _)| key.clone())
                .filter(|key| is_identifier_text(key))
                .collect();
            if fields.is_empty() {
                None
            } else {
                Some(fields)
            }
        }
        ExprKind::FunctionCall { name, .. } => structs.get(name).cloned(),
        ExprKind::Variable(name) => bindings.get(name).cloned(),
        _ => None,
    }
}

fn collect_binding_fields(
    stmts: &[Stmt],
    position: Position,
    structs: &HashMap<String, Vec<String>>,
    bindings: &mut HashMap<String, Vec<String>>,
) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                collect_binding_fields_expr(value, position, structs, bindings);
                if defined_before(*name_span, position)
                    && let Some(fields) = infer_field_names(value, structs, bindings)
                {
                    bindings.insert(name.clone(), fields);
                }
            }
            StmtKind::Function {
                name_span, body, ..
            } => {
                let _ = name_span;
                collect_binding_fields_expr(body, position, structs, bindings);
            }
            StmtKind::Struct { fields, .. } => {
                for (_, default) in fields {
                    if let Some(expr) = default {
                        collect_binding_fields_expr(expr, position, structs, bindings);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                collect_binding_fields_expr(expr, position, structs, bindings);
            }
            StmtKind::Import { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return(None) => {}
        }
    }
}

fn collect_binding_fields_expr(
    expr: &Expr,
    position: Position,
    structs: &HashMap<String, Vec<String>>,
    bindings: &mut HashMap<String, Vec<String>>,
) {
    match &expr.kind {
        ExprKind::Block(stmts) => {
            collect_binding_fields(stmts, position, structs, bindings);
        }
        _ => {
            for child in expr.children() {
                collect_binding_fields_expr(child, position, structs, bindings);
            }
        }
    }
}

fn find_import_path_for_alias(ast: &[Stmt], alias: &str) -> Option<String> {
    fn in_expr(expr: &Expr, alias: &str) -> Option<String> {
        if let ExprKind::Block(stmts) = &expr.kind
            && let Some(path) = find_import_path_for_alias(stmts, alias)
        {
            return Some(path);
        }
        expr.children()
            .into_iter()
            .find_map(|child| in_expr(child, alias))
    }

    for stmt in ast {
        match &stmt.kind {
            StmtKind::Import {
                path, alias: name, ..
            } if name == alias => {
                return Some(path.clone());
            }
            StmtKind::Let { value, .. } => {
                if let Some(path) = in_expr(value, alias) {
                    return Some(path);
                }
            }
            StmtKind::Function { body, .. } => {
                if let Some(path) = in_expr(body, alias) {
                    return Some(path);
                }
            }
            StmtKind::Struct { fields, .. } => {
                for (_, default) in fields {
                    if let Some(expr) = default
                        && let Some(path) = in_expr(expr, alias)
                    {
                        return Some(path);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                if let Some(path) = in_expr(expr, alias) {
                    return Some(path);
                }
            }
            StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return(None)
            | StmtKind::Import { .. } => {}
        }
    }
    None
}

fn module_export_completions(ast: &[Stmt]) -> Vec<CompletionItem> {
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for stmt in ast {
        let (name, kind) = match &stmt.kind {
            StmtKind::Let { name, .. } => (name.clone(), CompletionItemKind::VARIABLE),
            StmtKind::Function { name, .. } => (name.clone(), CompletionItemKind::FUNCTION),
            StmtKind::Struct { name, .. } => (name.clone(), CompletionItemKind::CLASS),
            StmtKind::Import { alias, .. } => (alias.clone(), CompletionItemKind::MODULE),
            _ => continue,
        };
        if !seen.insert(name.clone()) {
            continue;
        }
        items.push(CompletionItem {
            label: name,
            kind: Some(kind),
            detail: Some("module export".to_string()),
            ..Default::default()
        });
    }
    items
}
