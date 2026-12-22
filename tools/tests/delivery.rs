//! Delivery-mode verification tests (#215): independent obligations, impact
//! classification, prerequisite probing, fresh full-run override, and post-execution
//! accounting.
use baseball_tools::delivery::{
    AGENT_CLIENT_CONFIG, AccountedCheckOutcome, AssetsStatus, BaseResolution, CheckKind,
    CheckRunOutput, DeliveryCheck, DeliveryFingerprint, DeliveryImpact, DeliveryPlanRequest,
    DeliveryRunner, DeliveryVerdict, EnvironmentProbe, ObligationCatalog, ObligationTier,
    PlannedCheckStatus, RESIZE_REGRESSION_TEST, RendererEnvironment, VulkanStatus,
    build_delivery_plan, classify_delivery, execute_delivery, render_delivery_accounting,
    render_delivery_accounting_verbose, render_delivery_plan,
};
use baseball_tools::select::{GitSources, Sources, Target, TargetSpec, WorkspaceLayout};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

struct StubProbe {
    commands: BTreeSet<String>,
    assets: AssetsStatus,
    vulkan: VulkanStatus,
}

impl StubProbe {
    fn equipped() -> Self {
        Self {
            commands: ["xvfb-run", "Xvfb", "xauth", "xdotool"]
                .into_iter()
                .map(String::from)
                .collect(),
            assets: AssetsStatus::Available {
                dir: PathBuf::from("/cards/assets"),
                manifest: PathBuf::from("/cards/assets/SHA256SUMS"),
            },
            vulkan: VulkanStatus::Available {
                detail: "mock-icd.json".into(),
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
        RendererEnvironment {
            detected_vulkan: match &self.vulkan {
                VulkanStatus::Available { detail } => detail.clone(),
                VulkanStatus::Missing { reason } => format!("missing ({reason})"),
            },
            ..RendererEnvironment::default()
        }
    }
}

#[test]
fn obligations_match_workflow_and_separate_required_native_from_optional_route_catalog() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let catalog = ObligationCatalog::baseball();

    // Hosted CPU obligations match scripts/check (10 checks).
    let cpu_ids: Vec<&str> = catalog.hosted_cpu.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        cpu_ids,
        vec![
            "hosted:no-python",
            "hosted:shellcheck",
            "hosted:fmt",
            "hosted:shared-pins",
            "hosted:bevy-version",
            "hosted:core-tests",
            "hosted:clippy",
            "hosted:app-tests",
            "hosted:default-run",
            "hosted:tools-tests",
        ]
    );
    let check_script = std::fs::read_to_string(repo_root.join("scripts/check")).unwrap();
    for check in &catalog.hosted_cpu {
        assert!(
            check_script.contains(&check.command_summary),
            "scripts/check should contain hosted_cpu command {:?} (for {})",
            check.command_summary,
            check.id
        );
    }
    assert!(
        catalog
            .hosted_cpu
            .iter()
            .all(|c| c.tier == ObligationTier::HostedCpu)
    );

    // Hosted Xvfb obligation matches .github/workflows/check.yml resize regression.
    let workflow = std::fs::read_to_string(repo_root.join(".github/workflows/check.yml")).unwrap();
    assert_eq!(catalog.hosted_xvfb.len(), 1);
    let resize = &catalog.hosted_xvfb[0];
    assert_eq!(resize.id, "hosted:xvfb-resize");
    assert_eq!(resize.tier, ObligationTier::HostedXvfb);
    assert!(
        workflow.contains(
            "desktop::resize_tests::resize_waits_for_the_client_to_paint_the_bottom_strip"
        ),
        "workflow should contain resize test"
    );
    assert!(
        resize.command_summary.contains(
            "desktop::resize_tests::resize_waits_for_the_client_to_paint_the_bottom_strip"
        ),
        "{}",
        resize.command_summary
    );

    // Required equipped-machine native obligations are separated from the optional route catalog.
    let required_native_names: BTreeSet<&str> = catalog
        .required_native
        .iter()
        .map(|c| c.id.strip_prefix("native:").unwrap())
        .collect();
    assert_eq!(
        required_native_names,
        BTreeSet::from(["buy-round", "glove", "stadium"])
    );
    for check in &catalog.required_native {
        assert_eq!(check.tier, ObligationTier::EquippedNative);
        let preserves = check.preserves.join(" ");
        assert!(
            preserves.contains("OS-delivered input")
                && preserves.contains("Vulkan")
                && preserves.contains("save")
                && preserves.contains("pixel"),
            "native check {} must declare preserved evidence properties: {preserves}",
            check.id
        );
    }

