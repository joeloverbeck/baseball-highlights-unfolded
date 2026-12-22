//! Evidence recording, qualification, rejection, shard/detached handling, focused-scope
//! isolation, and 4-category accounting tests for `scripts/check --delivery` (#216).
mod common;

use baseball_tools::delivery::{
    AccountedCheckOutcome, AssetsStatus, BaseResolution, CandidateLoad, CheckKind, CheckRunOutput,
    DeliveryCheck, DeliveryFingerprint, DeliveryPlan, DeliveryPlanRequest, DeliveryRunner,
    DeliveryVerdict, EnvironmentProbe, EvidenceRecord, EvidenceScope, ImpactClassification,
    JobStatus, ObligationCatalog, PlannedCheckStatus, RESIZE_REGRESSION_TEST, RecordedCheck,
    RendererEnvironment, ShardInfo, VulkanStatus, build_delivery_plan, classify_delivery,
    execute_delivery, load_evidence_candidates, render_delivery_accounting, render_delivery_plan,
    write_evidence_record,
};
use baseball_tools::select::{Sources, Target, TargetSpec, WorkspaceLayout};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct StubProbe {
    commands: BTreeSet<String>,
    assets: AssetsStatus,
    vulkan: VulkanStatus,
    renderer: RendererEnvironment,
}

impl StubProbe {
    fn equipped() -> Self {
        let vulkan = VulkanStatus::Available {
            detail: "nvidia_icd.json".into(),
        };
        Self {
            commands: ["xvfb-run", "Xvfb", "xauth", "xdotool"]
                .into_iter()
                .map(String::from)
                .collect(),
            assets: AssetsStatus::Available {
                dir: PathBuf::from("/cards/assets"),
                manifest: PathBuf::from("/cards/assets/SHA256SUMS"),
            },
            vulkan,
            renderer: RendererEnvironment {
                wgpu_backend: Some("vulkan".into()),
                vk_driver_files: Some("/etc/vulkan/nvidia_icd.json".into()),
                vk_icd_filenames: None,
                wgpu_adapter_name: Some("RTX 2080 Ti".into()),
                detected_vulkan: "nvidia_icd.json".into(),
                observed_adapter: Some("NVIDIA GeForce RTX 2080 Ti".into()),
            },
        }
    }
}

impl EnvironmentProbe for StubProbe {
    fn command_available(&self, command: &str) -> bool {
        self.commands.contains(command)
    }

    fn card_assets(&self, _repo_root: &Path, _override_dir: Option<&Path>) -> AssetsStatus {
        self.assets.clone()
    }

    fn vulkan(&self) -> VulkanStatus {
        self.vulkan.clone()
    }

    fn renderer_env(&self) -> RendererEnvironment {
        self.renderer.clone()
    }
}

#[derive(Default)]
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
}

impl Sources for MemorySources {
    fn current(&self, path: &str) -> anyhow::Result<Option<String>> {
        Ok(self.current.get(path).cloned())
    }

    fn base(&self, path: &str) -> anyhow::Result<Option<String>> {
        Ok(self.base.get(path).cloned())
    }

    fn present(&self, path: &str) -> anyhow::Result<bool> {
        Ok(self.current.contains_key(path))
    }

    fn differs(&self, path: &str) -> anyhow::Result<bool> {
        Ok(self.current.get(path) != self.base.get(path))
    }
}

// Synthetic workspace layout for evidence reuse tests (#216).
fn synthetic_layout() -> WorkspaceLayout {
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
                target: Target::Bin("baseball-highlights-unfolded".into()),
                root_file: "src/main.rs".into(),
                whole_crate_is_tests: false,
            },
            TargetSpec {
                target: Target::ToolsLib,
                root_file: "tools/src/lib.rs".into(),
                whole_crate_is_tests: false,
            },
        ],
    }
}

// Synthetic sources for evidence reuse tests (#216).
fn native_impacting_sources() -> MemorySources {
    MemorySources::default()
        .both("src/lib.rs", "pub fn runs(n: u8) -> u8 { n }\n")
        .now("src/lib.rs", "pub fn runs(n: u8) -> u8 { n + 1 }\n")
        .both("src/main.rs", "fn main() {}\n")
        .both("tools/src/lib.rs", "pub fn ok() -> bool { true }\n")
        .both("docs/foundation/product.md", "# Product\n")
}

fn resolved_base() -> BaseResolution {
    BaseResolution::Resolved {
        label: "origin/main".into(),
        commit: "1111111111111111111111111111111111111111".into(),
    }
}

fn clean_fingerprint(probe: &StubProbe) -> DeliveryFingerprint {
    DeliveryFingerprint {
        commit: "2222222222222222222222222222222222222222".into(),
        working_tree_dirty: false,
        suite_inputs_hash: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
        assets_manifest_hash: Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into()),
        renderer_env: probe.renderer_env(),
    }
}

fn full_passing_record(
    run_id: &str,
    fp: &DeliveryFingerprint,
    catalog: &ObligationCatalog,
) -> EvidenceRecord {
    let checks: Vec<RecordedCheck> = catalog
        .hosted_cpu
        .iter()
        .chain(&catalog.hosted_xvfb)
        .chain(&catalog.required_native)
        .map(|c| RecordedCheck {
            id: c.id.clone(),
            tier: c.tier,
            command_summary: c.command_summary.clone(),
            status: "passed".into(),
            detail: "ok".into(),
            passed_tests: Vec::new(),
            duration_ms: None,
        })
        .collect();
    let covered_checks = checks.iter().map(|c| c.id.clone()).collect();
    EvidenceRecord {
        schema_version: 1,
        run_id: run_id.into(),
        source_path: None,
        scope: EvidenceScope::Full,
        fingerprint: fp.clone(),
        job_status: JobStatus::Finished,
        exit_code: Some(0),
        detached: false,
        shard: None,
        verdict: Some("passed".into()),
        checks,
        covered_checks,
        covered_tests: Vec::new(),
        notes: Vec::new(),
    }
}

struct StubDeliveryRunner {
    ran: RefCell<Vec<String>>,
}

impl StubDeliveryRunner {
    fn new() -> Self {
        Self {
            ran: RefCell::new(Vec::new()),
        }
    }

    fn executed_ids(&self) -> Vec<String> {
        self.ran.borrow().clone()
    }
}

impl DeliveryRunner for StubDeliveryRunner {
    fn run_check(&self, check: &DeliveryCheck) -> anyhow::Result<CheckRunOutput> {
        self.ran.borrow_mut().push(check.id.clone());
        let stdout = match &check.kind {
            CheckKind::Cargo {
                expect_libtest: true,
                ..
            } => "running 1 test\ntest ok_case ... ok\n\ntest result: ok. 1 passed; 0 failed;\n"
                .into(),
            CheckKind::XvfbExactTest { test_name, .. } => format!(
                "running 1 test\ntest {test_name} ... ok\n\ntest result: ok. 1 passed; 0 failed;\n"
            ),
            _ => "ok\n".into(),
        };
        Ok(CheckRunOutput {
            exit_code: Some(0),
            stdout,
            stderr: String::new(),
        })
    }
}

fn plan_with_evidence(
    classification: ImpactClassification,
    catalog: &ObligationCatalog,
    probe: &dyn EnvironmentProbe,
    fresh_full: bool,
    fingerprint: Option<DeliveryFingerprint>,
    evidence_candidates: &[CandidateLoad],
) -> DeliveryPlan {
    build_delivery_plan(DeliveryPlanRequest {
        classification,
        catalog,
        probe,
        repo_root: Path::new("/repo"),
        assets_override: None,
        fresh_full,
        fingerprint,
        evidence_candidates,
    })
}

#[test]
fn qualifying_complete_prior_run_satisfies_all_obligations_with_zero_reexecutions() {
    let dir = tempfile::tempdir().unwrap();
    let probe = StubProbe::equipped();
    let catalog = ObligationCatalog::baseball();
    let fp = clean_fingerprint(&probe);

    let record = full_passing_record("prior-run-001", &fp, &catalog);
    let written_path = write_evidence_record(dir.path(), &record).unwrap();
    assert!(written_path.is_file());

    let candidates = load_evidence_candidates(&[dir.path().to_path_buf()]);
    let classification = classify_delivery(
        &native_impacting_sources(),
        &synthetic_layout(),
        resolved_base(),
        false,
        &["src/lib.rs".into()],
    )
    .unwrap();

    let plan = plan_with_evidence(
        classification,
        &catalog,
        &probe,
        false,
        Some(fp),
        &candidates,
    );

    // Every required obligation is satisfied by the prior run BEFORE execution.
    assert_eq!(plan.hosted.len(), catalog.hosted_count());
    assert_eq!(plan.native.len(), catalog.native_count());
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::ReusedEarlierEvidence { .. }))
    );

    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("prior-run-001"), "{plan_text}");
    assert!(plan_text.contains("aaaaaaaaaaaa"), "{plan_text}");
    assert!(plan_text.contains("bbbbbbbbbbbb"), "{plan_text}");
    assert!(
        plan_text.contains("NVIDIA GeForce RTX 2080 Ti"),
        "{plan_text}"
    );
    assert!(
        plan_text.contains(&format!(
            "Earlier evidence used ({})",
            catalog.required_count()
        )),
        "{plan_text}"
    );

    let runner = StubDeliveryRunner::new();
    let accounting = execute_delivery(&plan, &runner).unwrap();
    assert_eq!(accounting.verdict, DeliveryVerdict::Passed);
    assert!(runner.executed_ids().is_empty(), "0 re-executions expected");

    let rendered = render_delivery_accounting(&accounting);
    assert!(rendered.contains("Checks executed now (0)"), "{rendered}");
    assert!(
        rendered.contains(&format!(
            "Earlier evidence used ({})",
            catalog.required_count()
        )),
        "{rendered}"
    );
    assert!(rendered.contains("prior-run-001"), "{rendered}");
    assert!(rendered.contains("Delivery verdict (PASSED)"), "{rendered}");
}

