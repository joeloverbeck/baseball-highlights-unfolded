//! Changed-test selection, pre-execution explanation, and exact pass accounting (#214).
use anyhow::Result;
use baseball_tools::select::{
    AccountedOutcome, PlanMode, SelectedTest, SelectionReport, Sources, Target, TargetRunOutput,
    TargetSpec, TestOutcome, TestRunner, WorkspaceLayout, analyse, discover_tests, execute_plan,
    parse_cargo_test_output, parse_libtest_output, render_accounting, render_plan,
    select_by_filters,
};
use std::collections::HashMap;

#[derive(Clone, Default)]
struct MemorySources {
    current: HashMap<String, String>,
    base: HashMap<String, String>,
}

impl MemorySources {
    fn both(mut self, path: &str, text: &str) -> Self {
        self.current.insert(path.into(), text.into());
        self.base.insert(path.into(), text.into());
        self
    }

    fn now(mut self, path: &str, text: &str) -> Self {
        self.current.insert(path.into(), text.into());
        self
    }

    fn was(mut self, path: &str, text: &str) -> Self {
        self.base.insert(path.into(), text.into());
        self
    }

    fn gone(mut self, path: &str) -> Self {
        self.current.remove(path);
        self
    }
}

impl Sources for MemorySources {
    fn current(&self, path: &str) -> Result<Option<String>> {
        Ok(self.current.get(path).cloned())
    }

    fn base(&self, path: &str) -> Result<Option<String>> {
        Ok(self.base.get(path).cloned())
    }

    fn present(&self, path: &str) -> Result<bool> {
        Ok(self.current.contains_key(path))
    }

    fn differs(&self, path: &str) -> Result<bool> {
        Ok(self.current.get(path) != self.base.get(path))
    }
}

// Synthetic workspace fixture layout (#214).
fn fixture_layout() -> WorkspaceLayout {
    WorkspaceLayout {
        root_package: "baseball-highlights-unfolded".into(),
        tools_package: "baseball-tools".into(),
        targets: vec![
            TargetSpec {
                target: Target::Lib,
                root_file: "src/lib.rs".into(),
                whole_crate_is_tests: false,
            },
            TargetSpec {
                target: Target::Test("alpha".into()),
                root_file: "tests/alpha.rs".into(),
                whole_crate_is_tests: true,
            },
            TargetSpec {
                target: Target::Test("beta".into()),
                root_file: "tests/beta.rs".into(),
                whole_crate_is_tests: true,
            },
            TargetSpec {
                target: Target::ToolsLib,
                root_file: "tools/src/lib.rs".into(),
                whole_crate_is_tests: false,
            },
        ],
    }
}

const LIB_RS: &str = r#"
pub fn score_runs(n: u8) -> u8 { n }

#[cfg(test)]
mod unit_tests {
    use super::score_runs;

    fn expected() -> u8 { 3 }

    #[test]
    fn scores_three() {
        assert_eq!(score_runs(3), expected());
    }

    #[test]
    fn scores_zero() {
        assert_eq!(score_runs(0), 0);
    }
}
"#;

const SUPPORT_RS: &str = r#"
pub fn shared_setup() -> u8 { 10 }
pub fn unused_by_beta() -> u8 { 20 }
"#;

const ALPHA_RS: &str = r#"
#[path = "support/helpers.rs"]
mod helpers;

fn leaf_helper() -> u8 { 1 }
fn middle_helper() -> u8 { leaf_helper() + 1 }

#[test]
fn alpha_direct() {
    assert_eq!(helpers::shared_setup(), 10);
}

#[test]
fn alpha_transitive() {
    assert_eq!(middle_helper(), 2);
}

#[test]
fn alpha_other() {
    assert_eq!(helpers::unused_by_beta(), 20);
}
"#;

const BETA_RS: &str = r#"
#[path = "support/helpers.rs"]
mod helpers;

#[test]
fn beta_uses_shared() {
    assert_eq!(helpers::shared_setup(), 10);
}

#[test]
fn beta_independent() {
    assert_eq!(2 + 2, 4);
}
"#;

