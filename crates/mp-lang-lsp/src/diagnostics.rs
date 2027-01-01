use std::collections::HashMap;
use std::str::FromStr;

use tower_lsp_server::{Client, ls_types::*};

use mp_lang::lexer::Span;
use crate::shared::{
    builtin, infer_type_with_vars, is_builtin_function, parse_document, single_char_range,
};
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};

#[derive(Debug, Clone)]
pub struct VariableType {
    pub name: String,
    pub span: Span,
    pub var_type: String,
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

    pub async fn publish(&self, client: &Client, uri: &str, content: &str) {
        let (diagnostics, _) = self.analyze(content);
        if let Ok(uri) = Uri::from_str(uri) {
            client.publish_diagnostics(uri, diagnostics, None).await;
        }
    }

    pub fn analyze(&self, content: &str) -> (Vec<Diagnostic>, Vec<VariableType>) {
        let (diagnostics, variable_types, _) = self.analyze_with_ast(content);
        (diagnostics, variable_types)
    }

    pub fn analyze_with_ast(
        &self,
        content: &str,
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
        let (static_diagnostics, variable_types) = analyzer.analyze(&document.ast);
        diagnostics.extend(static_diagnostics);

        (diagnostics, variable_types, document.ast.clone())
    }
}

struct FunctionInfo {
    #[allow(dead_code)]
    name_span: Span,
    params: Vec<String>,
}

struct StructInfo {
    #[allow(dead_code)]
    name_span: Span,
    fields: usize,
    required: usize,
}

struct StaticAnalyzer {
    /// Scopes used while checking variable usages.
    scopes: Vec<HashMap<String, VariableType>>,
    /// Scopes used during the declaration pre-pass, for duplicate detection
    /// and type inference of variable initialisers.
    decl_scopes: Vec<HashMap<String, VariableType>>,
    functions: HashMap<String, FunctionInfo>,
    structs: HashMap<String, StructInfo>,
    variable_types: Vec<VariableType>,
    loop_depth: usize,
    function_depth: usize,
}

impl StaticAnalyzer {
    fn new() -> Self {
        Self {
            scopes: vec![HashMap::new()],
            decl_scopes: vec![HashMap::new()],
            functions: HashMap::new(),
            structs: HashMap::new(),
            variable_types: Vec::new(),
            loop_depth: 0,
            function_depth: 0,
        }
    }

    fn analyze(&mut self, ast: &[Stmt]) -> (Vec<Diagnostic>, Vec<VariableType>) {
        let mut diagnostics = Vec::new();
        self.collect_declarations(ast, &mut diagnostics);
        self.scopes = vec![HashMap::new()];
        self.check_usages(ast, &mut diagnostics);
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
    }

