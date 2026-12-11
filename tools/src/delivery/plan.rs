//! Pre-execution delivery plan, fresh full-run override, and `#216`-ready delivery
//! input fingerprint (#215).
use super::classify::{BaseResolution, DeliveryImpact, ImpactClassification};
use super::evidence::{
    CandidateLoad, EvidenceEvaluation, ReusedObligation, evaluate_evidence_reuse,
};
use super::obligations::{
    AssetsStatus, DeliveryCheck, EnvironmentProbe, ObligationCatalog, OptionalRoute,
    RendererEnvironment,
};
use crate::select::{resolve_commit, working_tree_dirty};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use unfolded_dev_tools::digest;

/// Input, asset, and renderer fingerprint for a delivery verification candidate (#215 / #216).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryFingerprint {
    pub commit: String,
    pub working_tree_dirty: bool,
    pub suite_inputs_hash: String,
    pub assets_manifest_hash: Option<String>,
    pub renderer_env: RendererEnvironment,
}

impl DeliveryFingerprint {
    /// Computes the current checkout + asset + renderer fingerprint for `#216` evidence matching.
    pub fn compute(
        repo_root: &Path,
        probe: &dyn EnvironmentProbe,
        assets_override: Option<&Path>,
    ) -> Result<Self> {
        let commit = resolve_commit(repo_root, "HEAD")?;
        let dirty = working_tree_dirty(repo_root)?;
        let suite_inputs_hash = compute_suite_inputs_hash(repo_root)?;
        let assets_manifest_hash = match probe.card_assets(repo_root, assets_override) {
            AssetsStatus::Available { manifest, .. } => Some(digest(&manifest)?),
            AssetsStatus::Missing { .. } => None,
        };
        let renderer_env = probe.renderer_env();
        Ok(Self {
            commit,
            working_tree_dirty: dirty,
            suite_inputs_hash,
            assets_manifest_hash,
            renderer_env,
        })
    }

    /// Serializes this fingerprint into the structured `#216` record schema.
    pub fn to_json(&self) -> Value {
        json!({
            "commit": self.commit,
            "working_tree_dirty": self.working_tree_dirty,
            "suite_inputs_hash": self.suite_inputs_hash,
            "assets_manifest_hash": self.assets_manifest_hash,
            "renderer_env": {
                "wgpu_adapter_name": self.renderer_env.wgpu_adapter_name,
                "wgpu_backend": self.renderer_env.wgpu_backend,
                "vk_driver_files": self.renderer_env.vk_driver_files,
                "vk_icd_filenames": self.renderer_env.vk_icd_filenames,
                "detected_vulkan": self.renderer_env.detected_vulkan,
                "observed_adapter": self.renderer_env.observed_adapter,
            },
        })
    }
}

/// Computes a sound content hash over all tracked repository files (`git ls-files -s`)
/// plus any tracked working-tree diff (`git diff HEAD`).
///
/// Hosted checks inspect tracked files across the whole repository (`scripts/no-python`
/// checks every tracked path and shebang, `tests/named_paths.rs` reads tracked text,
/// `tests/` and `tools/tests/` compile test targets, and `rust-toolchain*` / `.cargo/`
/// affect builds), so hashing every tracked file prevents stale evidence reuse whenever
/// any consumed input changes.
fn compute_suite_inputs_hash(repo_root: &Path) -> Result<String> {
    let ls = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["ls-files", "-s"])
        .output()
        .context("running git ls-files for suite inputs fingerprint")?;
    if !ls.status.success() {
        bail!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&ls.stderr).trim()
        );
    }
    let diff = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["diff", "--no-ext-diff", "HEAD"])
        .output()
        .context("running git diff for suite inputs fingerprint")?;
    if !diff.status.success() {
        bail!(
            "git diff HEAD failed: {}",
            String::from_utf8_lossy(&diff.stderr).trim()
        );
    }
    hash_suite_inputs(repo_root, &ls.stdout, &diff.stdout)
}

