use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use tower_lsp_server::{Client, ls_types::*};

use crate::shared::{
    builtin, infer_type_with_vars, is_builtin_function, parse_document, resolve_import_path,
    single_char_range,
};
use mp_lang::lexer::Span;
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};

#[derive(Debug, Clone)]
pub struct VariableType {
    pub name: String,
    pub span: Span,
    pub var_type: String,
}

/// Plain diagnostic representation for non-LSP consumers such as the CLI
/// linter. Lines and UTF-16 columns are 1-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintDiagnostic {
    pub line: usize,
    pub column: usize,
    pub severity: &'static str,
    pub code: Option<String>,
    pub message: String,
}

pub fn lint_source(content: &str) -> Vec<LintDiagnostic> {
    let (diagnostics, _) = MpDiagnostics::new().analyze(content);
    to_lint_diagnostics(diagnostics)
}

/// Lint a source file while resolving relative `import` paths against `path`
/// (for example the file being checked by `mp --lint`). `None` skips import
/// path existence checks, as for stdin input.
pub fn lint_source_with_path(content: &str, path: Option<&std::path::Path>) -> Vec<LintDiagnostic> {
    lint_sources(&[(path, content)])
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// Lint a batch of source files together. Files with paths are placed in a
/// shared document map so importers can inform module export MP016 handling;
/// entries with `None` paths (stdin) are linted without a base directory.
pub fn lint_sources(sources: &[(Option<&std::path::Path>, &str)]) -> Vec<Vec<LintDiagnostic>> {
    let mut documents = HashMap::new();
    for (path, content) in sources {
        if let Some(uri) = file_uri(*path) {
            documents.insert(uri.to_string(), (*content).to_string());
        }
    }
    sources
        .iter()
        .map(|(path, content)| {
            let uri = file_uri(*path).map(|uri| uri.to_string());
            let (diagnostics, _) = MpDiagnostics::new().analyze_with_uri_and_documents(
                content,
                uri.as_deref(),
                &documents,
            );
            to_lint_diagnostics(diagnostics)
        })
        .collect()
}

fn file_uri(path: Option<&std::path::Path>) -> Option<Uri> {
    path.and_then(|path| std::fs::canonicalize(path).ok())
        .and_then(Uri::from_file_path)
}

fn to_lint_diagnostics(diagnostics: Vec<Diagnostic>) -> Vec<LintDiagnostic> {
    diagnostics
        .into_iter()
        .map(|diagnostic| LintDiagnostic {
            line: diagnostic.range.start.line as usize + 1,
            column: diagnostic.range.start.character as usize + 1,
            severity: match diagnostic.severity {
                Some(DiagnosticSeverity::ERROR) => "error",
                Some(DiagnosticSeverity::WARNING) => "warning",
                Some(DiagnosticSeverity::INFORMATION) => "info",
                Some(DiagnosticSeverity::HINT) => "hint",
                _ => "error",
            },
            code: match diagnostic.code {
                Some(NumberOrString::String(code)) => Some(code),
                Some(NumberOrString::Number(code)) => Some(code.to_string()),
                None => None,
            },
            message: diagnostic.message,
        })
        .collect()
}

#[derive(Debug)]
pub struct MpDiagnostics;

impl Default for MpDiagnostics {
    fn default() -> Self {
        Self::new()
    }
}

impl MpDiagnostics {
    pub fn new() -> Self {
        Self
    }

    pub async fn publish(
        &self,
        client: &Client,
        uri: &str,
        content: &str,
        documents: &HashMap<String, String>,
    ) {
        let (diagnostics, _) = self.analyze_with_uri_and_documents(content, Some(uri), documents);
        if let Ok(uri) = Uri::from_str(uri) {
            client.publish_diagnostics(uri, diagnostics, None).await;
        }
    }

    pub fn analyze(&self, content: &str) -> (Vec<Diagnostic>, Vec<VariableType>) {
        self.analyze_with_uri(content, None)
    }

    pub fn analyze_with_uri(
        &self,
        content: &str,
        uri: Option<&str>,
    ) -> (Vec<Diagnostic>, Vec<VariableType>) {
        self.analyze_with_uri_and_documents(content, uri, &HashMap::new())
    }

    /// Analyze `content`, resolving imports against `uri` and prefer open
    /// document contents in `documents` over on-disk module files.
    pub fn analyze_with_uri_and_documents(
        &self,
        content: &str,
        uri: Option<&str>,
        documents: &HashMap<String, String>,
    ) -> (Vec<Diagnostic>, Vec<VariableType>) {
        let (diagnostics, variable_types, _) =
            self.analyze_with_ast_and_uri(content, uri, documents);
        (diagnostics, variable_types)
    }

    pub fn analyze_with_ast(
        &self,
        content: &str,
    ) -> (Vec<Diagnostic>, Vec<VariableType>, Vec<Stmt>) {
        self.analyze_with_ast_and_uri(content, None, &HashMap::new())
    }

    fn analyze_with_ast_and_uri(
        &self,
        content: &str,
        uri: Option<&str>,
        documents: &HashMap<String, String>,
    ) -> (Vec<Diagnostic>, Vec<VariableType>, Vec<Stmt>) {
        let mut diagnostics = Vec::new();

        let document = parse_document(content);
        for e in &document.lexer_errors {
            diagnostics.push(Diagnostic {
                range: single_char_range(e.span()),
                severity: Some(DiagnosticSeverity::ERROR),
                code: Some(NumberOrString::String("MP001".to_string())),
                source: Some("mp-lang".to_string()),
                message: format!("Lexer error: {}", e.message()),
                ..Default::default()
            });
        }

        for e in &document.parser_errors {
            diagnostics.push(Diagnostic {
                range: single_char_range(e.span()),
                severity: Some(DiagnosticSeverity::ERROR),
                code: Some(NumberOrString::String("MP002".to_string())),
                source: Some("mp-lang".to_string()),
                message: format!("Parser error: {e}"),
                ..Default::default()
            });
        }

        let mut analyzer = StaticAnalyzer::new();
        let (mut static_diagnostics, variable_types) = analyzer.analyze(&document.ast);
        if let Some(uri) = uri
            && !documents.is_empty()
        {
            let exported = exported_spans_if_imported(&document.ast, uri, documents);
            if !exported.is_empty() {
                static_diagnostics.retain(|diagnostic| {
                    diagnostic.code != Some(NumberOrString::String("MP016".to_string()))
                        || !exported.contains(&(
                            diagnostic.range.start.line,
                            diagnostic.range.start.character,
                        ))
                });
            }
        }
        diagnostics.extend(static_diagnostics);
        if let Some(uri) = uri {
            collect_import_path_diagnostics(&document.ast, uri, documents, &mut diagnostics);
        }

        (diagnostics, variable_types, document.ast.clone())
    }
}

fn exported_spans_if_imported(
    ast: &[Stmt],
    uri: &str,
    documents: &HashMap<String, String>,
) -> HashSet<(u32, u32)> {
    let Some(canonical) = Uri::from_str(uri).ok().and_then(|source_uri| {
        source_uri
            .to_file_path()
            .and_then(|path| path.canonicalize().ok())
    }) else {
        return HashSet::new();
    };
    let imported = documents.iter().any(|(doc_uri, doc_content)| {
        if doc_uri == uri {
            return false;
        }
        crate::modules::collect_import_bindings(&parse_document(doc_content).ast)
            .iter()
            .any(|(path, _)| {
                resolve_import_path(path, doc_uri).as_deref() == Some(canonical.as_path())
            })
    });
    if !imported {
        return HashSet::new();
    }
    let mut spans = HashSet::new();
    for stmt in ast {
        match &stmt.kind {
            StmtKind::Let { name_span, .. } => {
                spans.insert((
                    name_span.line.saturating_sub(1) as u32,
                    name_span.column.saturating_sub(1) as u32,
                ));
            }
            StmtKind::Import { alias_span, .. } => {
                spans.insert((
                    alias_span.line.saturating_sub(1) as u32,
                    alias_span.column.saturating_sub(1) as u32,
                ));
            }
            _ => {}
        }
    }
    spans
}

fn collect_import_path_diagnostics(
    ast: &[Stmt],
    uri: &str,
    documents: &HashMap<String, String>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    fn collect_imports(ast: &[Stmt], imports: &mut Vec<(String, String, Span)>) {
        fn in_expr(expr: &Expr, imports: &mut Vec<(String, String, Span)>) {
            if let ExprKind::Block(stmts) = &expr.kind {
                collect_imports(stmts, imports);
                return;
            }
            for child in expr.children() {
                in_expr(child, imports);
            }
        }

        for stmt in ast {
            match &stmt.kind {
                StmtKind::Import {
                    path,
                    path_span,
                    alias,
                    ..
                } => imports.push((alias.clone(), path.clone(), *path_span)),
                StmtKind::Let { value, .. } => in_expr(value, imports),
                StmtKind::Function { body, .. } => in_expr(body, imports),
                StmtKind::Struct { fields, .. } => {
                    for (_, default) in fields {
                        if let Some(expr) = default {
                            in_expr(expr, imports);
                        }
                    }
                }
                StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                    in_expr(expr, imports);
                }
                StmtKind::Break | StmtKind::Continue | StmtKind::Return(None) => {}
            }
        }
    }

    fn module_exports(source: &str) -> Option<HashSet<String>> {
        let document = parse_document(source);
        if !document.lexer_errors.is_empty() || !document.parser_errors.is_empty() {
            return None;
        }
        let mut exports = HashSet::new();
        for stmt in &document.ast {
            match &stmt.kind {
                StmtKind::Let { name, .. }
                | StmtKind::Function { name, .. }
                | StmtKind::Struct { name, .. } => {
                    exports.insert(name.clone());
                }
                StmtKind::Import { alias, .. } => {
                    exports.insert(alias.clone());
                }
                _ => {}
            }
        }
        Some(exports)
    }

    let mut imports = Vec::new();
    collect_imports(ast, &mut imports);
    let mut module_exports_by_alias: HashMap<String, Option<HashSet<String>>> = HashMap::new();
    for (alias, path, path_span) in &imports {
        let exports = resolve_import_path(path, uri).map(|resolved| {
            let module_uri = Uri::from_file_path(&resolved).map(|uri| uri.to_string());
            let source = module_uri
                .and_then(|uri| documents.get(&uri).cloned())
                .or_else(|| std::fs::read_to_string(&resolved).ok());
            source.and_then(|source| module_exports(&source))
        });
        if exports.is_none() {
            diagnostics.push(Diagnostic {
                range: single_char_range(*path_span),
                severity: Some(DiagnosticSeverity::ERROR),
                code: Some(NumberOrString::String("MP017".to_string())),
                source: Some("mp-lang".to_string()),
                message: format!("Cannot resolve import '{path}'"),
                ..Default::default()
            });
        }
        module_exports_by_alias.insert(alias.clone(), exports.flatten());
    }

    fn alias_shadowed(name: &str, shadowed_scopes: &[HashSet<String>]) -> bool {
        shadowed_scopes.iter().any(|scope| scope.contains(name))
    }

    fn walk_stmt(
        stmt: &Stmt,
        shadowed_scopes: &mut Vec<HashSet<String>>,
        diagnostics: &mut Vec<Diagnostic>,
        module_exports_by_alias: &HashMap<String, Option<HashSet<String>>>,
    ) {
        match &stmt.kind {
            StmtKind::Let { name, value, .. } => {
                walk_expr(value, shadowed_scopes, diagnostics, module_exports_by_alias);
                if let Some(scope) = shadowed_scopes.last_mut() {
                    scope.insert(name.clone());
                }
            }
            StmtKind::Function {
                name, params, body, ..
            } => {
                if let Some(scope) = shadowed_scopes.last_mut() {
                    scope.insert(name.clone());
                }
                shadowed_scopes.push(params.iter().cloned().collect());
                walk_expr(body, shadowed_scopes, diagnostics, module_exports_by_alias);
                shadowed_scopes.pop();
            }
            StmtKind::Struct { name, fields, .. } => {
                if let Some(scope) = shadowed_scopes.last_mut() {
                    scope.insert(name.clone());
                }
                for (_, default) in fields {
                    if let Some(expr) = default {
                        walk_expr(expr, shadowed_scopes, diagnostics, module_exports_by_alias);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                walk_expr(expr, shadowed_scopes, diagnostics, module_exports_by_alias);
            }
            StmtKind::Import { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return(None) => {}
        }
    }

    fn walk_stmt_list(
        stmts: &[Stmt],
        shadowed_scopes: &mut Vec<HashSet<String>>,
        diagnostics: &mut Vec<Diagnostic>,
        module_exports_by_alias: &HashMap<String, Option<HashSet<String>>>,
    ) {
        shadowed_scopes.push(HashSet::new());
        for stmt in stmts {
            walk_stmt(stmt, shadowed_scopes, diagnostics, module_exports_by_alias);
        }
        shadowed_scopes.pop();
    }

    fn walk_expr(
        expr: &Expr,
        shadowed_scopes: &mut Vec<HashSet<String>>,
        diagnostics: &mut Vec<Diagnostic>,
        module_exports_by_alias: &HashMap<String, Option<HashSet<String>>>,
    ) {
        match &expr.kind {
            ExprKind::Block(stmts) => {
                walk_stmt_list(stmts, shadowed_scopes, diagnostics, module_exports_by_alias);
                return;
            }
            ExprKind::Lambda { params, body } => {
                shadowed_scopes.push(params.iter().cloned().collect());
                walk_expr(body, shadowed_scopes, diagnostics, module_exports_by_alias);
                shadowed_scopes.pop();
                return;
            }
            _ => {}
        }
        let missing_member = match &expr.kind {
            ExprKind::GetProperty { object, property } => {
                if let ExprKind::Variable(name) = &object.kind
                    && !alias_shadowed(name, shadowed_scopes)
                    && let Some(Some(exports)) = module_exports_by_alias.get(name)
                    && !exports.contains(property)
                {
                    Some((name.as_str(), property.as_str(), expr.span))
                } else {
                    None
                }
            }
            ExprKind::Index { object, index } => {
                if let ExprKind::Variable(name) = &object.kind
                    && !alias_shadowed(name, shadowed_scopes)
                    && let ExprKind::String(property) = &index.kind
                    && let Some(Some(exports)) = module_exports_by_alias.get(name)
                    && !exports.contains(property)
                {
                    Some((name.as_str(), property.as_str(), index.start_span()))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some((name, property, span)) = missing_member {
            diagnostics.push(Diagnostic {
                range: single_char_range(span),
                severity: Some(DiagnosticSeverity::ERROR),
                code: Some(NumberOrString::String("MP018".to_string())),
                source: Some("mp-lang".to_string()),
                message: format!("Module alias '{name}' has no exported member '{property}'"),
                ..Default::default()
            });
        }
        for child in expr.children() {
            walk_expr(child, shadowed_scopes, diagnostics, module_exports_by_alias);
        }
    }

    let mut shadowed_scopes = Vec::new();
    walk_stmt_list(
        ast,
        &mut shadowed_scopes,
        diagnostics,
        &module_exports_by_alias,
    );
}

#[derive(Clone)]
struct FunctionInfo {
    #[allow(dead_code)]
    name_span: Span,
    params: Vec<String>,
}

#[derive(Clone)]
struct StructInfo {
    #[allow(dead_code)]
    name_span: Span,
    fields: usize,
    required: usize,
}

#[derive(Clone)]
enum CallableInfo {
    Function(FunctionInfo),
    Struct(StructInfo),
}

enum ResolvedBinding<'a> {
    Variable(&'a VariableType),
    Callable(&'a CallableInfo),
}

struct StaticAnalyzer {
    /// Scopes used while checking variable usages.
    scopes: Vec<HashMap<String, VariableType>>,
    /// Scopes used during the declaration pre-pass, for duplicate detection
    /// and type inference of variable initialisers.
    decl_scopes: Vec<HashMap<String, VariableType>>,
    /// Callable bindings (functions and structs) per check scope. The root
    /// scope is pre-populated with hoisted top-level declarations.
    callables: Vec<HashMap<String, CallableInfo>>,
    /// Callable bindings per declaration-pass scope, used for duplicate checks.
    decl_callables: Vec<HashMap<String, CallableInfo>>,
    variable_types: Vec<VariableType>,
    /// Tracks `let` declarations that have not been referenced yet. `None`
    /// means the binding is used (or is a parameter, which is not warned).
    usage_candidates: Vec<HashMap<String, Option<Span>>>,
    unused_diagnostics: Vec<Diagnostic>,
    /// Top-level `let` bindings that deferred closures (functions, lambdas,
    /// struct defaults) may capture even before the declaration statement is
    /// reached in textual order.
    forward_globals: HashMap<String, VariableType>,
    loop_depth: usize,
    function_depth: usize,
    deferred_depth: usize,
}

impl StaticAnalyzer {
    fn new() -> Self {
        Self {
            scopes: vec![HashMap::new()],
            decl_scopes: vec![HashMap::new()],
            callables: vec![HashMap::new()],
            decl_callables: vec![HashMap::new()],
            variable_types: Vec::new(),
            usage_candidates: vec![HashMap::new()],
            unused_diagnostics: Vec::new(),
            forward_globals: HashMap::new(),
            loop_depth: 0,
            function_depth: 0,
            deferred_depth: 0,
        }
    }

    fn analyze(&mut self, ast: &[Stmt]) -> (Vec<Diagnostic>, Vec<VariableType>) {
        let mut diagnostics = Vec::new();
        // Top-level functions and structs are hoisted by the evaluator.
        self.collect_hoisted_top_level(ast, &mut diagnostics);
        self.collect_declarations(ast, &mut diagnostics);
        self.forward_globals = self.decl_scopes.first().cloned().unwrap_or_default();
        self.deferred_depth = 0;
        // Usage checking starts with an empty variable scope, but the root
        // callable scope already knows all hoisted top-level declarations and
        // top-level lets are tracked for deferred closure references.
        self.scopes = vec![HashMap::new()];
        self.callables = vec![self.decl_callables[0].clone()];
        self.usage_candidates = vec![HashMap::new()];
        if let Some(candidates) = self.usage_candidates.first_mut() {
            for (name, info) in &self.forward_globals {
                candidates.insert(name.clone(), Some(info.span));
            }
        }
        self.unused_diagnostics.clear();
        self.check_usages(ast, &mut diagnostics);
        self.finalize_root_unused();
        diagnostics.extend(self.unused_diagnostics.clone());
        diagnostics.sort_by_key(|d| (d.range.start.line, d.range.start.character));
        (diagnostics, self.variable_types.clone())
    }

    fn diagnostic(
        &self,
        span: Span,
        severity: DiagnosticSeverity,
        code: &str,
        message: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic {
            range: single_char_range(span),
            severity: Some(severity),
            code: Some(NumberOrString::String(code.to_string())),
            source: Some("mp-lang".to_string()),
            message: message.into(),
            ..Default::default()
        }
    }

    // ---------- declaration pre-pass ----------

    fn push_decl_scope(&mut self) {
        self.decl_scopes.push(HashMap::new());
        self.decl_callables.push(HashMap::new());
    }

    fn pop_decl_scope(&mut self) {
        if self.decl_scopes.len() > 1 {
            self.decl_scopes.pop();
            self.decl_callables.pop();
        }
    }

    fn decl_get_type(&self, name: &str) -> Option<String> {
        for scope in self.decl_scopes.iter().rev() {
            if let Some(info) = scope.get(name) {
                return Some(info.var_type.clone());
            }
        }
        None
    }

    fn add_decl_variable(&mut self, name: &str, span: Span, var_type: String) {
        let info = VariableType {
            name: name.to_string(),
            span,
            var_type,
        };
        if let Some(scope) = self.decl_scopes.last_mut() {
            scope.insert(name.to_string(), info.clone());
        }
        self.variable_types.push(info);
    }

    fn current_decl_callables(&self) -> Option<&HashMap<String, CallableInfo>> {
        self.decl_callables.last()
    }

    fn add_decl_callable(&mut self, name: &str, info: CallableInfo) {
        if let Some(scope) = self.decl_callables.last_mut() {
            scope.insert(name.to_string(), info);
        }
    }

    fn add_decl_params(
        &mut self,
        params: &[String],
        name_span: Span,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        for param in params {
            let duplicated = self
                .decl_scopes
                .last()
                .map(|scope| scope.contains_key(param))
                .unwrap_or(false);
            if duplicated {
                diagnostics.push(self.diagnostic(
                    name_span,
                    DiagnosticSeverity::ERROR,
                    "MP003",
                    format!("Parameter '{param}' is already defined"),
                ));
            }
            self.add_decl_variable(param, name_span, "unknown".to_string());
        }
    }

    /// Register hoisted top-level `fn`/`struct` names before any declaration
    /// is processed, matching the runtime's `eval_program` hoisting.
    fn collect_hoisted_top_level(&mut self, ast: &[Stmt], diagnostics: &mut Vec<Diagnostic>) {
        for stmt in ast {
            match &stmt.kind {
                StmtKind::Function {
                    name,
                    name_span,
                    params,
                    ..
                } => {
                    if self.decl_callables[0].contains_key(name) || is_builtin_function(name) {
                        diagnostics.push(self.diagnostic(
                            stmt.span,
                            DiagnosticSeverity::WARNING,
                            "MP004",
                            format!("Function '{name}' is already defined"),
                        ));
                    } else {
                        self.decl_callables[0].insert(
                            name.clone(),
                            CallableInfo::Function(FunctionInfo {
                                name_span: *name_span,
                                params: params.clone(),
                            }),
                        );
                    }
                }
                StmtKind::Struct {
                    name,
                    name_span,
                    fields,
                } => {
                    if self.decl_callables[0].contains_key(name) || is_builtin_function(name) {
                        diagnostics.push(self.diagnostic(
                            stmt.span,
                            DiagnosticSeverity::WARNING,
                            "MP009",
                            format!("Struct '{name}' is already defined"),
                        ));
                    } else {
                        let required = fields
                            .iter()
                            .filter(|(_, default)| default.is_none())
                            .count();
                        self.decl_callables[0].insert(
                            name.clone(),
                            CallableInfo::Struct(StructInfo {
                                name_span: *name_span,
                                fields: fields.len(),
                                required,
                            }),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    fn collect_declarations(&mut self, ast: &[Stmt], diagnostics: &mut Vec<Diagnostic>) {
        for stmt in ast {
            self.collect_stmt_declarations(stmt, diagnostics, true);
        }
    }

    fn collect_stmt_declarations(
        &mut self,
        stmt: &Stmt,
        diagnostics: &mut Vec<Diagnostic>,
        top_level: bool,
    ) {
        match &stmt.kind {
            StmtKind::Import {
                alias, alias_span, ..
            } => {
                let duplicated = self
                    .decl_scopes
                    .last()
                    .map(|s| s.contains_key(alias))
                    .unwrap_or(false)
                    || (self.decl_scopes.len() == 1 && is_builtin_function(alias));
                if duplicated {
                    diagnostics.push(self.diagnostic(
                        *alias_span,
                        DiagnosticSeverity::ERROR,
                        "MP003",
                        format!("Variable '{alias}' is already defined"),
                    ));
                }
                self.add_decl_variable(alias, *alias_span, "object".to_string());
            }
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                let duplicated = self
                    .decl_scopes
                    .last()
                    .map(|s| s.contains_key(name))
                    .unwrap_or(false)
                    || self
                        .current_decl_callables()
                        .map(|s| s.contains_key(name))
                        .unwrap_or(false)
                    || (self.decl_scopes.len() == 1 && is_builtin_function(name));
                if duplicated {
                    diagnostics.push(self.diagnostic(
                        *name_span,
                        DiagnosticSeverity::ERROR,
                        "MP003",
                        format!("Variable '{name}' is already defined"),
                    ));
                }
                let var_type = infer_type_with_vars(value, &|n| self.decl_get_type(n));
                self.add_decl_variable(name, *name_span, var_type);
                self.collect_expr_declarations(value, diagnostics);
            }
            StmtKind::Function {
                name,
                name_span,
                params,
                body,
            } => {
                if !top_level {
                    let duplicated = self
                        .current_decl_callables()
                        .map(|s| s.contains_key(name))
                        .unwrap_or(false)
                        || self
                            .decl_scopes
                            .last()
                            .map(|s| s.contains_key(name))
                            .unwrap_or(false)
                        || (self.decl_scopes.len() == 1 && is_builtin_function(name));
                    if duplicated {
                        diagnostics.push(self.diagnostic(
                            stmt.span,
                            DiagnosticSeverity::WARNING,
                            "MP004",
                            format!("Function '{name}' is already defined"),
                        ));
                    }
                    self.add_decl_callable(
                        name,
                        CallableInfo::Function(FunctionInfo {
                            name_span: *name_span,
                            params: params.clone(),
                        }),
                    );
                }
                self.push_decl_scope();
                self.add_decl_params(params, *name_span, diagnostics);
                self.collect_expr_declarations(body, diagnostics);
                self.pop_decl_scope();
            }
            StmtKind::Struct {
                name,
                name_span,
                fields,
            } => {
                if !top_level {
                    let duplicated = self
                        .current_decl_callables()
                        .map(|s| s.contains_key(name))
                        .unwrap_or(false)
                        || self
                            .decl_scopes
                            .last()
                            .map(|s| s.contains_key(name))
                            .unwrap_or(false)
                        || (self.decl_scopes.len() == 1 && is_builtin_function(name));
                    if duplicated {
                        diagnostics.push(self.diagnostic(
                            stmt.span,
                            DiagnosticSeverity::WARNING,
                            "MP009",
                            format!("Struct '{name}' is already defined"),
                        ));
                    }
                    let required = fields
                        .iter()
                        .filter(|(_, default)| default.is_none())
                        .count();
                    self.add_decl_callable(
                        name,
                        CallableInfo::Struct(StructInfo {
                            name_span: *name_span,
                            fields: fields.len(),
                            required,
                        }),
                    );
                }
                for (_, default) in fields {
                    if let Some(expr) = default {
                        self.collect_expr_declarations(expr, diagnostics);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) => {
                self.collect_expr_declarations(expr, diagnostics);
            }
            StmtKind::Return(Some(expr)) => {
                self.collect_expr_declarations(expr, diagnostics);
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::Return(None) => {}
        }
    }

    fn collect_expr_declarations(&mut self, expr: &Expr, diagnostics: &mut Vec<Diagnostic>) {
        match &expr.kind {
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.collect_expr_declarations(condition, diagnostics);
                self.push_decl_scope();
                self.collect_expr_declarations(then_branch, diagnostics);
                self.pop_decl_scope();
                if let Some(else_b) = else_branch {
                    self.push_decl_scope();
                    self.collect_expr_declarations(else_b, diagnostics);
                    self.pop_decl_scope();
                }
            }
            ExprKind::While { condition, body } => {
                self.collect_expr_declarations(condition, diagnostics);
                self.push_decl_scope();
                self.collect_expr_declarations(body, diagnostics);
                self.pop_decl_scope();
            }
            ExprKind::Block(stmts) => {
                self.push_decl_scope();
                for stmt in stmts {
                    self.collect_stmt_declarations(stmt, diagnostics, false);
                }
                self.pop_decl_scope();
            }
            ExprKind::Lambda { params, body } => {
                self.push_decl_scope();
                self.add_decl_params(params, expr.span, diagnostics);
                self.collect_expr_declarations(body, diagnostics);
                self.pop_decl_scope();
            }
            _ => {
                for child in expr.children() {
                    self.collect_expr_declarations(child, diagnostics);
                }
            }
        }
    }

    // ---------- usage checking pass ----------

    fn current_type(&self, name: &str) -> Option<String> {
        for (index, scope) in self.scopes.iter().enumerate().rev() {
            if let Some(info) = scope.get(name) {
                return Some(info.var_type.clone());
            }
            if let Some(scope) = self.callables.get(index)
                && let Some(CallableInfo::Function(_)) = scope.get(name)
            {
                return Some("function".to_string());
            }
        }
        None
    }

    fn resolve_binding(&self, name: &str) -> Option<ResolvedBinding<'_>> {
        for (index, scope) in self.scopes.iter().enumerate().rev() {
            if let Some(info) = scope.get(name) {
                return Some(ResolvedBinding::Variable(info));
            }
            if let Some(callable) = self.callables.get(index).and_then(|s| s.get(name)) {
                return Some(ResolvedBinding::Callable(callable));
            }
        }
        if self.deferred_depth > 0
            && let Some(info) = self.forward_globals.get(name)
        {
            return Some(ResolvedBinding::Variable(info));
        }
        None
    }

    fn add_usage_variable(&mut self, name: &str, span: Span, var_type: String, track_unused: bool) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name.to_string(),
                VariableType {
                    name: name.to_string(),
                    span,
                    var_type,
                },
            );
        }
        if let Some(candidates) = self.usage_candidates.last_mut() {
            let candidate = if track_unused { Some(span) } else { None };
            match candidates.get_mut(name) {
                Some(existing) => {
                    // Preserve "used" state recorded by deferred closures before
                    // the top-level `let` statement was checked.
                    if !(existing.is_none() && candidate.is_some()) {
                        *existing = candidate;
                    }
                }
                None => {
                    candidates.insert(name.to_string(), candidate);
                }
            }
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
        self.callables.push(HashMap::new());
        self.usage_candidates.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
            self.callables.pop();
            if let Some(candidates) = self.usage_candidates.pop() {
                self.report_unused(candidates);
            }
        }
    }

    fn report_unused(&mut self, candidates: HashMap<String, Option<Span>>) {
        for (name, span) in candidates {
            if name.starts_with('_') {
                continue;
            }
            if let Some(span) = span {
                self.unused_diagnostics.push(self.diagnostic(
                    span,
                    DiagnosticSeverity::WARNING,
                    "MP016",
                    format!("Variable '{name}' is never used"),
                ));
            }
        }
    }

    fn finalize_root_unused(&mut self) {
        if let Some(candidates) = self.usage_candidates.first().cloned() {
            self.report_unused(candidates);
        }
    }

    fn mark_variable_used(&mut self, name: &str) {
        for index in (0..self.scopes.len()).rev() {
            if self.scopes[index].contains_key(name) {
                if let Some(slot) = self
                    .usage_candidates
                    .get_mut(index)
                    .and_then(|candidates| candidates.get_mut(name))
                {
                    *slot = None;
                }
                return;
            }
            if self
                .callables
                .get(index)
                .is_some_and(|scope| scope.contains_key(name))
            {
                return;
            }
        }
        if self.deferred_depth > 0
            && self.forward_globals.contains_key(name)
            && let Some(slot) = self
                .usage_candidates
                .first_mut()
                .and_then(|candidates| candidates.get_mut(name))
        {
            *slot = None;
        }
    }

    fn add_usage_callable(&mut self, name: &str, info: CallableInfo) {
        if let Some(scope) = self.callables.last_mut() {
            scope.insert(name.to_string(), info);
        }
    }

    fn check_usages(&mut self, ast: &[Stmt], diagnostics: &mut Vec<Diagnostic>) {
        self.check_stmt_list(ast, diagnostics);
    }

    fn check_stmt_list(&mut self, stmts: &[Stmt], diagnostics: &mut Vec<Diagnostic>) {
        let mut terminated = false;
        let mut reported = false;
        for stmt in stmts {
            if terminated && !reported {
                diagnostics.push(self.diagnostic(
                    stmt.span,
                    DiagnosticSeverity::WARNING,
                    "MP015",
                    "Unreachable code after control-flow statement",
                ));
                reported = true;
            }
            self.check_stmt(stmt, diagnostics);
            if matches!(
                stmt.kind,
                StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue
            ) {
                terminated = true;
            }
        }
    }

    fn check_stmt(&mut self, stmt: &Stmt, diagnostics: &mut Vec<Diagnostic>) {
        match &stmt.kind {
            StmtKind::Import {
                alias, alias_span, ..
            } => {
                self.add_usage_variable(alias, *alias_span, "object".to_string(), true);
            }
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                self.check_expr(value, diagnostics);
                let var_type = infer_type_with_vars(value, &|n| self.current_type(n));
                self.add_usage_variable(name, *name_span, var_type, true);
            }
            StmtKind::Function {
                name,
                name_span,
                params,
                body,
            } => {
                // Top-level declarations were hoisted into the root callable
                // scope. Nested declarations become visible only after their
                // statement is reached in the current scope.
                if self.scopes.len() > 1 {
                    self.add_usage_callable(
                        name,
                        CallableInfo::Function(FunctionInfo {
                            name_span: *name_span,
                            params: params.clone(),
                        }),
                    );
                }
                self.push_scope();
                for param in params {
                    self.add_usage_variable(param, stmt.span, "unknown".to_string(), false);
                }
                self.function_depth += 1;
                self.deferred_depth += 1;
                let saved_loop_depth = self.loop_depth;
                self.loop_depth = 0;
                self.check_expr(body, diagnostics);
                self.loop_depth = saved_loop_depth;
                self.deferred_depth -= 1;
                self.function_depth -= 1;
                self.pop_scope();
            }
            StmtKind::Struct {
                name,
                name_span,
                fields,
            } => {
                if self.scopes.len() > 1 {
                    let required = fields
                        .iter()
                        .filter(|(_, default)| default.is_none())
                        .count();
                    self.add_usage_callable(
                        name,
                        CallableInfo::Struct(StructInfo {
                            name_span: *name_span,
                            fields: fields.len(),
                            required,
                        }),
                    );
                }
                self.deferred_depth += 1;
                for (_, default) in fields {
                    if let Some(expr) = default {
                        self.check_expr(expr, diagnostics);
                    }
                }
                self.deferred_depth -= 1;
            }
            StmtKind::Break => {
                if self.loop_depth == 0 {
                    diagnostics.push(self.diagnostic(
                        stmt.span,
                        DiagnosticSeverity::ERROR,
                        "MP011",
                        "'break' used outside of a loop",
                    ));
                }
            }
            StmtKind::Continue => {
                if self.loop_depth == 0 {
                    diagnostics.push(self.diagnostic(
                        stmt.span,
                        DiagnosticSeverity::ERROR,
                        "MP012",
                        "'continue' used outside of a loop",
                    ));
                }
            }
            StmtKind::Return(value) => {
                if self.function_depth == 0 {
                    diagnostics.push(self.diagnostic(
                        stmt.span,
                        DiagnosticSeverity::ERROR,
                        "MP013",
                        "'return' used outside of a function",
                    ));
                }
                if let Some(expr) = value {
                    self.check_expr(expr, diagnostics);
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) => {
                self.check_expr(expr, diagnostics);
            }
        }
    }

    fn check_call_arity(
        &mut self,
        expr: &Expr,
        name: &str,
        args: &[Expr],
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        if matches!(
            self.resolve_binding(name),
            Some(ResolvedBinding::Variable(_))
        ) {
            self.mark_variable_used(name);
        }
        match self.resolve_binding(name) {
            Some(ResolvedBinding::Variable(info)) => {
                let var_type = &info.var_type;
                if var_type != "unknown" && var_type != "function" && !var_type.starts_with("fn(") {
                    diagnostics.push(self.diagnostic(
                        expr.span,
                        DiagnosticSeverity::ERROR,
                        "MP007",
                        format!("Variable '{name}' of type '{var_type}' is not callable"),
                    ));
                }
            }
            Some(ResolvedBinding::Callable(CallableInfo::Function(info))) => {
                if args.len() != info.params.len() {
                    let severity = if args.len() < info.params.len() {
                        DiagnosticSeverity::ERROR
                    } else {
                        DiagnosticSeverity::WARNING
                    };
                    let expected = info.params.len();
                    diagnostics.push(self.diagnostic(
                        expr.span,
                        severity,
                        "MP008",
                        format!(
                            "Function '{}' expects {} argument(s), got {}",
                            name,
                            expected,
                            args.len()
                        ),
                    ));
                }
            }
            Some(ResolvedBinding::Callable(CallableInfo::Struct(info))) => {
                if args.len() > info.fields {
                    diagnostics.push(self.diagnostic(
                        expr.span,
                        DiagnosticSeverity::ERROR,
                        "MP006",
                        format!(
                            "Struct '{}' expects at most {} argument(s), got {}",
                            name,
                            info.fields,
                            args.len()
                        ),
                    ));
                } else if args.len() < info.required {
                    diagnostics.push(self.diagnostic(
                        expr.span,
                        DiagnosticSeverity::ERROR,
                        "MP014",
                        format!(
                            "Struct '{}' expects at least {} argument(s), got {}",
                            name,
                            info.required,
                            args.len()
                        ),
                    ));
                }
            }
            None => {
                if let Some(spec) = builtin(name) {
                    if args.len() < spec.min_args || args.len() > spec.max_args {
                        let severity = if args.len() < spec.min_args {
                            DiagnosticSeverity::ERROR
                        } else {
                            DiagnosticSeverity::WARNING
                        };
                        let expected = if spec.max_args == usize::MAX {
                            format!("at least {}", spec.min_args)
                        } else if spec.min_args == spec.max_args {
                            spec.min_args.to_string()
                        } else {
                            format!("{} to {}", spec.min_args, spec.max_args)
                        };
                        diagnostics.push(self.diagnostic(
                            expr.span,
                            severity,
                            "MP006",
                            format!(
                                "Builtin function '{}' expects {} argument(s), got {}",
                                name,
                                expected,
                                args.len()
                            ),
                        ));
                    }
                } else {
                    diagnostics.push(self.diagnostic(
                        expr.span,
                        DiagnosticSeverity::ERROR,
                        "MP007",
                        format!("Undefined function: '{name}'"),
                    ));
                }
            }
        }
    }

    fn check_expr(&mut self, expr: &Expr, diagnostics: &mut Vec<Diagnostic>) {
        match &expr.kind {
            ExprKind::Variable(name) => {
                let defined = match self.resolve_binding(name) {
                    Some(ResolvedBinding::Variable(_)) => {
                        self.mark_variable_used(name);
                        true
                    }
                    Some(ResolvedBinding::Callable(CallableInfo::Function(_))) => true,
                    // Struct constructors are first-class callable values.
                    Some(ResolvedBinding::Callable(CallableInfo::Struct(_))) => true,
                    None => is_builtin_function(name),
                };
                if !defined {
                    diagnostics.push(self.diagnostic(
                        expr.span,
                        DiagnosticSeverity::ERROR,
                        "MP005",
                        format!("Undefined variable or function: '{name}'"),
                    ));
                }
            }
            ExprKind::FunctionCall { name, args } => {
                self.check_call_arity(expr, name, args, diagnostics);
                for arg in args {
                    self.check_expr(arg, diagnostics);
                }
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.check_expr(condition, diagnostics);
                self.push_scope();
                self.check_expr(then_branch, diagnostics);
                self.pop_scope();
                if let Some(else_b) = else_branch {
                    self.push_scope();
                    self.check_expr(else_b, diagnostics);
                    self.pop_scope();
                }
            }
            ExprKind::While { condition, body } => {
                self.check_expr(condition, diagnostics);
                self.loop_depth += 1;
                self.push_scope();
                self.check_expr(body, diagnostics);
                self.pop_scope();
                self.loop_depth -= 1;
            }
            ExprKind::Block(stmts) => {
                self.push_scope();
                self.check_stmt_list(stmts, diagnostics);
                self.pop_scope();
            }
            ExprKind::Lambda { params, body } => {
                self.push_scope();
                for param in params {
                    self.add_usage_variable(param, expr.span, "unknown".to_string(), false);
                }
                self.function_depth += 1;
                self.deferred_depth += 1;
                let saved_loop_depth = self.loop_depth;
                self.loop_depth = 0;
                self.check_expr(body, diagnostics);
                self.loop_depth = saved_loop_depth;
                self.deferred_depth -= 1;
                self.function_depth -= 1;
                self.pop_scope();
            }
            _ => {
                for child in expr.children() {
                    self.check_expr(child, diagnostics);
                }
            }
        }
    }
}
