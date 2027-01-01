use tower_lsp_server::ls_types::*;

use mp_lang_formatter::format_code;

#[derive(Debug, Default)]
pub struct MpFormatting;

impl MpFormatting {
    pub fn new() -> Self {
        Self
    }

    pub fn document_formatting(&self, content: &str) -> Option<Vec<TextEdit>> {
        let formatted = format_code(content).ok()?;
        Some(vec![TextEdit {
            range: Range::new(Position::new(0, 0), Position::new(u32::MAX, u32::MAX)),
            new_text: formatted,
        }])
    }

    /// Format the complete lines covered by `range`. The selected text must
    /// parse as a standalone MP program; otherwise no edit is returned.
    /// Common leading indentation is stripped before formatting and restored
    /// afterwards so selections inside blocks keep their nesting depth.
    pub fn range_formatting(&self, content: &str, range: Range) -> Option<Vec<TextEdit>> {
        let lines: Vec<&str> = content.split_inclusive('\n').collect();
        if lines.is_empty() {
            return None;
        }
        let start_line = range.start.line as usize;
        if start_line >= lines.len() {
            return None;
        }
        let mut end_line = range.end.line as usize;
        if range.end.character == 0 && end_line > start_line {
            end_line -= 1;
        }
        let last_line = end_line.min(lines.len() - 1);

        let selected: Vec<&str> = lines[start_line..=last_line].to_vec();
        let base_indent = common_indent(&selected);
        let mut snippet = String::new();
        for raw in &selected {
            let line = strip_line_ending(raw);
            let stripped = line.strip_prefix(base_indent).unwrap_or(line);
            snippet.push_str(stripped);
            snippet.push('\n');
        }

        let formatted = format_code(&snippet).ok()?;
        let has_trailing_newline = selected.last().is_some_and(|line| line.ends_with('\n'));
        let mut new_text = String::new();
        for line in formatted.split_terminator('\n') {
            if line.is_empty() {
                new_text.push('\n');
            } else {
                new_text.push_str(base_indent);
                new_text.push_str(line);
                new_text.push('\n');
            }
        }
        if !has_trailing_newline {
            new_text.pop();
        }

        let original: String = selected.concat();
        if new_text == original {
            return None;
        }
        let end_position = if has_trailing_newline {
            Position::new(last_line as u32 + 1, 0)
        } else {
            let last = strip_line_ending(selected[selected.len() - 1]);
            Position::new(last_line as u32, last.encode_utf16().count() as u32)
        };
        Some(vec![TextEdit {
            range: Range::new(Position::new(start_line as u32, 0), end_position),
            new_text,
        }])
    }
}

fn strip_line_ending(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

fn leading_whitespace(line: &str) -> &str {
    let len: usize = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .map(char::len_utf8)
        .sum();
    &line[..len]
}

fn common_indent<'a>(lines: &[&'a str]) -> &'a str {
    let mut prefix: Option<&str> = None;
    for raw in lines {
        let line = strip_line_ending(raw);
        if line.trim().is_empty() {
            continue;
        }
        let ws = leading_whitespace(line);
        prefix = Some(match prefix {
            None => ws,
            Some(previous) => {
                let common = previous
                    .bytes()
                    .zip(ws.bytes())
                    .take_while(|(a, b)| a == b)
                    .count();
                &previous[..common]
            }
        });
    }
    prefix.unwrap_or("")
}