/// Reconstruct the existing fingerprint directly from a clean commit's tree.
pub(super) fn clean_commit_suite_hash(repo_root: &Path, commit: &str) -> Result<String> {
    let tree = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        // Match `git ls-files -s` stage-zero rows.
        .args([
            "ls-tree",
            "-r",
            "--full-tree",
            "--format=%(objectmode) %(objectname) 0%x09%(path)",
            commit,
        ])
        .output()
        .context("running git ls-tree for prior suite inputs fingerprint")?;
    if !tree.status.success() {
        bail!("git ls-tree failed for prior suite inputs");
    }
    hash_suite_inputs(repo_root, &tree.stdout, &[])
}

fn hash_suite_inputs(repo_root: &Path, tracked: &[u8], diff: &[u8]) -> Result<String> {
    let mut hash_child = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["hash-object", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running git hash-object")?;
    if let Some(mut stdin) = hash_child.stdin.take() {
        stdin.write_all(tracked)?;
        stdin.write_all(b"\n---DIFF---\n")?;
        stdin.write_all(diff)?;
    }
    let hashed = hash_child.wait_with_output()?;
    if !hashed.status.success() {
        bail!(
            "git hash-object failed: {}",
            String::from_utf8_lossy(&hashed.stderr).trim()
        );
    }
    Ok(String::from_utf8(hashed.stdout)?.trim().to_string())
}

/// Planned execution state for one required delivery check before running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlannedCheckStatus {
    WillRun,
    ReusedEarlierEvidence { evidence: Box<ReusedObligation> },
    SkippedUnrelated { reason: String },
    BlockedMissingPrerequisites { missing: Vec<String> },
}

/// One required check paired with its pre-execution status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedCheck {
    pub check: DeliveryCheck,
    pub status: PlannedCheckStatus,
}

/// Complete pre-execution delivery verification plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryPlan {
    pub fresh_full: bool,
    pub classification: ImpactClassification,
    pub fingerprint: Option<DeliveryFingerprint>,
    pub evidence: EvidenceEvaluation,
    pub hosted: Vec<PlannedCheck>,
    pub native: Vec<PlannedCheck>,
    pub optional_catalog: Vec<OptionalRoute>,
}

fn plan_due_check(
    check: DeliveryCheck,
    probe: &dyn EnvironmentProbe,
    repo_root: &Path,
    assets_override: Option<&Path>,
) -> PlannedCheck {
    let missing =
        ObligationCatalog::missing_prerequisites(&check, probe, repo_root, assets_override);
    let status = if missing.is_empty() {
        PlannedCheckStatus::WillRun
    } else {
        PlannedCheckStatus::BlockedMissingPrerequisites { missing }
    };
    PlannedCheck { check, status }
}

/// Inputs for building a pre-execution [`DeliveryPlan`].
pub struct DeliveryPlanRequest<'a> {
    pub classification: ImpactClassification,
    pub catalog: &'a ObligationCatalog,
    pub probe: &'a dyn EnvironmentProbe,
    pub repo_root: &'a Path,
    pub assets_override: Option<&'a Path>,
    pub fresh_full: bool,
    pub fingerprint: Option<DeliveryFingerprint>,
    pub evidence_candidates: &'a [CandidateLoad],
}