    let optional_names: BTreeSet<&str> = catalog
        .optional_catalog
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    assert!(
        required_native_names.is_disjoint(&optional_names),
        "required native checks and optional catalog must not overlap"
    );

    // Together, required native routes + optional catalog equal `scripts/native-routes --list`.
    let output = Command::new(repo_root.join("scripts/native-routes"))
        .arg("--list")
        .output()
        .unwrap();
    assert!(output.status.success());
    let script_routes: BTreeSet<String> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(String::from)
        .collect();
    let combined: BTreeSet<String> = required_native_names
        .iter()
        .chain(optional_names.iter())
        .map(|s| (*s).to_string())
        .collect();
    assert_eq!(
        combined, script_routes,
        "required native routes + optional catalog must match scripts/native-routes --list"
    );
}

#[test]
fn prerequisite_probing_names_each_missing_tool_asset_and_vulkan_requirement() {
    let catalog = ObligationCatalog::baseball();
    let repo_root = Path::new("/repo");

    // Fully equipped host -> zero missing prerequisites for all obligations.
    let equipped = StubProbe::equipped();
    for check in catalog
        .hosted_cpu
        .iter()
        .chain(&catalog.hosted_xvfb)
        .chain(&catalog.required_native)
    {
        let missing = ObligationCatalog::missing_prerequisites(check, &equipped, repo_root, None);
        assert!(missing.is_empty(), "{} had missing: {missing:?}", check.id);
    }

    // Host missing xvfb-run, xdotool, card assets, and Vulkan.
    let bare = StubProbe {
        commands: ["xauth"].into_iter().map(String::from).collect(),
        assets: AssetsStatus::Missing {
            expected: PathBuf::from("/repo/local/issue-43/assets"),
            reason: "directory does not exist".into(),
        },
        vulkan: VulkanStatus::Missing {
            reason: "no Vulkan ICD manifest found".into(),
        },
    };

    // Hosted CPU checks still have zero hardware prerequisites.
    for check in &catalog.hosted_cpu {
        assert!(
            ObligationCatalog::missing_prerequisites(check, &bare, repo_root, None).is_empty(),
            "CPU check {} should not require hardware",
            check.id
        );
    }

    // Hosted Xvfb check reports missing xvfb-run and Xvfb (not xdotool/Vulkan/cards).
    let xvfb_missing =
        ObligationCatalog::missing_prerequisites(&catalog.hosted_xvfb[0], &bare, repo_root, None);
    let xvfb_joined = xvfb_missing.join("\n");
    assert!(xvfb_joined.contains("xvfb-run"), "{xvfb_joined}");
    assert!(xvfb_joined.contains("Xvfb"), "{xvfb_joined}");
    assert!(!xvfb_joined.contains("xdotool"), "{xvfb_joined}");
    assert!(!xvfb_joined.contains("Vulkan"), "{xvfb_joined}");

    // Native route reports missing xvfb-run, Xvfb, xdotool, card assets, and Vulkan.
    let native_missing = ObligationCatalog::missing_prerequisites(
        &catalog.required_native[0],
        &bare,
        repo_root,
        None,
    );
    let native_joined = native_missing.join("\n");
    assert!(native_joined.contains("xvfb-run"), "{native_joined}");
    assert!(native_joined.contains("Xvfb"), "{native_joined}");
    assert!(native_joined.contains("xdotool"), "{native_joined}");
    assert!(
        native_joined.contains("local/issue-43/assets"),
        "{native_joined}"
    );
    assert!(native_joined.contains("Vulkan"), "{native_joined}");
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

// Synthetic workspace layout for delivery classification tests (#215).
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
                target: Target::Test("game_two".into()),
                root_file: "tests/game_two.rs".into(),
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

fn synthetic_sources() -> MemorySources {
    // Synthetic crate tree mirroring game includes and hosted test includes (#215).
    MemorySources::default()
        .both(
            "src/lib.rs",
            r#"const LEDGER: &str = include_str!("../docs/foundation/card-content.csv");
pub fn score(n: u8) -> u8 { n + LEDGER.len() as u8 }

#[cfg(test)]
mod tests {
    #[test]
    fn unit_ok() { assert_eq!(super::score(0), super::score(0)); }
}
"#,
        )
        .both(
            "src/main.rs",
            r#"const PARK: &[u8] = include_bytes!("../art/manager-review/park-0.png");
fn main() { let _ = PARK.len(); }
"#,
        )
        .both(
            "tests/game_two.rs",
            r#"const SPEC: &str = include_str!("../docs/specs/two-expert-games.md");
#[test]
fn spec_present() { assert!(!SPEC.is_empty()); }
"#,
        )
        .both(
            "tools/src/lib.rs",
            r#"pub fn drive_window() -> bool { true }

#[cfg(test)]
mod resize_tests {
    #[test]
    #[ignore]
    fn resize_ok() {}
}
"#,
        )
        .both(
            "docs/foundation/card-content.csv",
            "id,name\nST-001,Rookie\n",
        )
        .both("docs/foundation/product.md", "# Product\n")
        .both("docs/specs/two-expert-games.md", "# Spec\n")
        .both("art/manager-review/park-0.png", "PNGDATA")
        .both("assets/stadium/harbor-arcade.glb", "GLBDATA")
        .both("tests/fixtures/expert-game-two-start.json", "{}")
}

fn resolved_base() -> BaseResolution {
    BaseResolution::Resolved {
        label: "origin/main".into(),
        commit: "0123456789abcdef0123456789abcdef01234567".into(),
    }
}

#[test]
fn unrelated_markdown_doc_and_test_only_edits_classify_unrelated_while_noting_hosted_checks() {
    // Genuinely unrelated prose edit in docs/foundation/product.md (#215).
    let sources =
        synthetic_sources().now("docs/foundation/product.md", "# Product\nUpdated prose.\n");
    let report = classify_delivery(
        &sources,
        &synthetic_layout(),
        resolved_base(),
        false,
        &["docs/foundation/product.md".into()],
    )
    .unwrap();
    assert_eq!(report.impact, DeliveryImpact::Unrelated, "{report:?}");
    assert!(!report.requires_native());
    assert!(report.native_reasons.is_empty());
    assert!(report.uncertain_reasons.is_empty());
    assert!(
        report
            .unrelated_reasons
            .iter()
            .any(|r| r.contains("docs/foundation/product.md")),
        "{:?}",
        report.unrelated_reasons
    );
    assert!(
        report
            .hosted_notes
            .iter()
            .any(|n| n.contains("tests/named_paths.rs")),
        "must note hosted named-path check: {:?}",
        report.hosted_notes
    );

    // Doc included ONLY by hosted test tests/game_two.rs -> still Unrelated to native, notes hosted test (#215).
    let sources = synthetic_sources().now(
        "docs/specs/two-expert-games.md",
        "# Spec\nClarified wording.\n",
    );
    let report = classify_delivery(
        &sources,
        &synthetic_layout(),
        resolved_base(),
        false,
        &["docs/specs/two-expert-games.md".into()],
    )
    .unwrap();
    assert_eq!(report.impact, DeliveryImpact::Unrelated, "{report:?}");
    assert!(
        report
            .hosted_notes
            .iter()
            .any(|n| n.contains("tests/game_two.rs")),
        "expected hosted test include note: {:?}",
        report.hosted_notes
    );

    // Edit strictly inside #[cfg(test)] of src/lib.rs -> Unrelated to native runtime (#215).
    let test_only = sources.current("src/lib.rs").unwrap().unwrap().replace(
        "assert_eq!(super::score(0), super::score(0));",
        "let _ = super::score(1);",
    );
    let sources = synthetic_sources().now("src/lib.rs", &test_only);
    let report = classify_delivery(
        &sources,
        &synthetic_layout(),
        resolved_base(),
        false,
        &["src/lib.rs".into()],
    )
    .unwrap();
    assert_eq!(report.impact, DeliveryImpact::Unrelated, "{report:?}");
}

#[test]
fn agent_client_configuration_classifies_unrelated_while_noting_hosted_checks() {
    // Agent clients alone read these; a hook-only change ran the native suite four times in #327.
    for path in [
        ".claude/hooks/no-edit-during-delivery.sh",
        ".claude/settings.json",
        ".claude/skills/implement/SKILL.md",
        ".agents/skills/implement/SKILL.md",
        ".codex/config.toml",
        ".mcp.json",
    ] {
        let sources = synthetic_sources().now(path, "changed");
        let report = classify_delivery(
            &sources,
            &synthetic_layout(),
            resolved_base(),
            false,
            &[path.into()],
        )
        .unwrap();
        assert_eq!(
            report.impact,
            DeliveryImpact::Unrelated,
            "{path} must classify Unrelated: {report:?}"
        );
        assert!(
            report
                .unrelated_reasons
                .iter()
                .any(|r| r.contains(path) && r.contains("agent client")),
            "{:?}",
            report.unrelated_reasons
        );
        assert!(
            report
                .hosted_notes
                .iter()
                .any(|n| n.contains(path) && n.contains("hosted CI still runs")),
            "{:?}",
            report.hosted_notes
        );
    }
}

/// Agent client configuration classifies Unrelated because no build input, script or
/// harness reads it. A new file that names one of these paths must be reviewed: if it
/// reads the checkout's agent configuration, that configuration became a delivery input.
#[test]
fn only_known_files_name_agent_client_configuration() {
    // src/manager names `.claude/settings.json` and `.codex/` files inside the manager
    // role folders it generates, never the checkout's own; the delivery code names the
    // paths to classify them.
    const KNOWN: [&str; 4] = [
        "src/main.rs",
        "src/manager/folders.rs",
        "tools/src/delivery/classify.rs",
        "tools/src/delivery/evidence.rs",
    ];
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let listed = Command::new("git")
        .args(["ls-files", "-z", "--", "src", "tools/src", "scripts"])
        .current_dir(repo_root)
        .output()
        .unwrap();
    assert!(listed.status.success(), "{listed:?}");
    let mut unexpected = Vec::new();
    for file in String::from_utf8(listed.stdout).unwrap().split('\0') {
        if file.is_empty() || KNOWN.contains(&file) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(repo_root.join(file)) else {
            continue;
        };
        // Without the trailing `/`, so `join(".claude")` is caught too.
        if AGENT_CLIENT_CONFIG
            .iter()
            .any(|entry| text.contains(entry.trim_end_matches('/')))
        {
            unexpected.push(file.to_string());
        }
    }
    assert!(
        unexpected.is_empty(),
        "these files name agent client configuration; if one reads the checkout's own, \
         classify that path as a delivery input in tools/src/delivery/classify.rs, \
         otherwise add it to KNOWN with the reason: {unexpected:?}"
    );
}

#[test]
fn embedded_files_runtime_assets_shaders_pins_game_and_harness_code_classify_native_impacting() {
    let layout = synthetic_layout();

    // 1. Embedded CSV inside docs/ (included by src/assets.rs / src/lib.rs) (#215).
    let sources = synthetic_sources().now(
        "docs/foundation/card-content.csv",
        "id,name\nST-001,Veteran\n",
    );
    let report = classify_delivery(
        &sources,
        &layout,
        resolved_base(),
        false,
        &["docs/foundation/card-content.csv".into()],
    )
    .unwrap();
    assert_eq!(report.impact, DeliveryImpact::NativeImpacting, "{report:?}");
    assert!(report.requires_native());
    assert!(
        report
            .native_reasons
            .iter()
            .any(|r| r.contains("docs/foundation/card-content.csv") && r.contains("src/lib.rs")),
        "{:?}",
        report.native_reasons
    );

    // 2. Embedded art PNG included by src/main.rs (#215).
    let sources = synthetic_sources().now("art/manager-review/park-0.png", "NEWPNG");
    let report = classify_delivery(
        &sources,
        &layout,
        resolved_base(),
        false,
        &["art/manager-review/park-0.png".into()],
    )
    .unwrap();
    assert_eq!(report.impact, DeliveryImpact::NativeImpacting, "{report:?}");

    // 3. Runtime asset under assets/ and shader .wgsl (#215).
    for path in [
        "assets/stadium/harbor-arcade.glb",
        "assets/shaders/field.wgsl",
        "tests/fixtures/expert-game-two-start.json",
        "Cargo.toml",
        "Cargo.lock",
        "tools/Cargo.toml",
    ] {
        let sources = synthetic_sources().now(path, "changed");
        let report =
            classify_delivery(&sources, &layout, resolved_base(), false, &[path.into()]).unwrap();
        assert_eq!(
            report.impact,
            DeliveryImpact::NativeImpacting,
            "{path} must classify NativeImpacting: {report:?}"
        );
    }

    // 4. Production game item change in src/lib.rs and harness item change in tools/src/lib.rs (#215).
    let game_changed = synthetic_sources()
        .current("src/lib.rs")
        .unwrap()
        .unwrap()
        .replace("n + LEDGER.len() as u8", "n.saturating_add(1)");
    let sources = synthetic_sources().now("src/lib.rs", &game_changed);
    let report = classify_delivery(
        &sources,
        &layout,
        resolved_base(),
        false,
        &["src/lib.rs".into()],
    )
    .unwrap();
    assert_eq!(report.impact, DeliveryImpact::NativeImpacting, "{report:?}");
    assert!(
        report.native_reasons.iter().any(|r| r.contains("score")),
        "{:?}",
        report.native_reasons
    );

    let harness_changed = synthetic_sources()
        .current("tools/src/lib.rs")
        .unwrap()
        .unwrap()
        .replace("true", "false");
    let sources = synthetic_sources().now("tools/src/lib.rs", &harness_changed);
    let report = classify_delivery(
        &sources,
        &layout,
        resolved_base(),
        false,
        &["tools/src/lib.rs".into()],
    )
    .unwrap();
    assert_eq!(report.impact, DeliveryImpact::NativeImpacting, "{report:?}");
    assert!(
        report
            .native_reasons
            .iter()
            .any(|r| r.contains("drive_window")),
        "{:?}",
        report.native_reasons
    );
}

#[test]
fn deleted_files_opaque_includes_unknown_files_scripts_and_missing_base_classify_uncertain() {
    let layout = synthetic_layout();

    // 1. Deleted file (#215).
    let sources = synthetic_sources()
        .was("docs/old-guide.md", "# Old\n")
        .gone("docs/old-guide.md");
    let report = classify_delivery(
        &sources,
        &layout,
        resolved_base(),
        false,
        &["docs/old-guide.md".into()],
    )
    .unwrap();
    assert_eq!(report.impact, DeliveryImpact::Uncertain, "{report:?}");
    assert!(report.requires_native());
    assert!(
        report
            .uncertain_reasons
            .iter()
            .any(|r| r.contains("docs/old-guide.md") && r.contains("deleted")),
        "{:?}",
        report.uncertain_reasons
    );

    // 2. Non-literal/opaque include_str! in game code even when only an unrelated doc changed (#215).
    let with_opaque = r#"const GEN: &str = include_str!(concat!(env!("OUT_DIR"), "/table.txt"));
pub fn score(n: u8) -> u8 { n + GEN.len() as u8 }
"#;
    let sources = synthetic_sources()
        .both("src/lib.rs", with_opaque)
        .now("docs/foundation/product.md", "# Updated\n");
    let report = classify_delivery(
        &sources,
        &layout,
        resolved_base(),
        false,
        &["docs/foundation/product.md".into()],
    )
    .unwrap();
    assert_eq!(report.impact, DeliveryImpact::Uncertain, "{report:?}");
    assert!(
        report
            .opaque_include_files
            .contains(&"src/lib.rs".to_string()),
        "{:?}",
        report.opaque_include_files
    );

    // 3. Unknown file and changed workflow/script (#215).
    for path in [
        "mystery.bin",
        ".github/workflows/check.yml",
        "scripts/check",
    ] {
        let sources = synthetic_sources().now(path, "changed");
        let report =
            classify_delivery(&sources, &layout, resolved_base(), false, &[path.into()]).unwrap();
        assert_eq!(
            report.impact,
            DeliveryImpact::Uncertain,
            "{path} must classify Uncertain: {report:?}"
        );
    }

    // 4. Missing/unresolvable comparison base prevents any skip (#215).
    let sources = synthetic_sources();
    let report = classify_delivery(
        &sources,
        &layout,
        BaseResolution::Missing {
            reason: "base revision 'no-such-ref' could not be resolved".into(),
        },
        false,
        &[],
    )
    .unwrap();
    assert_eq!(report.impact, DeliveryImpact::Uncertain, "{report:?}");
    assert!(report.requires_native());
    assert!(
        report
            .uncertain_reasons
            .iter()
            .any(|r| r.contains("no-such-ref") || r.contains("comparison base")),
        "{:?}",
        report.uncertain_reasons
    );
}

#[test]
fn real_baseball_repo_scan_discovers_all_embedded_files_with_zero_opaque_includes() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let layout = WorkspaceLayout::discover(repo_root).unwrap();
    let sources = GitSources::new(repo_root, "HEAD");

    let report = classify_delivery(
        &sources,
        &layout,
        BaseResolution::Resolved {
            label: "HEAD".into(),
            commit: "HEAD".into(),
        },
        false,
        &[],
    )
    .unwrap();

    assert!(
        report.opaque_include_files.is_empty(),
        "real repo should have no opaque includes: {:?}",
        report.opaque_include_files
    );
    for expected in [
        "docs/foundation/card-content.csv",
        "assets/stadium/harbor-arcade.glb",
        "art/manager-review/park-0.png",
        "art/manager-review/match/pennant.png",
        "art/manager-review/symbols/print-S.png",
        "art/manager-review/symbols/print-A.png",
        "art/manager-review/symbols/print-F.png",
        "art/manager-review/symbols/print-PH.png",
        "art/manager-review/signing/autograph.png",
        "art/manager-review/between-games/transfer-card.png",
    ] {
        assert!(
            report.embedded_files.contains_key(expected),
            "missing real embedded file {expected}; found: {:?}",
            report.embedded_files
        );
    }
}