#[test]
fn absent_stale_dirty_and_changed_assets_or_renderer_reject_reuse_with_reasons() {
    let dir = tempfile::tempdir().unwrap();
    let probe = StubProbe::equipped();
    let catalog = ObligationCatalog::baseball();
    let current_fp = clean_fingerprint(&probe);

    let classification_base = || {
        classify_delivery(
            &native_impacting_sources(),
            &synthetic_layout(),
            resolved_base(),
            false,
            &["src/lib.rs".into()],
        )
        .unwrap()
    };

    // 1. Missing evidence path -> rejected, all 10 checks run.
    let missing_candidates = load_evidence_candidates(&[dir.path().join("does-not-exist.json")]);
    let plan = plan_with_evidence(
        classification_base(),
        &catalog,
        &probe,
        false,
        Some(current_fp.clone()),
        &missing_candidates,
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );
    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("does-not-exist.json"), "{plan_text}");

    // 2. Stale suite_inputs_hash -> rejected, all 10 checks run.
    let mut stale_fp = current_fp.clone();
    stale_fp.suite_inputs_hash = "cccccccccccccccccccccccccccccccccccccccc".into();
    let stale_file = dir.path().join("stale.json");
    write_evidence_record(
        &stale_file,
        &full_passing_record("stale-run", &stale_fp, &catalog),
    )
    .unwrap();
    let plan = plan_with_evidence(
        classification_base(),
        &catalog,
        &probe,
        false,
        Some(current_fp.clone()),
        &load_evidence_candidates(&[stale_file]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );
    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("suite_inputs_hash"), "{plan_text}");

    // 3. Dirty candidate working tree -> NEVER qualifies!
    let matching_file = dir.path().join("clean-prior.json");
    write_evidence_record(
        &matching_file,
        &full_passing_record("clean-prior", &current_fp, &catalog),
    )
    .unwrap();
    let mut dirty_current = current_fp.clone();
    dirty_current.working_tree_dirty = true;
    let plan = plan_with_evidence(
        classify_delivery(
            &native_impacting_sources(),
            &synthetic_layout(),
            resolved_base(),
            true,
            &["src/lib.rs".into()],
        )
        .unwrap(),
        &catalog,
        &probe,
        false,
        Some(dirty_current),
        &load_evidence_candidates(std::slice::from_ref(&matching_file)),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );
    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("dirty"), "{plan_text}");

    // 3b. Prior evidence recorded on a dirty working tree -> NEVER qualifies even when current tree is clean!
    let mut dirty_prior_fp = current_fp.clone();
    dirty_prior_fp.working_tree_dirty = true;
    let dirty_prior_file = dir.path().join("dirty-prior.json");
    write_evidence_record(
        &dirty_prior_file,
        &full_passing_record("dirty-prior-run", &dirty_prior_fp, &catalog),
    )
    .unwrap();
    let plan = plan_with_evidence(
        classification_base(),
        &catalog,
        &probe,
        false,
        Some(current_fp.clone()),
        &load_evidence_candidates(&[dirty_prior_file]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );
    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("dirty-prior-run"), "{plan_text}");
    assert!(plan_text.contains("dirty"), "{plan_text}");

    // 4. Changed assets_manifest_hash -> rejects native obligations and explains why.
    let mut changed_assets = current_fp.clone();
    changed_assets.assets_manifest_hash = Some("dddddddddddddddddddddddddddddddddddddddd".into());
    let plan = plan_with_evidence(
        classification_base(),
        &catalog,
        &probe,
        false,
        Some(changed_assets),
        &load_evidence_candidates(std::slice::from_ref(&matching_file)),
    );
    assert!(
        plan.native
            .iter()
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
        "changed asset manifest MUST disqualify native reuse"
    );
    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("assets_manifest_hash"), "{plan_text}");

    // 5. Changed renderer / environment -> rejects hardware obligations for each env var + observed adapter.
    let env_mutations: Vec<(&str, Box<dyn Fn(&mut RendererEnvironment)>)> = vec![
        (
            "WGPU_BACKEND",
            Box::new(|r| r.wgpu_backend = Some("gl".into())),
        ),
        (
            "VK_DRIVER_FILES",
            Box::new(|r| r.vk_driver_files = Some("/etc/vulkan/lvp_icd.json".into())),
        ),
        (
            "VK_ICD_FILENAMES",
            Box::new(|r| r.vk_icd_filenames = Some("/etc/vulkan/other_icd.json".into())),
        ),
        (
            "WGPU_ADAPTER_NAME",
            Box::new(|r| r.wgpu_adapter_name = Some("llvmpipe".into())),
        ),
        (
            "observed_adapter",
            Box::new(|r| r.observed_adapter = Some("llvmpipe (LLVM 19.1.1)".into())),
        ),
    ];
    for (label, mutate) in env_mutations {
        let mut mutated_fp = current_fp.clone();
        mutate(&mut mutated_fp.renderer_env);
        let plan = plan_with_evidence(
            classification_base(),
            &catalog,
            &probe,
            false,
            Some(mutated_fp),
            &load_evidence_candidates(std::slice::from_ref(&matching_file)),
        );
        assert!(
            plan.native
                .iter()
                .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
            "mutating {label} MUST reject native reuse"
        );
        let plan_text = render_delivery_plan(&plan);
        assert!(
            plan_text.contains(label),
            "rejection must name {label}:\n{plan_text}"
        );
    }
}

fn shard_record(
    run_id: &str,
    fp: &DeliveryFingerprint,
    checks: &[&DeliveryCheck],
    index: u32,
    total: u32,
    group: Option<&str>,
    job_status: JobStatus,
    exit_code: Option<i32>,
) -> EvidenceRecord {
    let verdict = match (job_status, exit_code) {
        (JobStatus::Finished, Some(0)) => Some("passed".into()),
        (JobStatus::Failed, _) => Some("failed".into()),
        (JobStatus::Finished, Some(_)) => Some("failed".into()),
        _ => Some("incomplete".into()),
    };
    let check_status = if verdict.as_deref() == Some("passed") {
        "passed"
    } else {
        "failed"
    };
    let recorded: Vec<RecordedCheck> = checks
        .iter()
        .map(|c| RecordedCheck {
            id: c.id.clone(),
            tier: c.tier,
            command_summary: c.command_summary.clone(),
            status: check_status.into(),
            detail: check_status.into(),
            passed_tests: Vec::new(),
            duration_ms: None,
        })
        .collect();
    let covered_checks = if check_status == "passed" {
        recorded.iter().map(|c| c.id.clone()).collect()
    } else {
        Vec::new()
    };
    EvidenceRecord {
        schema_version: 1,
        run_id: run_id.into(),
        source_path: None,
        scope: EvidenceScope::Full,
        fingerprint: fp.clone(),
        job_status,
        exit_code,
        detached: true,
        shard: Some(ShardInfo {
            index,
            total,
            group: group.map(String::from),
        }),
        verdict,
        checks: recorded,
        covered_checks,
        covered_tests: Vec::new(),
        notes: Vec::new(),
    }
}

#[test]
fn complete_passing_shard_set_qualifies_atomically_and_reports_all_shards() {
    let dir = tempfile::tempdir().unwrap();
    let probe = StubProbe::equipped();
    let catalog = ObligationCatalog::baseball();
    let fp = clean_fingerprint(&probe);

    let all: Vec<&DeliveryCheck> = catalog
        .hosted_cpu
        .iter()
        .chain(&catalog.hosted_xvfb)
        .chain(&catalog.required_native)
        .collect();
    // Split required checks across 3 shards (1/3, 2/3, 3/3) (#216).
    let hosted_count = catalog.hosted_count();
    let mid_hosted = hosted_count / 2;
    let s1 = shard_record(
        "shard-run-1",
        &fp,
        &all[..mid_hosted],
        1,
        3,
        Some("delivery-shards-42"),
        JobStatus::Finished,
        Some(0),
    );
    let s2 = shard_record(
        "shard-run-2",
        &fp,
        &all[mid_hosted..hosted_count],
        2,
        3,
        Some("delivery-shards-42"),
        JobStatus::Finished,
        Some(0),
    );
    let s3 = shard_record(
        "shard-run-3",
        &fp,
        &all[hosted_count..],
        3,
        3,
        Some("delivery-shards-42"),
        JobStatus::Finished,
        Some(0),
    );
    write_evidence_record(&dir.path().join("shard-1.json"), &s1).unwrap();
    write_evidence_record(&dir.path().join("shard-2.json"), &s2).unwrap();
    write_evidence_record(&dir.path().join("shard-3.json"), &s3).unwrap();

    let candidates = load_evidence_candidates(&[dir.path().to_path_buf()]);
    let classification = classify_delivery(
        &native_impacting_sources(),
        &synthetic_layout(),
        resolved_base(),
        false,
        &["src/lib.rs".into()],
    )
    .unwrap();

    let plan = plan_with_evidence(
        classification,
        &catalog,
        &probe,
        false,
        Some(fp),
        &candidates,
    );

    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::ReusedEarlierEvidence { .. }))
    );

    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("delivery-shards-42"), "{plan_text}");
    assert!(plan_text.contains("1/3..3/3"), "{plan_text}");

    let runner = StubDeliveryRunner::new();
    let accounting = execute_delivery(&plan, &runner).unwrap();
    assert_eq!(accounting.verdict, DeliveryVerdict::Passed);
    assert!(runner.executed_ids().is_empty());
}

