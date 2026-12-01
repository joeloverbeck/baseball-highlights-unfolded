//! `desktop::run`, the harness's `subprocess.run(…, capture_output=True, timeout=…)`.
use baseball_tools::desktop::run;
use std::{process::Command, time::Duration};

#[test]
fn a_run_that_writes_more_than_a_pipe_holds_finishes_with_all_its_output() {
    // Four times a 64 KiB pipe on each stream, which a child blocks on unless read.
    let output = run(
        Command::new("sh").args([
            "-c",
            "head -c 262144 /dev/zero; head -c 262144 /dev/zero | tr '\\0' e >&2; exit 1",
        ]),
        Duration::from_secs(20),
    )
    .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, vec![0; 262_144]);
    assert_eq!(output.stderr, vec![b'e'; 262_144]);
}

#[test]
fn a_run_past_its_timeout_is_refused() {
    let error = run(Command::new("sleep").arg("10"), Duration::from_millis(200)).unwrap_err();
    assert!(error.to_string().contains("timed out after"), "{error:#}");
}
