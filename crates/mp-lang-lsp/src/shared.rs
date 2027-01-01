use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock};

use tower_lsp_server::ls_types::{Position, Range, TextDocumentContentChangeEvent, Uri};

use mp_lang::lexer::{LexerError, Span, Token, TokenKind, tokenize_with_errors};
use mp_lang::number::Number;
use mp_lang::parser::{Expr, ExprKind, ParserError, Stmt, StmtKind, parse_with_errors};

/// Metadata for every builtin function. This is the single source of truth
/// used by completion, hover, diagnostics and type inference.
pub struct BuiltinSpec {
    pub name: &'static str,
    pub min_args: usize,
    pub max_args: usize,
    pub return_type: &'static str,
    pub doc: &'static str,
}

pub const BUILTINS: &[BuiltinSpec] = &[
    BuiltinSpec {
        name: "print",
        min_args: 0,
        max_args: usize::MAX,
        return_type: "nil",
        doc: "print(...values) - Print values to the console",
    },
    BuiltinSpec {
        name: "input",
        min_args: 0,
        max_args: 0,
        return_type: "string",
        doc: "input() - Read a line from the console",
    },
    BuiltinSpec {
        name: "len",
        min_args: 1,
        max_args: 1,
        return_type: "int",
        doc: "len(collection) - Length of a string, array, object or struct",
    },
    BuiltinSpec {
        name: "type",
        min_args: 1,
        max_args: 1,
        return_type: "string",
        doc: "type(value) - Type name of value",
    },
    BuiltinSpec {
        name: "str",
        min_args: 1,
        max_args: 1,
        return_type: "string",
        doc: "str(value) - Convert value to a string",
    },
    BuiltinSpec {
        name: "int",
        min_args: 1,
        max_args: 1,
        return_type: "int",
        doc: "int(value) - Convert a number or string to an integer",
    },
    BuiltinSpec {
        name: "float",
        min_args: 1,
        max_args: 1,
        return_type: "float",
        doc: "float(value) - Convert a number or string to a float",
    },
    BuiltinSpec {
        name: "random",
        min_args: 0,
        max_args: 2,
        return_type: "number",
        doc: "random() | random(max) | random(min, max) - Generate a random number",
    },
    BuiltinSpec {
        name: "push",
        min_args: 2,
        max_args: 2,
        return_type: "array",
        doc: "push(array, item) - Append item to array",
    },
    BuiltinSpec {
        name: "pop",
        min_args: 1,
        max_args: 1,
        return_type: "unknown",
        doc: "pop(array) - Remove and return the last item of array",
    },
    BuiltinSpec {
        name: "time",
        min_args: 0,
        max_args: 0,
        return_type: "int",
        doc: "time() - Current Unix timestamp in seconds",
    },
    BuiltinSpec {
        name: "slice",
        min_args: 2,
        max_args: 3,
        return_type: "unknown",
        doc: "slice(value, start[, end]) - Slice a string or array; negative indices count from the end",
    },
    BuiltinSpec {
        name: "split",
        min_args: 2,
        max_args: 2,
        return_type: "array",
        doc: "split(string, separator) - Split a string into an array of parts",
    },
    BuiltinSpec {
        name: "join",
        min_args: 2,
        max_args: 2,
        return_type: "string",
        doc: "join(array, separator) - Join array elements into a string",
    },
    BuiltinSpec {
        name: "keys",
        min_args: 1,
        max_args: 1,
        return_type: "array",
        doc: "keys(object_or_struct) - Return field names in insertion order",
    },
    BuiltinSpec {
        name: "abs",
        min_args: 1,
        max_args: 1,
        return_type: "number",
        doc: "abs(number) - Absolute value",
    },
    BuiltinSpec {
        name: "floor",
        min_args: 1,
        max_args: 1,
        return_type: "number",
        doc: "floor(number) - Largest integer not greater than number",
    },
    BuiltinSpec {
        name: "ceil",
        min_args: 1,
        max_args: 1,
        return_type: "number",
        doc: "ceil(number) - Smallest integer not less than number",
    },
    BuiltinSpec {
        name: "sqrt",
        min_args: 1,
        max_args: 1,
        return_type: "float",
        doc: "sqrt(number) - Square root of a non-negative number",
    },
    BuiltinSpec {
        name: "min",
        min_args: 2,
        max_args: 2,
        return_type: "number",
        doc: "min(a, b) - Smaller of two numbers",
    },
    BuiltinSpec {
        name: "max",
        min_args: 2,
        max_args: 2,
        return_type: "number",
        doc: "max(a, b) - Larger of two numbers",
    },
    BuiltinSpec {
        name: "args",
        min_args: 0,
        max_args: 0,
        return_type: "array",
        doc: "args() - Command-line script arguments as an array of strings",
    },
    BuiltinSpec {
        name: "trim",
        min_args: 1,
        max_args: 1,
        return_type: "string",
        doc: "trim(string) - Remove leading and trailing whitespace",
    },
    BuiltinSpec {
        name: "upper",
        min_args: 1,
        max_args: 1,
        return_type: "string",
        doc: "upper(string) - Convert a string to uppercase",
    },
    BuiltinSpec {
        name: "lower",
        min_args: 1,
        max_args: 1,
        return_type: "string",
        doc: "lower(string) - Convert a string to lowercase",
    },
    BuiltinSpec {
        name: "replace",
        min_args: 3,
        max_args: 3,
        return_type: "string",
        doc: "replace(string, old, new) - Replace all occurrences of old with new",
    },
    BuiltinSpec {
        name: "contains",
        min_args: 2,
        max_args: 2,
        return_type: "boolean",
        doc: "contains(collection, value) - Check for a substring or array element",
    },
    BuiltinSpec {
        name: "reverse",
        min_args: 1,
        max_args: 1,
        return_type: "unknown",
        doc: "reverse(string_or_array) - Reverse a string or array",
    },
    BuiltinSpec {
        name: "map",
        min_args: 2,
        max_args: 2,
        return_type: "array",
        doc: "map(array, function) - Apply a function to every array element",
    },
    BuiltinSpec {
        name: "filter",
        min_args: 2,
        max_args: 2,
        return_type: "array",
        doc: "filter(array, function) - Keep array elements whose predicate is truthy",
    },
    BuiltinSpec {
        name: "reduce",
        min_args: 3,
        max_args: 3,
        return_type: "unknown",
        doc: "reduce(array, function, initial) - Fold an array with fn(accumulator, item)",
    },
    BuiltinSpec {
        name: "sort",
        min_args: 1,
        max_args: 1,
        return_type: "array",
        doc: "sort(array) - Return a sorted copy of an array of numbers or strings",
    },
];