#[test]
fn partial_failed_or_disagreeing_shards_are_rejected_atomically() {
    let probe = StubProbe::equipped();
    let catalog = ObligationCatalog::baseball();
    let fp = clean_fingerprint(&probe);
    let all: Vec<&DeliveryCheck> = catalog
        .hosted_cpu
        .iter()
        .chain(&catalog.hosted_xvfb)
        .chain(&catalog.required_native)
        .collect();

    let make_classification = || {
        classify_delivery(
            &native_impacting_sources(),
            &synthetic_layout(),
            resolved_base(),
            false,
            &["src/lib.rs".into()],
        )
        .unwrap()
    };

    // Case 1: Only shards 1/3 and 2/3 present (missing 3/3) -> 0 reused!
    let hosted_count = catalog.hosted_count();
    let mid_hosted = hosted_count / 2;
    let dir1 = tempfile::tempdir().unwrap();
    write_evidence_record(
        &dir1.path().join("shard-1.json"),
        &shard_record(
            "s1",
            &fp,
            &all[..mid_hosted],
            1,
            3,
            Some("grp-partial"),
            JobStatus::Finished,
            Some(0),
        ),
    )
    .unwrap();
    write_evidence_record(
        &dir1.path().join("shard-2.json"),
        &shard_record(
            "s2",
            &fp,
            &all[mid_hosted..hosted_count],
            2,
            3,
            Some("grp-partial"),
            JobStatus::Finished,
            Some(0),
        ),
    )
    .unwrap();
    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp.clone()),
        &load_evidence_candidates(&[dir1.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
        "partial shard set MUST NOT reuse ANY obligation"
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("3/3"), "{text}");

    // Case 2: All 3 shards present, shard 2/3 failed -> 0 reused!
    let dir2 = tempfile::tempdir().unwrap();
    write_evidence_record(
        &dir2.path().join("shard-1.json"),
        &shard_record(
            "s1",
            &fp,
            &all[..mid_hosted],
            1,
            3,
            Some("grp-failed"),
            JobStatus::Finished,
            Some(0),
        ),
    )
    .unwrap();
    write_evidence_record(
        &dir2.path().join("shard-2.json"),
        &shard_record(
            "s2",
            &fp,
            &all[mid_hosted..hosted_count],
            2,
            3,
            Some("grp-failed"),
            JobStatus::Failed,
            Some(1),
        ),
    )
    .unwrap();
    write_evidence_record(
        &dir2.path().join("shard-3.json"),
        &shard_record(
            "s3",
            &fp,
            &all[hosted_count..],
            3,
            3,
            Some("grp-failed"),
            JobStatus::Finished,
            Some(0),
        ),
    )
    .unwrap();
    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp.clone()),
        &load_evidence_candidates(&[dir2.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
        "failed shard MUST reject entire shard set"
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("shard 2/3"), "{text}");

    // Case 3: Shards disagree on suite_inputs_hash -> 0 reused!
    let dir3 = tempfile::tempdir().unwrap();
    let mut bad_inputs = fp.clone();
    bad_inputs.suite_inputs_hash = "9999999999999999999999999999999999999999".into();
    write_evidence_record(
        &dir3.path().join("shard-1.json"),
        &shard_record(
            "s1",
            &fp,
            &all[..mid_hosted],
            1,
            3,
            Some("grp-hash"),
            JobStatus::Finished,
            Some(0),
        ),
    )
    .unwrap();
    write_evidence_record(
        &dir3.path().join("shard-2.json"),
        &shard_record(
            "s2",
            &fp,
            &all[mid_hosted..hosted_count],
            2,
            3,
            Some("grp-hash"),
            JobStatus::Finished,
            Some(0),
        ),
    )
    .unwrap();
    write_evidence_record(
        &dir3.path().join("shard-3.json"),
        &shard_record(
            "s3",
            &bad_inputs,
            &all[hosted_count..],
            3,
            3,
            Some("grp-hash"),
            JobStatus::Finished,
            Some(0),
        ),
    )
    .unwrap();
    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp.clone()),
        &load_evidence_candidates(&[dir3.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("suite_inputs_hash"), "{text}");

    // Case 4: Two hardware-covering shards disagree on renderer -> 0 reused!
    let first_native_end = hosted_count + 1;
    let dir4 = tempfile::tempdir().unwrap();
    let mut bad_renderer = fp.clone();
    bad_renderer.renderer_env.wgpu_backend = Some("gl".into());
    write_evidence_record(
        &dir4.path().join("shard-1.json"),
        &shard_record(
            "s1",
            &fp,
            &all[..mid_hosted],
            1,
            3,
            Some("grp-rend"),
            JobStatus::Finished,
            Some(0),
        ),
    )
    .unwrap();
    write_evidence_record(
        &dir4.path().join("shard-2.json"),
        &shard_record(
            "s2",
            &fp,
            &all[mid_hosted..first_native_end],
            2,
            3,
            Some("grp-rend"),
            JobStatus::Finished,
            Some(0),
        ),
    )
    .unwrap();
    write_evidence_record(
        &dir4.path().join("shard-3.json"),
        &shard_record(
            "s3",
            &bad_renderer,
            &all[first_native_end..],
            3,
            3,
            Some("grp-rend"),
            JobStatus::Finished,
            Some(0),
        ),
    )
    .unwrap();
    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp),
        &load_evidence_candidates(&[dir4.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("renderer"), "{text}");
}

#[test]
fn detached_jobs_qualify_only_on_finished_exit_zero_terminal_outcome() {
    let probe = StubProbe::equipped();
    let catalog = ObligationCatalog::baseball();
    let fp = clean_fingerprint(&probe);
    let make_classification = || {
        classify_delivery(
            &native_impacting_sources(),
            &synthetic_layout(),
            resolved_base(),
            false,
            &["src/lib.rs".into()],
        )
        .unwrap()
    };

    // Unfinished / interrupted / failed detached records MUST NOT qualify.
    for (name, status, exit_code) in [
        ("detached-running", JobStatus::Running, None),
        ("detached-interrupted", JobStatus::Interrupted, Some(143)),
        ("detached-incomplete", JobStatus::Incomplete, None),
        ("detached-missing-exit", JobStatus::Finished, None),
        ("detached-failed-exit1", JobStatus::Finished, Some(1)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut rec = full_passing_record(name, &fp, &catalog);
        rec.detached = true;
        rec.job_status = status;
        rec.exit_code = exit_code;
        let path = dir.path().join("evidence.json");
        write_evidence_record(&path, &rec).unwrap();

        let plan = plan_with_evidence(
            make_classification(),
            &catalog,
            &probe,
            false,
            Some(fp.clone()),
            &load_evidence_candidates(&[path]),
        );
        assert!(
            plan.hosted
                .iter()
                .chain(&plan.native)
                .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
            "detached record {name} ({status:?}, {exit_code:?}) MUST NOT qualify"
        );
        let text = render_delivery_plan(&plan);
        assert!(text.contains("detached"), "{name}:\n{text}");
    }

    // Detached job directory with `start` + `run.log` and no `exit` file or JSON -> rejected!
    let raw_detached_dir = tempfile::tempdir().unwrap();
    fs::write(
        raw_detached_dir.path().join("start"),
        "revision: 22222222\n",
    )
    .unwrap();
    fs::write(raw_detached_dir.path().join("run.log"), "running...\n").unwrap();
    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp.clone()),
        &load_evidence_candidates(&[raw_detached_dir.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("unfinished"), "{text}");

    // Finished detached job with sibling `exit` file = 0 -> QUALIFIES!
    let dir_ok = tempfile::tempdir().unwrap();
    let mut rec_ok = full_passing_record("detached-finished-0", &fp, &catalog);
    rec_ok.detached = true;
    rec_ok.job_status = JobStatus::Finished;
    rec_ok.exit_code = None;
    write_evidence_record(&dir_ok.path().join("evidence.json"), &rec_ok).unwrap();
    fs::write(dir_ok.path().join("exit"), "0\n").unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp),
        &load_evidence_candidates(&[dir_ok.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::ReusedEarlierEvidence { .. }))
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("detached-finished-0"), "{text}");
    assert!(text.contains("detached=true"), "{text}");
}