const TOOLS_LIB_RS: &str = r#"
pub fn tool_fn() -> u8 { 1 }

#[cfg(test)]
mod resize_tests {
    #[test]
    #[ignore = "requires an isolated X11 display"]
    fn needs_display() {
        assert_eq!(1, 1);
    }
}
"#;

// Base sources for synthetic workspace fixture (#214).
fn base_sources() -> MemorySources {
    MemorySources::default()
        .both("src/lib.rs", LIB_RS)
        .both("tests/support/helpers.rs", SUPPORT_RS)
        .both("tests/alpha.rs", ALPHA_RS)
        .both("tests/beta.rs", BETA_RS)
        .both("tools/src/lib.rs", TOOLS_LIB_RS)
}

fn selected_pairs(report: &SelectionReport) -> Vec<(String, String)> {
    report
        .run
        .iter()
        .map(|s| (s.target.to_string(), s.name.clone()))
        .collect()
}

#[test]
fn changed_test_body_selects_only_that_test() {
    // Synthetic fixture path (#214).
    let after = BETA_RS.replace("assert_eq!(2 + 2, 4);", "assert_eq!(2 + 2, 4); let _ = 1;");
    let sources = base_sources().now("tests/beta.rs", &after);
    let report = analyse(&sources, &fixture_layout(), &["tests/beta.rs".into()]).unwrap();
    assert_eq!(
        selected_pairs(&report),
        vec![("test:beta".into(), "beta_independent".into())]
    );
    assert_eq!(report.run[0].reason, "body changed");
    assert!(report.uncertain.is_empty(), "{:?}", report.uncertain);
    assert!(report.other.is_empty(), "{:?}", report.other);
}

#[test]
fn new_test_is_selected_as_new_and_comment_only_change_selects_nothing() {
    // Synthetic fixture paths (#214).
    let with_new = format!("{BETA_RS}\n#[test]\nfn beta_added() {{ assert!(true); }}\n");
    let sources = base_sources().now("tests/beta.rs", &with_new);
    let report = analyse(&sources, &fixture_layout(), &["tests/beta.rs".into()]).unwrap();
    assert_eq!(
        selected_pairs(&report),
        vec![("test:beta".into(), "beta_added".into())]
    );
    assert_eq!(report.run[0].reason, "new test");

    // Formatting/comment-only edit on synthetic fixture path (#214).
    let comment_only = BETA_RS.replace(
        "fn beta_independent() {",
        "// formatting/comment tweak\nfn beta_independent()\n{",
    );
    let sources = base_sources().now("tests/beta.rs", &comment_only);
    let report = analyse(&sources, &fixture_layout(), &["tests/beta.rs".into()]).unwrap();
    assert!(report.run.is_empty(), "{:?}", report.run);
    assert!(report.uncertain.is_empty(), "{:?}", report.uncertain);
}