/// Builds the pre-execution delivery plan from an independent [`ObligationCatalog`],
/// impact classification, host prerequisite probe, fresh full-run override, and any
/// candidate prior verification evidence (#215 / #216).
pub fn build_delivery_plan(request: DeliveryPlanRequest<'_>) -> DeliveryPlan {
    let DeliveryPlanRequest {
        classification,
        catalog,
        probe,
        repo_root,
        assets_override,
        fresh_full,
        fingerprint,
        evidence_candidates,
    } = request;

    let native_required = fresh_full || classification.requires_native();
    let skip_reason = if classification.changed_paths.is_empty() {
        "no changes relative to comparison base; game executable, native harness, runtime assets, \
         and shared pins are unchanged"
            .to_string()
    } else {
        "neither the game executable nor the native harness, consumed runtime assets, shaders, \
         or shared pins changed (hosted CI still runs)"
            .to_string()
    };

    let hosted_checks: Vec<DeliveryCheck> = catalog
        .hosted_cpu
        .iter()
        .chain(&catalog.hosted_xvfb)
        .cloned()
        .collect();

    let native_entries: Vec<(DeliveryCheck, bool)> = catalog
        .required_native
        .iter()
        .cloned()
        .map(|c| (c, native_required))
        .collect();

    let due_checks: Vec<&DeliveryCheck> = hosted_checks
        .iter()
        .chain(
            native_entries
                .iter()
                .filter_map(|(c, due)| due.then_some(c)),
        )
        .collect();

    let evidence = evaluate_evidence_reuse(
        fingerprint.as_ref(),
        &due_checks,
        evidence_candidates,
        fresh_full,
        matches!(&classification.base, BaseResolution::Resolved { .. }).then_some(repo_root),
    );

    let plan_with_reuse = |check: DeliveryCheck| -> PlannedCheck {
        if let Some(reused) = evidence.reused.get(&check.id) {
            PlannedCheck {
                check,
                status: PlannedCheckStatus::ReusedEarlierEvidence {
                    evidence: Box::new(reused.clone()),
                },
            }
        } else {
            plan_due_check(check, probe, repo_root, assets_override)
        }
    };

    let hosted: Vec<PlannedCheck> = hosted_checks.into_iter().map(plan_with_reuse).collect();
    let native: Vec<PlannedCheck> = native_entries
        .into_iter()
        .map(|(check, due)| {
            if due {
                plan_with_reuse(check)
            } else {
                PlannedCheck {
                    check,
                    status: PlannedCheckStatus::SkippedUnrelated {
                        reason: skip_reason.clone(),
                    },
                }
            }
        })
        .collect();

    let optional_catalog = catalog.optional_catalog.clone();

    DeliveryPlan {
        fresh_full,
        classification,
        fingerprint,
        evidence,
        hosted,
        native,
        optional_catalog,
    }
}

struct PartitionedChecks<'a> {
    will_run: Vec<&'a PlannedCheck>,
    reused: Vec<&'a PlannedCheck>,
    skipped: Vec<&'a PlannedCheck>,
    blocked: Vec<&'a PlannedCheck>,
}

fn partition_planned_checks(plan: &DeliveryPlan) -> PartitionedChecks<'_> {
    let mut partitioned = PartitionedChecks {
        will_run: Vec::new(),
        reused: Vec::new(),
        skipped: Vec::new(),
        blocked: Vec::new(),
    };
    for check in plan.hosted.iter().chain(&plan.native) {
        match check.status {
            PlannedCheckStatus::WillRun => partitioned.will_run.push(check),
            PlannedCheckStatus::ReusedEarlierEvidence { .. } => partitioned.reused.push(check),
            PlannedCheckStatus::SkippedUnrelated { .. } => partitioned.skipped.push(check),
            PlannedCheckStatus::BlockedMissingPrerequisites { .. } => {
                partitioned.blocked.push(check)
            }
        }
    }
    partitioned
}

/// Renders the compact pre-execution header used during default delivery execution,
/// omitting the full obligation lists and optional route catalog already summarized in
/// `--list` and post-execution accounting.
pub fn render_delivery_plan_compact(plan: &DeliveryPlan) -> String {
    let mut out = String::new();
    render_delivery_plan_header(plan, true, &mut out);
    let buckets = partition_planned_checks(plan);
    out.push_str(&format!(
        "Checks to execute now ({}); earlier evidence used ({}); explained \
         unrelated skips ({}); blocked ({}).\n",
        buckets.will_run.len(),
        buckets.reused.len(),
        buckets.skipped.len(),
        buckets.blocked.len(),
    ));
    out
}

