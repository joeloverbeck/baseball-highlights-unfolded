//! Independent inventory of Baseball Highlights' verification obligations and hardware
//! prerequisites (#215).
use anyhow::{Result, bail};
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Exact libtest name of the Xvfb resize regression in `.github/workflows/check.yml`.
pub const RESIZE_REGRESSION_TEST: &str =
    "desktop::resize_tests::resize_waits_for_the_client_to_paint_the_bottom_strip";

/// Default owner-local audited card collection relative to the checkout.
pub const DEFAULT_CARD_ASSETS: &str = "local/issue-43/assets";
/// Default owner-local directory containing `printed-market.csv` and `provenance.json`.
pub const DEFAULT_OWNER_LOCAL: &str = "local/issue-43";

/// Which verification tier owns a required delivery check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObligationTier {
    /// Display-independent checks run by `scripts/check` and `.github/workflows/check.yml`.
    HostedCpu,
    /// Isolated X11 display regression run by `.github/workflows/check.yml` under Xvfb.
    HostedXvfb,
    /// Equipped-machine native routes requiring Xvfb, xdotool, Vulkan, and audited card assets.
    EquippedNative,
}

/// Hardware or host-environment prerequisite required before a check can run.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Prerequisite {
    /// Executable command required on `PATH` (for example `xvfb-run`, `Xvfb`, `xauth`, `xdotool`).
    Command(String),
    /// Audited owner-local card collection containing `SHA256SUMS` (`local/issue-43/assets` or `--assets`).
    CardAssets,
    /// Additional audited files required by `full-market` (`printed-market.csv`, `provenance.json`).
    FullMarketAudit,
    /// Available Vulkan ICD / renderer for native Bevy window checks.
    VulkanRenderer,
}

/// Concrete execution kind for a delivery obligation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckKind {
    /// Repository script (relative to repo root), such as `scripts/no-python`.
    Script { path: String, args: Vec<String> },
    /// `cargo` invocation with arguments and whether libtest output must confirm >0 tests.
    Cargo {
        args: Vec<String>,
        expect_libtest: bool,
    },
    /// `.github/workflows/check.yml` Xvfb resize regression verified by exact libtest `ok` line.
    XvfbExactTest { package: String, test_name: String },
    /// Native smoke route (invoked via its wrapper script or `scripts/native-routes`).
    NativeRoute {
        route_name: String,
        script: String,
        args: Vec<String>,
        accepts_assets_flag: bool,
    },
}

/// One required verification check in Baseball Highlights' delivery obligations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryCheck {
    pub id: String,
    pub tier: ObligationTier,
    pub label: String,
    pub command_summary: String,
    pub prerequisites: Vec<Prerequisite>,
    /// Properties preserved by this check that weaker substitutes must not replace.
    pub preserves: Vec<String>,
    pub kind: CheckKind,
}

/// One route in Baseball Highlights' optional native route catalog (`scripts/native-routes --list`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionalRoute {
    pub name: String,
    pub command_summary: String,
}

/// Independent catalog separating required Hosted CI checks, required Equipped-Machine
/// native checks, and the optional `scripts/native-routes --list` catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObligationCatalog {
    pub hosted_cpu: Vec<DeliveryCheck>,
    pub hosted_xvfb: Vec<DeliveryCheck>,
    pub required_native: Vec<DeliveryCheck>,
    pub optional_catalog: Vec<OptionalRoute>,
}

/// Result of probing the audited owner-local card assets directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetsStatus {
    Available { dir: PathBuf, manifest: PathBuf },
    Missing { expected: PathBuf, reason: String },
}

/// Result of probing Vulkan renderer availability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VulkanStatus {
    Available { detail: String },
    Missing { reason: String },
}