pub fn builtin(name: &str) -> Option<&'static BuiltinSpec> {
    BUILTINS.iter().find(|b| b.name == name)
}

pub fn is_builtin_function(name: &str) -> bool {
    builtin(name).is_some()
}

pub fn get_builtin_return_type(name: &str) -> String {
    builtin(name)
        .map(|spec| spec.return_type.to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn infer_type(expr: &Expr) -> String {
    infer_type_with_vars(expr, &|_| None)
}

pub fn infer_type_with_vars(expr: &Expr, get_var: &dyn Fn(&str) -> Option<String>) -> String {
    match &expr.kind {
        ExprKind::Number(n) => match n {
            Number::Int(_) => "int".to_string(),
            Number::Float(_) => "float".to_string(),
        },
        ExprKind::Boolean(_) => "bool".to_string(),
        ExprKind::String(_) => "string".to_string(),
        ExprKind::Nil => "nil".to_string(),
        ExprKind::Array(_) => "array".to_string(),
        ExprKind::Object(_) => "object".to_string(),
        ExprKind::Variable(name) => get_var(name).unwrap_or_else(|| "unknown".to_string()),
        ExprKind::Parenthesized(inner) => infer_type_with_vars(inner, get_var),
        ExprKind::FunctionCall { name, .. } => {
            if get_var(name).is_none() && is_builtin_function(name) {
                get_builtin_return_type(name)
            } else {
                "unknown".to_string()
            }
        }
        ExprKind::BinaryOp { op, left, right } => match op {
            TokenKind::Plus => {
                let left_type = infer_type_with_vars(left, get_var);
                let right_type = infer_type_with_vars(right, get_var);
                if left_type == "string" || right_type == "string" {
                    "string".to_string()
                } else {
                    "number".to_string()
                }
            }
            TokenKind::Minus | TokenKind::Multiply | TokenKind::Divide | TokenKind::Modulo => {
                "number".to_string()
            }
            TokenKind::Equal
            | TokenKind::NotEqual
            | TokenKind::GreaterThan
            | TokenKind::LessThan
            | TokenKind::GreaterThanOrEqual
            | TokenKind::LessThanOrEqual
            | TokenKind::LogicalAnd
            | TokenKind::LogicalOr => "bool".to_string(),
            TokenKind::Assign => infer_type_with_vars(left, get_var),
            _ => "unknown".to_string(),
        },
        ExprKind::UnaryOp { op, .. } => match op {
            TokenKind::Minus => "number".to_string(),
            TokenKind::Not => "bool".to_string(),
            _ => "unknown".to_string(),
        },
        ExprKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            let Some(else_branch) = else_branch else {
                return "unknown".to_string();
            };
            let then_type = infer_type_with_vars(then_branch, get_var);
            let else_type = infer_type_with_vars(else_branch, get_var);
            if then_type == else_type && then_type != "unknown" {
                then_type
            } else {
                "unknown".to_string()
            }
        }
        ExprKind::While { .. } => "nil".to_string(),
        ExprKind::Call { .. } => "unknown".to_string(),
        ExprKind::Lambda { .. } => "function".to_string(),
        ExprKind::Block(stmts) => stmts
            .last()
            .map(|stmt| match &stmt.kind {
                StmtKind::Result(expr) => infer_type_with_vars(expr, get_var),
                _ => "unknown".to_string(),
            })
            .unwrap_or_else(|| "unknown".to_string()),
        ExprKind::Index { .. } | ExprKind::GetProperty { .. } => "unknown".to_string(),
    }
}

pub fn start_position(span: Span) -> Position {
    Position {
        line: span.line.saturating_sub(1) as u32,
        character: span.column.saturating_sub(1) as u32,
    }
}

/// Range covering `name` starting at `span` (exclusive end).
pub fn name_range(span: Span, name: &str) -> Range {
    let start = start_position(span);
    Range {
        start,
        end: Position {
            line: start.line,
            character: start.character + name.encode_utf16().count() as u32,
        },
    }
}

/// Range covering a single-character token at `span`.
pub fn single_char_range(span: Span) -> Range {
    let start = start_position(span);
    Range {
        start,
        end: Position {
            line: start.line,
            character: start.character + 1,
        },
    }
}

/// Parsed representation of a document, shared between LSP features.
pub struct ParsedDocument {
    pub tokens: Vec<Token>,
    pub lexer_errors: Vec<LexerError>,
    pub ast: Vec<Stmt>,
    pub parser_errors: Vec<ParserError>,
}

const DOCUMENT_CACHE_LIMIT: usize = 32;

#[derive(Default)]
struct ParseCache {
    entries: HashMap<String, Arc<ParsedDocument>>,
    order: VecDeque<String>,
}

impl ParseCache {
    fn get(&mut self, content: &str) -> Option<Arc<ParsedDocument>> {
        let document = self.entries.get(content).cloned()?;
        if let Some(index) = self.order.iter().position(|key| key == content)
            && let Some(key) = self.order.remove(index)
        {
            self.order.push_back(key);
        }
        Some(document)
    }

    fn insert(&mut self, content: &str, document: Arc<ParsedDocument>) {
        if self.entries.contains_key(content) {
            if let Some(index) = self.order.iter().position(|key| key == content) {
                self.order.remove(index);
            }
        } else if self.entries.len() >= DOCUMENT_CACHE_LIMIT
            && let Some(oldest) = self.order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        self.entries
            .insert(content.to_string(), Arc::clone(&document));
        self.order.push_back(content.to_string());
    }
}

fn document_cache() -> &'static Mutex<ParseCache> {
    static CACHE: OnceLock<Mutex<ParseCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(ParseCache::default()))
}