#[test]
fn focused_prior_pass_accounts_only_for_exact_exercised_scope() {
    let dir = tempfile::tempdir().unwrap();
    let probe = StubProbe::equipped();
    let catalog = ObligationCatalog::baseball();
    let fp = clean_fingerprint(&probe);
    let make_classification = || {
        classify_delivery(
            &native_impacting_sources(),
            &synthetic_layout(),
            resolved_base(),
            false,
            &["src/lib.rs".into()],
        )
        .unwrap()
    };

    // 1. Focused `--select` pass exercising only a unit test -> satisfies ZERO delivery obligations!
    let focused_unit = EvidenceRecord {
        schema_version: 1,
        run_id: "focused-unit-1".into(),
        source_path: None,
        scope: EvidenceScope::Focused {
            selectors: vec!["rules::score_runs".into()],
            covered_tests: vec!["rules::score_runs".into()],
        },
        fingerprint: fp.clone(),
        job_status: JobStatus::Finished,
        exit_code: Some(0),
        detached: false,
        shard: None,
        verdict: Some("passed".into()),
        checks: Vec::new(),
        covered_checks: Vec::new(),
        covered_tests: vec!["rules::score_runs".into()],
        notes: Vec::new(),
    };
    let p1 = dir.path().join("focused-unit.json");
    write_evidence_record(&p1, &focused_unit).unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp.clone()),
        &load_evidence_candidates(&[p1]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
        "focused unit test run MUST NOT satisfy any full delivery obligation"
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("focused"), "{text}");
    assert!(text.contains("rules::score_runs"), "{text}");

    // 2. Focused single-check pass covering ONLY `native:glove` + exact Xvfb resize test ->
    //    accounts ONLY for those 2 exact checks, leaving all remaining 8 delivery obligations due!
    let focused_exact = EvidenceRecord {
        schema_version: 1,
        run_id: "focused-glove-and-resize".into(),
        source_path: None,
        scope: EvidenceScope::Focused {
            selectors: vec!["native:glove".into(), RESIZE_REGRESSION_TEST.into()],
            covered_tests: vec![RESIZE_REGRESSION_TEST.into()],
        },
        fingerprint: fp.clone(),
        job_status: JobStatus::Finished,
        exit_code: Some(0),
        detached: false,
        shard: None,
        verdict: Some("passed".into()),
        checks: Vec::new(),
        covered_checks: vec!["native:glove".into()],
        covered_tests: vec![RESIZE_REGRESSION_TEST.into()],
        notes: Vec::new(),
    };
    let p2 = dir.path().join("focused-exact.json");
    write_evidence_record(&p2, &focused_exact).unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp),
        &load_evidence_candidates(&[p2]),
    );

    let reused_ids: BTreeSet<&str> = plan
        .hosted
        .iter()
        .chain(&plan.native)
        .filter_map(|c| {
            matches!(c.status, PlannedCheckStatus::ReusedEarlierEvidence { .. })
                .then_some(c.check.id.as_str())
        })
        .collect();
    assert_eq!(
        reused_ids,
        BTreeSet::from(["hosted:xvfb-resize", "native:glove"])
    );
    let will_run_ids: BTreeSet<&str> = plan
        .hosted
        .iter()
        .chain(&plan.native)
        .filter_map(|c| {
            matches!(c.status, PlannedCheckStatus::WillRun).then_some(c.check.id.as_str())
        })
        .collect();
    assert_eq!(
        will_run_ids.len(),
        catalog.required_count() - reused_ids.len()
    );
    assert!(will_run_ids.contains("hosted:core-tests"));
    assert!(will_run_ids.contains("native:buy-round"));
    assert!(will_run_ids.contains("native:stadium"));
}

#[test]
fn full_override_ignores_qualifying_prior_evidence_and_runs_all_checks_fresh() {
    let dir = tempfile::tempdir().unwrap();
    let probe = StubProbe::equipped();
    let catalog = ObligationCatalog::baseball();
    let fp = clean_fingerprint(&probe);

    let prior_file = dir.path().join("qualifying.json");
    write_evidence_record(
        &prior_file,
        &full_passing_record("qualifying-full-run", &fp, &catalog),
    )
    .unwrap();

    let classification = classify_delivery(
        &native_impacting_sources(),
        &synthetic_layout(),
        resolved_base(),
        false,
        &["src/lib.rs".into()],
    )
    .unwrap();

    let plan = plan_with_evidence(
        classification,
        &catalog,
        &probe,
        true,
        Some(fp),
        &load_evidence_candidates(&[prior_file]),
    );

    assert!(plan.fresh_full);
    assert!(plan.evidence.reused.is_empty());
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );

    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("[OVERRIDE]"), "{plan_text}");
    assert!(plan_text.contains("qualifying-full-run"), "{plan_text}");
    let total_count = catalog.required_count();
    assert!(
        plan_text.contains(&format!("Checks to execute now ({total_count})")),
        "{plan_text}"
    );
    assert!(
        plan_text.contains("Earlier evidence used (0)"),
        "{plan_text}"
    );

    let runner = StubDeliveryRunner::new();
    let accounting = execute_delivery(&plan, &runner).unwrap();
    assert_eq!(accounting.verdict, DeliveryVerdict::Passed);
    assert_eq!(runner.executed_ids().len(), total_count);

    let rendered = render_delivery_accounting(&accounting);
    assert!(
        rendered.contains(&format!("Checks executed now ({total_count})")),
        "{rendered}"
    );
    assert!(rendered.contains("Earlier evidence used (0)"), "{rendered}");
    assert!(rendered.contains("qualifying-full-run"), "{rendered}");
}

#[test]
fn combined_scenario_reports_all_four_distinct_categories_in_plan_and_accounting() {
    let dir = tempfile::tempdir().unwrap();
    // Host lacks Xvfb/xvfb-run/xdotool/Vulkan/assets, so `hosted:xvfb-resize` is OUTSTANDING
    // while unrelated doc edits skip the 3 required native routes (#216).
    let probe = StubProbe {
        commands: ["xauth"].into_iter().map(String::from).collect(),
        assets: AssetsStatus::Missing {
            expected: PathBuf::from("/repo/local/issue-43/assets"),
            reason: "directory does not exist".into(),
        },
        vulkan: VulkanStatus::Missing {
            reason: "no Vulkan ICD".into(),
        },
        renderer: RendererEnvironment {
            detected_vulkan: "missing (no Vulkan ICD)".into(),
            ..RendererEnvironment::default()
        },
    };
    let catalog = ObligationCatalog::baseball();
    let fp = DeliveryFingerprint {
        commit: "3333333333333333333333333333333333333333".into(),
        working_tree_dirty: false,
        suite_inputs_hash: "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee".into(),
        assets_manifest_hash: None,
        renderer_env: probe.renderer_env(),
    };

    // Unrelated doc edit in docs/foundation/product.md (#216):
    // required native routes (buy-round, glove, stadium) -> Category 3 (Explained unrelated skips).
    let sources = MemorySources::default()
        .both("src/lib.rs", "pub fn runs(n: u8) -> u8 { n }\n")
        .both("src/main.rs", "fn main() {}\n")
        .both("tools/src/lib.rs", "pub fn ok() -> bool { true }\n")
        .both("docs/foundation/product.md", "# Product\n")
        .now("docs/foundation/product.md", "# Product\nClarified.\n");
    let classification = classify_delivery(
        &sources,
        &synthetic_layout(),
        resolved_base(),
        false,
        &["docs/foundation/product.md".into()],
    )
    .unwrap();

    // Prior run satisfies 3 hosted checks -> Category 2 (Earlier evidence used).
    let prior_checks: Vec<RecordedCheck> = catalog.hosted_cpu[0..3]
        .iter()
        .map(|c| RecordedCheck {
            id: c.id.clone(),
            tier: c.tier,
            command_summary: c.command_summary.clone(),
            status: "passed".into(),
            detail: "ok".into(),
            passed_tests: Vec::new(),
            duration_ms: None,
        })
        .collect();
    let partial_hosted = EvidenceRecord {
        schema_version: 1,
        run_id: "prior-hosted-subset".into(),
        source_path: None,
        scope: EvidenceScope::Full,
        fingerprint: fp.clone(),
        job_status: JobStatus::Finished,
        exit_code: Some(0),
        detached: false,
        shard: None,
        verdict: Some("passed".into()),
        covered_checks: prior_checks.iter().map(|c| c.id.clone()).collect(),
        checks: prior_checks,
        covered_tests: Vec::new(),
        notes: Vec::new(),
    };
    let prior_path = dir.path().join("prior-hosted.json");
    write_evidence_record(&prior_path, &partial_hosted).unwrap();

    // Also pass an absent path so rejected-evidence reporting is exercised alongside all 4 categories.
    let missing_path = dir.path().join("missing-prior.json");
    let candidates = load_evidence_candidates(&[prior_path, missing_path]);

    let plan = plan_with_evidence(
        classification,
        &catalog,
        &probe,
        false,
        Some(fp),
        &candidates,
    );

    // Pre-execution plan distinctly accounts for all required obligations across all 4 categories:
    // remaining hosted_cpu checks WillRun, first 3 hosted_cpu checks ReusedEarlierEvidence,
    // all required_native routes SkippedUnrelated, and hosted_xvfb BlockedMissingPrerequisites.
    let native_count = catalog.native_count();
    let total_count = catalog.required_count();
    let reused_expected = partial_hosted.checks.len();
    let will_run_expected = catalog.hosted_cpu.len() - reused_expected;
    let xvfb_expected = catalog.hosted_xvfb.len();
    let plan_text = render_delivery_plan(&plan);
    assert!(
        plan_text.contains(&format!("Checks to execute now ({will_run_expected})")),
        "{plan_text}"
    );
    assert!(
        plan_text.contains(&format!("Earlier evidence used ({reused_expected})")),
        "{plan_text}"
    );
    assert!(
        plan_text.contains(&format!("Explained unrelated skips ({native_count})")),
        "{plan_text}"
    );
    assert!(
        plan_text.contains(&format!(
            "Incomplete, outstanding, or blocked work ({xvfb_expected})"
        )),
        "{plan_text}"
    );
    assert!(plan_text.contains("prior-hosted-subset"), "{plan_text}");
    assert!(plan_text.contains("missing-prior.json"), "{plan_text}");

    let runner = StubDeliveryRunner::new();
    let accounting = execute_delivery(&plan, &runner).unwrap();
    assert_eq!(accounting.verdict, DeliveryVerdict::Incomplete);
    assert_eq!(runner.executed_ids().len(), will_run_expected);
    assert_eq!(accounting.checks.len(), total_count);

    let reused_count = accounting
        .checks
        .iter()
        .filter(|c| {
            matches!(
                c.outcome,
                AccountedCheckOutcome::ReusedEarlierEvidence { .. }
            )
        })
        .count();
    let passed_count = accounting
        .checks
        .iter()
        .filter(|c| matches!(c.outcome, AccountedCheckOutcome::Passed { .. }))
        .count();
    let skipped_count = accounting
        .checks
        .iter()
        .filter(|c| matches!(c.outcome, AccountedCheckOutcome::SkippedUnrelated { .. }))
        .count();
    let outstanding_count = accounting
        .checks
        .iter()
        .filter(|c| {
            matches!(
                c.outcome,
                AccountedCheckOutcome::OutstandingMissingPrerequisites { .. }
            )
        })
        .count();
    assert_eq!(
        (passed_count, reused_count, skipped_count, outstanding_count),
        (
            will_run_expected,
            reused_expected,
            native_count,
            xvfb_expected
        )
    );

    let rendered = render_delivery_accounting(&accounting);
    assert!(
        rendered.contains(&format!("Checks executed now ({will_run_expected})")),
        "{rendered}"
    );
    assert!(
        rendered.contains(&format!("Earlier evidence used ({reused_expected})")),
        "{rendered}"
    );
    assert!(
        rendered.contains(&format!("Explained unrelated skips ({native_count})")),
        "{rendered}"
    );
    assert!(
        rendered.contains(&format!(
            "Incomplete, outstanding, or failed work ({xvfb_expected})"
        )),
        "{rendered}"
    );
    assert!(rendered.contains("hosted:xvfb-resize"), "{rendered}");
    assert!(rendered.contains("missing-prior.json"), "{rendered}");
    assert!(rendered.contains("INCOMPLETE"), "{rendered}");
}