/// Renderer environment captured for fingerprinting (#215 / #216).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RendererEnvironment {
    pub wgpu_adapter_name: Option<String>,
    pub wgpu_backend: Option<String>,
    pub vk_driver_files: Option<String>,
    pub vk_icd_filenames: Option<String>,
    pub detected_vulkan: String,
    pub observed_adapter: Option<String>,
}

/// Injectable environment probe for hardware and host prerequisites.
pub trait EnvironmentProbe {
    fn command_available(&self, command: &str) -> bool;
    fn card_assets(&self, repo_root: &Path, override_dir: Option<&Path>) -> AssetsStatus;
    fn full_market_audit(&self, repo_root: &Path) -> Result<PathBuf, String>;
    fn vulkan(&self) -> VulkanStatus;
    fn renderer_env(&self) -> RendererEnvironment;
}

/// Real host-environment probe using `PATH`, `local/issue-43`, and Vulkan loader state.
pub struct HostEnvironmentProbe;

const OPTIONAL_CATALOG_SPECS: &[(&str, &str)] = &[
    ("order", "scripts/native-buy-round --order"),
    ("market", "scripts/native-buy-round --market"),
    (
        "full-market",
        "scripts/native-buy-round --full-market --assets local/issue-43/assets --printed-audit local/issue-43/printed-market.csv --provenance local/issue-43/provenance.json",
    ),
    ("signing", "scripts/native-buy-round --signing"),
    ("names", "scripts/native-buy-round --names"),
    ("start-game", "scripts/native-buy-round --start-game"),
    ("game-two", "scripts/native-buy-round --game-two"),
    (
        "runner-targets",
        "scripts/native-buy-round --runner-targets",
    ),
    ("pinch-hit", "scripts/native-buy-round --pinch-hit"),
    ("game-one", "scripts/native-buy-round --game-one"),
    (
        "game-one-opening",
        "scripts/native-buy-round --game-one --opening",
    ),
    (
        "game-one-save-decline",
        "scripts/native-buy-round --game-one --save-case decline",
    ),
    (
        "game-one-save-lineup",
        "scripts/native-buy-round --game-one --save-case lineup",
    ),
    (
        "game-one-save-on-deck",
        "scripts/native-buy-round --game-one --save-case on-deck",
    ),
    (
        "game-one-save-tie",
        "scripts/native-buy-round --game-one --save-case tie",
    ),
    (
        "game-one-extra",
        "scripts/native-buy-round --game-one --extra-inning",
    ),
    (
        "game-one-late-recycle",
        "scripts/native-buy-round --game-one --long-extra-inning recycle",
    ),
    (
        "game-one-late-pinch-hit",
        "scripts/native-buy-round --game-one --long-extra-inning pinch-hit",
    ),
    (
        "game-one-late-finish",
        "scripts/native-buy-round --game-one --long-extra-inning finish",
    ),
    (
        "game-one-earned",
        "scripts/native-buy-round --game-one --earned-buy-round",
    ),
    (
        "game-one-earned-after-extras",
        "scripts/native-buy-round --game-one --earned-buy-round-after-extras",
    ),
    ("camera", "scripts/native-stadium --camera"),
];

fn standard_native_prerequisites() -> Vec<Prerequisite> {
    vec![
        Prerequisite::Command("Xvfb".into()),
        Prerequisite::Command("xvfb-run".into()),
        Prerequisite::Command("xauth".into()),
        Prerequisite::Command("xdotool".into()),
        Prerequisite::CardAssets,
        Prerequisite::VulkanRenderer,
    ]
}

fn standard_native_preserves() -> Vec<String> {
    vec![
        "OS-delivered input (xdotool on isolated Xvfb display)".into(),
        "Vulkan renderer output".into(),
        "save persistence, reopen, and recovery".into(),
        "independent pixel evidence (tools/src/checks.rs)".into(),
    ]
}