/// Parse `content` once and cache the tokens/AST/errors for reuse. LSP
/// requests call this repeatedly for the same document, so parsing must not be
/// duplicated between diagnostics, hover, completion, symbols and inlay hints.
/// The cache is keyed by full content (no hash collisions) and evicts the
/// least recently used entry once `DOCUMENT_CACHE_LIMIT` documents are held.
pub fn parse_document(content: &str) -> Arc<ParsedDocument> {
    if let Some(doc) = document_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(content)
    {
        return doc;
    }

    let (tokens, lexer_errors) = tokenize_with_errors(content);
    let (ast, parser_errors) = parse_with_errors(tokens.clone());
    let document = Arc::new(ParsedDocument {
        tokens,
        lexer_errors,
        ast,
        parser_errors,
    });

    document_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(content, Arc::clone(&document));
    document
}

/// Convert an LSP UTF-16 column on `line` into a Unicode scalar index
/// (suitable for `chars().take(..)`), clamping to the end of the line.
pub fn utf16_column_to_char_index(line: &str, utf16_column: u32) -> usize {
    let mut units = 0u32;
    for (index, ch) in line.chars().enumerate() {
        if units >= utf16_column {
            return index;
        }
        units += ch.len_utf16() as u32;
    }
    line.chars().count()
}