// ---------- End-to-end real-Git CLI tests (#216) ----------

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "user.name=Delivery",
            "-c",
            "user.email=delivery@example.invalid",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn write_repo_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(full, content).unwrap();
}

fn write_exec(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}

struct EvidenceCliFixture {
    _scratch: tempfile::TempDir,
    root: PathBuf,
    base_sha: String,
    fake_bin: PathBuf,
    vulkan_icd: PathBuf,
    assets_dir: PathBuf,
    exec_log: PathBuf,
}

impl EvidenceCliFixture {
    // Creates a miniature real Git repository with fake cargo/xvfb/native shims (#216).
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("repo");
        fs::create_dir_all(&root).unwrap();

        write_repo_file(
            &root,
            "Cargo.toml",
            "[package]\nname = \"baseball-highlights-unfolded\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        );
        write_repo_file(
            &root,
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"baseball-highlights-unfolded\"\nversion = \"0.1.0\"\n",
        );
        write_repo_file(
            &root,
            "src/lib.rs",
            "pub fn runs(n: u8) -> u8 { n }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn sample_ok() { assert_eq!(super::runs(1), 1); }\n}\n",
        );
        write_repo_file(&root, "src/main.rs", "fn main() {}\n");
        write_repo_file(&root, "docs/foundation/product.md", "# Product\n");

        write_exec(
            &root.join("scripts/no-python"),
            "#!/bin/sh\nprintf 'script:no-python\\n' >> \"$DELIVERY_LOG\"\nexit 0\n",
        );
        write_exec(
            &root.join("scripts/lint-shell"),
            "#!/bin/sh\nprintf 'script:lint-shell\\n' >> \"$DELIVERY_LOG\"\nexit 0\n",
        );
        for route in ["buy-round", "glove", "stadium"] {
            write_exec(
                &root.join(format!("scripts/native-{route}")),
                &format!(
                    "#!/bin/sh\nprintf 'Vulkan adapter (sf) NVIDIA GeForce RTX 2080 Ti\\n'\nprintf 'script:native-{route} %s\\n' \"$*\" >> \"$DELIVERY_LOG\"\nexit 0\n"
                ),
            );
        }

        git(&root, &["init", "-q"]);
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-q", "-m", "base"]);
        let base_sha = git(&root, &["rev-parse", "HEAD"]).trim().to_string();

        // Commit a native-impacting change so full delivery suite is required.
        write_repo_file(
            &root,
            "src/lib.rs",
            "pub fn runs(n: u8) -> u8 { n + 1 }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn sample_ok() { assert_eq!(super::runs(1), 2); }\n}\n",
        );
        git(&root, &["add", "src/lib.rs"]);
        git(&root, &["commit", "-q", "-m", "change runs"]);

        let fake_bin = scratch.path().join("fake-bin");
        fs::create_dir_all(&fake_bin).unwrap();
        let exec_log = scratch.path().join("exec.log");

        write_exec(
            &fake_bin.join("cargo"),
            r#"#!/bin/sh
printf 'cargo:%s\n' "$*" >> "$DELIVERY_LOG"
case " $* " in
*" desktop::resize_tests::resize_waits_for_the_client_to_paint_the_bottom_strip "*)
    printf 'running 1 test\ntest desktop::resize_tests::resize_waits_for_the_client_to_paint_the_bottom_strip ... ok\n\ntest result: ok. 1 passed; 0 failed;\n'
    ;;
*" tests::sample_ok "*)
    printf 'running 1 test\ntest tests::sample_ok ... ok\n\ntest result: ok. 1 passed; 0 failed;\n'
    ;;
*" test "*)
    printf 'running 1 test\ntest tests::sample_ok ... ok\n\ntest result: ok. 1 passed; 0 failed;\n'
    ;;
esac
exit 0
"#,
        );
        write_exec(
            &fake_bin.join("xvfb-run"),
            "#!/bin/sh\nprintf 'xvfb-run:%s\\n' \"$*\" >> \"$DELIVERY_LOG\"\nshift\nexec \"$@\"\n",
        );
        for tool in ["Xvfb", "xauth", "xdotool"] {
            write_exec(&fake_bin.join(tool), "#!/bin/sh\nexit 0\n");
        }

        let vulkan_icd = scratch.path().join("mock_icd.json");
        fs::write(&vulkan_icd, "{}\n").unwrap();

        let assets_dir = scratch.path().join("audited-assets");
        fs::create_dir_all(&assets_dir).unwrap();
        fs::write(assets_dir.join("SHA256SUMS"), "0000  ST-001.png\n").unwrap();

        Self {
            _scratch: scratch,
            root,
            base_sha,
            fake_bin,
            vulkan_icd,
            assets_dir,
            exec_log,
        }
    }

    fn run_with_env(
        &self,
        args: &[&str],
        extra_env: &[(&str, &str)],
    ) -> (i32, String, String, String) {
        let _ = fs::remove_file(&self.exec_log);
        let path_env = format!(
            "{}:{}",
            self.fake_bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_baseball-tools"));
        cmd.args(["check", "--root"])
            .arg(&self.root)
            .args(args)
            .env("PATH", path_env)
            .env("VK_DRIVER_FILES", &self.vulkan_icd)
            .env("WGPU_BACKEND", "vulkan")
            .env_remove("VK_ICD_FILENAMES")
            .env_remove("WGPU_ADAPTER_NAME")
            .env("DELIVERY_LOG", &self.exec_log);
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let output = cmd.output().unwrap();
        let log = fs::read_to_string(&self.exec_log).unwrap_or_default();
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            log,
        )
    }
}

#[test]
fn cli_record_and_reuse_qualifying_delivery_evidence_and_full_override_end_to_end() {
    let _guard = common::scripts();
    let fx = EvidenceCliFixture::new();
    let evidence_dir = fx._scratch.path().join("evidence");

    // 1. Record complete passing delivery evidence on clean commit.
    let (code, stdout, stderr, log) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--record-evidence",
            evidence_dir.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("Recorded delivery evidence"), "{stdout}");
    assert!(stdout.contains("Delivery verdict (PASSED)"), "{stdout}");
    assert!(log.contains("script:native-buy-round"), "{log}");

    // Verify recorded JSON carries observed adapter + qualifying conditions.
    let recorded_files: Vec<PathBuf> = fs::read_dir(&evidence_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(recorded_files.len(), 1);
    let recorded_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&recorded_files[0]).unwrap()).unwrap();
    assert_eq!(
        recorded_json["fingerprint"]["renderer_env"]["observed_adapter"],
        "NVIDIA GeForce RTX 2080 Ti"
    );
    assert_eq!(recorded_json["job_status"], "finished");
    assert_eq!(recorded_json["exit_code"], 0);
    assert_eq!(recorded_json["scope"], "full");
    // Recorded checks and top-level covered_tests carry exact parsed test names (#216).
    let core_check = recorded_json["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "hosted:core-tests")
        .unwrap();
    assert_eq!(
        core_check["passed_tests"],
        serde_json::json!(["tests::sample_ok"])
    );
    let resize_check = recorded_json["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "hosted:xvfb-resize")
        .unwrap();
    assert_eq!(
        resize_check["passed_tests"],
        serde_json::json!([RESIZE_REGRESSION_TEST])
    );
    assert!(stdout.contains("1 test(s) passed (ok)"), "{stdout}");
    assert!(
        !stdout.contains("passed tests (1): tests::sample_ok"),
        "default delivery summary should omit verbose passed-test dumps:\n{stdout}"
    );

    // 2. Reuse qualifying prior evidence -> 0 checks executed, reuse explained before execution!
    let (code, stdout, stderr, log) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--reuse-evidence",
            evidence_dir.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(log.is_empty(), "expected ZERO re-executions, got:\n{log}");
    let total_count = ObligationCatalog::baseball().required_count();
    assert!(stdout.contains("Checks to execute now (0)"), "{stdout}");
    assert!(stdout.contains("Checks executed now (0)"), "{stdout}");
    assert!(
        stdout.contains(&format!("Earlier evidence used ({total_count})")),
        "{stdout}"
    );
    assert!(stdout.contains("NVIDIA GeForce RTX 2080 Ti"), "{stdout}");
    assert!(stdout.contains("Delivery verdict (PASSED)"), "{stdout}");

    // 3. `--full` override with qualifying prior evidence -> ignores evidence and runs all fresh!
    let (code, stdout, stderr, log) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--reuse-evidence",
            evidence_dir.to_str().unwrap(),
            "--full",
            "--verbose",
        ],
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("[OVERRIDE]"), "{stdout}");
    assert!(stdout.contains("Earlier evidence used (0)"), "{stdout}");
    assert!(
        stdout.contains(&format!("Checks executed now ({total_count})")),
        "{stdout}"
    );
    assert!(
        stdout.contains("passed tests (1): tests::sample_ok"),
        "{stdout}"
    );
    assert!(log.contains("script:no-python"), "{log}");
    assert!(log.contains("script:native-buy-round"), "{log}");
    assert!(log.contains("script:native-glove"), "{log}");
    assert!(log.contains("script:native-stadium"), "{log}");
}