impl ObligationCatalog {
    /// Baseball Highlights' existing verification obligations, defined independently of
    /// the change selector (mirrors `.github/workflows/check.yml`, `scripts/check`, and
    /// `scripts/native-routes`).
    pub fn baseball() -> Self {
        let hosted_cpu = vec![
            DeliveryCheck {
                id: "hosted:no-python".into(),
                tier: ObligationTier::HostedCpu,
                label: "Refuse tracked Python files".into(),
                command_summary: "scripts/no-python".into(),
                prerequisites: Vec::new(),
                preserves: Vec::new(),
                kind: CheckKind::Script {
                    path: "scripts/no-python".into(),
                    args: Vec::new(),
                },
            },
            DeliveryCheck {
                id: "hosted:fmt".into(),
                tier: ObligationTier::HostedCpu,
                label: "Check formatting".into(),
                command_summary: "cargo fmt --all --check".into(),
                prerequisites: Vec::new(),
                preserves: Vec::new(),
                kind: CheckKind::Cargo {
                    args: vec!["fmt".into(), "--all".into(), "--check".into()],
                    expect_libtest: false,
                },
            },
            DeliveryCheck {
                id: "hosted:core-tests".into(),
                tier: ObligationTier::HostedCpu,
                label: "Test game rules, saves, and repository data (incl. named paths and card ledger)".into(),
                command_summary: "cargo test --locked --no-default-features".into(),
                prerequisites: Vec::new(),
                preserves: Vec::new(),
                kind: CheckKind::Cargo {
                    args: vec![
                        "test".into(),
                        "--locked".into(),
                        "--no-default-features".into(),
                    ],
                    expect_libtest: true,
                },
            },
            DeliveryCheck {
                id: "hosted:clippy".into(),
                tier: ObligationTier::HostedCpu,
                label: "Lint and typecheck the Ubuntu app and the harness".into(),
                command_summary: "cargo clippy --locked --workspace --all-targets -- -D warnings"
                    .into(),
                prerequisites: Vec::new(),
                preserves: Vec::new(),
                kind: CheckKind::Cargo {
                    args: vec![
                        "clippy".into(),
                        "--locked".into(),
                        "--workspace".into(),
                        "--all-targets".into(),
                        "--".into(),
                        "-D".into(),
                        "warnings".into(),
                    ],
                    expect_libtest: false,
                },
            },
            DeliveryCheck {
                id: "hosted:app-tests".into(),
                tier: ObligationTier::HostedCpu,
                label: "Test tabletop input, labels, and playback".into(),
                command_summary: "cargo test --locked --bin baseball-highlights-unfolded".into(),
                prerequisites: Vec::new(),
                preserves: Vec::new(),
                kind: CheckKind::Cargo {
                    args: vec![
                        "test".into(),
                        "--locked".into(),
                        "--bin".into(),
                        "baseball-highlights-unfolded".into(),
                    ],
                    expect_libtest: true,
                },
            },
            DeliveryCheck {
                id: "hosted:tools-tests".into(),
                tier: ObligationTier::HostedCpu,
                label: "Test the native smoke harness".into(),
                command_summary: "cargo test --locked -p baseball-tools".into(),
                prerequisites: Vec::new(),
                preserves: Vec::new(),
                kind: CheckKind::Cargo {
                    args: vec![
                        "test".into(),
                        "--locked".into(),
                        "-p".into(),
                        "baseball-tools".into(),
                    ],
                    expect_libtest: true,
                },
            },
        ];

        let hosted_xvfb = vec![DeliveryCheck {
            id: "hosted:xvfb-resize".into(),
            tier: ObligationTier::HostedXvfb,
            label: "Verify the native resize redraw under Xvfb".into(),
            command_summary: format!(
                "xvfb-run -a cargo test --locked -p baseball-tools --lib -- --include-ignored \
                 --exact {RESIZE_REGRESSION_TEST}"
            ),
            prerequisites: vec![
                Prerequisite::Command("Xvfb".into()),
                Prerequisite::Command("xvfb-run".into()),
                Prerequisite::Command("xauth".into()),
            ],
            preserves: vec![
                "isolated X11 XDamage resize redraw timing under Xvfb".into(),
                format!("exact libtest terminal `ok` for {RESIZE_REGRESSION_TEST}"),
            ],
            kind: CheckKind::XvfbExactTest {
                package: "baseball-tools".into(),
                test_name: RESIZE_REGRESSION_TEST.into(),
            },
        }];

        let required_native = vec![
            DeliveryCheck {
                id: "native:buy-round".into(),
                tier: ObligationTier::EquippedNative,
                label: "Native Buy Round desktop smoke".into(),
                command_summary: "scripts/native-buy-round".into(),
                prerequisites: standard_native_prerequisites(),
                preserves: standard_native_preserves(),
                kind: CheckKind::NativeRoute {
                    route_name: "buy-round".into(),
                    script: "scripts/native-buy-round".into(),
                    args: Vec::new(),
                    accepts_assets_flag: true,
                },
            },
            DeliveryCheck {
                id: "native:glove".into(),
                tier: ObligationTier::EquippedNative,
                label: "Native Glove desktop smoke".into(),
                command_summary: "scripts/native-glove".into(),
                prerequisites: standard_native_prerequisites(),
                preserves: standard_native_preserves(),
                kind: CheckKind::NativeRoute {
                    route_name: "glove".into(),
                    script: "scripts/native-glove".into(),
                    args: Vec::new(),
                    accepts_assets_flag: true,
                },
            },
            DeliveryCheck {
                id: "native:stadium".into(),
                tier: ObligationTier::EquippedNative,
                label: "Native Stadium & hand desktop smoke".into(),
                command_summary: "scripts/native-stadium".into(),
                prerequisites: standard_native_prerequisites(),
                preserves: standard_native_preserves(),
                kind: CheckKind::NativeRoute {
                    route_name: "stadium".into(),
                    script: "scripts/native-stadium".into(),
                    args: Vec::new(),
                    accepts_assets_flag: true,
                },
            },
        ];

        let optional_catalog = OPTIONAL_CATALOG_SPECS
            .iter()
            .map(|&(name, cmd)| OptionalRoute {
                name: name.into(),
                command_summary: cmd.into(),
            })
            .collect();

        Self {
            hosted_cpu,
            hosted_xvfb,
            required_native,
            optional_catalog,
        }
    }

