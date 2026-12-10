//! Changed-test selection, pre-execution explanation, and exact pass accounting for
//! `scripts/check` (#214).
//!
//! Designed so follow-up delivery classification and prior-evidence reuse can build
//! directly on the same [`Sources`], [`WorkspaceLayout`], [`SelectionReport`], and
//! accounting types.
pub mod accounting;
pub mod analyse;
pub(crate) mod ast;
pub mod git;
pub mod lint;
pub mod plan;

pub use accounting::{
    AccountedOutcome, AccountedTest, AccountingReport, CargoRunner, TargetRunOutput, TestOutcome,
    TestRunner, execute_plan, parse_cargo_test_output, parse_libtest_output, render_accounting,
};
pub(crate) use accounting::{LibtestBlockState, LibtestLine, is_suite_header};
pub use analyse::{
    SelectedTest, SelectionReport, Sources, Target, TargetSpec, TestEntry, WorkspaceLayout,
    analyse, discover_tests,
};
pub use git::{GitSources, changed_paths_since, repo_root, resolve_commit, working_tree_dirty};
pub use plan::{FOCUSED_SCOPE_DISCLOSURE, PlanMode, render_plan, select_by_filters};

use crate::delivery::{
    self, DeliveryArgs, DeliveryFingerprint, EVIDENCE_SCHEMA_VERSION, EvidenceRecord,
    EvidenceScope, HostEnvironmentProbe, JobStatus, write_evidence_record,
};
use anyhow::{Result, bail};
use clap::{ArgAction, Args as ClapArgs};
use std::path::PathBuf;
use std::process::ExitCode;

/// Focused changed-test selection, delivery-mode verification, and exact pass accounting
/// behind `scripts/check`.
#[derive(ClapArgs)]
#[command(
    about = "Run focused changed/selected tests or delivery-mode verification with exact accounting.",
    after_help = "Run `scripts/check` with no arguments for the full display-independent CI suite."
)]
pub struct Args {
    /// Select tests whose code or reachable test helpers changed since REV.
    #[arg(
        long = "changed-since",
        value_name = "REV",
        conflicts_with_all = ["select", "delivery"]
    )]
    pub changed_since: Option<String>,

    /// Select tests explicitly by name or `<target>::<name>` selector.
    #[arg(
        long = "select",
        value_name = "SELECTOR",
        num_args = 1..,
        action = ArgAction::Append,
        conflicts_with_all = ["changed_since", "delivery"]
    )]
    pub select: Vec<String>,

    /// Match `--select` selectors by exact test name (or exact `<target>::<name>`).
    #[arg(long = "exact", requires = "select")]
    pub exact: bool,

    /// Run delivery-mode verification (hosted CI + equipped-machine native impact & accounting).
    #[arg(long = "delivery", conflicts_with_all = ["changed_since", "select"])]
    pub delivery: bool,

    /// Base revision to classify delivery impact against (requires `--delivery`).
    #[arg(long = "base", value_name = "REV", requires = "delivery")]
    pub base: Option<String>,

    /// Bypass comparison-based skips (and prior evidence) and run the complete required delivery suite fresh.
    #[arg(long = "full", visible_alias = "fresh-full", requires = "delivery")]
    pub full: bool,

    /// Audited card assets directory for equipped-machine native delivery checks.
    #[arg(long = "assets", value_name = "DIR", requires = "delivery")]
    pub assets: Option<PathBuf>,

    /// Write a structured verification evidence record to this JSON file or directory.
    #[arg(
        long = "record-evidence",
        visible_alias = "write-evidence",
        value_name = "PATH",
        conflicts_with = "list"
    )]
    pub record_evidence: Option<PathBuf>,

    /// Candidate prior verification evidence JSON file or directory (repeatable; requires `--delivery`).
    #[arg(
        long = "reuse-evidence",
        value_name = "PATH",
        action = ArgAction::Append,
        requires = "delivery"
    )]
    pub reuse_evidence: Vec<PathBuf>,

    /// Print the pre-execution plan without running checks or tests.
    #[arg(long = "list")]
    pub list: bool,

    /// Stream individual passing test lines and include full passing test-name lists in the delivery terminal summary (requires `--delivery`).
    #[arg(long = "verbose", requires = "delivery")]
    pub verbose: bool,

    /// Repository root to inspect (defaults to the current git checkout root).
    #[arg(long = "root", value_name = "DIR", hide = true)]
    pub root: Option<PathBuf>,
}