#[test]
fn transitive_and_shared_helper_changes_select_all_reaching_tests_without_false_uncertain() {
    // Transitive helper in one integration test target (#214).
    let after_alpha = ALPHA_RS.replace(
        "fn leaf_helper() -> u8 { 1 }",
        "fn leaf_helper() -> u8 { 9 }",
    );
    let sources = base_sources().now("tests/alpha.rs", &after_alpha);
    let report = analyse(&sources, &fixture_layout(), &["tests/alpha.rs".into()]).unwrap();
    assert_eq!(
        selected_pairs(&report),
        vec![("test:alpha".into(), "alpha_transitive".into())]
    );
    assert!(
        report.run[0].reason.contains("leaf_helper"),
        "{}",
        report.run[0].reason
    );
    assert!(report.uncertain.is_empty(), "{:?}", report.uncertain);

    // Shared helper used by only one of two targets that import it (#214):
    // must NOT emit a false "no test names it" uncertain warning from beta.
    let after_support = SUPPORT_RS.replace(
        "unused_by_beta() -> u8 { 20 }",
        "unused_by_beta() -> u8 { 21 }",
    );
    let sources = base_sources().now("tests/support/helpers.rs", &after_support);
    let report = analyse(
        &sources,
        &fixture_layout(),
        &["tests/support/helpers.rs".into()],
    )
    .unwrap();
    assert_eq!(
        selected_pairs(&report),
        vec![("test:alpha".into(), "alpha_other".into())]
    );
    assert!(
        report.run[0].reason.contains("unused_by_beta"),
        "{}",
        report.run[0].reason
    );
    assert!(report.uncertain.is_empty(), "{:?}", report.uncertain);

    // Shared helper used by both alpha and beta (#214).
    let after_both =
        SUPPORT_RS.replace("shared_setup() -> u8 { 10 }", "shared_setup() -> u8 { 11 }");
    let sources = base_sources().now("tests/support/helpers.rs", &after_both);
    let report = analyse(
        &sources,
        &fixture_layout(),
        &["tests/support/helpers.rs".into()],
    )
    .unwrap();
    assert_eq!(
        selected_pairs(&report),
        vec![
            ("test:alpha".into(), "alpha_direct".into()),
            ("test:beta".into(), "beta_uses_shared".into()),
        ]
    );
    assert!(report.uncertain.is_empty(), "{:?}", report.uncertain);
}

#[test]
fn any_change_selects_every_test_of_a_target_that_runs_git_ls_files() {
    // tests/named_paths.rs checks every tracked file, so any change can fail it; in #327 a
    // probe naming missing paths was first caught by a delivery run. Synthetic fixture
    // paths (#327).
    const GAMMA_RS: &str = r#"
#[path = "gamma_support/scan.rs"]
mod scan;

#[test]
fn named_paths_exist() {
    assert!(!scan::tracked().is_empty());
}

#[test]
fn lists_nothing_else() {
    assert_eq!(1, 1);
}
"#;
    const GAMMA_SCAN_RS: &str = r#"
pub fn tracked() -> Vec<String> {
    let out = std::process::Command::new("git").args(["ls-files"]).output().unwrap();
    String::from_utf8(out.stdout).unwrap().lines().map(String::from).collect()
}
"#;
    // Names ls-files only in a comment and inside a longer string: not a scanner.
    const DELTA_RS: &str = r#"
// Unlike ls-files, this reads one file.
#[test]
fn reads_one_file() {
    assert_eq!("no ls-files here".len(), 16);
}
"#;
    let mut layout = fixture_layout();
    for name in ["gamma", "delta"] {
        layout.targets.push(TargetSpec {
            target: Target::Test(name.into()),
            root_file: format!("tests/{name}.rs"),
            whole_crate_is_tests: true,
        });
    }
    // A library whose production code runs git ls-files is not a scanner: only test
    // targets are (synthetic fixture paths, #327).
    let lib = format!("{LIB_RS}\npub fn files() -> [&'static str; 1] {{ [\"ls-files\"] }}\n");
    let base = base_sources()
        .both("src/lib.rs", &lib)
        .both("tests/gamma.rs", GAMMA_RS)
        .both("tests/gamma_support/scan.rs", GAMMA_SCAN_RS)
        .both("tests/delta.rs", DELTA_RS)
        .both("docs/agents/notes.md", "# Notes\n");
    let scanners = vec![
        ("test:gamma".to_string(), "lists_nothing_else".to_string()),
        ("test:gamma".to_string(), "named_paths_exist".to_string()),
    ];

    // A change outside test sources (synthetic fixture paths, #327).
    let sources = base
        .clone()
        .now("docs/agents/notes.md", "# Notes, revised\n");
    let report = analyse(&sources, &layout, &["docs/agents/notes.md".into()]).unwrap();
    assert_eq!(selected_pairs(&report), scanners);
    assert!(
        report
            .run
            .iter()
            .all(|s| s.reason.contains("tests/gamma.rs")
                && s.reason.contains("docs/agents/notes.md")),
        "{:?}",
        report.run
    );

    // A deletion alone (synthetic fixture paths, #327).
    let sources = base.clone().gone("docs/agents/notes.md");
    let report = analyse(&sources, &layout, &["docs/agents/notes.md".into()]).unwrap();
    assert_eq!(selected_pairs(&report), scanners);

    // A change inside test sources selects what it reaches and the scanners (synthetic
    // fixture paths, #327).
    let changed = ALPHA_RS.replace(
        "assert_eq!(middle_helper(), 2);",
        "assert_eq!(middle_helper(), 2 + 0);",
    );
    let sources = base.now("tests/alpha.rs", &changed);
    let report = analyse(&sources, &layout, &["tests/alpha.rs".into()]).unwrap();
    let mut expected = vec![("test:alpha".to_string(), "alpha_transitive".to_string())];
    expected.extend(scanners);
    assert_eq!(selected_pairs(&report), expected);
}