    /// Checks whether all prerequisites for `check` are satisfied on the current host,
    /// returning human-readable descriptions of every missing prerequisite.
    pub fn missing_prerequisites(
        check: &DeliveryCheck,
        probe: &dyn EnvironmentProbe,
        repo_root: &Path,
        assets_override: Option<&Path>,
    ) -> Vec<String> {
        let mut missing = Vec::new();
        for prereq in &check.prerequisites {
            match prereq {
                Prerequisite::Command(cmd) => {
                    if !probe.command_available(cmd) {
                        missing.push(format!("command `{cmd}` not found on PATH"));
                    }
                }
                Prerequisite::CardAssets => {
                    if let AssetsStatus::Missing { expected, reason } =
                        probe.card_assets(repo_root, assets_override)
                    {
                        missing.push(format!(
                            "audited card assets `{}` unavailable ({reason})",
                            expected.display()
                        ));
                    }
                }
                Prerequisite::FullMarketAudit => {
                    if let Err(reason) = probe.full_market_audit(repo_root) {
                        missing.push(format!("full-market audit inputs unavailable ({reason})"));
                    }
                }
                Prerequisite::VulkanRenderer => {
                    if let VulkanStatus::Missing { reason } = probe.vulkan() {
                        missing.push(format!("Vulkan renderer unavailable ({reason})"));
                    }
                }
            }
        }
        missing
    }

