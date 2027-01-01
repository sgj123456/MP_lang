use tower_lsp_server::ls_types::*;

use crate::rename::MpRename;
use crate::shared::parse_document;
use mp_lang::lexer::TokenKind;

#[derive(Debug, Default)]
pub struct MpCodeActions;

impl MpCodeActions {
    pub fn new() -> Self {
        Self
    }

    pub fn code_actions(
        &self,
        content: &str,
        uri: &str,
        diagnostics: &[Diagnostic],
    ) -> Vec<CodeAction> {
        let document = parse_document(content);
        let rename = MpRename::new();
        let mut actions = Vec::new();
        for diagnostic in diagnostics {
            let Some(NumberOrString::String(code)) = &diagnostic.code else {
                continue;
            };
            if code != "MP016" {
                continue;
            }
            let line = diagnostic.range.start.line as usize + 1;
            let col = diagnostic.range.start.character as usize + 1;
            let Some(name) = document.tokens.iter().find_map(|token| {
                if token.span.line != line || token.span.column != col {
                    return None;
                }
                match &token.kind {
                    TokenKind::Identifier(name) => Some(name.clone()),
                    _ => None,
                }
            }) else {
                continue;
            };
            if name.starts_with('_') {
                continue;
            }
            let new_name = format!("_{name}");
            let Some(edit) = rename.rename(content, diagnostic.range.start, &new_name, uri) else {
                continue;
            };
            actions.push(CodeAction {
                title: format!("Prefix unused variable '{name}' with underscore"),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![diagnostic.clone()]),
                edit: Some(edit),
                is_preferred: Some(true),
                ..Default::default()
            });
        }
        actions
    }
}