#[test]
fn cli_changed_renderer_assets_dirty_tree_and_stale_inputs_reject_reuse_end_to_end() {
    let _guard = common::scripts();
    let fx = EvidenceCliFixture::new();
    let evidence_file = fx._scratch.path().join("prior.json");

    // Record passing evidence.
    let (code, stdout, stderr, _) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--write-evidence",
            evidence_file.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");

    // 1. Changed WGPU_BACKEND -> rejects native obligations and executes them fresh.
    let (code, stdout, stderr, log) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--reuse-evidence",
            evidence_file.to_str().unwrap(),
        ],
        &[("WGPU_BACKEND", "gl")],
    );
    let catalog = ObligationCatalog::baseball();
    let (hosted_count, native_count, total_count) = (
        catalog.hosted_count(),
        catalog.native_count(),
        catalog.required_count(),
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("WGPU_BACKEND"), "{stdout}");
    assert!(
        stdout.contains(&format!("Checks executed now ({native_count})")),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!("Earlier evidence used ({hosted_count})")),
        "{stdout}"
    );
    assert!(log.contains("script:native-buy-round"), "{log}");
    assert!(log.contains("script:native-glove"), "{log}");
    assert!(log.contains("script:native-stadium"), "{log}");

    // 2. Changed assets manifest -> rejects native obligations and executes them fresh.
    fs::write(fx.assets_dir.join("SHA256SUMS"), "1111  ST-001.png\n").unwrap();
    let (code, stdout, stderr, log) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--reuse-evidence",
            evidence_file.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("assets_manifest_hash"), "{stdout}");
    assert!(log.contains("script:native-buy-round"), "{log}");

    // Restore assets manifest for next checks.
    fs::write(fx.assets_dir.join("SHA256SUMS"), "0000  ST-001.png\n").unwrap();

    // 3. Dirty working tree -> rejects ALL prior evidence!
    write_repo_file(&fx.root, "docs/foundation/product.md", "# Dirty edit\n");
    let (code, stdout, stderr, log) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--reuse-evidence",
            evidence_file.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("dirty"), "{stdout}");
    assert!(stdout.contains("Earlier evidence used (0)"), "{stdout}");
    assert!(
        stdout.contains(&format!("Checks executed now ({total_count})")),
        "{stdout}"
    );
    assert!(log.contains("script:no-python"), "{log}");
    assert!(log.contains("script:native-buy-round"), "{log}");

    // 4. Commit a change to src/lib.rs (clean tree, stale suite_inputs_hash) -> rejects ALL!
    git(&fx.root, &["checkout", "--", "docs/foundation/product.md"]);
    write_repo_file(
        &fx.root,
        "src/lib.rs",
        "pub fn runs(n: u8) -> u8 { n + 2 }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn sample_ok() { assert_eq!(super::runs(1), 3); }\n}\n",
    );
    git(&fx.root, &["add", "src/lib.rs"]);
    git(&fx.root, &["commit", "-q", "-m", "bump runs"]);

    let (code, stdout, stderr, log) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--reuse-evidence",
            evidence_file.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("suite_inputs_hash"), "{stdout}");
    assert!(stdout.contains("Earlier evidence used (0)"), "{stdout}");
    assert!(
        stdout.contains(&format!("Checks executed now ({total_count})")),
        "{stdout}"
    );
    assert!(log.contains("script:no-python"), "{log}");
    assert!(log.contains("script:native-buy-round"), "{log}");
}

#[test]
fn cli_reuses_native_checks_across_a_documentation_only_rebase() {
    let _guard = common::scripts();
    let fx = EvidenceCliFixture::new();
    let evidence = fx._scratch.path().join("prior.json");
    let documents = ["README.md", ".claude/skills/implement/SKILL.md"];
    for path in documents {
        write_repo_file(&fx.root, path, "# Earlier guidance\n");
    }
    git(&fx.root, &["add", "--", documents[0], documents[1]]);
    git(&fx.root, &["commit", "-q", "-m", "record earlier guidance"]);

    let delivery = [
        "--delivery",
        "--base",
        &fx.base_sha,
        "--assets",
        fx.assets_dir.to_str().unwrap(),
    ];
    let (code, stdout, stderr, _) = fx.run_with_env(
        &[
            delivery.as_slice(),
            &["--record-evidence", evidence.to_str().unwrap()],
        ]
        .concat(),
        &[],
    );
    let catalog = ObligationCatalog::baseball();
    let (hosted_count, native_count, total_count) = (
        catalog.hosted_count(),
        catalog.native_count(),
        catalog.required_count(),
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        stdout.contains(&format!("{total_count} executed passed")),
        "{stdout}"
    );

    for path in documents {
        write_repo_file(&fx.root, path, "# Revised guidance\n");
    }
    git(&fx.root, &["add", "--", documents[0], documents[1]]);
    git(&fx.root, &["commit", "-q", "-m", "revise guidance"]);

    let reuse = [
        delivery.as_slice(),
        &["--reuse-evidence", evidence.to_str().unwrap()],
    ]
    .concat();
    let (code, stdout, stderr, log) = fx.run_with_env(&reuse, &[]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        stdout.contains(&format!(
            "{hosted_count} executed passed, {native_count} reused"
        )),
        "{stdout}"
    );
    assert!(stdout.contains("documentation-only rebase"), "{stdout}");
    assert!(log.contains("script:no-python"), "{log}");
    assert!(!log.contains("script:native-"), "{log}");

    let route = "scripts/native-buy-round";
    write_exec(&fx.root.join(route), "#!/bin/sh\nexit 1\n");
    git(&fx.root, &["add", "--", route]);
    git(&fx.root, &["commit", "-q", "-m", "change native launcher"]);
    let (code, stdout, stderr, _) = fx.run_with_env(&[reuse.as_slice(), &["--list"]].concat(), &[]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        stdout.contains(&format!("Checks to execute now ({total_count})")),
        "{stdout}"
    );
    assert!(stdout.contains("Earlier evidence used (0)"), "{stdout}");
}

#[test]
fn cli_rejects_reuse_across_a_rebase_that_edits_an_embedded_readme() {
    let _guard = common::scripts();
    let fx = EvidenceCliFixture::new();
    let evidence = fx._scratch.path().join("prior.json");
    write_repo_file(&fx.root, "README.md", "# Earlier guidance\n");
    write_repo_file(
        &fx.root,
        "src/lib.rs",
        "pub const GUIDE: &str = include_str!(\"../README.md\");\n",
    );
    git(&fx.root, &["add", "--", "README.md", "src/lib.rs"]);
    git(
        &fx.root,
        &["commit", "-q", "-m", "embed README in the game"],
    );
    let delivery = [
        "--delivery",
        "--base",
        &fx.base_sha,
        "--assets",
        fx.assets_dir.to_str().unwrap(),
    ];
    let (code, stdout, stderr, _) = fx.run_with_env(
        &[
            delivery.as_slice(),
            &["--record-evidence", evidence.to_str().unwrap()],
        ]
        .concat(),
        &[],
    );
    let total_count = ObligationCatalog::baseball().required_count();
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        stdout.contains(&format!("{total_count} executed passed")),
        "{stdout}"
    );

    write_repo_file(&fx.root, "README.md", "# Revised embedded guidance\n");
    git(&fx.root, &["add", "--", "README.md"]);
    git(&fx.root, &["commit", "-q", "-m", "edit embedded README"]);
    let (code, stdout, stderr, _) = fx.run_with_env(
        &[
            delivery.as_slice(),
            &["--reuse-evidence", evidence.to_str().unwrap(), "--list"],
        ]
        .concat(),
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        stdout.contains(&format!("Checks to execute now ({total_count})")),
        "{stdout}"
    );
    assert!(stdout.contains("Earlier evidence used (0)"), "{stdout}");
}