#[test]
fn inline_cfg_test_changes_select_unit_tests_while_game_code_changes_are_reported_in_other() {
    // Editing only inside #[cfg(test)] selects only the reaching unit test (#214).
    let test_only = LIB_RS.replace("fn expected() -> u8 { 3 }", "fn expected() -> u8 { 4 }");
    let sources = base_sources().now("src/lib.rs", &test_only);
    let report = analyse(&sources, &fixture_layout(), &["src/lib.rs".into()]).unwrap();
    assert_eq!(
        selected_pairs(&report),
        vec![("lib".into(), "unit_tests::scores_three".into())]
    );
    assert!(report.other.is_empty(), "{:?}", report.other);

    // Editing game code outside #[cfg(test)] reports src/lib.rs in `other` (#214).
    let game_only = LIB_RS.replace(
        "pub fn score_runs(n: u8) -> u8 { n }",
        "pub fn score_runs(n: u8) -> u8 { n + 1 }",
    );
    let sources = base_sources().now("src/lib.rs", &game_only);
    let report = analyse(&sources, &fixture_layout(), &["src/lib.rs".into()]).unwrap();
    assert!(report.run.is_empty(), "{:?}", report.run);
    assert_eq!(report.other, vec!["src/lib.rs"]);
}

#[test]
fn ignored_test_changes_are_separated_from_runnable_cpu_tests() {
    // Synthetic fixture path (#214).
    let after = TOOLS_LIB_RS.replace("assert_eq!(1, 1);", "assert_eq!(2, 2);");
    let sources = base_sources().now("tools/src/lib.rs", &after);
    let report = analyse(&sources, &fixture_layout(), &["tools/src/lib.rs".into()]).unwrap();
    assert!(report.run.is_empty(), "{:?}", report.run);
    assert_eq!(report.ignored.len(), 1);
    assert_eq!(report.ignored[0].target, Target::ToolsLib);
    assert_eq!(report.ignored[0].name, "resize_tests::needs_display");
    assert_eq!(report.ignored[0].reason, "body changed");
}

