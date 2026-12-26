//! How a finished child process ended: exit code or terminating signal.

use std::process::ExitStatus;

/// The signal that terminated a child process, when the platform reports one.
fn terminating_signal(status: &ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        std::os::unix::process::ExitStatusExt::signal(status)
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

/// Exit code to report for a finished child: its own code, or the shell
/// convention `128 + signal` when it was killed by a signal. A signal death
/// must stay distinguishable from a program that chose to exit 1.
pub(super) fn run_exit_code(status: &ExitStatus) -> i32 {
    status
        .code()
        .or_else(|| terminating_signal(status).map(|signal| 128 + signal))
        .unwrap_or(1)
}

fn signal_name(signal: i32) -> String {
    #[cfg(unix)]
    {
        let name = match signal {
            libc::SIGHUP => "SIGHUP",
            libc::SIGINT => "SIGINT",
            libc::SIGQUIT => "SIGQUIT",
            libc::SIGILL => "SIGILL",
            libc::SIGTRAP => "SIGTRAP",
            libc::SIGABRT => "SIGABRT",
            libc::SIGBUS => "SIGBUS",
            libc::SIGFPE => "SIGFPE",
            libc::SIGKILL => "SIGKILL",
            libc::SIGUSR1 => "SIGUSR1",
            libc::SIGSEGV => "SIGSEGV",
            libc::SIGUSR2 => "SIGUSR2",
            libc::SIGPIPE => "SIGPIPE",
            libc::SIGALRM => "SIGALRM",
            libc::SIGTERM => "SIGTERM",
            libc::SIGSYS => "SIGSYS",
            _ => return format!("signal {signal}"),
        };
        format!("{name} ({signal})")
    }
    #[cfg(not(unix))]
    {
        format!("signal {signal}")
    }
}

fn signal_termination_message(binary: &str, signal: i32) -> String {
    format!(
        "run: {binary} was terminated by {}; exit code {}",
        signal_name(signal),
        128 + signal
    )
}

/// How a failed test process ended, for diagnostics.
pub(super) fn exit_description(status: &ExitStatus) -> String {
    match (status.code(), terminating_signal(status)) {
        (Some(code), _) => format!("exited with status {code}"),
        (None, Some(signal)) => format!("was terminated by {}", signal_name(signal)),
        (None, None) => "exited with status 1".to_owned(),
    }
}

/// Reports a signal death on axiomc's own stderr. `run --json` keeps its
/// envelope on stdout, so the signal is visible there only through the
/// conventional `128 + signal` exit code.
pub(super) fn report_signal_termination(binary: &str, status: &ExitStatus) {
    if let Some(signal) = terminating_signal(status) {
        eprintln!("{}", signal_termination_message(binary, signal));
    }
}

/// A declared expected stderr only legitimizes a VOLUNTARY nonzero exit code.
/// Signal termination has no exit code and is never an expected runtime
/// failure, even when the captured stderr matches the expectation (#1784).
pub(super) fn is_expected_runtime_failure(status: &ExitStatus, has_expected_stderr: bool) -> bool {
    has_expected_stderr && status.code().is_some_and(|code| code != 0)
}

#[cfg(all(test, unix))]
mod expected_runtime_failure_tests {
    use super::is_expected_runtime_failure;
    use std::process::ExitStatus;

    #[cfg(unix)]
    fn status_from_raw(raw: i32) -> ExitStatus {
        std::os::unix::process::ExitStatusExt::from_raw(raw)
    }

    #[cfg(unix)]
    #[test]
    fn signal_death_with_declared_stderr_is_rejected() {
        // SIGTERM (15), SIGKILL (9), SIGSEGV (11): no exit code, so a declared
        // (even empty) expected stderr never legitimizes a signal death.
        for signal in [15, 9, 11] {
            assert!(!is_expected_runtime_failure(&status_from_raw(signal), true));
            assert!(!is_expected_runtime_failure(&status_from_raw(signal), false));
        }
    }

    #[cfg(unix)]
    #[test]
    fn voluntary_nonzero_with_declared_stderr_is_accepted() {
        assert!(is_expected_runtime_failure(&status_from_raw(1 << 8), true));
        // Ordinary voluntary 143 keeps the expected-failure semantics.
        assert!(is_expected_runtime_failure(&status_from_raw(143 << 8), true));
    }

    #[cfg(unix)]
    #[test]
    fn zero_exit_and_missing_expectation_are_rejected() {
        assert!(!is_expected_runtime_failure(&status_from_raw(0), true));
        assert!(!is_expected_runtime_failure(&status_from_raw(1 << 8), false));
        assert!(!is_expected_runtime_failure(&status_from_raw(143 << 8), false));
    }

    #[cfg(unix)]
    #[test]
    fn voluntary_143_and_sigterm_differ_by_exit_code_provenance() {
        let voluntary = status_from_raw(143 << 8);
        let sigterm = status_from_raw(15);
        assert_eq!(voluntary.code(), Some(143));
        assert_eq!(sigterm.code(), None);
        assert!(is_expected_runtime_failure(&voluntary, true));
        assert!(!is_expected_runtime_failure(&sigterm, true));
    }
}