fn render_delivery_plan_header(plan: &DeliveryPlan, compact: bool, out: &mut String) {
    let tree = if plan.classification.working_tree_dirty {
        "working tree modified"
    } else {
        "working tree clean"
    };

    if plan.fresh_full {
        out.push_str(&format!(
            "Delivery verification plan (fresh full run via --full, {tree}):\n"
        ));
        out.push_str(
            "  Fresh full-run override active: bypassing comparison-based skips (and any prior \
             evidence) to run the complete required delivery suite.\n",
        );
    } else {
        match &plan.classification.base {
            BaseResolution::Resolved { label, commit } => {
                let short = &commit[..commit.len().min(12)];
                out.push_str(&format!(
                    "Delivery verification plan (base {label} @ {short}, {tree}):\n"
                ));
            }
            BaseResolution::Missing { reason } => {
                out.push_str(&format!(
                    "Delivery verification plan (comparison base missing: {reason}, {tree}):\n"
                ));
            }
        }
    }

    out.push_str(&format!(
        "Impact classification: {}\n",
        plan.classification.impact
    ));

    if let Some(fp) = &plan.fingerprint {
        let short = &fp.commit[..fp.commit.len().min(12)];
        let inputs_short = &fp.suite_inputs_hash[..fp.suite_inputs_hash.len().min(12)];
        let assets = fp
            .assets_manifest_hash
            .as_deref()
            .map(|h| &h[..h.len().min(12)])
            .unwrap_or("unavailable");
        let backend = fp
            .renderer_env
            .wgpu_backend
            .as_deref()
            .unwrap_or("<default>");
        let adapter = fp
            .renderer_env
            .observed_adapter
            .as_deref()
            .or(fp.renderer_env.wgpu_adapter_name.as_deref())
            .unwrap_or("<default>");
        out.push_str(&format!(
            "Delivery fingerprint: commit={short} dirty={} suite_inputs={inputs_short} \
             assets_manifest={assets} backend={backend} adapter={adapter} vulkan={}\n",
            fp.working_tree_dirty, fp.renderer_env.detected_vulkan
        ));
    }

    if !plan.evidence.override_notes.is_empty()
        || !plan.evidence.focused_notes.is_empty()
        || !plan.evidence.rejections.is_empty()
        || !plan.evidence.reused.is_empty()
    {
        out.push_str("\nPrior verification evidence evaluation:\n");
        for note in &plan.evidence.override_notes {
            out.push_str(&format!("  [OVERRIDE] {note}\n"));
        }
        for note in &plan.evidence.focused_notes {
            out.push_str(&format!("  [FOCUSED]  {note}\n"));
        }
        for rej in &plan.evidence.rejections {
            out.push_str(&format!(
                "  [REJECTED] {} (affected: {}): {}\n",
                rej.source,
                rej.affected_obligations.join(", "),
                rej.reasons.join("; ")
            ));
        }
        if !plan.evidence.reused.is_empty() {
            let where_explained = if compact {
                "explained in post-execution accounting"
            } else {
                "explained below before execution"
            };
            out.push_str(&format!(
                "  [QUALIFIED] {} obligation(s) satisfied by earlier evidence ({where_explained}).\n",
                plan.evidence.reused.len()
            ));
        }
    }

    if !plan.classification.native_reasons.is_empty() {
        out.push_str("Native-impacting changes (require full delivery suite):\n");
        for reason in &plan.classification.native_reasons {
            out.push_str(&format!("  - {reason}\n"));
        }
    }
    if !plan.classification.uncertain_reasons.is_empty() {
        out.push_str("Uncertain delivery impact (comparison skips disabled; full suite due):\n");
        for reason in &plan.classification.uncertain_reasons {
            out.push_str(&format!("  - {reason}\n"));
        }
    }
    if !plan.classification.unrelated_reasons.is_empty() {
        out.push_str("Unrelated to native executable/harness/runtime assets:\n");
        for reason in &plan.classification.unrelated_reasons {
            out.push_str(&format!("  - {reason}\n"));
        }
    }
    if !plan.classification.hosted_notes.is_empty() {
        out.push_str("Hosted CI obligations still covering these changes:\n");
        for note in &plan.classification.hosted_notes {
            out.push_str(&format!("  - {note}\n"));
        }
    }
}