/// Convert an LSP position into a UTF-8 byte offset in `content`.
/// Positions beyond the end of a line are clamped to the line end; lines
/// beyond the document return `None`.
pub fn position_to_byte_offset(content: &str, position: Position) -> Option<usize> {
    let mut line_start = 0usize;
    let mut line_number = 0u32;
    for segment in content.split_inclusive('\n') {
        if line_number == position.line {
            let line_without_newline = segment.strip_suffix('\n').unwrap_or(segment);
            let line = line_without_newline
                .strip_suffix('\r')
                .unwrap_or(line_without_newline);
            let char_index = utf16_column_to_char_index(line, position.character);
            let byte_in_line: usize = line.chars().take(char_index).map(char::len_utf8).sum();
            return Some(line_start + byte_in_line);
        }
        line_start += segment.len();
        line_number += 1;
    }
    if line_number == position.line {
        Some(content.len())
    } else {
        None
    }
}

/// Apply LSP content changes in order. Range edits are converted from UTF-16
/// positions to byte offsets; invalid ranges are ignored rather than panicking.
pub fn apply_content_changes(
    mut content: String,
    changes: &[TextDocumentContentChangeEvent],
) -> String {
    for change in changes {
        let Some(range) = change.range else {
            content = change.text.clone();
            continue;
        };
        let (Some(start), Some(end)) = (
            position_to_byte_offset(&content, range.start),
            position_to_byte_offset(&content, range.end),
        ) else {
            continue;
        };
        if start <= end
            && end <= content.len()
            && content.is_char_boundary(start)
            && content.is_char_boundary(end)
        {
            content.replace_range(start..end, &change.text);
        }
    }
    content
}

/// Return the directory containing the document identified by `uri` when it
/// is a `file://` URI.
pub fn document_directory(uri: &str) -> Option<PathBuf> {
    let source_uri = Uri::from_str(uri).ok()?;
    let source_path = source_uri.to_file_path()?;
    source_path.parent().map(Path::to_path_buf)
}

/// Resolve a relative or absolute `import` path against the directory of the
/// importing document's `file://` URI. Returns `None` for non-file URIs,
/// missing/invalid paths, or non-file targets.
pub fn resolve_import_path(path: &str, uri: &str) -> Option<PathBuf> {
    let source_uri = Uri::from_str(uri).ok()?;
    let source_path = source_uri.to_file_path()?;
    let base = source_path.parent()?;
    let candidate = if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        base.join(path)
    };
    let canonical = candidate.canonicalize().ok()?;
    canonical.is_file().then_some(canonical)
}

