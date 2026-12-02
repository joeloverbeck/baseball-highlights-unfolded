//! `scripts/rules` starts its output with the IDs asked for and ends it with the IDs
//! it printed, so output cut short by a capped pipe, such as `| head -c`, shows by
//! its missing last line (#143 and #167 retros).
use std::{path::Path, process::Command};

fn rules(ids: &[&str]) -> (bool, String) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/rules");
    let output = Command::new(script).args(ids).output().unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

#[test]
fn the_last_line_names_every_rule_printed() {
    let (passed, text) = rules(&["OPS-3", "OPS-5"]);

    assert!(passed);
    assert!(text.starts_with("Rules: OPS-3 OPS-5\n### OPS-3 "));
    assert_eq!(text.lines().last(), Some("End of rules: OPS-3 OPS-5"));
}

#[test]
fn a_missing_rule_is_left_out_of_the_last_line_and_fails() {
    let (passed, text) = rules(&["OPS-3", "NOPE-1"]);

    assert!(!passed);
    assert_eq!(text.lines().next(), Some("Rules: OPS-3 NOPE-1"));
    assert_eq!(text.lines().last(), Some("End of rules: OPS-3"));
}