    fn pop_decl_scope(&mut self) {
        if self.decl_scopes.len() > 1 {
            self.decl_scopes.pop();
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

    fn collect_declarations(&mut self, ast: &[Stmt], diagnostics: &mut Vec<Diagnostic>) {
        for stmt in ast {
            self.collect_stmt_declarations(stmt, diagnostics);
        }
    }

    fn collect_stmt_declarations(&mut self, stmt: &Stmt, diagnostics: &mut Vec<Diagnostic>) {
        match &stmt.kind {
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                let duplicated = self
                    .decl_scopes
                    .last()
                    .map(|s| s.contains_key(name))
                    .unwrap_or(false);
                if duplicated {
                    diagnostics.push(self.diagnostic(
                        *name_span,
                        DiagnosticSeverity::ERROR,
                        "MP003",
                        format!("Variable '{name}' is already defined"),
                    ));
                }
                let var_type =
                    infer_type_with_vars(value, &|n| self.decl_get_type(n));
                self.add_decl_variable(name, *name_span, var_type);
                self.collect_expr_declarations(value, diagnostics);
            }
            StmtKind::Function {
                name,
                name_span,
                params,
                body,
            } => {
                if self.functions.contains_key(name) {
                    diagnostics.push(self.diagnostic(
                        stmt.span,
                        DiagnosticSeverity::WARNING,
                        "MP004",
                        format!("Function '{name}' is already defined"),
                    ));
                }
                self.functions.insert(
                    name.clone(),
                    FunctionInfo {
                        name_span: *name_span,
                        params: params.clone(),
                    },
                );
                self.push_decl_scope();
                for param in params {
                    self.add_decl_variable(param, *name_span, "unknown".to_string());
                }
                self.collect_expr_declarations(body, diagnostics);
                self.pop_decl_scope();
            }
            StmtKind::Struct {
                name,
                name_span,
                fields,
            } => {
                if self.structs.contains_key(name) {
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
                self.structs.insert(
                    name.clone(),
                    StructInfo {
                        name_span: *name_span,
                        fields: fields.len(),
                        required,
                    },
                );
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
                    self.collect_stmt_declarations(stmt, diagnostics);
                }
                self.pop_decl_scope();
            }
            ExprKind::Lambda { params, body } => {
                self.push_decl_scope();
                for param in params {
                    self.add_decl_variable(param, expr.span, "unknown".to_string());
                }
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

    fn contains_variable(&self, name: &str) -> bool {
        self.scopes.iter().rev().any(|scope| scope.contains_key(name))
    }

    fn current_type(&self, name: &str) -> Option<String> {
        for scope in self.scopes.iter().rev() {
            if let Some(info) = scope.get(name) {
                return Some(info.var_type.clone());
            }
        }
        None
    }

    fn add_usage_variable(&mut self, name: &str, span: Span, var_type: String) {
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
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    fn check_usages(&mut self, ast: &[Stmt], diagnostics: &mut Vec<Diagnostic>) {
        for stmt in ast {
            self.check_stmt(stmt, diagnostics);
        }
    }

    fn check_stmt(&mut self, stmt: &Stmt, diagnostics: &mut Vec<Diagnostic>) {
        match &stmt.kind {
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                self.check_expr(value, diagnostics);
                let var_type = infer_type_with_vars(value, &|n| self.current_type(n));
                self.add_usage_variable(name, *name_span, var_type);
            }
            StmtKind::Function { params, body, .. } => {
                self.push_scope();
                for param in params {
                    self.add_usage_variable(param, stmt.span, "unknown".to_string());
                }
                self.function_depth += 1;
                let saved_loop_depth = self.loop_depth;
                self.loop_depth = 0;
                self.check_expr(body, diagnostics);
                self.loop_depth = saved_loop_depth;
                self.function_depth -= 1;
                self.pop_scope();
            }
            StmtKind::Struct { fields, .. } => {
                for (_, default) in fields {
                    if let Some(expr) = default {
                        self.check_expr(expr, diagnostics);
                    }
                }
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

    fn check_expr(&mut self, expr: &Expr, diagnostics: &mut Vec<Diagnostic>) {
        match &expr.kind {
            ExprKind::Variable(name) => {
                if !self.contains_variable(name)
                    && !self.functions.contains_key(name)
                    && !is_builtin_function(name)
                {
                    diagnostics.push(self.diagnostic(
                        expr.span,
                        DiagnosticSeverity::ERROR,
                        "MP005",
                        format!("Undefined variable or function: '{name}'"),
                    ));
                }
            }
            ExprKind::FunctionCall { name, args } => {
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
                } else if let Some(info) = self.functions.get(name) {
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
                } else if let Some(info) = self.structs.get(name) {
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
                } else if self.contains_variable(name) {
                    if let Some(var_type) = self.current_type(name)
                        && var_type != "unknown"
                        && var_type != "function"
                        && !var_type.starts_with("fn(")
                    {
                        diagnostics.push(self.diagnostic(
                            expr.span,
                            DiagnosticSeverity::ERROR,
                            "MP007",
                            format!("Variable '{name}' of type '{var_type}' is not callable"),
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
                for stmt in stmts {
                    self.check_stmt(stmt, diagnostics);
                }
                self.pop_scope();
            }
            ExprKind::Lambda { params, body } => {
                self.push_scope();
                for param in params {
                    self.add_usage_variable(param, expr.span, "unknown".to_string());
                }
                self.function_depth += 1;
                let saved_loop_depth = self.loop_depth;
                self.loop_depth = 0;
                self.check_expr(body, diagnostics);
                self.loop_depth = saved_loop_depth;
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