#[test]
fn uncertain_changes_report_deleted_files_trait_impls_globs_mod_decls_and_unreferenced_helpers() {
    // Deleted file (#214).
    let sources = base_sources()
        .was("tests/old_fixture.rs", "#[test] fn old() {}")
        .gone("tests/old_fixture.rs");
    let report = analyse(
        &sources,
        &fixture_layout(),
        &["tests/old_fixture.rs".into()],
    )
    .unwrap();
    assert!(
        report
            .uncertain
            .iter()
            .any(|u| u.contains("tests/old_fixture.rs was deleted")),
        "{:?}",
        report.uncertain
    );
    assert!(report.other.contains(&"tests/old_fixture.rs".to_string()));

    // Changed trait impl (`Drop`) (#214).
    let with_drop =
        format!("{BETA_RS}\nstruct Guard;\nimpl Drop for Guard {{ fn drop(&mut self) {{}} }}");
    let changed_drop =
        with_drop.replace("fn drop(&mut self) {}", "fn drop(&mut self) { let _ = 1; }");
    let sources = base_sources()
        .was("tests/beta.rs", &with_drop)
        .now("tests/beta.rs", &changed_drop);
    let report = analyse(&sources, &fixture_layout(), &["tests/beta.rs".into()]).unwrap();
    assert!(
        report
            .uncertain
            .iter()
            .any(|u| u.contains("impl Drop for Guard")),
        "{:?}",
        report.uncertain
    );

    // Removed trait impl (#214).
    let sources = base_sources()
        .was("tests/beta.rs", &with_drop)
        .now("tests/beta.rs", BETA_RS);
    let report = analyse(&sources, &fixture_layout(), &["tests/beta.rs".into()]).unwrap();
    assert!(
        report
            .uncertain
            .iter()
            .any(|u| u.contains("removed `drop` in `impl Drop for Guard`")),
        "{:?}",
        report.uncertain
    );

    // Glob import and changed `mod` declaration (#214).
    let glob_and_mod = BETA_RS
        .replace(
            "#[path = \"support/helpers.rs\"]",
            "#[cfg(unix)]\n#[path = \"support/helpers.rs\"]",
        )
        .replace("mod helpers;", "mod helpers;\nuse helpers::*;");
    let sources = base_sources().now("tests/beta.rs", &glob_and_mod);
    let report = analyse(&sources, &fixture_layout(), &["tests/beta.rs".into()]).unwrap();
    let uncertain = report.uncertain.join("\n");
    assert!(
        uncertain.contains("changed outside its named items"),
        "{uncertain}"
    );
    assert!(
        uncertain.contains("the declaration of module `helpers` changed"),
        "{uncertain}"
    );

    // Unreferenced helper changed (#214).
    let with_orphan = format!("{SUPPORT_RS}\npub fn orphan_helper() -> u8 {{ 99 }}\n");
    let sources = base_sources().now("tests/support/helpers.rs", &with_orphan);
    let report = analyse(
        &sources,
        &fixture_layout(),
        &["tests/support/helpers.rs".into()],
    )
    .unwrap();
    assert!(report.run.is_empty(), "{:?}", report.run);
    assert!(
        report
            .uncertain
            .iter()
            .any(|u| u.contains("orphan_helper") && u.contains("no test's code names it")),
        "{:?}",
        report.uncertain
    );
}

#[test]
fn renamed_import_and_out_of_line_cfg_test_support_select_reaching_tests() {
    // Out-of-line #[cfg(test)] support module in a binary crate (like src/tabletop/test_support.rs) (#214).
    let main_rs = "mod tabletop;\nfn main() {}";
    let tabletop_mod = "#[cfg(test)]\nmod test_support;\nmod controls;";
    let support_base = "pub(super) fn boot() -> u8 { 1 }";
    let support_after = "pub(super) fn boot() -> u8 { 2 }";
    let controls_rs = "pub fn click() {}\n#[cfg(test)]\nmod runner_tests;";
    let runner_tests_rs = "use crate::tabletop::test_support::boot as start_app;\n#[test]\nfn runs_click() { assert_eq!(start_app(), 1); }\n#[test]\nfn static_check() { assert!(true); }";
    let layout = WorkspaceLayout {
        root_package: "game".into(),
        tools_package: "tools".into(),
        targets: vec![TargetSpec {
            target: Target::Bin("game".into()),
            root_file: "src/main.rs".into(),
            whole_crate_is_tests: false,
        }],
    };
    let sources = MemorySources::default()
        .both("src/main.rs", main_rs)
        .both("src/tabletop/mod.rs", tabletop_mod)
        .was("src/tabletop/test_support.rs", support_base)
        .now("src/tabletop/test_support.rs", support_after)
        .both("src/tabletop/controls.rs", controls_rs)
        .both("src/tabletop/controls/runner_tests.rs", runner_tests_rs);

    let report = analyse(&sources, &layout, &["src/tabletop/test_support.rs".into()]).unwrap();
    assert_eq!(
        selected_pairs(&report),
        vec![(
            "bin:game".into(),
            "tabletop::controls::runner_tests::runs_click".into()
        )]
    );
    assert!(report.other.is_empty(), "{:?}", report.other);
    assert!(report.uncertain.is_empty(), "{:?}", report.uncertain);
}