#[test]
fn cli_focused_recorded_evidence_never_satisfies_delivery_obligations_end_to_end() {
    let _guard = common::scripts();
    let fx = EvidenceCliFixture::new();
    let focused_file = fx._scratch.path().join("focused.json");

    // 1. Run focused `--select sample_ok --record-evidence`.
    let (code, stdout, stderr, _log) = fx.run_with_env(
        &[
            "--select",
            "sample_ok",
            "--record-evidence",
            focused_file.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("Recorded focused evidence"), "{stdout}");

    // 2. Pass focused evidence to `--delivery --reuse-evidence` -> 0 obligations reused!
    let (code, stdout, stderr, log) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--reuse-evidence",
            focused_file.to_str().unwrap(),
        ],
        &[],
    );
    let total_count = ObligationCatalog::baseball().required_count();
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("[FOCUSED]"), "{stdout}");
    assert!(stdout.contains("tests::sample_ok"), "{stdout}");
    assert!(stdout.contains("Earlier evidence used (0)"), "{stdout}");
    assert!(
        stdout.contains(&format!("Checks executed now ({total_count})")),
        "{stdout}"
    );
    assert!(log.contains("script:no-python"), "{log}");
    assert!(log.contains("script:native-buy-round"), "{log}");
}

#[test]
fn cli_partial_shard_and_unfinished_detached_job_leave_obligations_outstanding_and_exit_nonzero() {
    let _guard = common::scripts();
    let fx = EvidenceCliFixture::new();
    let prior_dir = fx._scratch.path().join("mixed-prior");
    fs::create_dir_all(&prior_dir).unwrap();

    // First record a real passing file to grab the real repo's exact suite_inputs_hash & commit.
    let template_file = fx._scratch.path().join("template.json");
    let (code, stdout, stderr, _) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--write-evidence",
            template_file.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    let template: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&template_file).unwrap()).unwrap();

    // Write partial shard 1/3 (missing 2/3 and 3/3) + an unfinished detached job (`running`, `exit_code: null`).
    let mut shard1 = template.clone();
    shard1["run_id"] = serde_json::json!("detached-shard-1");
    shard1["detached"] = serde_json::json!(true);
    shard1["shard"] = serde_json::json!({
        "shard_index": 1,
        "shard_total": 3,
        "group": "shards-99"
    });
    fs::write(
        prior_dir.join("shard-1.json"),
        serde_json::to_vec_pretty(&shard1).unwrap(),
    )
    .unwrap();

    let mut running_detached = template;
    running_detached["run_id"] = serde_json::json!("detached-still-running");
    running_detached["detached"] = serde_json::json!(true);
    running_detached["job_status"] = serde_json::json!("running");
    running_detached["exit_code"] = serde_json::Value::Null;
    fs::write(
        prior_dir.join("detached-running.json"),
        serde_json::to_vec_pretty(&running_detached).unwrap(),
    )
    .unwrap();

    // Run on a bare host missing xdotool/Vulkan/assets -> MUST exit non-zero (3) and leave native checks OUTSTANDING!
    let bare_bin = fx._scratch.path().join("bare-bin");
    fs::create_dir_all(&bare_bin).unwrap();
    fs::copy(fx.fake_bin.join("cargo"), bare_bin.join("cargo")).unwrap();
    for needed in ["git", "sh"] {
        let which = Command::new("which").arg(needed).output().unwrap();
        let real = PathBuf::from(String::from_utf8(which.stdout).unwrap().trim());
        std::os::unix::fs::symlink(real, bare_bin.join(needed)).unwrap();
    }
    let missing_assets = fx._scratch.path().join("no-assets");
    let missing_icd = fx._scratch.path().join("no-icd.json");

    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["check", "--root"])
        .arg(&fx.root)
        .args(["--delivery", "--base", &fx.base_sha, "--assets"])
        .arg(&missing_assets)
        .args(["--reuse-evidence"])
        .arg(&prior_dir)
        .env("PATH", &bare_bin)
        .env("VK_DRIVER_FILES", &missing_icd)
        .env("DELIVERY_LOG", &fx.exec_log)
        .output()
        .unwrap();

    let exit_code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(
        exit_code, 0,
        "expected non-zero exit!\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("INCOMPLETE"), "{stdout}");
    assert!(stdout.contains("2/3, 3/3"), "{stdout}");
    assert!(stdout.contains("detached-still-running"), "{stdout}");
    assert!(stdout.contains("Earlier evidence used (0)"), "{stdout}");
    assert!(stdout.contains("native:buy-round"), "{stdout}");
    assert!(stdout.contains("native:glove"), "{stdout}");
    assert!(stdout.contains("native:stadium"), "{stdout}");

    // Also verify invalid evidence flag combinations are refused with clap exit 2.
    for bad in [
        vec!["--reuse-evidence", "/tmp/some.json"],
        vec!["--delivery", "--list", "--record-evidence", "/tmp/out.json"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
            .args(["check", "--root"])
            .arg(&fx.root)
            .args(&bad)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected clap exit 2 for {bad:?}, stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn detached_start_and_exit_markers_govern_terminal_outcome() {
    let probe = StubProbe::equipped();
    let catalog = ObligationCatalog::baseball();
    let fp = clean_fingerprint(&probe);
    let make_classification = || {
        classify_delivery(
            &native_impacting_sources(),
            &synthetic_layout(),
            resolved_base(),
            false,
            &["src/lib.rs".into()],
        )
        .unwrap()
    };

    // 1. `start` WITHOUT `exit` alongside a JSON file claiming `finished` + `exit_code: 0`
    //    and `detached: false` MUST be rejected as unfinished (#216)!
    let dir_unfinished = tempfile::tempdir().unwrap();
    fs::write(dir_unfinished.path().join("start"), "revision: 22222222\n").unwrap();
    let rec_claims_done = full_passing_record("unfinished-with-json", &fp, &catalog);
    write_evidence_record(
        &dir_unfinished.path().join("evidence.json"),
        &rec_claims_done,
    )
    .unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp.clone()),
        &load_evidence_candidates(&[dir_unfinished.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
        "start without exit alongside JSON MUST be rejected as unfinished"
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("unfinished"), "{text}");

    // 2. `start` + `running` JSON + sibling `exit` containing `0` -> QUALIFIES (#216)!
    let dir_running_exit0 = tempfile::tempdir().unwrap();
    fs::write(
        dir_running_exit0.path().join("start"),
        "revision: 22222222\n",
    )
    .unwrap();
    fs::write(dir_running_exit0.path().join("exit"), "0\n").unwrap();
    let mut rec_running_0 = full_passing_record("running-then-exit-0", &fp, &catalog);
    rec_running_0.job_status = JobStatus::Running;
    rec_running_0.exit_code = None;
    rec_running_0.verdict = None;
    rec_running_0.detached = false;
    write_evidence_record(
        &dir_running_exit0.path().join("evidence.json"),
        &rec_running_0,
    )
    .unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp.clone()),
        &load_evidence_candidates(&[dir_running_exit0.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::ReusedEarlierEvidence { .. })),
        "running JSON + sibling exit 0 should qualify:\n{}",
        render_delivery_plan(&plan)
    );

    // 3. `start` + `running` JSON + sibling `exit` containing `1` -> REJECTED as failed (#216)!
    let dir_running_exit1 = tempfile::tempdir().unwrap();
    fs::write(
        dir_running_exit1.path().join("start"),
        "revision: 22222222\n",
    )
    .unwrap();
    fs::write(dir_running_exit1.path().join("exit"), "1\n").unwrap();
    let mut rec_running_1 = full_passing_record("running-then-exit-1", &fp, &catalog);
    rec_running_1.job_status = JobStatus::Running;
    rec_running_1.exit_code = None;
    rec_running_1.verdict = None;
    write_evidence_record(
        &dir_running_exit1.path().join("evidence.json"),
        &rec_running_1,
    )
    .unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp.clone()),
        &load_evidence_candidates(&[dir_running_exit1.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
        "running JSON + sibling exit 1 MUST be rejected as failed"
    );
    let text = render_delivery_plan(&plan);
    assert!(
        text.contains("failed") && text.contains("exit_code=1"),
        "{text}"
    );

    // 4. `start` + `finished` JSON (`exit_code: 0`, `detached: false`) + sibling `exit` = `1`
    //    -> REJECTED as failed (#216)!
    let dir_finished_exit1 = tempfile::tempdir().unwrap();
    fs::write(
        dir_finished_exit1.path().join("start"),
        "revision: 22222222\n",
    )
    .unwrap();
    fs::write(dir_finished_exit1.path().join("exit"), "1\n").unwrap();
    let rec_finished_1 = full_passing_record("finished-but-exit-1", &fp, &catalog);
    write_evidence_record(
        &dir_finished_exit1.path().join("evidence.json"),
        &rec_finished_1,
    )
    .unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp),
        &load_evidence_candidates(&[dir_finished_exit1.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
        "finished JSON + sibling exit 1 MUST be rejected as failed"
    );
    let text = render_delivery_plan(&plan);
    assert!(
        text.contains("failed") && text.contains("exit_code=1"),
        "{text}"
    );
}

#[test]
fn recorded_check_non_passing_status_is_rejected_for_full_records_and_shards() {
    let probe = StubProbe::equipped();
    let catalog = ObligationCatalog::baseball();
    let fp = clean_fingerprint(&probe);
    let make_classification = || {
        classify_delivery(
            &native_impacting_sources(),
            &synthetic_layout(),
            resolved_base(),
            false,
            &["src/lib.rs".into()],
        )
        .unwrap()
    };

    // 1. Unsharded record claims finished/exit 0/passed and lists all checks in `covered_checks`,
    //    but `hosted:core-tests` has status "failed" and `hosted:clippy` has status "incomplete" (#216).
    let dir1 = tempfile::tempdir().unwrap();
    let mut bad_full = full_passing_record("full-with-bad-checks", &fp, &catalog);
    for c in &mut bad_full.checks {
        if c.id == "hosted:core-tests" {
            c.status = "failed".into();
        } else if c.id == "hosted:clippy" {
            c.status = "incomplete".into();
        }
    }
    let p1 = dir1.path().join("bad-full.json");
    write_evidence_record(&p1, &bad_full).unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp.clone()),
        &load_evidence_candidates(&[p1]),
    );
    let will_run: BTreeSet<&str> = plan
        .hosted
        .iter()
        .chain(&plan.native)
        .filter_map(|c| {
            matches!(c.status, PlannedCheckStatus::WillRun).then_some(c.check.id.as_str())
        })
        .collect();
    assert_eq!(
        will_run,
        BTreeSet::from(["hosted:core-tests", "hosted:clippy"]),
        "failed/incomplete entries in record.checks MUST NOT be reused"
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("hosted:core-tests"), "{text}");
    assert!(text.contains("hosted:clippy"), "{text}");

    // 2. Shard 1/2 claims finished/exit 0/passed, but one entry in `shard1.checks` is "failed"
    //    -> ENTIRE shard set rejected atomically (0 reused) (#216)!
    let dir2 = tempfile::tempdir().unwrap();
    let all: Vec<&DeliveryCheck> = catalog
        .hosted_cpu
        .iter()
        .chain(&catalog.hosted_xvfb)
        .chain(&catalog.required_native)
        .collect();
    let hosted_count = catalog.hosted_count();
    let mut s1 = shard_record(
        "s1-bad-check",
        &fp,
        &all[..hosted_count],
        1,
        2,
        Some("grp-check-fail"),
        JobStatus::Finished,
        Some(0),
    );
    s1.checks[2].status = "failed".into();
    let s2 = shard_record(
        "s2-ok",
        &fp,
        &all[hosted_count..],
        2,
        2,
        Some("grp-check-fail"),
        JobStatus::Finished,
        Some(0),
    );
    write_evidence_record(&dir2.path().join("shard-1.json"), &s1).unwrap();
    write_evidence_record(&dir2.path().join("shard-2.json"), &s2).unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(fp),
        &load_evidence_candidates(&[dir2.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
        "shard with a non-passing check entry MUST reject entire shard group"
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("did not pass"), "{text}");
}

