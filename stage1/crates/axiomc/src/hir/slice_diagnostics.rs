use crate::diagnostics::Diagnostic;

pub(super) fn noncopy_slice_read(
    operation: Option<&str>,
    element: &impl std::fmt::Display,
) -> Diagnostic {
    let message = match operation {
        Some(name) => format!(
            "{name} requires a Copy element type when called on a borrowed slice, got {element}"
        ),
        None => format!("borrowed slice indexing requires a Copy element type, got {element}"),
    };
    Diagnostic::new("type", message)
        .with_help(
            "Reading this element would move it out of a borrowed slice. Use len for the size \
             instead. See https://github.com/OMT-Global/axiomlang/issues/1426",
        )
        .with_repair(
            "edit_source",
            Some(
                "If you only need the size, use len(tail) for a slice named tail. \
                 For element reads, borrow a slice of Copy elements such as &[int].",
            ),
            None::<String>,
        )
}
