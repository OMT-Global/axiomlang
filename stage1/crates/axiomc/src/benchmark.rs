//! Execution-backed benchmark discovery, sampling, and baseline comparison.

use axiomc::diagnostics::Diagnostic;
use axiomc::manifest::TestKind;
use axiomc::project::{run_project_tests_with_options, TestOptions};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const BASELINE_SCHEMA_VERSION: &str = "axiom.stage1.bench.baseline.v1";

#[derive(Debug, Clone)]
pub struct BenchOptions {
    pub warmup: usize,
    pub iterations: usize,
    pub retries: usize,
    pub baseline: Option<PathBuf>,
    pub max_regression_percent: f64,
    pub timeout: Duration,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchReport {
    pub schema_version: &'static str,
    pub command: &'static str,
    pub warmup: usize,
    pub iterations: usize,
    pub retries: usize,
    pub baseline: Option<String>,
    pub max_regression_percent: f64,
    pub timeout_ms: u64,
    pub benches: Vec<BenchResult>,
    pub passed: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchResult {
    pub id: String,
    pub path: String,
    pub warmup: usize,
    pub iterations: usize,
    pub retries: usize,
    pub flaky: bool,
    pub samples_ms: Vec<u64>,
    pub median_ms: u64,
    pub p95_ms: u64,
    pub variance_ms2: f64,
    /// Stage1 does not currently expose a portable allocation counter.
    pub allocations: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline_median_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub regression_percent: Option<f64>,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct BenchBaseline {
    schema_version: String,
    version: u64,
    benches: Vec<BenchBaselineEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct BenchBaselineEntry {
    id: String,
    median_ms: u64,
}

pub fn run_benchmarks(
    project_root: &Path,
    options: &BenchOptions,
) -> Result<BenchReport, Diagnostic> {
    if options.iterations == 0 {
        return Err(Diagnostic::new(
            "bench",
            "iterations must be greater than zero",
        ));
    }
    if !options.max_regression_percent.is_finite() || options.max_regression_percent < 0.0 {
        return Err(Diagnostic::new(
            "bench",
            "max regression percent must be a finite non-negative number",
        ));
    }
    if options.timeout.is_zero() {
        return Err(Diagnostic::new(
            "bench",
            "benchmark timeout must be greater than zero",
        ));
    }

    let baselines = match &options.baseline {
        Some(path) => load_baseline(path)?,
        None => Vec::new(),
    };
    let benchmarks = discover_benchmarks(project_root)?;
    if benchmarks.is_empty() {
        return Err(Diagnostic::new(
            "bench",
            format!("no *_bench.ax files found under {}", project_root.display()),
        ));
    }

    let mut benches = Vec::with_capacity(benchmarks.len());
    for benchmark in benchmarks {
        let baseline = baselines
            .iter()
            .find(|entry| entry.id == benchmark.id)
            .map(|entry| entry.median_ms);
        benches.push(run_one_benchmark(
            project_root,
            benchmark,
            options,
            baseline,
        ));
    }
    let passed = benches.iter().filter(|bench| bench.ok).count();
    Ok(BenchReport {
        schema_version: "axiom.stage1.bench.v1",
        command: "bench",
        warmup: options.warmup,
        iterations: options.iterations,
        retries: options.retries,
        baseline: options
            .baseline
            .as_ref()
            .map(|path| path.display().to_string()),
        max_regression_percent: options.max_regression_percent,
        timeout_ms: options.timeout.as_millis() as u64,
        failed: benches.len().saturating_sub(passed),
        passed,
        benches,
    })
}

#[derive(Debug, Clone)]
struct DiscoveredBenchmark {
    id: String,
    path: PathBuf,
}

fn run_one_benchmark(
    project_root: &Path,
    benchmark: DiscoveredBenchmark,
    options: &BenchOptions,
    baseline: Option<u64>,
) -> BenchResult {
    let mut failure = None;
    let mut retries = 0;
    let mut flaky = false;
    for _ in 0..options.warmup {
        match execute_with_retries(project_root, &benchmark.id, options.timeout, options.retries) {
            Ok((_duration_ms, used_retries, recovered)) => {
                retries += used_retries;
                flaky |= recovered;
            }
            Err(error) => {
                failure = Some(error.to_string());
                retries += options.retries;
                break;
            }
        }
    }

    let mut samples_ms = Vec::with_capacity(options.iterations);
    if failure.is_none() {
        for _ in 0..options.iterations {
            match execute_with_retries(project_root, &benchmark.id, options.timeout, options.retries) {
                Ok((duration_ms, used_retries, recovered)) => {
                    samples_ms.push(duration_ms);
                    retries += used_retries;
                    flaky |= recovered;
                }
                Err(error) => {
                    failure = Some(error.to_string());
                    retries += options.retries;
                    break;
                }
            }
        }
    }
    let mut ordered_samples = samples_ms.clone();
    ordered_samples.sort_unstable();
    let median_ms = ordered_samples
        .get(ordered_samples.len() / 2)
        .copied()
        .unwrap_or_default();
    let p95_index = ((ordered_samples.len() * 95).div_ceil(100)).saturating_sub(1);
    let p95_ms = ordered_samples
        .get(p95_index.min(ordered_samples.len().saturating_sub(1)))
        .copied()
        .unwrap_or_default();
    let variance_ms2 = sample_variance(&samples_ms);
    let regression_percent = sampled_regression_percent(&samples_ms, median_ms, baseline);
    if failure.is_none()
        && exceeds_regression_limit(regression_percent, options.max_regression_percent)
    {
        failure = Some(regression_limit_message(
            regression_percent.unwrap_or_default(),
            options.max_regression_percent,
        ));
    }
    BenchResult {
        id: benchmark.id,
        path: benchmark.path.display().to_string(),
        warmup: options.warmup,
        iterations: options.iterations,
        retries,
        flaky,
        samples_ms,
        median_ms,
        p95_ms,
        variance_ms2,
        allocations: None,
        baseline_median_ms: baseline,
        regression_percent,
        ok: failure.is_none(),
        error: failure,
    }
}

fn execute_with_retries(
    project_root: &Path,
    benchmark_id: &str,
    timeout: Duration,
    retries: usize,
) -> Result<(u64, usize, bool), Diagnostic> {
    retry_operation(retries, || execute_benchmark(project_root, benchmark_id, timeout))
}

fn retry_operation<T>(
    retries: usize,
    mut operation: impl FnMut() -> Result<T, Diagnostic>,
) -> Result<(T, usize, bool), Diagnostic> {
    let mut last_error = None;
    for attempt in 0..=retries {
        match operation() {
            Ok(value) => return Ok((value, attempt, attempt > 0)),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.expect("retry operation always attempts at least once"))
}

fn execute_benchmark(
    project_root: &Path,
    benchmark_id: &str,
    timeout: Duration,
) -> Result<u64, Diagnostic> {
    let output = run_project_tests_with_options(
        project_root,
        &TestOptions {
            filter: Some(benchmark_id.to_string()),
            include_benchmarks: true,
            run_limits: Some(axiomc::project::RunLimits::benchmark(timeout)),
            ..TestOptions::default()
        },
    )?;
    let cases = output
        .cases
        .iter()
        .filter(|case| case.kind == TestKind::Benchmark)
        .collect::<Vec<_>>();
    if cases.len() != 1 {
        return Err(Diagnostic::new(
            "bench",
            format!(
                "benchmark {benchmark_id:?} resolved to {} benchmark entrypoints, expected exactly one",
                cases.len()
            ),
        ));
    }
    let case = cases[0];
    if !case.ok {
        return Err(case.error.clone().unwrap_or_else(|| {
            Diagnostic::new("bench", format!("benchmark {benchmark_id:?} failed"))
        }));
    }
    Ok(case.duration_ms)
}

fn load_baseline(path: &Path) -> Result<Vec<BenchBaselineEntry>, Diagnostic> {
    let source = fs::read_to_string(path).map_err(|error| {
        Diagnostic::new(
            "bench",
            format!(
                "failed to read benchmark baseline {}: {error}",
                path.display()
            ),
        )
        .with_path(path.display().to_string())
    })?;
    let baseline = serde_json::from_str::<BenchBaseline>(&source).map_err(|error| {
        Diagnostic::new(
            "bench",
            format!("invalid benchmark baseline {}: {error}", path.display()),
        )
        .with_path(path.display().to_string())
    })?;
    if baseline.schema_version != BASELINE_SCHEMA_VERSION || baseline.version != 1 {
        return Err(Diagnostic::new(
            "bench",
            format!(
                "benchmark baseline {} has an unsupported schema version",
                path.display()
            ),
        )
        .with_path(path.display().to_string()));
    }
    if baseline.benches.is_empty() {
        return Err(Diagnostic::new(
            "bench",
            format!("benchmark baseline {} must contain at least one entry", path.display()),
        )
        .with_path(path.display().to_string()));
    }
    if baseline.benches.iter().any(|entry| entry.id.is_empty()) {
        return Err(Diagnostic::new(
            "bench",
            format!("benchmark baseline {} contains an empty id", path.display()),
        )
        .with_path(path.display().to_string()));
    }
    let mut ids = baseline
        .benches
        .iter()
        .map(|entry| entry.id.as_str())
        .collect::<Vec<_>>();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() != baseline.benches.len()
        || baseline.benches.iter().any(|entry| entry.median_ms == 0)
    {
        return Err(Diagnostic::new(
            "bench",
            format!(
                "benchmark baseline {} has duplicate ids or zero medians",
                path.display()
            ),
        )
        .with_path(path.display().to_string()));
    }
    Ok(baseline.benches)
}

fn discover_benchmarks(project_root: &Path) -> Result<Vec<DiscoveredBenchmark>, Diagnostic> {
    let src = project_root.join("src");
    let mut paths = Vec::new();
    discover_benchmark_paths(&src, &mut paths)?;
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let relative = path.strip_prefix(project_root).map_err(|_| {
                Diagnostic::new(
                    "bench",
                    format!("benchmark {} escaped project root", path.display()),
                )
            })?;
            Ok(DiscoveredBenchmark {
                id: relative
                    .with_extension("")
                    .to_string_lossy()
                    .replace('\\', "/"),
                path,
            })
        })
        .collect()
}

fn discover_benchmark_paths(path: &Path, paths: &mut Vec<PathBuf>) -> Result<(), Diagnostic> {
    if !path.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(path).map_err(|error| {
        Diagnostic::new(
            "bench",
            format!("failed to read {}: {error}", path.display()),
        )
        .with_path(path.display().to_string())
    })? {
        let entry = entry.map_err(|error| {
            Diagnostic::new(
                "bench",
                format!("failed to inspect {}: {error}", path.display()),
            )
        })?;
        let entry_path = entry.path();
        let file_type = entry.file_type().map_err(|error| {
            Diagnostic::new(
                "bench",
                format!("failed to inspect {}: {error}", entry_path.display()),
            )
        })?;
        if file_type.is_dir() {
            discover_benchmark_paths(&entry_path, paths)?;
        } else if file_type.is_file()
            && entry_path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with("_bench.ax"))
        {
            paths.push(entry_path);
        }
    }
    Ok(())
}

fn sample_variance(samples: &[u64]) -> f64 {
    if samples.len() < 2 {
        return 0.0;
    }
    let mean = samples.iter().map(|sample| *sample as f64).sum::<f64>() / samples.len() as f64;
    samples
        .iter()
        .map(|sample| (*sample as f64 - mean).powi(2))
        .sum::<f64>()
        / (samples.len() - 1) as f64
}

fn sampled_regression_percent(samples: &[u64], median: u64, baseline: Option<u64>) -> Option<f64> {
    if samples.is_empty() {
        None
    } else {
        benchmark_regression_percent(median, baseline)
    }
}

fn benchmark_regression_percent(median_ms: u64, baseline: Option<u64>) -> Option<f64> {
    baseline.filter(|baseline_ms| *baseline_ms > 0).map(|baseline_ms| {
        // Subtract and scale before conversion: ratio-minus-one can round exact
        // threshold ties upward and erase differences between adjacent u64s.
        let scaled_delta = (i128::from(median_ms) - i128::from(baseline_ms)) * 100;
        if scaled_delta == 0 {
            return 0.0;
        }
        let n = scaled_delta.unsigned_abs();
        let d = u128::from(baseline_ms);
        let mut exponent = d.leading_zeros() as i32 - n.leading_zeros() as i32;
        if (n << (-exponent).max(0) as u32) < (d << exponent.max(0) as u32) {
            exponent -= 1;
        }
        exponent -= 52;
        // n < 2^71 and d < 2^64. Normalizing the ratio to a 53-bit
        // significand keeps shifted operands below 2^117, within u128.
        let numerator = n << (-exponent).max(0) as u32;
        let denominator = d << exponent.max(0) as u32;
        let mut significand = numerator / denominator;
        let remainder = numerator % denominator;
        let twice_remainder = remainder * 2;
        if twice_remainder > denominator
            || (twice_remainder == denominator && significand % 2 != 0)
        {
            significand += 1;
        }
        // At most 2^53 (including carry), so conversion is exact. Every
        // possible percentage here is normal and finite; binary scaling is
        // exact, leaving only the single ties-even rounding above.
        let magnitude = significand as f64 * 2.0_f64.powi(exponent);
        if scaled_delta < 0 { -magnitude } else { magnitude }
    })
}

fn regression_limit_message(percent: f64, limit: f64) -> String {
    let rendered_percent = format!("{percent:.2}");
    let rendered_limit = format!("{limit:.2}");
    if percent != limit && rendered_percent == rendered_limit {
        // Display retains distinct float values when two-decimal rounding hides
        // the reason for a strict failure. Do not change the comparison itself.
        format!("benchmark regression {percent}% exceeds the accepted {limit}% threshold")
    } else {
        format!(
            "benchmark regression {rendered_percent}% exceeds the accepted {rendered_limit}% threshold"
        )
    }
}

fn exceeds_regression_limit(regression_percent: Option<f64>, max_regression_percent: f64) -> bool {
    regression_percent.is_some_and(|percent| percent > max_regression_percent)
}

#[cfg(test)]
mod tests {
    use super::{
        sampled_regression_percent,
        regression_limit_message, BenchOptions, benchmark_regression_percent, exceeds_regression_limit, retry_operation,
        load_baseline, run_benchmarks, sample_variance,
    };
    use axiomc::project::RunLimits;
    use serde_json::Value;
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn sample_variance_uses_the_unbiased_denominator() {
        assert_eq!(sample_variance(&[1, 3]), 2.0);
        assert_eq!(sample_variance(&[7]), 0.0);
    }

    #[test]
    fn regression_gate_rejects_only_values_over_the_accepted_limit() {
        assert!(!exceeds_regression_limit(None, 20.0));
        assert!(!exceeds_regression_limit(Some(20.0), 20.0));
        assert!(exceeds_regression_limit(Some(20.01), 20.0));
    }

    #[test]
    fn regression_percent_preserves_exact_threshold_ties() {
        for (median, baseline, limit) in [
            (110, 100, 10.0),
            (135, 100, 35.0),
            (9, 8, 12.5),
            (1001, 1000, 0.1),
        ] {
            let percent = benchmark_regression_percent(median, Some(baseline));
            assert_eq!(percent, Some(limit));
            assert!(!exceeds_regression_limit(percent, limit));
            assert!(!exceeds_regression_limit(
                benchmark_regression_percent(median - 1, Some(baseline)),
                limit,
            ));
            assert!(exceeds_regression_limit(
                benchmark_regression_percent(median + 1, Some(baseline)),
                limit,
            ));
        }
    }

    #[test]
    fn regression_percent_preserves_improvements_and_optional_baselines() {
        assert_eq!(benchmark_regression_percent(1, None), None);
        assert_eq!(benchmark_regression_percent(1, Some(0)), None);
        assert_eq!(benchmark_regression_percent(0, Some(0)), None);
        for (median, baseline, expected) in [(0, 100, -100.0), (65, 100, -35.0), (100, 100, 0.0)] {
            let percent = benchmark_regression_percent(median, Some(baseline));
            assert_eq!(percent, Some(expected));
            assert!(!exceeds_regression_limit(percent, 0.0));
        }
    }

    #[test]
    fn regression_percent_retains_adjacent_large_u64_deltas() {
        let increase = benchmark_regression_percent(u64::MAX, Some(u64::MAX - 1));
        assert_eq!(increase, Some(100.0 / (u64::MAX - 1) as f64));
        assert!(exceeds_regression_limit(increase, 0.0));
        let decrease = benchmark_regression_percent(u64::MAX - 1, Some(u64::MAX));
        assert_eq!(decrease, Some(-100.0 / u64::MAX as f64));
        assert!(!exceeds_regression_limit(decrease, 0.0));
        assert_eq!(benchmark_regression_percent(0, Some(u64::MAX)), Some(-100.0));
        assert_eq!(
            benchmark_regression_percent(u64::MAX, Some(1)),
            Some((i128::from(u64::MAX) * 100 - 100) as f64),
        );
    }

    #[test]
    fn regression_message_preserves_ordinary_two_decimal_output() {
        let percent = benchmark_regression_percent(113, Some(100)).unwrap();
        assert!(exceeds_regression_limit(Some(percent), 10.0));
        assert_eq!(
            regression_limit_message(percent, 10.0),
            "benchmark regression 13.00% exceeds the accepted 10.00% threshold",
        );
    }

    #[test]
    fn regression_message_distinguishes_close_strict_failures() {
        let percent = benchmark_regression_percent(110, Some(100)).unwrap();
        assert!(exceeds_regression_limit(Some(percent), 9.999));
        assert_eq!(
            regression_limit_message(percent, 9.999),
            "benchmark regression 10% exceeds the accepted 9.999% threshold",
        );
        let adjacent = f64::from_bits(percent.to_bits() + 1);
        assert!(exceeds_regression_limit(Some(adjacent), percent));
        assert_eq!(
            regression_limit_message(adjacent, percent),
            format!("benchmark regression {adjacent}% exceeds the accepted {percent}% threshold"),
        );
        assert_ne!(adjacent.to_string(), percent.to_string());
    }

    #[test]
    fn regression_message_does_not_change_exact_tie_policy() {
        for (median, baseline, limit) in [(110, 100, 10.0), (135, 100, 35.0), (9, 8, 12.5)] {
            let percent = benchmark_regression_percent(median, Some(baseline));
            assert_eq!(percent, Some(limit));
            assert!(!exceeds_regression_limit(percent, limit));
        }
        assert_eq!(
            regression_limit_message(10.0, 10.0),
            "benchmark regression 10.00% exceeds the accepted 10.00% threshold",
        );
    }

    #[test]
    fn regression_percent_preserves_large_reducible_threshold_ties() {
        let baseline = 112_589_990_684_262_600_u64;
        assert_eq!(baseline % 100, 0);
        for limit in [5_u64, 10, 20, 25, 35, 50, 100] {
            let delta = (baseline / 100) * limit;
            let percent = benchmark_regression_percent(baseline + delta, Some(baseline));
            assert_eq!(percent, Some(limit as f64), "limit={limit}");
            assert!(!exceeds_regression_limit(percent, limit as f64));
            assert_eq!(
                benchmark_regression_percent(baseline - delta, Some(baseline)),
                Some(-(limit as f64)),
                "improvement={limit}",
            );
        }
        assert_eq!(
            benchmark_regression_percent(123_848_989_752_688_860, Some(baseline)),
            Some(10.0),
        );
    }

    #[test]
    fn regression_percent_preserves_large_reducible_fractional_ties() {
        let baseline = 112_589_990_684_262_600_u64;
        for (base, delta, limit) in [
            (baseline, baseline / 8, 12.5),
            (baseline * 5, (baseline * 5) / 1000, 0.1),
        ] {
            let percent = benchmark_regression_percent(base + delta, Some(base));
            assert_eq!(percent, Some(limit));
            assert!(!exceeds_regression_limit(percent, limit));
        }
    }

    #[test]
    fn regression_percent_preserves_positive_adjacent_rounding() {
        let baseline = 18_446_744_073_709_550_615_u64;
        let percent = benchmark_regression_percent(baseline + 1, Some(baseline)).unwrap();
        let expected = 5.421010862427522e-18_f64;
        assert_eq!(percent.to_bits(), expected.to_bits());
        assert!(exceeds_regression_limit(Some(percent), 0.0));
    }

    #[test]
    fn regression_percent_preserves_negative_adjacent_rounding() {
        let baseline = 18_446_744_073_709_550_615_u64;
        let percent = benchmark_regression_percent(baseline - 1, Some(baseline)).unwrap();
        let expected = -5.421010862427522e-18_f64;
        assert_eq!(percent.to_bits(), expected.to_bits());
        assert!(!exceeds_regression_limit(Some(percent), 0.0));
    }

    #[test]
    fn regression_percent_does_not_fail_one_tick_below_large_tie() {
        let percent = benchmark_regression_percent(
            396_316_767_208_603_746,
            Some(360_287_970_189_639_770),
        );
        assert_eq!(percent, Some(10.0));
        assert!(!exceeds_regression_limit(percent, 10.0));
    }

    #[test]
    fn regression_percent_rounds_halfway_values_to_even_in_both_directions() {
        let base = 1_u64 << 49;
        // Exact ratios are halfway between offsets 12/13 and 37/38 ulps
        // above 100. Even significands select offsets 12 and 38.
        for (ticks, ulps) in [(1, 12), (3, 38)] {
            let actual = benchmark_regression_percent(2 * base + ticks, Some(base)).unwrap();
            let expected = f64::from_bits(100.0_f64.to_bits() + ulps);
            assert_eq!(actual.to_bits(), expected.to_bits());
        }
        let base = 1_u64 << 50;
        for (ticks, ulps) in [(1, 12), (3, 38)] {
            let actual = benchmark_regression_percent(base / 2 - ticks, Some(base)).unwrap();
            let expected = -f64::from_bits(50.0_f64.to_bits() + ulps);
            assert_eq!(actual.to_bits(), expected.to_bits());
        }
    }

    #[test]
    fn regression_requires_samples_not_a_nonzero_median() {
        assert_eq!(sampled_regression_percent(&[], 0, Some(100_000)), None);
        assert_eq!(sampled_regression_percent(&[0], 0, Some(100_000)), Some(-100.0));
        assert_eq!(sampled_regression_percent(&[110], 110, Some(100)), Some(10.0));
        assert_eq!(sampled_regression_percent(&[0], 0, None), None);
    }

    #[test]
    fn failed_benchmarks_without_samples_omit_regression_with_matching_baseline() {
        let folder = tempfile::tempdir().expect("temporary project");
        let project = folder.path();
        std::fs::create_dir(project.join("src")).unwrap();
        std::fs::write(project.join("axiom.toml"), r#"[package]
name = "empty-sample"
version = "0.1.0"
[build]
entry = "src/fibonacci_bench.ax"
out_dir = "dist"
"#).unwrap();
        std::fs::write(project.join("axiom.lock"), r#"version = 1
[[package]]
name = "empty-sample"
version = "0.1.0"
source = "path"
"#).unwrap();
        std::fs::write(project.join("src/fibonacci_bench.ax"), "let =\n").unwrap();
        let baseline = project.join("baseline.json");
        std::fs::write(&baseline, serde_json::json!({
            "schema_version": super::BASELINE_SCHEMA_VERSION, "version": 1,
            "benches": [{"id": "src/fibonacci_bench", "median_ms": 100_000}]
        }).to_string()).unwrap();
        for warmup in [0, 1] {
            let report = run_benchmarks(project, &BenchOptions {
                warmup, iterations: 1, retries: 1, baseline: Some(baseline.clone()),
                max_regression_percent: 10.0, timeout: Duration::from_secs(1),
            }).expect("failure remains a benchmark result");
            assert_eq!(report.failed, 1);
            let result = &report.benches[0];
            assert!(!result.ok);
            assert!(result.samples_ms.is_empty());
            assert_eq!(result.baseline_median_ms, Some(100_000));
            assert_eq!(result.regression_percent, None);
            assert_eq!((result.median_ms, result.p95_ms), (0, 0));
            assert_eq!(result.variance_ms2, 0.0);
            assert_eq!(result.retries, 1);
            assert!(result.error.is_some());
            let error = result.error.as_deref().expect("parser failure diagnostic");
            assert!(error.contains("fibonacci_bench.ax"), "{error}");
            assert!(error.contains("let binding is missing ':'"), "{error}");
        }
    }

    #[test]
    fn retry_operation_reports_recovery_without_hiding_final_failures() {
        let mut attempts = 0;
        let recovered = retry_operation(2, || {
            attempts += 1;
            if attempts == 1 {
                Err(axiomc::diagnostics::Diagnostic::new("bench", "transient"))
            } else {
                Ok(17_u64)
            }
        })
        .expect("retry should recover");
        assert_eq!(recovered, (17, 1, true));

        let mut failures = 0;
        let error = retry_operation(1, || {
            failures += 1;
            Err::<u64, _>(axiomc::diagnostics::Diagnostic::new("bench", "permanent"))
        })
        .expect_err("permanent failure should remain visible");
        assert_eq!(failures, 2);
        assert_eq!(error.message, "permanent");
    }

    #[test]
    fn baseline_loader_rejects_empty_lists_and_ids_with_path() {
        let folder = tempfile::tempdir().expect("temporary baseline directory");
        let path = folder.path().join("baseline.json");
        for (benches, message) in [
            (serde_json::json!([]), "at least one entry"),
            (serde_json::json!([{"id": "", "median_ms": 1}]), "empty id"),
            (serde_json::json!([
                {"id": "good", "median_ms": 1}, {"id": "", "median_ms": 2}
            ]), "empty id"),
            (serde_json::json!([
                {"id": "same", "median_ms": 1}, {"id": "same", "median_ms": 2}
            ]), "duplicate ids or zero medians"),
            (serde_json::json!([{"id": "good", "median_ms": 0}]), "duplicate ids or zero medians"),
        ] {
            let source = serde_json::json!({
                "schema_version": super::BASELINE_SCHEMA_VERSION, "version": 1, "benches": benches
            });
            std::fs::write(&path, source.to_string()).expect("write baseline");
            let error = load_baseline(&path).expect_err("invalid baseline rejected");
            assert!(error.message.contains(message), "{}", error.message);
            assert!(error.message.contains(&path.display().to_string()));
            assert_eq!(error.path.as_deref(), path.to_str());
        }
    }

    #[test]
    fn baseline_loader_preserves_unmatched_and_whitespace_ids() {
        let folder = tempfile::tempdir().expect("temporary baseline directory");
        let path = folder.path().join("baseline.json");
        let source = serde_json::json!({
            "schema_version": super::BASELINE_SCHEMA_VERSION,
            "version": 1,
            "benches": [{"id": "unmatched", "median_ms": 7}, {"id": " ", "median_ms": 2}]
        });
        std::fs::write(&path, source.to_string()).expect("write baseline");
        let entries = load_baseline(&path).expect("schema-valid baseline accepted");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, "unmatched");
        assert_eq!(entries[0].median_ms, 7);
        assert_eq!(entries[1].id, " ");
        assert_eq!(entries[1].median_ms, 2);
    }

    #[test]
    fn checked_in_baseline_matches_its_versioned_schema() {
        let schema: Value = serde_json::from_str(include_str!(
            "../../../schemas/axiom-benchmark-baseline-v1.schema.json"
        ))
        .expect("benchmark baseline schema is JSON");
        let baseline: Value = serde_json::from_str(include_str!(
            "../../../benchmarks/baselines/axiomc-bench-v1.json"
        ))
        .expect("benchmark baseline fixture is JSON");
        jsonschema::validator_for(&schema)
            .expect("compile benchmark baseline schema")
            .validate(&baseline)
            .expect("baseline fixture matches schema");
    }

    #[test]
    fn benchmark_budget_tracks_the_requested_timeout() {
        let limits = RunLimits::benchmark(Duration::from_millis(1_500));
        assert_eq!(limits.timeout, Duration::from_millis(1_500));
        assert_eq!(limits.max_output_bytes, 1024 * 1024);
        assert_eq!(limits.max_cpu_seconds, 2);
    }

    #[test]
    fn benchmark_rejects_an_unbounded_timeout() {
        let error = run_benchmarks(
            Path::new("missing"),
            &BenchOptions {
                warmup: 0,
                iterations: 1,
                retries: 0,
                baseline: None,
                max_regression_percent: 20.0,
                timeout: Duration::ZERO,
            },
        )
        .expect_err("zero timeout should be rejected");
        assert!(error.message.contains("timeout must be greater than zero"));
    }
}