    /// Resolves an explicitly requested native route name from either required or optional
    /// catalog entries into a [`DeliveryCheck`].
    pub fn resolve_native_route(&self, name: &str) -> Result<DeliveryCheck> {
        if let Some(existing) = self
            .required_native
            .iter()
            .find(|c| c.id.strip_prefix("native:") == Some(name))
        {
            return Ok(existing.clone());
        }
        let Some(opt) = self.optional_catalog.iter().find(|r| r.name == name) else {
            bail!(
                "Unknown native route '{name}'. Run `scripts/native-routes --list` to see the \
                 available route catalog."
            );
        };
        let mut prerequisites = standard_native_prerequisites();
        if name == "full-market" {
            prerequisites.push(Prerequisite::FullMarketAudit);
        }
        let (script, args, accepts_assets_flag) = match name {
            "camera" => ("scripts/native-stadium", vec!["--camera".into()], true),
            "order" => ("scripts/native-buy-round", vec!["--order".into()], true),
            "market" => ("scripts/native-buy-round", vec!["--market".into()], true),
            "signing" => ("scripts/native-buy-round", vec!["--signing".into()], true),
            "names" => ("scripts/native-buy-round", vec!["--names".into()], true),
            "start-game" => (
                "scripts/native-buy-round",
                vec!["--start-game".into()],
                true,
            ),
            "game-two" => ("scripts/native-buy-round", vec!["--game-two".into()], true),
            "runner-targets" => (
                "scripts/native-buy-round",
                vec!["--runner-targets".into()],
                true,
            ),
            "pinch-hit" => ("scripts/native-buy-round", vec!["--pinch-hit".into()], true),
            "game-one" => ("scripts/native-buy-round", vec!["--game-one".into()], true),
            "game-one-opening" => (
                "scripts/native-buy-round",
                vec!["--game-one".into(), "--opening".into()],
                true,
            ),
            "game-one-extra" => (
                "scripts/native-buy-round",
                vec!["--game-one".into(), "--extra-inning".into()],
                true,
            ),
            "game-one-earned" => (
                "scripts/native-buy-round",
                vec!["--game-one".into(), "--earned-buy-round".into()],
                true,
            ),
            "game-one-earned-after-extras" => (
                "scripts/native-buy-round",
                vec![
                    "--game-one".into(),
                    "--earned-buy-round-after-extras".into(),
                ],
                true,
            ),
            s if s.starts_with("game-one-save-") => (
                "scripts/native-buy-round",
                vec![
                    "--game-one".into(),
                    "--save-case".into(),
                    s.trim_start_matches("game-one-save-").into(),
                ],
                true,
            ),
            s if s.starts_with("game-one-late-") => (
                "scripts/native-buy-round",
                vec![
                    "--game-one".into(),
                    "--long-extra-inning".into(),
                    s.trim_start_matches("game-one-late-").into(),
                ],
                true,
            ),
            "full-market" => ("scripts/native-routes", vec!["full-market".into()], false),
            other => ("scripts/native-routes", vec![other.into()], false),
        };

        Ok(DeliveryCheck {
            id: format!("native:{name}"),
            tier: ObligationTier::EquippedNative,
            label: format!("Native catalog route `{name}` (explicitly requested)"),
            command_summary: opt.command_summary.clone(),
            prerequisites,
            preserves: standard_native_preserves(),
            kind: CheckKind::NativeRoute {
                route_name: name.into(),
                script: script.into(),
                args,
                accepts_assets_flag,
            },
        })
    }
}

fn owner_local_dir(repo_root: &Path, relative: &str) -> PathBuf {
    let local = repo_root.join(relative);
    if local.exists() {
        return local;
    }
    let output = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output();
    if let Ok(output) = output
        && output.status.success()
        && let Ok(common) = String::from_utf8(output.stdout)
        && let Some(main_root) = Path::new(common.trim()).parent()
    {
        let fallback = main_root.join(relative);
        if fallback.exists() {
            return fallback;
        }
    }
    local
}