#[test]
fn explicit_selectors_match_and_refuse_misspelled_or_ignored_only_selectors() {
    let sources = base_sources();
    let entries = discover_tests(&sources, &fixture_layout()).unwrap();

    // Substring match across targets.
    let report = select_by_filters(&entries, &["scores_".into()], false).unwrap();
    assert_eq!(
        selected_pairs(&report),
        vec![
            ("lib".into(), "unit_tests::scores_three".into()),
            ("lib".into(), "unit_tests::scores_zero".into()),
        ]
    );
    assert!(report.run[0].reason.contains("scores_"));

    // Target-qualified exact match.
    let report =
        select_by_filters(&entries, &["test:beta::beta_independent".into()], true).unwrap();
    assert_eq!(
        selected_pairs(&report),
        vec![("test:beta".into(), "beta_independent".into())]
    );

    // Exact match rejects substring.
    let err = select_by_filters(&entries, &["beta_ind".into()], true).unwrap_err();
    assert!(
        err.to_string().contains("beta_ind"),
        "expected misspelled/non-exact selector in error: {err}"
    );

    // One misspelled selector alongside a valid selector MUST still fail.
    let err = select_by_filters(
        &entries,
        &["beta_independent".into(), "does_not_exist_typo".into()],
        false,
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("does_not_exist_typo"),
        "expected misspelled selector in error: {err}"
    );

    // Selector matching only an #[ignore] test MUST fail with clear explanation.
    let err = select_by_filters(&entries, &["needs_display".into()], false).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("needs_display") && msg.contains("ignored"),
        "{msg}"
    );

    // Empty selector list MUST fail.
    assert!(select_by_filters(&entries, &[], false).is_err());
}

#[test]
fn pre_execution_plan_names_tests_reasons_uncertain_other_and_focused_scope_disclosure() {
    // Synthetic fixture path (#214).
    let after_alpha = ALPHA_RS.replace(
        "fn leaf_helper() -> u8 { 1 }",
        "fn leaf_helper() -> u8 { 9 }",
    );
    let after_lib = LIB_RS.replace(
        "pub fn score_runs(n: u8) -> u8 { n }",
        "pub fn score_runs(n: u8) -> u8 { n + 1 }",
    );
    let sources = base_sources()
        .now("tests/alpha.rs", &after_alpha)
        .now("src/lib.rs", &after_lib)
        .was("tests/gone.rs", "#[test] fn old() {}")
        .gone("tests/gone.rs");
    let report = analyse(
        &sources,
        &fixture_layout(),
        &[
            "tests/alpha.rs".into(),
            "src/lib.rs".into(),
            "tests/gone.rs".into(),
        ],
    )
    .unwrap();

    // Render plan for synthetic fixture paths (#214).
    let rendered = render_plan(
        &report,
        &PlanMode::ChangedSince {
            base: "origin/main".into(),
            working_tree_dirty: true,
        },
    );
    assert!(rendered.contains("origin/main"), "{rendered}");
    assert!(rendered.contains("test:alpha"), "{rendered}");
    assert!(rendered.contains("alpha_transitive"), "{rendered}");
    assert!(rendered.contains("leaf_helper"), "{rendered}");
    assert!(rendered.contains("tests/gone.rs was deleted"), "{rendered}");
    assert!(rendered.contains("src/lib.rs"), "{rendered}");
    assert!(
        rendered.contains("ONLY the named tests")
            && rendered.contains("do not discharge")
            && rendered.contains("equipped-machine"),
        "missing focused scope disclosure:\n{rendered}"
    );
}

struct StubRunner {
    responses: HashMap<Target, TargetRunOutput>,
}

impl TestRunner for StubRunner {
    fn run_target(&self, target: &Target, _exact_names: &[String]) -> Result<TargetRunOutput> {
        Ok(self
            .responses
            .get(target)
            .cloned()
            .unwrap_or(TargetRunOutput {
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            }))
    }
}

