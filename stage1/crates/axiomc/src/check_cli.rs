use super::{print_error, print_json_output_or_error, print_property_summary, run_property_check_tests};
use axiomc::codegen::NativeBackendKind;
use axiomc::json_contract;
use axiomc::project::{CheckOptions, check_project_with_lowering_preview, check_project_with_options};
use std::path::Path;

pub(super) fn run(
    path: &Path,
    options: &CheckOptions,
    json: bool,
    explain_lowering: bool,
    properties: bool,
    backend: NativeBackendKind,
) -> i32 {
    let result = if explain_lowering {
        check_project_with_lowering_preview(path, options)
    } else {
        check_project_with_options(path, options).map(|output| (output, Vec::new()))
    };
    let (output, plans) = match result {
        Ok(report) => report,
        Err(error) => return print_error("check", error, json),
    };
    let property_output = if properties {
        match run_property_check_tests(path, backend, options.package.clone()) {
            Ok(output) => Some(output),
            Err(error) => return print_error("check", error, json),
        }
    } else {
        None
    };
    let code = i32::from(property_output.as_ref().is_some_and(|result| result.failed != 0));
    if json {
        let mut payload = json_contract::check_success(path, &output);
        for (index, plan) in plans.iter().enumerate() {
            payload["packages"][index]["lowering_preview"] = serde_json::json!(plan);
        }
        if let Some(result) = &property_output {
            payload["ok"] = serde_json::json!(result.failed == 0);
            payload["properties"] = json_contract::test_property_summary(result);
        }
        return print_json_output_or_error("check", &payload, code);
    }
    for warning in &output.warnings {
        eprintln!("{warning}");
    }
    for (pkg, plan) in output.packages.iter().zip(&plans) {
        eprintln!("{}: {plan} (preview only)", pkg.package_root);
    }
    eprintln!("OK");
    if let Some(result) = &property_output {
        print_property_summary(result);
    }
    code
}
