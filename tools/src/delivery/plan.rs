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
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use unfolded_dev_tools::digest;

/// Pathspecs whose contents affect the delivery suite fingerprint (#215 / #216).
const SUITE_INPUT_PATHS: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "tools/Cargo.toml",
    "src",
    "tools/src",
    "examples",
    "assets",
    "art",
    "docs/foundation/card-content.csv",
    "tests/fixtures",
    "scripts",
    ".github/workflows",
];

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

fn compute_suite_inputs_hash(repo_root: &Path) -> Result<String> {
    let mut payload = Vec::new();
    let ls = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["ls-files", "-s", "--"])
        .args(SUITE_INPUT_PATHS)
        .output()
        .context("running git ls-files for suite inputs fingerprint")?;
    if !ls.status.success() {
        bail!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&ls.stderr).trim()
        );
    }
    payload.extend_from_slice(&ls.stdout);
    payload.extend_from_slice(b"\n---DIFF---\n");

    let diff = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["diff", "--no-ext-diff", "HEAD", "--"])
        .args(SUITE_INPUT_PATHS)
        .output()
        .context("running git diff for suite inputs fingerprint")?;
    if !diff.status.success() {
        bail!(
            "git diff HEAD failed: {}",
            String::from_utf8_lossy(&diff.stderr).trim()
        );
    }
    payload.extend_from_slice(&diff.stdout);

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
        stdin.write_all(&payload)?;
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

/// Builds the pre-execution delivery plan from an independent [`ObligationCatalog`],
/// impact classification, host prerequisite probe, fresh full-run override, and any
/// explicitly requested optional native routes.
#[allow(clippy::too_many_arguments)]
pub fn build_delivery_plan(
    classification: ImpactClassification,
    catalog: &ObligationCatalog,
    probe: &dyn EnvironmentProbe,
    repo_root: &Path,
    assets_override: Option<&Path>,
    fresh_full: bool,
    extra_routes: &[String],
    fingerprint: Option<DeliveryFingerprint>,
) -> Result<DeliveryPlan> {
    build_delivery_plan_with_evidence(
        classification,
        catalog,
        probe,
        repo_root,
        assets_override,
        fresh_full,
        extra_routes,
        fingerprint,
        &[],
    )
}

/// Builds the pre-execution delivery plan including evaluation of candidate prior
/// verification evidence (#216).
#[allow(clippy::too_many_arguments)]
pub fn build_delivery_plan_with_evidence(
    classification: ImpactClassification,
    catalog: &ObligationCatalog,
    probe: &dyn EnvironmentProbe,
    repo_root: &Path,
    assets_override: Option<&Path>,
    fresh_full: bool,
    extra_routes: &[String],
    fingerprint: Option<DeliveryFingerprint>,
    evidence_candidates: &[CandidateLoad],
) -> Result<DeliveryPlan> {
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

    let mut native_entries: Vec<(DeliveryCheck, bool)> = catalog
        .required_native
        .iter()
        .cloned()
        .map(|c| (c, native_required))
        .collect();
    let mut included_native_ids: BTreeSet<String> = catalog
        .required_native
        .iter()
        .map(|c| c.id.clone())
        .collect();
    let mut requested_optional = BTreeSet::new();
    for route_name in extra_routes {
        let resolved = catalog.resolve_native_route(route_name)?;
        requested_optional.insert(route_name.clone());
        if included_native_ids.insert(resolved.id.clone()) {
            native_entries.push((resolved, true));
        } else if !native_required
            && let Some(slot) = native_entries.iter_mut().find(|(c, _)| c.id == resolved.id)
        {
            slot.1 = true;
        }
    }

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

    let optional_catalog = catalog
        .optional_catalog
        .iter()
        .filter(|r| !requested_optional.contains(&r.name))
        .cloned()
        .collect();

    Ok(DeliveryPlan {
        fresh_full,
        classification,
        fingerprint,
        evidence,
        hosted,
        native,
        optional_catalog,
    })
}

/// Renders the human-readable pre-execution plan before any check runs.
pub fn render_delivery_plan(plan: &DeliveryPlan) -> String {
    let mut out = String::new();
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
            out.push_str(&format!(
                "  [QUALIFIED] {} obligation(s) satisfied by earlier evidence (explained below \
                 before execution).\n",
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

    out.push_str("\nHosted CI obligations (.github/workflows/check.yml):\n");
    render_check_list(&plan.hosted, &mut out);

    out.push_str("\nEquipped-machine native obligations:\n");
    render_check_list(&plan.native, &mut out);

    // Pre-execution 4-category accounting summary so reuse, unrelated skips, and blocked work
    // are explicitly separated before any remaining check executes (#216).
    let all_checks: Vec<&PlannedCheck> = plan.hosted.iter().chain(&plan.native).collect();
    let will_run: Vec<&PlannedCheck> = all_checks
        .iter()
        .copied()
        .filter(|c| matches!(c.status, PlannedCheckStatus::WillRun))
        .collect();
    let reused: Vec<&PlannedCheck> = all_checks
        .iter()
        .copied()
        .filter(|c| matches!(c.status, PlannedCheckStatus::ReusedEarlierEvidence { .. }))
        .collect();
    let skipped: Vec<&PlannedCheck> = all_checks
        .iter()
        .copied()
        .filter(|c| matches!(c.status, PlannedCheckStatus::SkippedUnrelated { .. }))
        .collect();
    let blocked: Vec<&PlannedCheck> = all_checks
        .iter()
        .copied()
        .filter(|c| {
            matches!(
                c.status,
                PlannedCheckStatus::BlockedMissingPrerequisites { .. }
            )
        })
        .collect();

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
        "\nOptional native route catalog (`scripts/native-routes --list`, {} routes — NOT required \
         for delivery unless requested via --native-route):\n",
        plan.optional_catalog.len()
    ));
    let names: Vec<&str> = plan
        .optional_catalog
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    out.push_str(&format!("  {}\n", names.join(", ")));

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