#[test]
fn libtest_parser_extracts_exact_outcomes_and_ignores_captured_failure_stdout() {
    let stdout = "\
running 4 tests
test a::passes ... ok
test a::panics_ok - should panic ... ok
test a::skipped ... ignored, requires X11
test a::breaks ... FAILED

failures:

---- a::breaks stdout ----
test a::breaks ... ok
assertion failed: left == right

failures:
    a::breaks

test result: FAILED. 2 passed; 1 failed; 1 ignored; 0 measured; 5 filtered out; finished in 0.01s
";
    let parsed = parse_libtest_output(stdout);
    assert_eq!(parsed.len(), 4, "{parsed:?}");
    assert_eq!(parsed.get("a::passes"), Some(&TestOutcome::Ok));
    assert_eq!(parsed.get("a::panics_ok"), Some(&TestOutcome::Ok));
    assert_eq!(parsed.get("a::skipped"), Some(&TestOutcome::Ignored));
    // Must NOT be spoofed by `test a::breaks ... ok` printed inside failure stdout!
    assert_eq!(parsed.get("a::breaks"), Some(&TestOutcome::Failed));
}

#[test]
fn libtest_parser_preserves_identically_named_tests_across_multiple_binaries() {
    // 1. Inline Cargo suite headers in combined output (#214 / #216).
    let combined = "\
     Running unittests src/lib.rs (target/debug/deps/game-111)
running 1 test
test smoke ... FAILED

failures:

---- smoke stdout ----
running 1 test
test smoke ... ok
assertion failed

failures:
    smoke

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
     Running tests/buy_round.rs (target/debug/deps/buy_round-222)
running 1 test
test smoke ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
";
    let parsed = parse_libtest_output(combined);
    assert_eq!(parsed.len(), 2, "{parsed:?}");
    assert_eq!(
        parsed.get("unittests src/lib.rs::smoke"),
        Some(&TestOutcome::Failed)
    );
    assert_eq!(
        parsed.get("tests/buy_round.rs::smoke"),
        Some(&TestOutcome::Ok)
    );

    // 2. Separate stdout + stderr from `cargo test` (where Cargo writes `Running ...` to stderr) (#214 / #216).
    let stdout_only = "\
running 1 test
test smoke ... FAILED

failures:
    smoke

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

running 1 test
test smoke ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
";
    let stderr_headers = "\
     Running unittests src/lib.rs (target/debug/deps/game-111)
     Running tests/buy_round.rs (target/debug/deps/buy_round-222)
";
    let paired = parse_cargo_test_output(stdout_only, stderr_headers);
    assert_eq!(paired.len(), 2, "{paired:?}");
    assert_eq!(
        paired.get("unittests src/lib.rs::smoke"),
        Some(&TestOutcome::Failed)
    );
    assert_eq!(
        paired.get("tests/buy_round.rs::smoke"),
        Some(&TestOutcome::Ok)
    );

    // 3. Even without stderr headers, block 2 `ok` MUST NOT overwrite block 1 `FAILED` (#214 / #216).
    let unpaired = parse_libtest_output(stdout_only);
    assert_eq!(unpaired.len(), 2, "{unpaired:?}");
    assert_eq!(
        unpaired
            .values()
            .filter(|&&o| o == TestOutcome::Failed)
            .count(),
        1,
        "{unpaired:?}"
    );
    assert_eq!(
        unpaired.values().filter(|&&o| o == TestOutcome::Ok).count(),
        1,
        "{unpaired:?}"
    );
}

