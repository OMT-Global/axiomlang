// Compiled directly into the native backend and embedded in the compatibility runtime.
pub(crate) fn axiom_json_whitespace(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r')
}

pub(crate) fn axiom_json_parse_int(text: impl AsRef<str>) -> Option<i64> {
    let token = text.as_ref().trim_matches(axiom_json_whitespace);
    let digits = token.strip_prefix('-').unwrap_or(token);
    // JSON permits a single zero or a nonzero first digit. The signed parser
    // checks the remaining digits and range without negating i64::MIN.
    match digits.as_bytes() {
        [b'0'] | [b'1'..=b'9', ..] => token.parse().ok(),
        _ => None,
    }
}
