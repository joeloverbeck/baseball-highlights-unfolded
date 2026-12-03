//! Delivery-mode verification: independent obligations registry, impact classification,
//! prerequisite probing, pre-execution plan, prior verification evidence recording and
//! reuse, fresh full-run override, and post-execution accounting for
//! `scripts/check --delivery` (#215 / #216).
pub mod classify;
pub mod evidence;
pub mod execute;
pub mod obligations;
pub mod plan;

pub use classify::{BaseResolution, DeliveryImpact, ImpactClassification, classify_delivery};
pub use evidence::{
    CandidateLoad, EVIDENCE_SCHEMA_VERSION, EvidenceEvaluation, EvidenceRecord, EvidenceRejection,
    EvidenceScope, JobStatus, RecordedCheck, ReusedObligation, ShardInfo, VerifiedConditions,
    evaluate_evidence_reuse, load_evidence_candidates, renderer_env_mismatches,
    write_evidence_record,
};
pub use execute::{
    AccountedCheckOutcome, AccountedDeliveryCheck, CheckRunOutput, DeliveryAccounting,
    DeliveryRunner, DeliveryVerdict, RealDeliveryRunner, execute_delivery,
    render_delivery_accounting,
};
pub use obligations::{
    AssetsStatus, CheckKind, DeliveryCheck, EnvironmentProbe, HostEnvironmentProbe,
    ObligationCatalog, ObligationTier, OptionalRoute, Prerequisite, RESIZE_REGRESSION_TEST,
    RendererEnvironment, VulkanStatus,
};
pub use plan::{
    DeliveryFingerprint, DeliveryPlan, PlannedCheck, PlannedCheckStatus, build_delivery_plan,
    build_delivery_plan_with_evidence, render_delivery_plan,
};

use crate::select::{
    GitSources, WorkspaceLayout, changed_paths_since, repo_root, resolve_commit, working_tree_dirty,
};
use anyhow::Result;
use std::path::PathBuf;
use std::process::ExitCode;

/// Arguments forwarded from `baseball-tools check --delivery`.
pub struct DeliveryArgs {
    pub base: Option<String>,
    pub full: bool,
    pub list: bool,
    pub assets: Option<PathBuf>,
    pub native_routes: Vec<String>,
    pub record_evidence: Option<PathBuf>,
    pub reuse_evidence: Vec<PathBuf>,
    pub root: Option<PathBuf>,
}

/// Runs delivery-mode verification (`scripts/check --delivery`).
pub fn run(args: DeliveryArgs) -> Result<ExitCode> {
    let root = match args.root {
        Some(path) => path,
        None => repo_root(&std::env::current_dir()?)?,
    };
    let layout = WorkspaceLayout::discover(&root)?;
    let dirty = working_tree_dirty(&root)?;

    let (base, changed, sources_rev) = match &args.base {
        Some(rev) => match resolve_commit(&root, rev) {
            Ok(sha) => {
                let changed = changed_paths_since(&root, &sha)?;
                (
                    BaseResolution::Resolved {
                        label: rev.clone(),
                        commit: sha.clone(),
                    },
                    changed,
                    sha,
                )
            }
            Err(_) => (
                BaseResolution::Missing {
                    reason: format!("base revision '{rev}' could not be resolved to a commit"),
                },
                Vec::new(),
                "HEAD".to_string(),
            ),
        },
        None => {
            if args.full {
                let head = resolve_commit(&root, "HEAD")?;
                (
                    BaseResolution::Resolved {
                        label: "HEAD (fresh full run)".into(),
                        commit: head,
                    },
                    Vec::new(),
                    "HEAD".to_string(),
                )
            } else {
                (
                    BaseResolution::Missing {
                        reason: "no comparison base provided (pass --base <REV>)".into(),
                    },
                    Vec::new(),
                    "HEAD".to_string(),
                )
            }
        }
    };

    let sources = GitSources::new(&root, &sources_rev);
    let classification = classify_delivery(&sources, &layout, base, dirty, &changed)?;
    let catalog = ObligationCatalog::baseball();
    let probe = HostEnvironmentProbe;
    let fingerprint = DeliveryFingerprint::compute(&root, &probe, args.assets.as_deref())?;
    let candidates = load_evidence_candidates(&args.reuse_evidence);
    let plan = build_delivery_plan_with_evidence(
        classification,
        &catalog,
        &probe,
        &root,
        args.assets.as_deref(),
        args.full,
        &args.native_routes,
        Some(fingerprint),
        &candidates,
    )?;

    print!("{}", render_delivery_plan(&plan));
    if args.list {
        return Ok(ExitCode::SUCCESS);
    }

    let runner = RealDeliveryRunner {
        repo_root: root,
        assets_override: args.assets,
    };
    let accounting = execute_delivery(&plan, &runner)?;
    print!("{}", render_delivery_accounting(&accounting));

    if let Some(dest) = &args.record_evidence {
        let record = accounting.to_evidence_record()?;
        let written = write_evidence_record(dest, &record)?;
        println!(
            "Recorded delivery evidence ({}): {}",
            record.run_id,
            written.display()
        );
    }

    Ok(match accounting.verdict {
        DeliveryVerdict::Passed => ExitCode::SUCCESS,
        DeliveryVerdict::Incomplete => ExitCode::from(3),
        DeliveryVerdict::Failed => ExitCode::FAILURE,
    })
}
