use tower_lsp_server::ls_types::*;

use crate::shared::parse_document;
use mp_lang::lexer::TokenKind;

#[derive(Debug, Default)]
pub struct MpFoldingRanges;

impl MpFoldingRanges {
    pub fn new() -> Self {
        Self
    }

    /// Fold multi-line brace regions (`{ ... }`) from the token stream.
    pub fn folding_ranges(&self, content: &str) -> Vec<FoldingRange> {
        let document = parse_document(content);
        let mut stack: Vec<u32> = Vec::new();
        let mut ranges = Vec::new();
        for token in &document.tokens {
            match &token.kind {
                TokenKind::Comment(comment) if comment.contains('\n') => {
                    let start_line = token.span.line.saturating_sub(1) as u32;
                    let line_count = comment.lines().count() as u32;
                    let end_line = start_line + line_count.saturating_sub(1);
                    if end_line > start_line {
                        ranges.push(FoldingRange {
                            start_line,
                            end_line,
                            start_character: None,
                            end_character: None,
                            kind: Some(FoldingRangeKind::Comment),
                            collapsed_text: None,
                        });
                    }
                }
                TokenKind::LeftBrace => {
                    stack.push(token.span.line.saturating_sub(1) as u32);
                }
                TokenKind::RightBrace => {
                    if let Some(start_line) = stack.pop() {
                        let end_line = token.span.line.saturating_sub(1) as u32;
                        if end_line > start_line {
                            ranges.push(FoldingRange {
                                start_line,
                                end_line,
                                start_character: None,
                                end_character: None,
                                kind: Some(FoldingRangeKind::Region),
                                collapsed_text: None,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        ranges.sort_by(|a, b| {
            a.start_line
                .cmp(&b.start_line)
                .then_with(|| b.end_line.cmp(&a.end_line))
        });
        ranges
    }
}
