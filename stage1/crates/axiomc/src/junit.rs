use axiomc::project::{TestCaseResult, TestOutput};
use std::fmt::Write as _;
use std::path::Path;

/// Render a deterministic JUnit XML report for a completed test run.
///
/// Cases are sorted by their stable package/name/entry identity so report
/// ordering does not depend on filesystem traversal order.
pub fn render_test_output(project: &Path, output: &TestOutput) -> String {
    let mut cases = output.cases.iter().collect::<Vec<_>>();
    cases.sort_by(|left, right| {
        (&left.package_root, &left.name, &left.entry).cmp(&(
            &right.package_root,
            &right.name,
            &right.entry,
        ))
    });

    let failures = cases.iter().filter(|case| !case.ok).count();
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        xml,
        "<testsuite name=\"axiomc test\" project=\"{}\" tests=\"{}\" failures=\"{}\" skipped=\"{}\" time=\"{:.3}\">",
        escape_attribute(&project.display().to_string()),
        cases.len(),
        failures,
        output.skipped,
        output.duration_ms as f64 / 1000.0,
    );
    for case in cases {
        render_case(&mut xml, case);
    }
    xml.push_str("</testsuite>\n");
    xml
}

fn render_case(xml: &mut String, case: &TestCaseResult) {
    let _ = writeln!(
        xml,
        "  <testcase classname=\"{}\" name=\"{}\" file=\"{}\" time=\"{:.3}\">",
        escape_attribute(&case.package_root),
        escape_attribute(&case.name),
        escape_attribute(&case.entry),
        case.duration_ms as f64 / 1000.0,
    );
    if !case.ok {
        let message = case
            .error
            .as_ref()
            .map(|error| error.message.as_str())
            .unwrap_or("test case failed");
        let kind = case
            .error
            .as_ref()
            .map(|error| error.kind.as_str())
            .unwrap_or("test_failure");
        let _ = writeln!(
            xml,
            "    <failure type=\"{}\" message=\"{}\">{}</failure>",
            escape_attribute(kind),
            escape_attribute(message),
            escape_text(&case.stderr),
        );
    }
    if !case.stdout.is_empty() {
        let _ = writeln!(
            xml,
            "    <system-out>{}</system-out>",
            escape_text(&case.stdout)
        );
    }
    if !case.stderr.is_empty() && case.ok {
        let _ = writeln!(
            xml,
            "    <system-err>{}</system-err>",
            escape_text(&case.stderr)
        );
    }
    xml.push_str("  </testcase>\n");
}

fn escape_attribute(value: &str) -> String {
    escape_xml(value, true)
}

fn escape_text(value: &str) -> String {
    escape_xml(value, false)
}

fn escape_xml(value: &str, in_attribute: bool) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if !is_xml_char(character) {
            escaped.push('\u{FFFD}');
            continue;
        }
        match character {
            // XML readers normalize literal CRs everywhere, and tabs and
            // line feeds in attributes. References preserve the original values.
            '\r' => escaped.push_str("&#13;"),
            '\t' if in_attribute => escaped.push_str("&#9;"),
            '\n' if in_attribute => escaped.push_str("&#10;"),
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            character => escaped.push(character),
        }
    }
    escaped
}

fn is_xml_char(character: char) -> bool {
    matches!(
        character as u32,
        0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
    )
}

#[cfg(test)]
mod tests {
    use super::render_test_output;
    use axiomc::codegen::NativeBackendKind;
    use axiomc::manifest::TestKind;
    use axiomc::project::{TestCaseResult, TestOutput};
    use std::collections::BTreeMap;
    use std::path::Path;

    fn case(name: &str, ok: bool, stdout: &str, stderr: &str) -> TestCaseResult {
        TestCaseResult {
            package_root: "pkg<&".to_string(),
            name: name.to_string(),
            kind: TestKind::Property,
            entry: format!("src/{name}.ax"),
            ok,
            binary: None,
            generated_rust: None,
            exit_code: Some(if ok { 0 } else { 1 }),
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            expected_stdout: None,
            expected_stderr: None,
            expected_error: None,
            lowering: None,
            duration_ms: 12,
            error: (!ok).then(|| axiomc::diagnostics::Diagnostic::new("property", "value < 2 & 3")),
        }
    }

    #[test]
    fn xml_readers_can_distinguish_names_and_preserve_failure_details() {
        for (separator, reference) in [(" ", " "), ("\t", "&#9;"), ("\n", "&#10;"), ("\r", "&#13;")]
        {
            let mut xml = String::new();
            let name = format!("same{separator}name");
            super::render_case(&mut xml, &case(&name, true, "", ""));
            assert!(xml.contains(&format!("name=\"same{reference}name\"")));
            assert!(xml.contains(&format!("file=\"src/same{reference}name.ax\"")));
        }

        let mut xml = String::new();
        let mut failed = case("source", false, "a\tb\n", "one\r\ntwo\r");
        failed.package_root = "pkg\troot".to_string();
        failed.error = Some(axiomc::diagnostics::Diagnostic::new(
            "bad\ninput",
            "first\r\nsecond\t<&",
        ));
        super::render_case(&mut xml, &failed);
        assert!(xml.contains("classname=\"pkg&#9;root\""));
        assert!(
            xml.contains("type=\"bad&#10;input\" message=\"first&#13;&#10;second&#9;&lt;&amp;\"")
        );
        assert!(xml.contains(">one&#13;\ntwo&#13;</failure>"));
        assert!(xml.contains("<system-out>a\tb\n</system-out>"));
    }

    #[test]
    fn report_is_sorted_and_escapes_xml() {
        let output = TestOutput {
            backend: NativeBackendKind::Cranelift,
            manifest: "axiom.toml".to_string(),
            packages: vec!["pkg<&".to_string()],
            cases: vec![
                case("z_case", true, "ok & done\u{0}", ""),
                case("a_case", false, "", "failure <details>"),
            ],
            passed: 1,
            failed: 1,
            skipped: 0,
            kinds: BTreeMap::new(),
            duration_ms: 25,
        };

        let xml = render_test_output(Path::new("project<&\t"), &output);
        assert!(xml.contains("project=\"project&lt;&amp;&#9;\""));
        assert!(xml.contains("failures=\"1\""));
        assert!(xml.find("name=\"a_case\"").unwrap() < xml.find("name=\"z_case\"").unwrap());
        assert!(xml.contains("value &lt; 2 &amp; 3"));
        assert!(xml.contains("ok &amp; done"));
        assert!(xml.contains("ok &amp; done�"));
        assert!(!xml.contains('\u{0}'));
        assert!(xml.contains("failure &lt;details&gt;"));
    }
}