#[test]
fn split_host_shards_allow_headless_hosted_shard_with_equipped_native_shard() {
    let probe = StubProbe::equipped();
    let catalog = ObligationCatalog::baseball();
    let equipped_fp = clean_fingerprint(&probe);
    let all: Vec<&DeliveryCheck> = catalog
        .hosted_cpu
        .iter()
        .chain(&catalog.hosted_xvfb)
        .chain(&catalog.required_native)
        .collect();

    let make_classification = || {
        classify_delivery(
            &native_impacting_sources(),
            &synthetic_layout(),
            resolved_base(),
            false,
            &["src/lib.rs".into()],
        )
        .unwrap()
    };

    // Headless shard 1/2: SAME commit & suite_inputs_hash, NO card assets, NO Vulkan ICD (#216).
    let headless_fp = DeliveryFingerprint {
        commit: equipped_fp.commit.clone(),
        working_tree_dirty: false,
        suite_inputs_hash: equipped_fp.suite_inputs_hash.clone(),
        assets_manifest_hash: None,
        renderer_env: RendererEnvironment {
            wgpu_adapter_name: None,
            wgpu_backend: None,
            vk_driver_files: None,
            vk_icd_filenames: None,
            detected_vulkan: "missing (no Vulkan ICD manifests found)".into(),
            observed_adapter: None,
        },
    };

    // Keep Xvfb on the equipped shard so the stale-assets case also checks its reuse.
    let hosted_cpu_count = catalog.hosted_cpu.len();
    let dir_ok = tempfile::tempdir().unwrap();
    let s1 = shard_record(
        "hosted-headless-1",
        &headless_fp,
        &all[..hosted_cpu_count],
        1,
        2,
        Some("split-host-1"),
        JobStatus::Finished,
        Some(0),
    );
    let s2 = shard_record(
        "native-equipped-2",
        &equipped_fp,
        &all[hosted_cpu_count..],
        2,
        2,
        Some("split-host-1"),
        JobStatus::Finished,
        Some(0),
    );
    write_evidence_record(&dir_ok.path().join("shard-1.json"), &s1).unwrap();
    write_evidence_record(&dir_ok.path().join("shard-2.json"), &s2).unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(equipped_fp.clone()),
        &load_evidence_candidates(&[dir_ok.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::ReusedEarlierEvidence { .. })),
        "split-host shards with matching suite_inputs_hash should reuse all {} checks:\n{}",
        catalog.required_count(),
        render_delivery_plan(&plan)
    );
    // Native obligations report the equipped shard's verified asset hash and adapter!
    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("bbbbbbbbbbbb"), "{plan_text}");
    assert!(
        plan_text.contains("NVIDIA GeForce RTX 2080 Ti"),
        "{plan_text}"
    );

    // Stale assets invalidate only the native checks on the equipped shard.
    let dir_bad_assets = tempfile::tempdir().unwrap();
    let mut stale_assets_fp = equipped_fp.clone();
    stale_assets_fp.assets_manifest_hash = Some("9999999999999999999999999999999999999999".into());
    let s1 = shard_record(
        "hosted-headless-1",
        &headless_fp,
        &all[..hosted_cpu_count],
        1,
        2,
        Some("split-host-2"),
        JobStatus::Finished,
        Some(0),
    );
    let s2 = shard_record(
        "native-stale-assets-2",
        &stale_assets_fp,
        &all[hosted_cpu_count..],
        2,
        2,
        Some("split-host-2"),
        JobStatus::Finished,
        Some(0),
    );
    write_evidence_record(&dir_bad_assets.path().join("shard-1.json"), &s1).unwrap();
    write_evidence_record(&dir_bad_assets.path().join("shard-2.json"), &s2).unwrap();

    let plan = plan_with_evidence(
        make_classification(),
        &catalog,
        &probe,
        false,
        Some(equipped_fp),
        &load_evidence_candidates(&[dir_bad_assets.path().to_path_buf()]),
    );
    assert!(
        plan.hosted
            .iter()
            .all(|c| matches!(c.status, PlannedCheckStatus::ReusedEarlierEvidence { .. })),
        "hosted checks, including Xvfb on the equipped shard, should still reuse when its assets changed"
    );
    assert!(
        plan.native
            .iter()
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun)),
        "native shard checks MUST be rejected when assets_manifest_hash mismatches"
    );
    let text = render_delivery_plan(&plan);
    assert!(text.contains("assets_manifest_hash"), "{text}");
}

#[test]
fn cli_suite_inputs_hash_invalidates_on_tests_tools_tests_toolchain_and_python_files() {
    let _guard = common::scripts();
    let fx = EvidenceCliFixture::new();

    // Seed synthetic tracked paths consumed by hosted checks (#216):
    // tests/sample_integration.rs, tools/tests/sample_tools.rs, rust-toolchain.toml.
    write_repo_file(
        &fx.root,
        "tests/sample_integration.rs",
        "#[test] fn ok() { assert_eq!(1, 1); }\n",
    );
    write_repo_file(
        &fx.root,
        "tools/tests/sample_tools.rs",
        "#[test] fn ok() { assert_eq!(2, 2); }\n",
    );
    write_repo_file(
        &fx.root,
        "rust-toolchain.toml",
        "[toolchain]\nchannel = \"1.100\"\n",
    );
    git(&fx.root, &["add", "-A"]);
    git(&fx.root, &["commit", "-q", "-m", "add consumed inputs"]);

    let evidence_file = fx._scratch.path().join("baseline.json");
    let (code, stdout, stderr, _) = fx.run_with_env(
        &[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--assets",
            fx.assets_dir.to_str().unwrap(),
            "--record-evidence",
            evidence_file.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");

    // Each clean commit modifying a consumed file MUST change `suite_inputs_hash` and
    // prevent stale reuse (0 reused, all checks execute fresh) (#216).
    for (rel_path, new_content, label) in [
        (
            "tests/sample_integration.rs",
            "#[test] fn ok() { assert_eq!(1 + 1, 2); }\n",
            "tests/*.rs",
        ),
        (
            "tools/tests/sample_tools.rs",
            "#[test] fn ok() { assert_eq!(2 + 2, 4); }\n",
            "tools/tests/",
        ),
        (
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"1.101\"\n",
            "rust-toolchain.toml",
        ),
        (
            "helper.py",
            "print('should invalidate no-python evidence')\n",
            "tracked .py file",
        ),
    ] {
        write_repo_file(&fx.root, rel_path, new_content);
        git(&fx.root, &["add", rel_path]);
        git(
            &fx.root,
            &["commit", "-q", "-m", &format!("change {label}")],
        );

        let (code, stdout, stderr, log) = fx.run_with_env(
            &[
                "--delivery",
                "--base",
                &fx.base_sha,
                "--assets",
                fx.assets_dir.to_str().unwrap(),
                "--reuse-evidence",
                evidence_file.to_str().unwrap(),
            ],
            &[],
        );
        assert_eq!(code, 0, "{label}: stderr: {stderr}\nstdout: {stdout}");
        assert!(
            stdout.contains("suite_inputs_hash"),
            "{label} change MUST invalidate suite_inputs_hash:\n{stdout}"
        );
        assert!(
            stdout.contains("Earlier evidence used (0)"),
            "{label} change MUST prevent stale evidence reuse:\n{stdout}"
        );
        assert!(
            log.contains("script:no-python"),
            "{label} change MUST re-execute checks:\n{log}"
        );
    }
}
