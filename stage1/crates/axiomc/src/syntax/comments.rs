//! Line-comment helpers: per-line `//` stripping and the `#` comment diagnostic.

use crate::diagnostics::Diagnostic;
use std::path::Path;

/// Recognize a comment marker outside double-quoted strings.
/// A single quote is not a string delimiter in the Axiom parser.
fn comment_marker(line: &str) -> Option<(usize, u8)> {
    let mut in_string = false;
    let mut escaped = false;
    for (index, byte) in line.bytes().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else if byte == b'"' {
            in_string = true;
        } else if byte == b'#' || (byte == b'/' && line.as_bytes().get(index + 1) == Some(&b'/')) {
            return Some((index, byte));
        }
    }
    None
}

/// Report one diagnostic per line with an unsupported `#` in source order.
pub fn validate_comment_syntax(source: &str, path: &Path) -> Result<(), Vec<Diagnostic>> {
    if !source.contains('#') {
        return Ok(());
    }
    let mut diagnostics = Vec::new();
    for (line_index, line) in source.lines().enumerate() {
        if let Some((index, b'#')) = comment_marker(line) {
            let column = line[..index].chars().count() + 1;
            diagnostics.push(Diagnostic::new(
                "parse",
                "`#` does not start a comment; use `//` for comments and `///` for doc comments",
            )
            .with_path(path.display().to_string())
            .with_span(line_index + 1, column));
        }
    }
    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(diagnostics)
    }
}

/// Returns `line` up to its `//` comment, ignoring comment markers inside literals.
pub(super) fn strip_line_comment(line: &str) -> &str {
    match comment_marker(line) {
        Some((index, b'/')) => &line[..index],
        _ => line,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{parse_program, parse_program_with_recovery};
    use std::path::Path;

    #[test]
    fn hash_comment_reports_the_supported_comment_syntax() {
        for (source, line, column) in [
            ("# leading\nprint 1\n", 1, 1),
            ("print 1 # trailing\n", 1, 9),
            ("// # ignored\r\nfn f(): int { # trailing\r\n", 2, 15),
            (
                "fn f(x: int): int {\n    # inner\n    return x\n}\nprint f(1)\n",
                2,
                5,
            ),
        ] {
            let error = parse_program(source, Path::new("main.ax")).expect_err("hash comment");
            assert!(
                error.message.contains("use `//` for comments"),
                "{}",
                error.message
            );
            assert_eq!((error.line, error.column), (Some(line), Some(column)));
        }
        // `#` inside a string literal and after `//` is ordinary text.
        parse_program(
            "print \"# not a comment\" // # still fine\n",
            Path::new("main.ax"),
        )
        .expect("hash inside string and comment");
    }
    #[test]
    fn hash_comments_report_unicode_columns_and_recover_after_invalid_single_quotes() {
        let source = concat!(
            "print \"é🐱\" # one # still one diagnostic\r\n",
            "print 'unclosed # two\r\n",
            "print 'invalid # closed' # three\r\n",
            "print \"escaped \\\" # text\" // # comment\r\n",
            "# four"
        );
        let path = Path::new("main.ax");
        let errors = parse_program_with_recovery(source, path).expect_err("hash comments");
        let positions = errors
            .iter()
            .map(|error| (error.line.unwrap(), error.column.unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(positions, [(1, 12), (2, 17), (3, 16), (5, 1)]);
        assert!(
            errors
                .iter()
                .all(|error| error.message.contains("use `//` for comments"))
        );
        let first = parse_program(source, path).expect_err("hash comments");
        assert_eq!(first.related.len(), 3);
    }
}