/// Run the focused selection, delivery verification, and exact accounting command.
pub fn run(args: Args) -> Result<ExitCode> {
    if args.delivery {
        return delivery::run(DeliveryArgs {
            base: args.base,
            full: args.full,
            list: args.list,
            verbose: args.verbose,
            assets: args.assets,
            record_evidence: args.record_evidence,
            reuse_evidence: args.reuse_evidence,
            root: args.root,
        });
    }

    if args.changed_since.is_none() && args.select.is_empty() {
        eprintln!(
            "Pass --changed-since <REV>, --select <SELECTOR>..., or --delivery [--base <REV>] \
             [--full] (or run `scripts/check` with no arguments for the full CI suite)."
        );
        return Ok(ExitCode::from(2));
    }

    let root = match args.root {
        Some(path) => path,
        None => repo_root(&std::env::current_dir()?)?,
    };
    let layout = WorkspaceLayout::discover(&root)?;

    // Paths that decide whether Clippy runs; `--select` names tests, not changes.
    let (report, mode, lint_paths) = if let Some(since) = args.changed_since {
        let base_sha = resolve_commit(&root, &since)?;
        let dirty = working_tree_dirty(&root)?;
        let changed = changed_paths_since(&root, &base_sha)?;
        let sources = GitSources::new(&root, &base_sha);
        let report = analyse(&sources, &layout, &changed)?;
        let mode = PlanMode::ChangedSince {
            base: since,
            working_tree_dirty: dirty,
        };
        (report, mode, changed)
    } else {
        let sources = GitSources::new(&root, "HEAD");
        let entries = discover_tests(&sources, &layout)?;
        let report = select_by_filters(&entries, &args.select, args.exact)?;
        let mode = PlanMode::Selectors {
            selectors: args.select,
            exact: args.exact,
        };
        (report, mode, Vec::new())
    };

    print!("{}", render_plan(&report, &mode));
    let lints = lint::lints_changed(&lint_paths);
    if lints {
        print!("{}", lint::LINT_PLAN);
    }
    if args.list {
        return Ok(ExitCode::SUCCESS);
    }
    if report.run.is_empty() {
        bail!(
            "Selection matched zero runnable tests; refusing to claim a pass. Use --select \
             <SELECTOR> or full `scripts/check`."
        );
    }

    let runner = CargoRunner {
        root: &root,
        tools_package: &layout.tools_package,
    };
    let accounting = execute_plan(&report.run, &runner)?;
    print!("{}", render_accounting(&accounting));
    let linted = !lints || lint::run_clippy(&root)?;

    if let Some(dest) = &args.record_evidence {
        let probe = HostEnvironmentProbe;
        let fingerprint = DeliveryFingerprint::compute(&root, &probe, None)?;
        let selectors = match &mode {
            PlanMode::ChangedSince { base, .. } => vec![format!("--changed-since {base}")],
            PlanMode::Selectors { selectors, .. } => selectors.clone(),
        };
        let covered_tests: Vec<String> = accounting
            .tests
            .iter()
            .filter(|t| t.outcome == AccountedOutcome::Ok)
            .map(|t| t.name.clone())
            .collect();
        let passed = accounting.passed() && linted;
        let record = EvidenceRecord {
            schema_version: EVIDENCE_SCHEMA_VERSION,
            run_id: EvidenceRecord::generate_run_id("focused", &fingerprint.commit),
            source_path: None,
            scope: EvidenceScope::Focused {
                selectors,
                covered_tests: covered_tests.clone(),
            },
            fingerprint,
            job_status: if passed {
                JobStatus::Finished
            } else {
                JobStatus::Failed
            },
            exit_code: Some(if passed { 0 } else { 1 }),
            detached: false,
            shard: None,
            verdict: Some(if passed { "passed" } else { "failed" }.into()),
            checks: Vec::new(),
            covered_checks: Vec::new(),
            covered_tests,
            notes: vec![FOCUSED_SCOPE_DISCLOSURE.to_string()],
        };
        let written = write_evidence_record(dest, &record)?;
        println!(
            "Recorded focused evidence ({}): {}",
            record.run_id,
            written.display()
        );
    }

    if accounting.passed() && linted {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::FAILURE)
    }
}