/// Renders the human-readable pre-execution plan before any check runs.
pub fn render_delivery_plan(plan: &DeliveryPlan) -> String {
    let mut out = String::new();
    render_delivery_plan_header(plan, false, &mut out);

    out.push_str("\nHosted CI obligations (.github/workflows/check.yml):\n");
    render_check_list(&plan.hosted, &mut out);

    out.push_str("\nEquipped-machine native obligations:\n");
    render_check_list(&plan.native, &mut out);

    // Pre-execution 4-category accounting summary so reuse, unrelated skips, and blocked work
    // are explicitly separated before any remaining check executes (#216).
    let PartitionedChecks {
        will_run,
        reused,
        skipped,
        blocked,
    } = partition_planned_checks(plan);

    out.push_str("\nPre-execution obligation accounting (4 categories):\n");
    out.push_str(&format!("  Checks to execute now ({}):\n", will_run.len()));
    if will_run.is_empty() {
        out.push_str("    (none)\n");
    } else {
        for c in &will_run {
            out.push_str(&format!(
                "    - {:<22} {}\n",
                c.check.id, c.check.command_summary
            ));
        }
    }

    out.push_str(&format!("  Earlier evidence used ({}):\n", reused.len()));
    if reused.is_empty() {
        out.push_str("    (none)\n");
    } else {
        for c in &reused {
            if let PlannedCheckStatus::ReusedEarlierEvidence { evidence } = &c.status {
                out.push_str(&format!(
                    "    - {:<22} from {} [scope: {}] ({})\n",
                    c.check.id,
                    evidence.display_source(),
                    evidence.scope_summary,
                    evidence.verified.summary()
                ));
            }
        }
    }

    out.push_str(&format!(
        "  Explained unrelated skips ({}):\n",
        skipped.len()
    ));
    if skipped.is_empty() {
        out.push_str("    (none)\n");
    } else {
        for c in &skipped {
            if let PlannedCheckStatus::SkippedUnrelated { reason } = &c.status {
                out.push_str(&format!("    - {:<22} {reason}\n", c.check.id));
            }
        }
    }

    out.push_str(&format!(
        "  Incomplete, outstanding, or blocked work ({}):\n",
        blocked.len()
    ));
    if blocked.is_empty() {
        out.push_str("    (none)\n");
    } else {
        for c in &blocked {
            if let PlannedCheckStatus::BlockedMissingPrerequisites { missing } = &c.status {
                out.push_str(&format!(
                    "    - {:<22} missing prerequisites: {}\n",
                    c.check.id,
                    missing.join("; ")
                ));
            }
        }
    }

    if matches!(
        plan.classification.impact,
        DeliveryImpact::NativeImpacting | DeliveryImpact::Uncertain
    ) || plan.fresh_full
    {
        out.push_str(
            "  Preserved native evidence: OS-delivered input (xdotool/Xvfb), Vulkan renderer, \
             save reopen/recovery, and independent pixel checks (no weaker substitution).\n",
        );
    }

    out.push_str(&format!(
        "\nOptional native route catalog (`scripts/native-routes --list`, {} routes — run \
         separately via `scripts/native-routes`, not part of delivery obligations):\n",
        plan.optional_catalog.len()
    ));
    let names: Vec<&str> = plan
        .optional_catalog
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    out.push_str(&format!("  {}\n", names.join(", ")));

    // Repeat the header's verdict last, so a capped `tail` of `--list` shows it.
    out.push_str(&format!(
        "\nImpact classification: {}\n",
        plan.classification.impact
    ));

    out
}

fn render_check_list(checks: &[PlannedCheck], out: &mut String) {
    for planned in checks {
        match &planned.status {
            PlannedCheckStatus::WillRun => {
                out.push_str(&format!(
                    "  [RUN]         {:<22} {}\n",
                    planned.check.id, planned.check.command_summary
                ));
            }
            PlannedCheckStatus::ReusedEarlierEvidence { evidence } => {
                out.push_str(&format!(
                    "  [REUSE]       {:<22} {}  (from {}; {})\n",
                    planned.check.id,
                    planned.check.command_summary,
                    evidence.display_source(),
                    evidence.verified.summary()
                ));
            }
            PlannedCheckStatus::SkippedUnrelated { reason } => {
                out.push_str(&format!(
                    "  [SKIP]        {:<22} {}  (reason: {reason})\n",
                    planned.check.id, planned.check.command_summary
                ));
            }
            PlannedCheckStatus::BlockedMissingPrerequisites { missing } => {
                out.push_str(&format!(
                    "  [OUTSTANDING] {:<22} {}  (missing prerequisites: {})\n",
                    planned.check.id,
                    planned.check.command_summary,
                    missing.join("; ")
                ));
            }
        }
    }
}
