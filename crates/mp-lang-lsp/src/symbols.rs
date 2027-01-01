use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::str::FromStr;

use crate::shared::{name_range, parse_document};
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};
use tower_lsp_server::ls_types::*;

#[derive(Debug)]
pub struct MpSymbols;

impl Default for MpSymbols {
    fn default() -> Self {
        Self::new()
    }
}

impl MpSymbols {
    pub fn new() -> Self {
        Self
    }

    pub fn symbols(&self, content: &str) -> Vec<DocumentSymbol> {
        let mut symbols = Vec::new();
        let document = parse_document(content);
        for stmt in &document.ast {
            self.extract_symbol_from_stmt(stmt, &mut symbols);
        }
        symbols
    }

    fn extract_symbol_from_stmt(&self, stmt: &Stmt, symbols: &mut Vec<DocumentSymbol>) {
        match &stmt.kind {
            StmtKind::Function {
                name,
                name_span,
                params,
                ..
            } => {
                if name.is_empty() {
                    return;
                }
                let range = name_range(*name_span, name);
                #[allow(deprecated)]
                let symbol = DocumentSymbol {
                    name: name.clone(),
                    detail: Some(format!("fn({})", params.join(", "))),
                    kind: SymbolKind::FUNCTION,
                    tags: None,
                    deprecated: None,
                    range,
                    selection_range: range,
                    children: None,
                };
                symbols.push(symbol);
            }
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                if name.is_empty() {
                    return;
                }
                let range = name_range(*name_span, name);
                let kind = self.infer_variable_kind(value);
                #[allow(deprecated)]
                let symbol = DocumentSymbol {
                    name: name.clone(),
                    detail: Some("let".to_string()),
                    kind,
                    tags: None,
                    deprecated: None,
                    range,
                    selection_range: range,
                    children: None,
                };
                symbols.push(symbol);
            }
            StmtKind::Import {
                path,
                alias,
                alias_span,
                ..
            } => {
                if alias.is_empty() {
                    return;
                }
                let range = name_range(*alias_span, alias);
                #[allow(deprecated)]
                let symbol = DocumentSymbol {
                    name: alias.clone(),
                    detail: Some(format!("import \"{path}\"")),
                    kind: SymbolKind::MODULE,
                    tags: None,
                    deprecated: None,
                    range,
                    selection_range: range,
                    children: None,
                };
                symbols.push(symbol);
            }
            StmtKind::Struct {
                name,
                name_span,
                fields,
            } => {
                if name.is_empty() {
                    return;
                }
                let range = name_range(*name_span, name);
                let detail = fields
                    .iter()
                    .map(|(f, _)| f.clone())
                    .collect::<Vec<_>>()
                    .join(", ");
                #[allow(deprecated)]
                let symbol = DocumentSymbol {
                    name: name.clone(),
                    detail: Some(format!("struct {{ {} }}", detail)),
                    kind: SymbolKind::STRUCT,
                    tags: None,
                    deprecated: None,
                    range,
                    selection_range: range,
                    children: None,
                };
                symbols.push(symbol);
            }
            _ => {}
        }
    }

    /// Collect symbols from all open documents for `workspace/symbol`.
    /// An empty query matches every symbol; otherwise matching is a
    /// case-insensitive substring match on the symbol name.
    pub fn workspace_symbols(
        &self,
        documents: &HashMap<String, String>,
        query: &str,
    ) -> Vec<SymbolInformation> {
        self.workspace_symbols_in_roots(documents, &[], query)
    }

    /// Like `workspace_symbols`, but also scans `.mp` files on disk under the
    /// workspace `roots`. Open documents take precedence over file contents.
    pub fn workspace_symbols_in_roots(
        &self,
        documents: &HashMap<String, String>,
        roots: &[PathBuf],
        query: &str,
    ) -> Vec<SymbolInformation> {
        let query = query.to_lowercase();
        let mut result = Vec::new();
        let mut open_paths = HashSet::new();
        for (uri_text, content) in documents {
            let Ok(uri) = Uri::from_str(uri_text) else {
                continue;
            };
            if let Some(path) = uri.to_file_path()
                && let Ok(canonical) = path.canonicalize()
            {
                open_paths.insert(canonical);
            }
            self.push_symbols(&mut result, &uri, content, &query);
        }
        for path in collect_workspace_mp_files(roots) {
            if open_paths.contains(&path) {
                continue;
            }
            let Some(uri) = Uri::from_file_path(&path) else {
                continue;
            };
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            self.push_symbols(&mut result, &uri, &content, &query);
        }
        result.sort_by(|a, b| {
            a.name
                .cmp(&b.name)
                .then_with(|| a.location.uri.as_str().cmp(b.location.uri.as_str()))
                .then_with(|| {
                    a.location
                        .range
                        .start
                        .line
                        .cmp(&b.location.range.start.line)
                })
        });
        result
    }

    fn push_symbols(
        &self,
        result: &mut Vec<SymbolInformation>,
        uri: &Uri,
        content: &str,
        query: &str,
    ) {
        for symbol in self.symbols(content) {
            if !query.is_empty() && !symbol.name.to_lowercase().contains(query) {
                continue;
            }
            #[allow(deprecated)]
            result.push(SymbolInformation {
                name: symbol.name,
                kind: symbol.kind,
                tags: symbol.tags,
                deprecated: symbol.deprecated,
                location: Location {
                    uri: uri.clone(),
                    range: symbol.range,
                },
                container_name: symbol.detail,
            });
        }
    }

    fn infer_variable_kind(&self, expr: &Expr) -> SymbolKind {
        match &expr.kind {
            ExprKind::FunctionCall { .. } | ExprKind::Call { .. } | ExprKind::Lambda { .. } => {
                SymbolKind::FUNCTION
            }
            ExprKind::Array(_) => SymbolKind::ARRAY,
            ExprKind::Object(_) => SymbolKind::OBJECT,
            ExprKind::Boolean(_) => SymbolKind::BOOLEAN,
            ExprKind::String(_) => SymbolKind::STRING,
            ExprKind::Number(_) => SymbolKind::NUMBER,
            _ => SymbolKind::VARIABLE,
        }
    }
}

const MAX_WORKSPACE_FILES: usize = 1000;

fn collect_workspace_mp_files(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut seen_dirs = HashSet::new();
    let mut stack: Vec<PathBuf> = roots.to_vec();
    while let Some(dir) = stack.pop() {
        if files.len() >= MAX_WORKSPACE_FILES {
            break;
        }
        let Ok(canonical) = dir.canonicalize() else {
            continue;
        };
        if !canonical.is_dir() || !seen_dirs.insert(canonical.clone()) {
            continue;
        }
        let entries = std::fs::read_dir(&canonical).ok();
        let Some(entries) = entries else {
            continue;
        };
        for entry in entries.filter_map(|entry| entry.ok()) {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if file_type.is_dir() {
                if name.starts_with('.') || matches!(name, "target" | "node_modules") {
                    continue;
                }
                stack.push(entry.path());
            } else if file_type.is_file() && name.ends_with(".mp") {
                files.push(entry.path());
                if files.len() >= MAX_WORKSPACE_FILES {
                    break;
                }
            }
        }
    }
    files.sort();
    files
}
