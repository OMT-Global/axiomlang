//! Line-comment helpers: per-line `//` stripping and the `#` comment diagnostic.

use crate::diagnostics::Diagnostic;
use std::path::Path;

/// Recognize a comment marker outside quoted literals.
fn comment_marker(line: &str) -> Option<(usize, u8)> {
    let mut quote = None;
    let mut escaped = false;
    for (index, byte) in line.bytes().enumerate() {
        if let Some(delimiter) = quote {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == delimiter {
                quote = None;
            }
        } else if matches!(byte, b'"' | b'\'') {
            quote = Some(byte);
        } else if byte == b'#'
            || (byte == b'/' && line.as_bytes().get(index + 1) == Some(&b'/'))
        {
            return Some((index, byte));
        }
    }
    None
}

/// Reject leading or trailing `#` outside literals and supported comments.
pub fn validate_comment_syntax(source: &str, path: &Path) -> Result<(), Diagnostic> {
    if !source.contains('#') {
        return Ok(());
    }
    for (line_index, line) in source.lines().enumerate() {
        if let Some((index, b'#')) = comment_marker(line) {
            return Err(Diagnostic::new(
                "parse",
                "`#` does not start a comment; use `//` for comments and `///` for doc comments",
            )
            .with_path(path.display().to_string())
            .with_span(line_index + 1, index + 1));
        }
    }
    Ok(())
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
    use super::super::parse_program;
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
}
