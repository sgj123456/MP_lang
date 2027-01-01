use std::collections::{HashMap, HashSet};

use tower_lsp_server::ls_types::*;

use crate::shared::{
    BUILTINS, builtin, defined_before, document_directory, find_import_path_for_alias_at,
    infer_type_with_vars, let_binding_visible_in_initializer, parse_document, resolve_import_path,
    utf16_column_to_char_index, visible_local_bindings_tolerant,
};
use mp_lang::lexer::{Span, TokenKind};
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
        self.complete_with_uri_and_documents(content, position, uri, &HashMap::new())
    }

    /// Like `complete_with_uri`, but prefers unsaved contents of open module
    /// documents over reading module files from disk.
    pub fn complete_with_uri_and_documents(
        &self,
        content: &str,
        position: Position,
        uri: Option<&str>,
        documents: &HashMap<String, String>,
    ) -> Vec<CompletionItem> {
        let mut items = Vec::new();
        let lines: Vec<&str> = content
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
            .collect();

        if content.is_empty() {
            items.extend(self.get_keyword_completions());
            items.extend(self.get_builtin_function_completions(&HashSet::new()));
            return items;
        }

        if position.line as usize >= lines.len() {
            return items;
        }

        let current_line = lines[position.line as usize];
        let char_index = utf16_column_to_char_index(current_line, position.character);

        if char_index == 0 || current_line.is_empty() {
            let variable_items = self.get_variable_completions(content, position);
            let shadowed: HashSet<String> = variable_items
                .iter()
                .map(|item| item.label.clone())
                .collect();
            items.extend(self.get_keyword_completions());
            items.extend(self.get_builtin_function_completions(&shadowed));
            items.extend(variable_items);
            return items;
        }

        // Work with character indices; slicing UTF-8 strings by byte offsets
        // panics on non-ASCII source such as Chinese identifiers/comments.
        let before_cursor: String = current_line.chars().take(char_index).collect();

        if let Some((prefix, replace_start)) = import_path_prefix(&before_cursor) {
            return self.get_import_path_completions(prefix, replace_start, position, uri);
        }

        if let Some((receiver, prefix, replace_start)) = module_index_prefix(&before_cursor)
            && let Some(items) = self.get_module_index_completions(
                content,
                char_index,
                position,
                receiver,
                prefix,
                replace_start,
                uri,
                documents,
            )
        {
            return items;
        }

        let trimmed = before_cursor.trim_end();
        if let Some(prefix) = trimmed
            .strip_suffix('.')
            .or_else(|| trimmed.strip_suffix(':'))
        {
            let receiver: String = prefix
                .chars()
                .rev()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            let receiver_start = prefix
                .rfind(&receiver)
                .unwrap_or(prefix.len().saturating_sub(receiver.len()));
            let nested_property = prefix[..receiver_start]
                .chars()
                .next_back()
                .is_some_and(|c| c == '.' || c == ':');
            if !receiver.is_empty() && !nested_property {
                let fields =
                    self.get_property_completions(content, position, &receiver, uri, documents);
                if !fields.is_empty() {
                    return fields;
                }
            }
        }

        let document = parse_document(content);
        if let Some(func_name) = self.find_enclosing_call(&document.tokens, position)
            && !visible_local_bindings_tolerant(
                &document.ast,
                position,
                !document.parser_errors.is_empty(),
            )
            .contains(&func_name)
        {
            items.extend(self.get_function_argument_completions(&func_name));
        }

        let word_start = before_cursor
            .char_indices()
            .rev()
            .find(|(_, c)| !c.is_alphanumeric() && *c != '_' && *c != ':' && *c != '.')
            .map(|(i, c)| i + c.len_utf8())
            .unwrap_or(0);

        let current_word = &before_cursor[word_start..];
        let variable_items = self.get_variable_completions(content, position);
        let shadowed: HashSet<String> = variable_items
            .iter()
            .map(|item| item.label.clone())
            .collect();

        if current_word.is_empty() || current_word.ends_with(':') || current_word.ends_with('.') {
            items.extend(self.get_keyword_completions());
            items.extend(self.get_builtin_function_completions(&shadowed));
            items.extend(variable_items);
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
                if (!shadowed.contains(spec.name))
                    && (spec.name.starts_with(&current_word_lower)
                        || spec.name.to_lowercase().starts_with(&current_word_lower))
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
            for item in variable_items {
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
                            if idx > 1
                                && matches!(before[idx - 2].kind, TokenKind::Dot | TokenKind::Colon)
                            {
                                return None;
                            }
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

    fn get_builtin_function_completions(&self, shadowed: &HashSet<String>) -> Vec<CompletionItem> {
        BUILTINS
            .iter()
            .filter(|spec| !shadowed.contains(spec.name))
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
        collect_variables(
            &document.ast,
            position,
            &mut variables,
            !document.parser_errors.is_empty(),
        );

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
        documents: &HashMap<String, String>,
    ) -> Vec<CompletionItem> {
        let document = parse_document(content);
        if !document.lexer_errors.is_empty() {
            return Vec::new();
        }
        let tolerant = !document.parser_errors.is_empty();
        let mut structs: HashMap<String, Vec<String>> = HashMap::new();
        collect_struct_fields(&document.ast, &mut structs);
        let mut bindings: HashMap<String, Vec<String>> = HashMap::new();
        collect_binding_fields(
            &document.ast,
            position,
            &structs,
            &mut bindings,
            None,
            tolerant,
        );
        let visible_locals = visible_local_bindings_tolerant(&document.ast, position, tolerant);
        if visible_locals.contains(receiver) && !bindings.contains_key(receiver) {
            return Vec::new();
        }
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
        let Some(import_path) = find_import_path_for_alias_at(&document.ast, receiver, position)
        else {
            return Vec::new();
        };
        let Some(uri) = uri else {
            return Vec::new();
        };
        let Some(resolved) = resolve_import_path(&import_path, uri) else {
            return Vec::new();
        };
        let module_uri = Uri::from_file_path(&resolved).map(|module_uri| module_uri.to_string());
        let source = module_uri
            .as_deref()
            .and_then(|module_uri| documents.get(module_uri).cloned())
            .or_else(|| std::fs::read_to_string(&resolved).ok());
        let Some(source) = source else {
            return Vec::new();
        };
        let module_document = parse_document(&source);
        module_export_completions(&module_document.ast)
    }

    fn get_import_path_completions(
        &self,
        prefix: &str,
        replace_start: u32,
        position: Position,
        uri: Option<&str>,
    ) -> Vec<CompletionItem> {
        let Some(base) = uri.and_then(document_directory) else {
            return Vec::new();
        };
        let (dir_part, file_prefix) = match prefix.rfind('/') {
            Some(index) => prefix.split_at(index + 1),
            None => ("", prefix),
        };
        let directory = if dir_part.is_empty() {
            base
        } else {
            let requested = std::path::Path::new(dir_part);
            if requested.is_absolute() {
                requested.to_path_buf()
            } else {
                base.join(requested)
            }
        };
        let Ok(entries) = std::fs::read_dir(directory) else {
            return Vec::new();
        };
        let range = Range::new(Position::new(position.line, replace_start), position);
        let mut candidates: Vec<(String, CompletionItemKind, &'static str)> = Vec::new();
        for entry in entries.filter_map(|entry| entry.ok()) {
            let Some(name) = entry.file_name().into_string().ok() else {
                continue;
            };
            if name.starts_with(file_prefix) {
                let is_dir = entry.path().is_dir();
                if is_dir {
                    candidates.push((
                        format!("{dir_part}{name}/"),
                        CompletionItemKind::FOLDER,
                        "Module directory",
                    ));
                } else if name.ends_with(".mp") {
                    candidates.push((
                        format!("{dir_part}{name}"),
                        CompletionItemKind::FILE,
                        "MP module",
                    ));
                }
            }
        }
        candidates.sort_by(|a, b| a.0.cmp(&b.0));
        candidates
            .into_iter()
            .map(|(path, kind, detail)| {
                let label = if let Some(trimmed) = path.strip_suffix('/') {
                    format!("{}/", trimmed.rsplit('/').next().unwrap_or(trimmed))
                } else {
                    path.rsplit('/').next().unwrap_or(&path).to_string()
                };
                CompletionItem {
                    label,
                    kind: Some(kind),
                    detail: Some(detail.to_string()),
                    text_edit: Some(
                        TextEdit {
                            range,
                            new_text: path,
                        }
                        .into(),
                    ),
                    ..Default::default()
                }
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn get_module_index_completions(
        &self,
        content: &str,
        char_index: usize,
        position: Position,
        receiver: &str,
        prefix: &str,
        replace_start: u32,
        uri: Option<&str>,
        documents: &HashMap<String, String>,
    ) -> Option<Vec<CompletionItem>> {
        let mut lines: Vec<String> = content.split('\n').map(String::from).collect();
        let source_line = lines.get(position.line as usize)?;
        let after_cursor: String = source_line.chars().skip(char_index).collect();
        let before_cursor: String = source_line.chars().take(char_index).collect();
        if !after_cursor.contains('"') {
            lines[position.line as usize] = format!("{before_cursor}\"]{after_cursor}");
        }
        let repaired = lines.join("\n");
        let document = parse_document(&repaired);
        if !document.lexer_errors.is_empty() {
            return None;
        }
        if visible_local_bindings_tolerant(
            &document.ast,
            position,
            !document.parser_errors.is_empty(),
        )
        .contains(receiver)
        {
            return None;
        }
        let import_path = find_import_path_for_alias_at(&document.ast, receiver, position)?;
        let uri = uri?;
        let resolved = resolve_import_path(&import_path, uri)?;
        let module_uri = Uri::from_file_path(&resolved).map(|module_uri| module_uri.to_string());
        let source = module_uri
            .as_deref()
            .and_then(|module_uri| documents.get(module_uri).cloned())
            .or_else(|| std::fs::read_to_string(&resolved).ok())?;
        let module_document = parse_document(&source);
        let range = Range::new(Position::new(position.line, replace_start), position);
        let items = module_export_completions(&module_document.ast)
            .into_iter()
            .filter(|item| item.label.starts_with(prefix))
            .map(|mut item| {
                item.text_edit = Some(
                    TextEdit {
                        range,
                        new_text: item.label.clone(),
                    }
                    .into(),
                );
                item
            })
            .collect();
        Some(items)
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

fn cursor_before_span(position: Position, span: Span) -> bool {
    let cursor = (position.line as usize + 1, position.character as usize + 1);
    cursor < (span.line, span.column)
}

fn collect_variables(
    ast: &[Stmt],
    position: Position,
    variables: &mut HashMap<String, String>,
    tolerant: bool,
) {
    collect_variables_in_stmts(ast, position, variables, None, tolerant);
}

fn collect_variables_in_stmts(
    stmts: &[Stmt],
    position: Position,
    variables: &mut HashMap<String, String>,
    scope_end: Option<Span>,
    tolerant: bool,
) {
    for (index, stmt) in stmts.iter().enumerate() {
        let stmt_end = stmts.get(index + 1).map(|next| next.span).or(scope_end);
        let within_stmt = stmt_end.is_none_or(|end| cursor_before_span(position, end));
        match &stmt.kind {
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                if !defined_before(*name_span, position) {
                    continue;
                }
                if within_stmt {
                    collect_expr_variables(value, position, variables, stmt_end, tolerant);
                }
                if defined_before(*name_span, position)
                    && (!within_stmt || let_binding_visible_in_initializer(value, position))
                {
                    let var_type = infer_type_with_vars(value, &|n| variables.get(n).cloned());
                    variables.insert(name.clone(), var_type);
                }
            }
            StmtKind::Function {
                name,
                name_span,
                params,
                body,
            } => {
                if defined_before(*name_span, position) {
                    variables.insert(name.clone(), format!("fn({})", params.join(", ")));
                    let in_body = match &body.kind {
                        ExprKind::Block(_) => {
                            !defined_before(body.span, position) || (tolerant && within_stmt)
                        }
                        _ => within_stmt,
                    };
                    if in_body {
                        for param in params {
                            variables.insert(param.clone(), "unknown".to_string());
                        }
                        collect_expr_variables(body, position, variables, stmt_end, tolerant);
                    }
                }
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
                if within_stmt {
                    for (_, default) in fields {
                        if let Some(expr) = default {
                            collect_expr_variables(expr, position, variables, stmt_end, tolerant);
                        }
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) => {
                if within_stmt {
                    collect_expr_variables(expr, position, variables, stmt_end, tolerant);
                }
            }
            StmtKind::Return(Some(expr)) => {
                if within_stmt {
                    collect_expr_variables(expr, position, variables, stmt_end, tolerant);
                }
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::Return(None) => {}
        }
    }
}

fn collect_expr_variables(
    expr: &Expr,
    position: Position,
    variables: &mut HashMap<String, String>,
    end: Option<Span>,
    tolerant: bool,
) {
    match &expr.kind {
        ExprKind::Block(stmts) => {
            if !defined_before(expr.span, position) {
                collect_variables_in_stmts(stmts, position, variables, Some(expr.span), tolerant);
            }
        }
        ExprKind::Lambda { params, body } => {
            let in_body = match &body.kind {
                ExprKind::Block(_) => {
                    !defined_before(body.span, position)
                        || (tolerant && end.is_none_or(|end| cursor_before_span(position, end)))
                }
                _ => true,
            };
            if defined_before(expr.span, position)
                && end.is_none_or(|end| cursor_before_span(position, end))
                && in_body
            {
                for param in params {
                    variables.insert(param.clone(), "unknown".to_string());
                }
                collect_expr_variables(body, position, variables, end, tolerant);
            }
        }
        _ => {
            let children = expr.children();
            for (index, child) in children.iter().enumerate() {
                let child_end = children.get(index + 1).map(|next| next.span).or(end);
                collect_expr_variables(child, position, variables, child_end, tolerant);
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
    scope_end: Option<Span>,
    tolerant: bool,
) {
    for (index, stmt) in stmts.iter().enumerate() {
        let stmt_end = stmts.get(index + 1).map(|next| next.span).or(scope_end);
        let within_stmt = stmt_end.is_none_or(|end| cursor_before_span(position, end));
        match &stmt.kind {
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                if within_stmt {
                    collect_binding_fields_expr(
                        value, position, structs, bindings, stmt_end, tolerant,
                    );
                }
                if defined_before(*name_span, position)
                    && (!within_stmt || let_binding_visible_in_initializer(value, position))
                    && let Some(fields) = infer_field_names(value, structs, bindings)
                {
                    bindings.insert(name.clone(), fields);
                }
            }
            StmtKind::Function {
                name_span,
                params,
                body,
                ..
            } => {
                if defined_before(*name_span, position) {
                    let in_body = match &body.kind {
                        ExprKind::Block(_) => {
                            !defined_before(body.span, position) || (tolerant && within_stmt)
                        }
                        _ => within_stmt,
                    };
                    if in_body {
                        // Parameters shadow outer bindings; their field types are unknown.
                        for param in params {
                            bindings.remove(param);
                        }
                        collect_binding_fields_expr(
                            body, position, structs, bindings, stmt_end, tolerant,
                        );
                    }
                }
            }
            StmtKind::Struct { fields, .. } => {
                if within_stmt {
                    for (_, default) in fields {
                        if let Some(expr) = default {
                            collect_binding_fields_expr(
                                expr, position, structs, bindings, stmt_end, tolerant,
                            );
                        }
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                if within_stmt {
                    collect_binding_fields_expr(
                        expr, position, structs, bindings, stmt_end, tolerant,
                    );
                }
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
    end: Option<Span>,
    tolerant: bool,
) {
    match &expr.kind {
        ExprKind::Block(stmts) => {
            if !defined_before(expr.span, position) {
                collect_binding_fields(
                    stmts,
                    position,
                    structs,
                    bindings,
                    Some(expr.span),
                    tolerant,
                );
            }
        }
        ExprKind::Lambda { params, body } => {
            let in_body = match &body.kind {
                ExprKind::Block(_) => {
                    !defined_before(body.span, position)
                        || (tolerant && end.is_none_or(|end| cursor_before_span(position, end)))
                }
                _ => true,
            };
            if defined_before(expr.span, position)
                && end.is_none_or(|end| cursor_before_span(position, end))
                && in_body
            {
                for param in params {
                    bindings.remove(param);
                }
                collect_binding_fields_expr(body, position, structs, bindings, end, tolerant);
            }
        }
        _ => {
            let children = expr.children();
            for (index, child) in children.iter().enumerate() {
                let child_end = children.get(index + 1).map(|next| next.span).or(end);
                collect_binding_fields_expr(
                    child, position, structs, bindings, child_end, tolerant,
                );
            }
        }
    }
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

fn import_path_prefix(before_cursor: &str) -> Option<(&str, u32)> {
    let import_index = before_cursor.rfind("import")?;
    if before_cursor[..import_index]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
    {
        return None;
    }
    let after_import = &before_cursor[import_index + "import".len()..];
    let quote_index = after_import.find('"')?;
    let after_quote = &after_import[quote_index + 1..];
    if after_quote.contains('"') {
        return None;
    }
    let prefix_start = before_cursor.len() - after_quote.len();
    let replace_start = before_cursor[..prefix_start].encode_utf16().count() as u32;
    Some((after_quote, replace_start))
}

fn module_index_prefix(before_cursor: &str) -> Option<(&str, &str, u32)> {
    let bracket = before_cursor.rfind("[\"")?;
    let after = &before_cursor[bracket + 2..];
    if after.contains('"') || after.contains(']') {
        return None;
    }
    let receiver_end = before_cursor[..bracket].trim_end();
    let receiver_start = receiver_end
        .char_indices()
        .rev()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
        .map(|(index, c)| index + c.len_utf8())
        .unwrap_or(0);
    let receiver = &receiver_end[receiver_start..];
    if !is_identifier_text(receiver) {
        return None;
    }
    if receiver_start > 0
        && matches!(
            receiver_end[..receiver_start].chars().next_back(),
            Some('.') | Some(':')
        )
    {
        return None;
    }
    let replace_start = before_cursor[..bracket + 2].encode_utf16().count() as u32;
    Some((receiver, after, replace_start))
}