fn find_on_path(command: &str) -> bool {
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(command);
        if let Ok(meta) = fs::metadata(&candidate)
            && meta.is_file()
            && meta.permissions().mode() & 0o111 != 0
        {
            return true;
        }
    }
    false
}

fn probe_vulkan_icds() -> VulkanStatus {
    for var in ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"] {
        if let Ok(value) = env::var(var) {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return VulkanStatus::Missing {
                    reason: format!("{var} is set but empty"),
                };
            }
            let mut found = Vec::new();
            let mut missing = Vec::new();
            for entry in env::split_paths(&value) {
                if entry.is_file() {
                    found.push(entry.display().to_string());
                } else {
                    missing.push(entry.display().to_string());
                }
            }
            if found.is_empty() {
                return VulkanStatus::Missing {
                    reason: format!(
                        "{var} points to no readable ICD file ({})",
                        missing.join(", ")
                    ),
                };
            }
            return VulkanStatus::Available {
                detail: format!("{var}={}", found.join(":")),
            };
        }
    }

    let mut manifests = BTreeSet::new();
    for dir in [
        "/usr/share/vulkan/icd.d",
        "/etc/vulkan/icd.d",
        "/usr/local/share/vulkan/icd.d",
    ] {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("json") {
                manifests.insert(
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default()
                        .to_string(),
                );
            }
        }
    }

    if manifests.is_empty() {
        VulkanStatus::Missing {
            reason: "no Vulkan ICD manifests found in /usr/share/vulkan/icd.d, /etc/vulkan/icd.d, \
                     or /usr/local/share/vulkan/icd.d"
                .into(),
        }
    } else {
        VulkanStatus::Available {
            detail: manifests.into_iter().collect::<Vec<_>>().join(", "),
        }
    }
}

impl EnvironmentProbe for HostEnvironmentProbe {
    fn command_available(&self, command: &str) -> bool {
        find_on_path(command)
    }

    fn card_assets(&self, repo_root: &Path, override_dir: Option<&Path>) -> AssetsStatus {
        let dir = match override_dir {
            Some(path) => path.to_path_buf(),
            None => owner_local_dir(repo_root, DEFAULT_CARD_ASSETS),
        };
        if !dir.is_dir() {
            return AssetsStatus::Missing {
                expected: dir,
                reason: "directory does not exist".into(),
            };
        }
        let manifest = dir.join("SHA256SUMS");
        if !manifest.is_file() {
            return AssetsStatus::Missing {
                expected: dir,
                reason: "missing SHA256SUMS manifest".into(),
            };
        }
        AssetsStatus::Available { dir, manifest }
    }

    fn full_market_audit(&self, repo_root: &Path) -> Result<PathBuf, String> {
        let dir = owner_local_dir(repo_root, DEFAULT_OWNER_LOCAL);
        let audit = dir.join("printed-market.csv");
        let provenance = dir.join("provenance.json");
        let mut missing = Vec::new();
        if !audit.is_file() {
            missing.push(audit.display().to_string());
        }
        if !provenance.is_file() {
            missing.push(provenance.display().to_string());
        }
        if missing.is_empty() {
            Ok(dir)
        } else {
            Err(format!("missing {}", missing.join(", ")))
        }
    }

    fn vulkan(&self) -> VulkanStatus {
        probe_vulkan_icds()
    }

    fn renderer_env(&self) -> RendererEnvironment {
        let detected_vulkan = match self.vulkan() {
            VulkanStatus::Available { detail } => detail,
            VulkanStatus::Missing { reason } => format!("missing ({reason})"),
        };
        RendererEnvironment {
            wgpu_adapter_name: env::var("WGPU_ADAPTER_NAME").ok(),
            wgpu_backend: env::var("WGPU_BACKEND").ok(),
            vk_driver_files: env::var("VK_DRIVER_FILES").ok(),
            vk_icd_filenames: env::var("VK_ICD_FILENAMES").ok(),
            detected_vulkan,
            observed_adapter: None,
        }
    }
}