struct StubDeliveryRunner {
    overrides: HashMap<String, CheckRunOutput>,
    ran: RefCell<Vec<String>>,
}

impl StubDeliveryRunner {
    fn all_passing() -> Self {
        Self {
            overrides: HashMap::new(),
            ran: RefCell::new(Vec::new()),
        }
    }

    fn with_override(mut self, id: &str, out: CheckRunOutput) -> Self {
        self.overrides.insert(id.into(), out);
        self
    }

    fn executed_ids(&self) -> Vec<String> {
        self.ran.borrow().clone()
    }
}

impl DeliveryRunner for StubDeliveryRunner {
    fn run_check(&self, check: &DeliveryCheck) -> anyhow::Result<CheckRunOutput> {
        self.ran.borrow_mut().push(check.id.clone());
        if let Some(custom) = self.overrides.get(&check.id) {
            return Ok(custom.clone());
        }
        let stdout = match &check.kind {
            CheckKind::Cargo {
                expect_libtest: true,
                ..
            } => "running 2 tests\ntest a ... ok\ntest b ... ok\n\ntest result: ok. 2 passed; 0 failed;\n".into(),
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

#[test]
fn unrelated_doc_delivery_skips_native_with_explanation_runs_hosted_and_separates_optional_catalog()
{
    // Unrelated doc edit in docs/foundation/product.md (#215).
    let sources = synthetic_sources().now("docs/foundation/product.md", "# Product\nEdits.\n");
    let classification = classify_delivery(
        &sources,
        &synthetic_layout(),
        resolved_base(),
        false,
        &["docs/foundation/product.md".into()],
    )
    .unwrap();
    let catalog = ObligationCatalog::baseball();
    let probe = StubProbe::equipped();

    let plan = build_delivery_plan(DeliveryPlanRequest {
        classification,
        catalog: &catalog,
        probe: &probe,
        repo_root: Path::new("/repo"),
        assets_override: None,
        fresh_full: false,
        fingerprint: None,
        evidence_candidates: &[],
    });

    // All hosted checks run; all required native routes are skipped with explanation.
    assert_eq!(plan.hosted.len(), catalog.hosted_count());
    assert!(
        plan.hosted
            .iter()
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );
    assert_eq!(plan.native.len(), catalog.native_count());
    assert!(
        plan.native
            .iter()
            .all(|c| matches!(c.status, PlannedCheckStatus::SkippedUnrelated { .. }))
    );
    assert_eq!(plan.optional_catalog.len(), 23);

    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("UNRELATED"), "{plan_text}");
    assert!(plan_text.contains("hosted:core-tests"), "{plan_text}");
    assert!(plan_text.contains("hosted:xvfb-resize"), "{plan_text}");
    assert!(plan_text.contains("native:buy-round"), "{plan_text}");
    assert!(plan_text.contains("SKIP"), "{plan_text}");
    assert!(
        plan_text.contains("Optional native route catalog"),
        "{plan_text}"
    );
    assert!(plan_text.contains("game-one-opening"), "{plan_text}");
    // A capped `tail` of `--list` still shows the verdict (#324 retro).
    assert_eq!(
        plan_text.lines().last(),
        Some("Impact classification: UNRELATED (native runtime unchanged)"),
        "{plan_text}"
    );

    let runner = StubDeliveryRunner::all_passing();
    let accounting = execute_delivery(&plan, &runner).unwrap();
    assert_eq!(accounting.verdict, DeliveryVerdict::Passed);
    assert!(accounting.passed());
    assert_eq!(runner.executed_ids().len(), catalog.hosted_count());
    assert!(
        !runner
            .executed_ids()
            .iter()
            .any(|id| id.starts_with("native:"))
    );

    let rendered = render_delivery_accounting(&accounting);
    assert!(rendered.contains("Checks executed now"), "{rendered}");
    assert!(rendered.contains("2 test(s) passed (ok)"), "{rendered}");
    assert!(
        !rendered.contains("passed tests (2): a, b"),
        "default delivery summary should stay compact:\n{rendered}"
    );
    assert!(rendered.contains(RESIZE_REGRESSION_TEST), "{rendered}");
    assert!(rendered.contains("Explained unrelated skips"), "{rendered}");
    assert!(rendered.contains("native:buy-round"), "{rendered}");
    assert!(rendered.contains("Optional route catalog"), "{rendered}");
    assert!(rendered.contains("PASSED"), "{rendered}");

    let verbose = render_delivery_accounting_verbose(&accounting, true);
    assert!(verbose.contains("passed tests (2): a, b"), "{verbose}");

    // Hosted Cargo test checks record their exact passed test names (#216).
    let core_check = accounting
        .checks
        .iter()
        .find(|c| c.id == "hosted:core-tests")
        .unwrap();
    assert_eq!(core_check.passed_tests, vec!["a", "b"]);
    let resize_check = accounting
        .checks
        .iter()
        .find(|c| c.id == "hosted:xvfb-resize")
        .unwrap();
    assert_eq!(resize_check.passed_tests, vec![RESIZE_REGRESSION_TEST]);
}

#[test]
fn fresh_full_override_bypasses_unrelated_skip_runs_complete_required_suite_and_keeps_catalog_separate()
 {
    // Unrelated doc edit + `--full` override (#215).
    let sources = synthetic_sources().now("docs/foundation/product.md", "# Product\nEdits.\n");
    let classification = classify_delivery(
        &sources,
        &synthetic_layout(),
        resolved_base(),
        false,
        &["docs/foundation/product.md".into()],
    )
    .unwrap();
    let catalog = ObligationCatalog::baseball();
    let probe = StubProbe::equipped();

    let plan = build_delivery_plan(DeliveryPlanRequest {
        classification,
        catalog: &catalog,
        probe: &probe,
        repo_root: Path::new("/repo"),
        assets_override: None,
        fresh_full: true,
        fingerprint: None,
        evidence_candidates: &[],
    });

    assert!(plan.fresh_full);
    assert!(
        plan.hosted
            .iter()
            .chain(&plan.native)
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );
    assert_eq!(plan.optional_catalog.len(), 23);

    let plan_text = render_delivery_plan(&plan);
    assert!(plan_text.contains("--full"), "{plan_text}");
    assert!(plan_text.contains("native:buy-round"), "{plan_text}");
    assert!(plan_text.contains("native:glove"), "{plan_text}");
    assert!(plan_text.contains("native:stadium"), "{plan_text}");
    assert!(
        plan_text.contains("Optional native route catalog"),
        "{plan_text}"
    );

    let runner = StubDeliveryRunner::all_passing();
    let accounting = execute_delivery(&plan, &runner).unwrap();
    assert_eq!(accounting.verdict, DeliveryVerdict::Passed);
    assert_eq!(runner.executed_ids().len(), catalog.required_count());
    assert!(runner.executed_ids().contains(&"native:buy-round".into()));
    assert!(runner.executed_ids().contains(&"native:glove".into()));
    assert!(runner.executed_ids().contains(&"native:stadium".into()));
}

#[test]
fn missing_hardware_prerequisites_never_claim_pass_and_list_missing_prereqs_and_outstanding_checks()
{
    // Native-impacting change on a host lacking xdotool, card assets, and Vulkan (#215).
    let sources = synthetic_sources().now("Cargo.lock", "updated lock");
    let classification = classify_delivery(
        &sources,
        &synthetic_layout(),
        resolved_base(),
        false,
        &["Cargo.lock".into()],
    )
    .unwrap();
    let catalog = ObligationCatalog::baseball();
    let probe = StubProbe {
        commands: ["Xvfb", "xvfb-run", "xauth"]
            .into_iter()
            .map(String::from)
            .collect(),
        assets: AssetsStatus::Missing {
            expected: PathBuf::from("/repo/local/issue-43/assets"),
            reason: "directory does not exist".into(),
        },
        vulkan: VulkanStatus::Missing {
            reason: "no Vulkan ICD found".into(),
        },
    };

    let plan = build_delivery_plan(DeliveryPlanRequest {
        classification,
        catalog: &catalog,
        probe: &probe,
        repo_root: Path::new("/repo"),
        assets_override: None,
        fresh_full: false,
        fingerprint: None,
        evidence_candidates: &[],
    });

    // Hosted checks can run; all 3 required native checks are blocked.
    assert!(
        plan.hosted
            .iter()
            .all(|c| matches!(c.status, PlannedCheckStatus::WillRun))
    );
    assert!(plan.native.iter().all(|c| matches!(
        c.status,
        PlannedCheckStatus::BlockedMissingPrerequisites { .. }
    )));

    let runner = StubDeliveryRunner::all_passing();
    let accounting = execute_delivery(&plan, &runner).unwrap();
    assert_eq!(
        accounting.verdict,
        DeliveryVerdict::Incomplete,
        "missing prerequisite MUST yield Incomplete, never Passed"
    );
    assert!(!accounting.passed());
    assert_eq!(runner.executed_ids().len(), catalog.hosted_count());

    let outstanding: Vec<&str> = accounting
        .checks
        .iter()
        .filter(|c| {
            matches!(
                c.outcome,
                AccountedCheckOutcome::OutstandingMissingPrerequisites { .. }
            )
        })
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(
        outstanding,
        vec!["native:buy-round", "native:glove", "native:stadium"]
    );

    let rendered = render_delivery_accounting(&accounting);
    assert!(rendered.contains("INCOMPLETE"), "{rendered}");
    assert!(rendered.contains("xdotool"), "{rendered}");
    assert!(rendered.contains("local/issue-43/assets"), "{rendered}");
    assert!(rendered.contains("Vulkan"), "{rendered}");
    assert!(rendered.contains("native:buy-round"), "{rendered}");
    assert!(rendered.contains("native:glove"), "{rendered}");
    assert!(rendered.contains("native:stadium"), "{rendered}");
    assert!(rendered.contains("OS-delivered input"), "{rendered}");
}

#[test]
fn failed_check_or_silent_zero_test_cargo_run_or_missing_resize_ok_fails_delivery() {
    let sources = synthetic_sources().now("docs/foundation/product.md", "# Updated\n");
    let classification = classify_delivery(
        &sources,
        &synthetic_layout(),
        resolved_base(),
        false,
        &["docs/foundation/product.md".into()],
    )
    .unwrap();
    let catalog = ObligationCatalog::baseball();
    let probe = StubProbe::equipped();
    let plan = build_delivery_plan(DeliveryPlanRequest {
        classification,
        catalog: &catalog,
        probe: &probe,
        repo_root: Path::new("/repo"),
        assets_override: None,
        fresh_full: false,
        fingerprint: Some(DeliveryFingerprint {
            commit: "abc1234".into(),
            working_tree_dirty: false,
            suite_inputs_hash: "deadbeef".into(),
            assets_manifest_hash: Some("cafebabe".into()),
            renderer_env: probe.renderer_env(),
        }),
        evidence_candidates: &[],
    });

    // Case 1: hosted:core-tests exits 0 after running 0 tests!
    let zero_runner = StubDeliveryRunner::all_passing().with_override(
        "hosted:core-tests",
        CheckRunOutput {
            exit_code: Some(0),
            stdout: "running 0 tests\n\ntest result: ok. 0 passed; 0 failed;\n".into(),
            stderr: String::new(),
        },
    );
    let accounting = execute_delivery(&plan, &zero_runner).unwrap();
    assert_eq!(accounting.verdict, DeliveryVerdict::Failed);
    assert!(!accounting.passed());
    let rendered = render_delivery_accounting(&accounting);
    assert!(
        rendered.contains("hosted:core-tests") && rendered.contains("FAILED"),
        "{rendered}"
    );

    // Case 2: hosted:xvfb-resize exits 0 without `test ... ok`!
    let resize_runner = StubDeliveryRunner::all_passing().with_override(
        "hosted:xvfb-resize",
        CheckRunOutput {
            exit_code: Some(0),
            stdout: "running 0 tests\n\ntest result: ok. 0 passed; 0 failed;\n".into(),
            stderr: String::new(),
        },
    );
    let accounting = execute_delivery(&plan, &resize_runner).unwrap();
    assert_eq!(accounting.verdict, DeliveryVerdict::Failed);

    // Case 3: Structured JSON record ready for #216 carries schema, verdict, fingerprint, and checks.
    let json = accounting.to_json();
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["verdict"], "failed");
    assert_eq!(json["fingerprint"]["commit"], "abc1234");
    assert_eq!(json["fingerprint"]["suite_inputs_hash"], "deadbeef");
    assert_eq!(json["fingerprint"]["assets_manifest_hash"], "cafebabe");
    assert!(
        json["checks"]
            .as_array()
            .is_some_and(|a| a.len() == catalog.required_count())
    );
}