#[test]
fn accounting_passes_only_when_exact_expected_set_finishes_ok() {
    let selected = vec![
        SelectedTest {
            target: Target::Test("alpha".into()),
            name: "alpha_direct".into(),
            reason: "body changed".into(),
        },
        SelectedTest {
            target: Target::Test("beta".into()),
            name: "beta_uses_shared".into(),
            reason: "reaches `shared_setup`".into(),
        },
    ];
    let mut responses = HashMap::new();
    responses.insert(
        Target::Test("alpha".into()),
        TargetRunOutput {
            exit_code: Some(0),
            stdout:
                "running 1 test\ntest alpha_direct ... ok\n\ntest result: ok. 1 passed; 0 failed;\n"
                    .into(),
            stderr: String::new(),
        },
    );
    responses.insert(
        Target::Test("beta".into()),
        TargetRunOutput {
            exit_code: Some(0),
            stdout: "running 1 test\ntest beta_uses_shared ... ok\n\ntest result: ok. 1 passed; 0 failed;\n".into(),
            stderr: String::new(),
        },
    );
    let runner = StubRunner { responses };

    let accounting = execute_plan(&selected, &runner).unwrap();
    assert!(accounting.passed(), "{accounting:?}");
    let summary = render_accounting(&accounting);
    assert!(
        summary.contains("alpha_direct") && summary.contains("ok"),
        "{summary}"
    );
    assert!(
        summary.contains("beta_uses_shared") && summary.contains("ok"),
        "{summary}"
    );
    assert!(
        summary.contains("2 passed, 0 failed, 0 ignored, 0 missing"),
        "{summary}"
    );
    assert!(summary.contains("ONLY the"), "{summary}");
}

#[test]
fn accounting_fails_when_underlying_process_exits_zero_with_zero_or_missing_tests() {
    let selected = vec![
        SelectedTest {
            target: Target::Test("alpha".into()),
            name: "alpha_direct".into(),
            reason: "body changed".into(),
        },
        SelectedTest {
            target: Target::Test("alpha".into()),
            name: "alpha_other".into(),
            reason: "body changed".into(),
        },
    ];

    // Case 1: underlying process exits 0 after running 0 tests!
    let mut zero_responses = HashMap::new();
    zero_responses.insert(
        Target::Test("alpha".into()),
        TargetRunOutput {
            exit_code: Some(0),
            stdout: "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out;\n".into(),
            stderr: String::new(),
        },
    );
    let accounting = execute_plan(
        &selected,
        &StubRunner {
            responses: zero_responses,
        },
    )
    .unwrap();
    assert!(!accounting.passed(), "exit 0 with 0 tests MUST fail");
    assert!(
        accounting
            .tests
            .iter()
            .all(|t| t.outcome == AccountedOutcome::Missing),
        "{accounting:?}"
    );
    let rendered = render_accounting(&accounting);
    assert!(rendered.contains("0 tests"), "{rendered}");
    assert!(rendered.contains("MISSING"), "{rendered}");

    // Case 2: underlying process exits 0 after running only 1 of 2 expected tests!
    let mut partial_responses = HashMap::new();
    partial_responses.insert(
        Target::Test("alpha".into()),
        TargetRunOutput {
            exit_code: Some(0),
            stdout:
                "running 1 test\ntest alpha_direct ... ok\n\ntest result: ok. 1 passed; 0 failed;\n"
                    .into(),
            stderr: String::new(),
        },
    );
    let accounting = execute_plan(
        &selected,
        &StubRunner {
            responses: partial_responses,
        },
    )
    .unwrap();
    assert!(!accounting.passed(), "missing expected test MUST fail");
    assert_eq!(accounting.tests[0].outcome, AccountedOutcome::Ok);
    assert_eq!(accounting.tests[1].outcome, AccountedOutcome::Missing);

    // Case 3: underlying process reports FAILED or ignored!
    let mut failed_responses = HashMap::new();
    failed_responses.insert(
        Target::Test("alpha".into()),
        TargetRunOutput {
            exit_code: Some(101),
            stdout: "running 2 tests\ntest alpha_direct ... FAILED\ntest alpha_other ... ignored\n\ntest result: FAILED.\n".into(),
            stderr: String::new(),
        },
    );
    let accounting = execute_plan(
        &selected,
        &StubRunner {
            responses: failed_responses,
        },
    )
    .unwrap();
    assert!(!accounting.passed());
    assert_eq!(accounting.tests[0].outcome, AccountedOutcome::Failed);
    assert_eq!(accounting.tests[1].outcome, AccountedOutcome::Ignored);

    // Case 4: empty expected selection refused before execution!
    let empty_runner = StubRunner {
        responses: HashMap::new(),
    };
    assert!(execute_plan(&[], &empty_runner).is_err());
}