pub fn defined_before(span: Span, position: Position) -> bool {
    let def_line = span.line;
    let cursor_line = position.line as usize + 1;
    if def_line != cursor_line {
        return def_line < cursor_line;
    }
    span.column.saturating_sub(1) <= position.character as usize
}

/// Local `let`, function, struct, parameter and Lambda bindings visible at
/// `position` (excluding `import` aliases and module alias bindings).
pub fn visible_local_bindings(stmts: &[Stmt], position: Position) -> HashSet<String> {
    visible_local_bindings_tolerant(stmts, position, false)
}

/// Like `visible_local_bindings`, but when the document has parser errors an
/// unclosed block may report its last token as its span, so function and lambda
/// parameters remain visible up to their enclosing statement end.
pub fn visible_local_bindings_tolerant(
    stmts: &[Stmt],
    position: Position,
    tolerant: bool,
) -> HashSet<String> {
    let mut names = HashSet::new();
    collect_visible_in_stmts(stmts, position, &mut names, None, tolerant);
    names
}

/// Whether `position` lies strictly before the token at `span`.
fn position_before_span(position: Position, span: Span) -> bool {
    let cursor = (position.line as usize + 1, position.character as usize + 1);
    cursor < (span.line, span.column)
}

fn collect_visible_in_stmts(
    stmts: &[Stmt],
    position: Position,
    names: &mut HashSet<String>,
    scope_end: Option<Span>,
    tolerant: bool,
) {
    for (index, stmt) in stmts.iter().enumerate() {
        let stmt_end = stmts.get(index + 1).map(|next| next.span).or(scope_end);
        let within_stmt = stmt_end.is_none_or(|end| position_before_span(position, end));
        match &stmt.kind {
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                collect_visible_in_expr(value, position, names, stmt_end, tolerant);
                if defined_before(*name_span, position)
                    && (!within_stmt || let_binding_visible_in_initializer(value, position))
                {
                    names.insert(name.clone());
                }
            }
            StmtKind::Function {
                name,
                name_span,
                params,
                body,
            } => {
                if defined_before(*name_span, position) {
                    names.insert(name.clone());
                    let in_body = match &body.kind {
                        ExprKind::Block(_) => {
                            !defined_before(body.span, position) || (tolerant && within_stmt)
                        }
                        _ => within_stmt,
                    };
                    if in_body {
                        names.extend(params.iter().cloned());
                        collect_visible_in_expr(body, position, names, stmt_end, tolerant);
                    }
                }
            }
            StmtKind::Struct {
                name, name_span, ..
            } => {
                if defined_before(*name_span, position) {
                    names.insert(name.clone());
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                collect_visible_in_expr(expr, position, names, stmt_end, tolerant);
            }
            StmtKind::Import { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return(None) => {}
        }
    }
}

/// Whether a `let` binding is already in scope at `position`: not while its
/// initializer is being evaluated, except inside deferred closures (functions
/// and lambdas), which can capture the binding once initialization finishes.
pub fn let_binding_visible_in_initializer(value: &Expr, position: Position) -> bool {
    !position_within_expr(value, position) || position_within_deferred_body(value, position)
}

/// Conservative position check over the start spans available in the AST:
/// positions on later lines than the value's last descendant span are after
/// the initializer.
fn position_within_expr(expr: &Expr, position: Position) -> bool {
    let cursor = (position.line as usize + 1, position.character as usize + 1);
    if let ExprKind::Block(_) = &expr.kind {
        // A block span points at its closing brace.
        let close = (expr.span.line, expr.span.column);
        return cursor < close
            && expr.children().into_iter().any(|child| {
                let start = child.start_span();
                cursor >= (start.line, start.column)
            });
    }
    let start = expr.start_span();
    let mut last = start;
    for child in expr.children() {
        let span = deepest_last_span(child);
        if (span.line, span.column) > (last.line, last.column) {
            last = span;
        }
    }
    if cursor < (start.line, start.column) {
        return false;
    }
    cursor <= (last.line, last.column)
        || (position.line as usize + 1 == start.line
            && position.character as usize + 1 >= start.column)
}

fn deepest_last_span(expr: &Expr) -> Span {
    let mut last = expr.start_span();
    for child in expr.children() {
        let span = deepest_last_span(child);
        if (span.line, span.column) > (last.line, last.column) {
            last = span;
        }
    }
    last
}

fn position_within_deferred_body(expr: &Expr, position: Position) -> bool {
    match &expr.kind {
        ExprKind::Lambda { body, .. } if position_within_expr(body, position) => true,
        _ => expr
            .children()
            .into_iter()
            .any(|child| position_within_deferred_body(child, position)),
    }
}

fn collect_visible_in_expr(
    expr: &Expr,
    position: Position,
    names: &mut HashSet<String>,
    end: Option<Span>,
    tolerant: bool,
) {
    match &expr.kind {
        ExprKind::Block(stmts) => {
            if !defined_before(expr.span, position) {
                // A block's span points at its closing brace.
                collect_visible_in_stmts(stmts, position, names, Some(expr.span), tolerant);
            }
        }
        ExprKind::Lambda { params, body } => {
            let in_body = match &body.kind {
                ExprKind::Block(_) => {
                    !defined_before(body.span, position)
                        || (tolerant && end.is_none_or(|end| position_before_span(position, end)))
                }
                _ => true,
            };
            if defined_before(expr.span, position)
                && end.is_none_or(|end| position_before_span(position, end))
                && in_body
            {
                names.extend(params.iter().cloned());
                collect_visible_in_expr(body, position, names, end, tolerant);
            }
        }
        _ => {
            let children = expr.children();
            for (index, child) in children.iter().enumerate() {
                let child_end = children.get(index + 1).map(|next| next.span).or(end);
                collect_visible_in_expr(child, position, names, child_end, tolerant);
            }
        }
    }
}

/// Find the import path string bound to `alias` at `position`, preferring
/// imports declared in the innermost enclosing scope before `position`.
pub fn find_import_path_for_alias_at(
    ast: &[Stmt],
    alias: &str,
    position: Position,
) -> Option<String> {
    import_in_stmts_at(ast, alias, position, None)
}

fn position_at_or_after_span(position: Position, span: Span) -> bool {
    !position_before_span(position, span)
}

fn import_in_stmts_at(
    stmts: &[Stmt],
    alias: &str,
    position: Position,
    scope_end: Option<Span>,
) -> Option<String> {
    for (index, stmt) in stmts.iter().enumerate() {
        let stmt_end = stmts.get(index + 1).map(|next| next.span).or(scope_end);
        if !position_at_or_after_span(position, stmt.span)
            || !stmt_end.is_none_or(|end| position_before_span(position, end))
        {
            continue;
        }
        let nested = match &stmt.kind {
            StmtKind::Import { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return(None) => None,
            StmtKind::Let { value, .. } => import_in_expr_at(value, alias, position, stmt_end),
            StmtKind::Function { body, .. } => import_in_expr_at(body, alias, position, stmt_end),
            StmtKind::Struct { fields, .. } => fields.iter().find_map(|(_, default)| {
                default
                    .as_ref()
                    .and_then(|expr| import_in_expr_at(expr, alias, position, stmt_end))
            }),
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                import_in_expr_at(expr, alias, position, stmt_end)
            }
        };
        if nested.is_some() {
            return nested;
        }
    }
    let mut path = None;
    for stmt in stmts {
        if let StmtKind::Import {
            path: import_path,
            alias: name,
            alias_span,
            ..
        } = &stmt.kind
            && name == alias
            && defined_before(*alias_span, position)
        {
            path = Some(import_path.clone());
        }
    }
    path
}

fn import_in_expr_at(
    expr: &Expr,
    alias: &str,
    position: Position,
    end: Option<Span>,
) -> Option<String> {
    match &expr.kind {
        ExprKind::Block(stmts) => {
            if !defined_before(expr.span, position) {
                import_in_stmts_at(stmts, alias, position, Some(expr.span))
            } else {
                None
            }
        }
        ExprKind::Lambda { body, .. } => {
            if position_at_or_after_span(position, expr.span)
                && end.is_none_or(|end| position_before_span(position, end))
            {
                import_in_expr_at(body, alias, position, end)
            } else {
                None
            }
        }
        _ => {
            let children = expr.children();
            for (index, child) in children.iter().enumerate() {
                let child_end = children.get(index + 1).map(|next| next.span).or(end);
                if let Some(path) = import_in_expr_at(child, alias, position, child_end) {
                    return Some(path);
                }
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_metadata_matches_runtime_registry() {
        let mut runtime: Vec<&str> = mp_lang::runtime::environment::function::BuiltinFunction::ALL
            .iter()
            .map(|builtin| builtin.name())
            .collect();
        let mut lsp: Vec<&str> = BUILTINS.iter().map(|spec| spec.name).collect();
        runtime.sort_unstable();
        lsp.sort_unstable();
        assert_eq!(runtime, lsp);
        assert_eq!(
            lsp.len(),
            std::collections::HashSet::<&str>::from_iter(lsp.iter().copied()).len()
        );
    }

    #[test]
    fn apply_content_changes_handles_utf16_ranges_and_full_replacements() {
        use tower_lsp_server::ls_types::TextDocumentContentChangeEvent;

        let edit = |start_line, start_character, end_line, end_character, text: &str| {
            TextDocumentContentChangeEvent {
                range: Some(Range::new(
                    Position::new(start_line, start_character),
                    Position::new(end_line, end_character),
                )),
                range_length: None,
                text: text.to_string(),
            }
        };
        let content = "let s = \"😀\" + 1\nprint(s)\n";
        // The emoji occupies two UTF-16 code units, so `+` is at UTF-16 column 13.
        let updated = apply_content_changes(content.to_string(), &[edit(0, 13, 0, 14, "*")]);
        assert_eq!(updated, "let s = \"😀\" * 1\nprint(s)\n");

        let multiple = apply_content_changes(
            content.to_string(),
            &[
                edit(1, 0, 1, 5, "log"),
                TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: "let x = 2".to_string(),
                },
            ],
        );
        assert_eq!(multiple, "let x = 2");

        // Out-of-range edits are ignored instead of panicking.
        let ignored = apply_content_changes(content.to_string(), &[edit(99, 0, 99, 1, "x")]);
        assert_eq!(ignored, content);
    }

    #[test]
    fn parse_cache_reuses_entries_and_evicts_least_recently_used() {
        {
            let mut cache = document_cache().lock().unwrap();
            cache.entries.clear();
            cache.order.clear();
        }
        let first = parse_document("let first = 1;");
        for index in 0..DOCUMENT_CACHE_LIMIT - 1 {
            let content = format!("let x{index} = {index};");
            let _ = parse_document(&content);
        }
        assert!(Arc::ptr_eq(&first, &parse_document("let first = 1;")));
        assert_eq!(
            document_cache().lock().unwrap().entries.len(),
            DOCUMENT_CACHE_LIMIT
        );
        // "let first = 1;" was touched recently, so the oldest untouched entry
        // is evicted rather than clearing the whole cache.
        let extra = parse_document("let extra = 42;");
        let cache = document_cache().lock().unwrap();
        assert_eq!(cache.entries.len(), DOCUMENT_CACHE_LIMIT);
        assert!(cache.entries.contains_key("let x1 = 1;"));
        assert!(!cache.entries.contains_key("let x0 = 0;"));
        drop(cache);
        assert!(Arc::ptr_eq(&extra, &parse_document("let extra = 42;")));
        assert!(Arc::ptr_eq(&first, &parse_document("let first = 1;")));
    }
}
