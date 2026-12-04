use super::{format_axiom_source, FormatRange};
use axiomc::diagnostics::Diagnostic;

pub(super) fn format_axiom_range(source: &str, range: FormatRange) -> Result<String, Diagnostic> {
    if range.start_byte > range.end_byte || range.end_byte > source.len() {
        return Err(Diagnostic::new(
            "fmt.range.invalid",
            format!(
                "format range {}:{} is outside the {}-byte input",
                range.start_byte,
                range.end_byte,
                source.len()
            ),
        )
        .with_code("fmt.range.invalid"));
    }
    if !source.is_char_boundary(range.start_byte) || !source.is_char_boundary(range.end_byte) {
        return Err(Diagnostic::new(
            "fmt.range.invalid",
            "format range boundaries must be UTF-8 byte boundaries",
        )
        .with_code("fmt.range.invalid"));
    }
    if splits_crlf(source, range.start_byte) || splits_crlf(source, range.end_byte) {
        return Err(Diagnostic::new(
            "fmt.range.invalid",
            "format range boundaries must not split a CRLF line ending",
        )
        .with_code("fmt.range.invalid"));
    }
    let slice = &source[range.start_byte..range.end_byte];
    let mut replacement = format_axiom_source(slice);
    if range.end_byte < source.len() && !ends_with_line_ending(slice) {
        replacement.pop();
    }

    let mut formatted = String::with_capacity(source.len() + replacement.len());
    formatted.push_str(&source[..range.start_byte]);
    formatted.push_str(&replacement);
    formatted.push_str(&source[range.end_byte..]);
    Ok(formatted)
}

fn ends_with_line_ending(source: &str) -> bool {
    source.ends_with('\n') || source.ends_with('\r')
}

fn splits_crlf(source: &str, byte: usize) -> bool {
    byte > 0
        && byte < source.len()
        && source.as_bytes()[byte - 1] == b'\r'
        && source.as_bytes()[byte] == b'\n'
}
