//! Structured delivery verification evidence recording, discovery, qualification, and
//! rejection rules for `scripts/check --delivery` (#216).
use super::classify::documentation_outside_native_inputs;
use super::obligations::{
    CheckKind, DeliveryCheck, ObligationTier, Prerequisite, RendererEnvironment,
};
use super::plan::{DeliveryFingerprint, clean_commit_suite_hash};
use crate::select::{GitSources, WorkspaceLayout};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Current schema version for structured delivery evidence JSON records.
pub const EVIDENCE_SCHEMA_VERSION: u64 = 1;

/// Scope of an evidence record (`full` delivery vs `focused` subset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvidenceScope {
    /// Complete delivery run (or a shard participating in a complete delivery suite).
    Full,
    /// Focused pass (`--changed-since`, `--select`, or single-check pass); accounts ONLY
    /// for its exact exercised scope and never for the complete delivery suite.
    Focused {
        selectors: Vec<String>,
        covered_tests: Vec<String>,
    },
}

impl EvidenceScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            EvidenceScope::Full => "full",
            EvidenceScope::Focused { .. } => "focused",
        }
    }
}

/// Shard metadata for sharded verification runs (`1/N .. N/N`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShardInfo {
    /// 1-based shard index (`1..=total`).
    pub index: u32,
    /// Total number of shards in the complete shard set (`>= 1`).
    pub total: u32,
    /// Optional explicit shard group identifier uniting sibling shards.
    pub group: Option<String>,
}

/// Terminal or live status of a verification run or detached job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Running,
    Finished,
    Failed,
    Interrupted,
    Incomplete,
}

impl JobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            JobStatus::Running => "running",
            JobStatus::Finished => "finished",
            JobStatus::Failed => "failed",
            JobStatus::Interrupted => "interrupted",
            JobStatus::Incomplete => "incomplete",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "running" => Ok(JobStatus::Running),
            "finished" => Ok(JobStatus::Finished),
            "failed" => Ok(JobStatus::Failed),
            "interrupted" => Ok(JobStatus::Interrupted),
            "incomplete" => Ok(JobStatus::Incomplete),
            other => bail!("unsupported job_status '{other}'"),
        }
    }
}

/// One recorded verification check inside an [`EvidenceRecord`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedCheck {
    pub id: String,
    pub tier: ObligationTier,
    pub command_summary: String,
    pub status: String,
    pub detail: String,
    pub passed_tests: Vec<String>,
    pub duration_ms: Option<u64>,
}

/// Structured evidence record written by delivery/focused checks and read by `--reuse-evidence`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidenceRecord {
    pub schema_version: u64,
    pub run_id: String,
    pub source_path: Option<PathBuf>,
    pub scope: EvidenceScope,
    pub fingerprint: DeliveryFingerprint,
    pub job_status: JobStatus,
    pub exit_code: Option<i32>,
    pub detached: bool,
    pub shard: Option<ShardInfo>,
    pub verdict: Option<String>,
    pub checks: Vec<RecordedCheck>,
    pub covered_checks: Vec<String>,
    pub covered_tests: Vec<String>,
    pub notes: Vec<String>,
}

impl EvidenceRecord {
    /// Generates a unique run identifier for a new evidence record.
    pub fn generate_run_id(prefix: &str, commit: &str) -> String {
        let short = &commit[..commit.len().min(12)];
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let pid = std::process::id();
        format!("{prefix}-{short}-{secs}-{pid}")
    }

    /// Serializes this record into the versioned JSON evidence schema.
    pub fn to_json(&self) -> Value {
        let checks: Vec<Value> = self
            .checks
            .iter()
            .map(|c| {
                let mut entry = json!({
                    "id": c.id,
                    "tier": tier_to_str(c.tier),
                    "command": c.command_summary,
                    "status": c.status,
                    "detail": c.detail,
                    "passed_tests": c.passed_tests,
                });
                if let Some(duration_ms) = c.duration_ms {
                    entry["duration_ms"] = json!(duration_ms);
                }
                entry
            })
            .collect();
        let (scope, focused_selectors) = match &self.scope {
            EvidenceScope::Full => ("full", Vec::new()),
            EvidenceScope::Focused { selectors, .. } => ("focused", selectors.clone()),
        };
        let shard = self.shard.as_ref().map(|s| {
            json!({
                "shard_index": s.index,
                "shard_total": s.total,
                "group": s.group,
            })
        });
        json!({
            "schema_version": self.schema_version,
            "run_id": self.run_id,
            "scope": scope,
            "focused_selectors": focused_selectors,
            "fingerprint": self.fingerprint.to_json(),
            "job_status": self.job_status.as_str(),
            "exit_code": self.exit_code,
            "detached": self.detached,
            "shard": shard,
            "verdict": self.verdict,
            "checks": checks,
            "covered_checks": self.covered_checks,
            "covered_tests": self.covered_tests,
            "notes": self.notes,
        })
    }

    /// Parses a structured evidence record from JSON.
    pub fn from_json(value: &Value, source_path: Option<PathBuf>) -> Result<Self> {
        let obj = value
            .as_object()
            .context("evidence record must be a JSON object")?;
        let schema_version = obj
            .get("schema_version")
            .and_then(Value::as_u64)
            .context("evidence record missing numeric schema_version")?;
        if schema_version != EVIDENCE_SCHEMA_VERSION {
            bail!(
                "unsupported evidence schema_version {schema_version} (expected \
                 {EVIDENCE_SCHEMA_VERSION})"
            );
        }

        let run_id = obj
            .get("run_id")
            .and_then(Value::as_str)
            .map(String::from)
            .or_else(|| {
                source_path
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .and_then(|s| s.to_str())
                    .map(String::from)
            })
            .unwrap_or_else(|| "unknown-run".into());

        let fp_val = obj
            .get("fingerprint")
            .and_then(Value::as_object)
            .context("evidence record missing fingerprint object")?;
        let commit = fp_val
            .get("commit")
            .and_then(Value::as_str)
            .context("fingerprint missing commit")?
            .to_string();
        let working_tree_dirty = fp_val
            .get("working_tree_dirty")
            .and_then(Value::as_bool)
            .context("fingerprint missing working_tree_dirty")?;
        let suite_inputs_hash = fp_val
            .get("suite_inputs_hash")
            .and_then(Value::as_str)
            .context("fingerprint missing suite_inputs_hash")?
            .to_string();
        let assets_manifest_hash = fp_val
            .get("assets_manifest_hash")
            .and_then(Value::as_str)
            .map(String::from);

        let r_val = fp_val
            .get("renderer_env")
            .and_then(Value::as_object)
            .context("fingerprint missing renderer_env object")?;
        let renderer_env = RendererEnvironment {
            wgpu_adapter_name: r_val
                .get("wgpu_adapter_name")
                .and_then(Value::as_str)
                .map(String::from),
            wgpu_backend: r_val
                .get("wgpu_backend")
                .and_then(Value::as_str)
                .map(String::from),
            vk_driver_files: r_val
                .get("vk_driver_files")
                .and_then(Value::as_str)
                .map(String::from),
            vk_icd_filenames: r_val
                .get("vk_icd_filenames")
                .and_then(Value::as_str)
                .map(String::from),
            detected_vulkan: r_val
                .get("detected_vulkan")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            observed_adapter: r_val
                .get("observed_adapter")
                .and_then(Value::as_str)
                .map(String::from),
        };

        let fingerprint = DeliveryFingerprint {
            commit,
            working_tree_dirty,
            suite_inputs_hash,
            assets_manifest_hash,
            renderer_env,
        };

        let detached = obj
            .get("detached")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let verdict = obj.get("verdict").and_then(Value::as_str).map(String::from);

        let job_status = match obj.get("job_status").and_then(Value::as_str) {
            Some(s) => JobStatus::parse(s)?,
            None if detached => JobStatus::Incomplete,
            None => match verdict.as_deref() {
                Some("passed") => JobStatus::Finished,
                Some("failed") => JobStatus::Failed,
                _ => JobStatus::Incomplete,
            },
        };

        let mut exit_code = obj
            .get("exit_code")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok());
        if exit_code.is_none() && !detached && obj.get("job_status").is_none() {
            exit_code = match verdict.as_deref() {
                Some("passed") => Some(0),
                Some("failed") => Some(1),
                Some("incomplete") => Some(3),
                _ => None,
            };
        }

        let shard = match obj.get("shard") {
            None | Some(Value::Null) => None,
            Some(Value::Object(s)) => {
                let index = s
                    .get("shard_index")
                    .or_else(|| s.get("index"))
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                    .context("shard missing valid shard_index")?;
                let total = s
                    .get("shard_total")
                    .or_else(|| s.get("total"))
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                    .context("shard missing valid shard_total")?;
                let group = s.get("group").and_then(Value::as_str).map(String::from);
                Some(ShardInfo {
                    index,
                    total,
                    group,
                })
            }
            Some(_) => bail!("shard field must be null or an object"),
        };

        let mut checks = Vec::new();
        if let Some(arr) = obj.get("checks").and_then(Value::as_array) {
            for item in arr {
                let c = item
                    .as_object()
                    .context("check entry must be a JSON object")?;
                let id = c
                    .get("id")
                    .and_then(Value::as_str)
                    .context("check entry missing id")?
                    .to_string();
                let tier = tier_from_str(
                    c.get("tier")
                        .and_then(Value::as_str)
                        .unwrap_or("hosted_cpu"),
                )?;
                let command_summary = c
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let status = c
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                let detail = c
                    .get("detail")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let passed_tests = string_array(c.get("passed_tests"));
                let duration_ms = c.get("duration_ms").and_then(Value::as_u64);
                checks.push(RecordedCheck {
                    id,
                    tier,
                    command_summary,
                    status,
                    detail,
                    passed_tests,
                    duration_ms,
                });
            }
        }

        let covered_checks = if obj.contains_key("covered_checks") {
            string_array(obj.get("covered_checks"))
        } else {
            checks
                .iter()
                .filter(|c| c.status == "passed" || c.status == "reused")
                .map(|c| c.id.clone())
                .collect()
        };

        let covered_tests = string_array(obj.get("covered_tests"));
        let focused_selectors = string_array(obj.get("focused_selectors"));

        let scope = match obj.get("scope").and_then(Value::as_str).unwrap_or("full") {
            "full" => EvidenceScope::Full,
            "focused" => EvidenceScope::Focused {
                selectors: focused_selectors,
                covered_tests: covered_tests.clone(),
            },
            other => bail!("unsupported evidence scope '{other}'"),
        };

        let notes = string_array(obj.get("notes"));

        Ok(Self {
            schema_version,
            run_id,
            source_path,
            scope,
            fingerprint,
            job_status,
            exit_code,
            detached,
            shard,
            verdict,
            checks,
            covered_checks,
            covered_tests,
            notes,
        })
    }
}

fn string_array(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn tier_to_str(tier: ObligationTier) -> &'static str {
    match tier {
        ObligationTier::HostedCpu => "hosted_cpu",
        ObligationTier::HostedXvfb => "hosted_xvfb",
        ObligationTier::EquippedNative => "equipped_native",
    }
}

fn tier_from_str(raw: &str) -> Result<ObligationTier> {
    match raw {
        "hosted_cpu" => Ok(ObligationTier::HostedCpu),
        "hosted_xvfb" => Ok(ObligationTier::HostedXvfb),
        "equipped_native" => Ok(ObligationTier::EquippedNative),
        other => bail!("unsupported obligation tier '{other}'"),
    }
}

/// Writes an [`EvidenceRecord`] to `dest`.
///
/// If `dest` ends with `.json` or already exists as a file, writes directly to `dest`.
/// Otherwise treats `dest` as a directory and writes `<dest>/<run_id>.json`.
pub fn write_evidence_record(dest: &Path, record: &EvidenceRecord) -> Result<PathBuf> {
    let is_json_file = dest
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        || dest.is_file();
    let target = if is_json_file {
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .with_context(|| format!("creating parent directory for {}", dest.display()))?;
        }
        dest.to_path_buf()
    } else {
        fs::create_dir_all(dest)
            .with_context(|| format!("creating evidence directory {}", dest.display()))?;
        dest.join(format!("{}.json", record.run_id))
    };

    let bytes = serde_json::to_vec_pretty(&record.to_json())
        .context("serializing delivery evidence JSON")?;
    fs::write(&target, bytes)
        .with_context(|| format!("writing evidence record {}", target.display()))?;
    Ok(target)
}

/// Result of attempting to discover and load candidate prior evidence from a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CandidateLoad {
    Loaded(Box<EvidenceRecord>),
    Missing { path: PathBuf, reason: String },
    Invalid { path: PathBuf, reason: String },
    EmptyDirectory { path: PathBuf },
}

/// Discovers and parses candidate prior evidence records from JSON files or directories
/// (recursively inspecting nested run / shard / detached directories).
pub fn load_evidence_candidates(paths: &[PathBuf]) -> Vec<CandidateLoad> {
    let mut out = Vec::new();
    for path in paths {
        if !path.exists() {
            out.push(CandidateLoad::Missing {
                path: path.clone(),
                reason: "evidence path does not exist".into(),
            });
            continue;
        }
        if path.is_file() {
            out.push(load_single_file(path));
        } else if path.is_dir() {
            let mut json_files = Vec::new();
            let mut detached_dirs_without_json = Vec::new();
            collect_evidence_files(path, &mut json_files, &mut detached_dirs_without_json);
            json_files.sort();
            detached_dirs_without_json.sort();

            if json_files.is_empty() && detached_dirs_without_json.is_empty() {
                out.push(CandidateLoad::EmptyDirectory { path: path.clone() });
            } else {
                for file in json_files {
                    out.push(load_single_file(&file));
                }
                for dir in detached_dirs_without_json {
                    let exit_file = dir.join("exit");
                    let reason = if exit_file.is_file() {
                        format!(
                            "detached directory has exit file (`{}`) but no structured delivery \
                             evidence JSON record",
                            exit_file.display()
                        )
                    } else {
                        "detached job directory has no terminal `exit` record or structured \
                         delivery evidence JSON (job appears unfinished or unverified)"
                            .into()
                    };
                    out.push(CandidateLoad::Invalid { path: dir, reason });
                }
            }
        } else {
            out.push(CandidateLoad::Invalid {
                path: path.clone(),
                reason: "path is neither a regular file nor a directory".into(),
            });
        }
    }
    out
}

fn collect_evidence_files(
    dir: &Path,
    json_files: &mut Vec<PathBuf>,
    detached_dirs_without_json: &mut Vec<PathBuf>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut dir_has_json = false;
    let mut dir_has_start = false;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            subdirs.push(p);
        } else if p.is_file() {
            if p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            {
                dir_has_json = true;
                json_files.push(p);
            } else if p.file_name().and_then(|n| n.to_str()) == Some("start") {
                dir_has_start = true;
            }
        }
    }
    if dir_has_start && !dir_has_json {
        detached_dirs_without_json.push(dir.to_path_buf());
    }
    for sub in subdirs {
        collect_evidence_files(&sub, json_files, detached_dirs_without_json);
    }
}

fn load_single_file(path: &Path) -> CandidateLoad {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(err) => {
            return CandidateLoad::Invalid {
                path: path.to_path_buf(),
                reason: format!("unable to read file: {err}"),
            };
        }
    };
    let parsed: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(err) => {
            return CandidateLoad::Invalid {
                path: path.to_path_buf(),
                reason: format!("invalid JSON: {err}"),
            };
        }
    };
    match EvidenceRecord::from_json(&parsed, Some(path.to_path_buf())) {
        Ok(mut record) => {
            if let Err(reason) = apply_detached_dir_markers(path, &mut record) {
                return CandidateLoad::Invalid {
                    path: path.to_path_buf(),
                    reason,
                };
            }
            CandidateLoad::Loaded(Box::new(record))
        }
        Err(err) => CandidateLoad::Invalid {
            path: path.to_path_buf(),
            reason: format!("{err:#}"),
        },
    }
}

/// Applies sibling detached-job lifecycle markers (`start` and `exit`) in `path`'s
/// directory as authoritative terminal state:
/// - If sibling `start` exists and sibling `exit` is absent, the job is unfinished
///   (`JobStatus::Running`, `exit_code = None`) regardless of what the JSON claims.
/// - If sibling `start` and `exit` both exist (or `record.detached && exit` exists),
///   the integer exit code in `exit` is authoritative (`0` finishes a `Finished`/`Running`
///   record; any non-zero code marks it `JobStatus::Failed`).
fn apply_detached_dir_markers(path: &Path, record: &mut EvidenceRecord) -> Result<(), String> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    let has_start = parent.join("start").is_file();
    let exit_path = parent.join("exit");
    let has_exit = exit_path.is_file();

    if has_start {
        record.detached = true;
        if !has_exit {
            record.job_status = JobStatus::Running;
            record.exit_code = None;
            return Ok(());
        }
    } else if !(record.detached && has_exit) {
        return Ok(());
    }

    let raw_exit = fs::read_to_string(&exit_path).map_err(|err| {
        format!(
            "unable to read detached sibling exit file `{}`: {err}",
            exit_path.display()
        )
    })?;
    let code = raw_exit.trim().parse::<i32>().map_err(|_| {
        format!(
            "detached sibling exit file `{}` does not contain a valid integer exit code",
            exit_path.display()
        )
    })?;
    record.exit_code = Some(code);
    if code == 0 {
        if matches!(record.job_status, JobStatus::Finished | JobStatus::Running) {
            record.job_status = JobStatus::Finished;
            if record.verdict.as_deref() == Some("running") {
                record.verdict = None;
            }
        }
    } else {
        record.job_status = JobStatus::Failed;
    }
    Ok(())
}

/// Verified qualifying conditions attached to a reused obligation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedConditions {
    pub commit: String,
    pub working_tree_clean: bool,
    pub suite_inputs_hash: String,
    pub assets_manifest_hash: Option<String>,
    pub renderer_env: RendererEnvironment,
    pub job_status: JobStatus,
    pub exit_code: i32,
    pub detached: bool,
}

impl VerifiedConditions {
    /// Human-readable one-line summary of all verified qualifying conditions.
    pub fn summary(&self) -> String {
        let short_commit = short_hash(&self.commit);
        let short_inputs = short_hash(&self.suite_inputs_hash);
        let assets = self
            .assets_manifest_hash
            .as_deref()
            .map(short_hash)
            .unwrap_or("n/a");
        let backend = self
            .renderer_env
            .wgpu_backend
            .as_deref()
            .unwrap_or("<default>");
        let adapter = self
            .renderer_env
            .observed_adapter
            .as_deref()
            .or(self.renderer_env.wgpu_adapter_name.as_deref())
            .unwrap_or("<default>");
        let vk_driver = self
            .renderer_env
            .vk_driver_files
            .as_deref()
            .or(self.renderer_env.vk_icd_filenames.as_deref())
            .unwrap_or(&self.renderer_env.detected_vulkan);
        let detached = if self.detached { " detached=true" } else { "" };
        format!(
            "commit={short_commit} clean_tree={} suite_inputs={short_inputs} \
             assets_manifest={assets} backend={backend} adapter={adapter} vulkan={vk_driver} \
             status={} exit_code={}{detached}",
            self.working_tree_clean,
            self.job_status.as_str(),
            self.exit_code,
        )
    }

    pub fn to_json(&self) -> Value {
        json!({
            "commit": self.commit,
            "working_tree_clean": self.working_tree_clean,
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
            "job_status": self.job_status.as_str(),
            "exit_code": self.exit_code,
            "detached": self.detached,
        })
    }
}

/// Qualifying earlier evidence satisfying one delivery obligation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReusedObligation {
    pub run_id: String,
    pub source_paths: Vec<PathBuf>,
    pub scope_summary: String,
    pub shard_summary: Option<String>,
    pub verified: VerifiedConditions,
    pub detail: String,
    pub passed_tests: Vec<String>,
}

impl ReusedObligation {
    pub fn display_source(&self) -> String {
        if self.source_paths.is_empty() {
            self.run_id.clone()
        } else {
            let paths: Vec<String> = self
                .source_paths
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            format!("{} ({})", self.run_id, paths.join(", "))
        }
    }

    pub fn to_json(&self) -> Value {
        let paths: Vec<String> = self
            .source_paths
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        json!({
            "run_id": self.run_id,
            "source_paths": paths,
            "scope": self.scope_summary,
            "shard_summary": self.shard_summary,
            "verified_conditions": self.verified.to_json(),
            "detail": self.detail,
        })
    }
}

/// Recorded reason why a candidate prior evidence record or shard set did not qualify
/// (in full or for affected hardware obligations).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidenceRejection {
    pub source: String,
    pub affected_obligations: Vec<String>,
    pub reasons: Vec<String>,
}

impl EvidenceRejection {
    pub fn to_json(&self) -> Value {
        json!({
            "source": self.source,
            "affected_obligations": self.affected_obligations,
            "reasons": self.reasons,
        })
    }
}

/// Complete result of evaluating all candidate prior evidence against the current delivery
/// fingerprint and due obligations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvidenceEvaluation {
    pub reused: BTreeMap<String, ReusedObligation>,
    pub rejections: Vec<EvidenceRejection>,
    pub override_notes: Vec<String>,
    pub focused_notes: Vec<String>,
}

/// Evaluates all loaded prior evidence candidates against the current delivery fingerprint,
/// required obligations, and `--full` override flag.
pub fn evaluate_evidence_reuse(
    current_fp: Option<&DeliveryFingerprint>,
    due_checks: &[&DeliveryCheck],
    candidates: &[CandidateLoad],
    fresh_full: bool,
    rebase_root: Option<&Path>,
) -> EvidenceEvaluation {
    let mut eval = EvidenceEvaluation::default();
    if candidates.is_empty() {
        return eval;
    }

    // Rule 0: `--full` / `--fresh-full` ALWAYS ignores prior evidence, even qualifying ones!
    if fresh_full {
        for cand in candidates {
            let label = candidate_label(cand);
            eval.override_notes.push(format!(
                "ignored supplied prior evidence {label} because --full / --fresh-full override \
                 is active (running all required checks fresh)"
            ));
        }
        return eval;
    }

    let Some(current) = current_fp else {
        eval.rejections.push(EvidenceRejection {
            source: "current delivery candidate".into(),
            affected_obligations: due_checks.iter().map(|c| c.id.clone()).collect(),
            reasons: vec![
                "current delivery fingerprint unavailable; cannot verify prior evidence".into(),
            ],
        });
        return eval;
    };

    let mut unsharded_full: Vec<&EvidenceRecord> = Vec::new();
    let mut unsharded_focused: Vec<&EvidenceRecord> = Vec::new();
    let mut shard_groups: BTreeMap<String, Vec<&EvidenceRecord>> = BTreeMap::new();

    for cand in candidates {
        match cand {
            CandidateLoad::Missing { path, reason } => {
                eval.rejections.push(EvidenceRejection {
                    source: path.display().to_string(),
                    affected_obligations: vec!["all".into()],
                    reasons: vec![reason.clone()],
                });
            }
            CandidateLoad::Invalid { path, reason } => {
                eval.rejections.push(EvidenceRejection {
                    source: path.display().to_string(),
                    affected_obligations: vec!["all".into()],
                    reasons: vec![reason.clone()],
                });
            }
            CandidateLoad::EmptyDirectory { path } => {
                eval.rejections.push(EvidenceRejection {
                    source: path.display().to_string(),
                    affected_obligations: vec!["all".into()],
                    reasons: vec!["evidence directory contains no prior run records".into()],
                });
            }
            CandidateLoad::Loaded(record) => {
                let record = record.as_ref();
                if let Some(shard) = &record.shard {
                    let key = shard_group_key(record, shard);
                    shard_groups.entry(key).or_default().push(record);
                } else {
                    match &record.scope {
                        EvidenceScope::Full => unsharded_full.push(record),
                        EvidenceScope::Focused { .. } => unsharded_focused.push(record),
                    }
                }
            }
        }
    }

    // Current working tree cleanliness: a dirty candidate tree NEVER qualifies for reuse!
    if current.working_tree_dirty {
        for cand in candidates {
            if let CandidateLoad::Loaded(record) = cand {
                eval.rejections.push(EvidenceRejection {
                    source: record_label(record),
                    affected_obligations: vec!["all".into()],
                    reasons: vec![
                        "candidate working tree is dirty (uncommitted edits disqualify prior \
                         evidence reuse)"
                            .into(),
                    ],
                });
            }
        }
        return eval;
    }

    // 1. Evaluate complete unsharded full-scope records first.
    for record in unsharded_full {
        evaluate_full_record(record, current, due_checks, rebase_root, &mut eval);
    }

    // 2. Evaluate sharded sets atomically (1/N .. N/N).
    for (group_key, shards) in shard_groups {
        evaluate_shard_group(&group_key, &shards, current, due_checks, &mut eval);
    }

    // 3. Evaluate focused prior passes (account ONLY for exact exercised scope).
    for record in unsharded_focused {
        evaluate_focused_record(record, current, due_checks, &mut eval);
    }

    eval
}

fn check_global_record_conditions(
    record: &EvidenceRecord,
    current: &DeliveryFingerprint,
) -> Vec<String> {
    let mut reasons = check_run_conditions(record);
    if !suite_inputs_match(&record.fingerprint, current) {
        reasons.push(stale_suite_inputs(&record.fingerprint, current));
    }
    reasons
}

fn check_run_conditions(record: &EvidenceRecord) -> Vec<String> {
    let mut reasons = Vec::new();
    if record.fingerprint.working_tree_dirty {
        reasons.push("prior evidence was recorded on a dirty working tree".into());
    }
    if record.job_status != JobStatus::Finished {
        let prefix = if record.detached {
            "detached job"
        } else {
            "prior run"
        };
        let code_str = record
            .exit_code
            .map_or_else(|| "none".into(), |c| c.to_string());
        let verb = if record.job_status == JobStatus::Failed {
            "failed"
        } else {
            "is unfinished"
        };
        reasons.push(format!(
            "{prefix} {verb} (status={}, exit_code={code_str}); only a finished run \
             with terminal exit code 0 qualifies",
            record.job_status.as_str()
        ));
    } else if record.exit_code != Some(0) {
        let prefix = if record.detached {
            "detached job"
        } else {
            "prior run"
        };
        let code_str = record.exit_code.map_or_else(
            || "none (missing terminal exit code)".into(),
            |c| c.to_string(),
        );
        reasons.push(format!(
            "{prefix} did not exit cleanly (status=finished, exit_code={code_str}); only terminal \
             exit code 0 qualifies"
        ));
    }
    if let Some(verdict) = &record.verdict
        && verdict != "passed"
    {
        reasons.push(format!(
            "prior run verdict is '{verdict}' (expected 'passed')"
        ));
    }
    reasons
}

fn suite_inputs_match(prior: &DeliveryFingerprint, current: &DeliveryFingerprint) -> bool {
    !prior.suite_inputs_hash.is_empty() && prior.suite_inputs_hash == current.suite_inputs_hash
}

fn stale_suite_inputs(prior: &DeliveryFingerprint, current: &DeliveryFingerprint) -> String {
    format!(
        "stale suite_inputs_hash (prior={}, current={})",
        short_hash(&prior.suite_inputs_hash),
        short_hash(&current.suite_inputs_hash)
    )
}

/// Verify the narrow documentation-only case observed in #235. Both input trees
/// must be available and match their recorded fingerprints.
fn verified_documentation_rebase(
    root: &Path,
    prior: &DeliveryFingerprint,
    current: &DeliveryFingerprint,
) -> Option<Vec<String>> {
    for commit in [&prior.commit, &current.commit] {
        if !matches!(commit.len(), 40 | 64) || !commit.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
    }
    let diff = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "diff",
            "--raw",
            "--no-renames",
            "--no-ext-diff",
            "--ignore-submodules=none",
            "-z",
            &prior.commit,
            &current.commit,
            "--",
        ])
        .output()
        .ok()?;
    if !diff.status.success() {
        return None;
    }

    let mut entries = diff.stdout.strip_suffix(b"\0")?.split(|&byte| byte == 0);
    let mut paths = Vec::new();
    while let Some(header) = entries.next() {
        let path = std::str::from_utf8(entries.next()?).ok()?;
        if !header.starts_with(b":100644 100644 ")
            || !header.ends_with(b" M")
            || !matches!(path, "README.md" | ".claude/skills/implement/SKILL.md")
        {
            return None;
        }
        paths.push(path.to_owned());
    }
    if clean_commit_suite_hash(root, &prior.commit).ok()? != prior.suite_inputs_hash
        || clean_commit_suite_hash(root, &current.commit).ok()? != current.suite_inputs_hash
    {
        return None;
    }
    let layout = WorkspaceLayout::discover(root).ok()?;
    let sources = GitSources::new(root, &prior.commit);
    documentation_outside_native_inputs(&sources, &layout, &paths)
        .ok()?
        .then_some(paths)
}

fn is_passing_check_status(status: &str) -> bool {
    matches!(status, "passed" | "reused")
}

fn non_passing_recorded_status<'a>(record: &'a EvidenceRecord, check_id: &str) -> Option<&'a str> {
    record
        .checks
        .iter()
        .find(|c| c.id == check_id && !is_passing_check_status(&c.status))
        .map(|c| c.status.as_str())
}

fn recorded_passed_tests(record: &EvidenceRecord, check_id: &str) -> Vec<String> {
    record
        .checks
        .iter()
        .find(|c| c.id == check_id && is_passing_check_status(&c.status))
        .map(|c| c.passed_tests.clone())
        .unwrap_or_default()
}

fn check_needs_assets(check: &DeliveryCheck) -> bool {
    check
        .prerequisites
        .iter()
        .any(|p| matches!(p, Prerequisite::CardAssets))
}

fn check_needs_vulkan(check: &DeliveryCheck) -> bool {
    check
        .prerequisites
        .iter()
        .any(|p| matches!(p, Prerequisite::VulkanRenderer))
}

fn check_hardware_conditions(
    check: &DeliveryCheck,
    prior: &DeliveryFingerprint,
    current: &DeliveryFingerprint,
) -> Vec<String> {
    let mut reasons = Vec::new();
    let needs_assets = check_needs_assets(check);
    let needs_vulkan = check_needs_vulkan(check);

    if needs_assets {
        match (&prior.assets_manifest_hash, &current.assets_manifest_hash) {
            (Some(p), Some(c)) if !p.is_empty() && p == c => {}
            (Some(p), Some(c)) => reasons.push(format!(
                "changed assets_manifest_hash (prior={}, current={})",
                short_hash(p),
                short_hash(c)
            )),
            (None, Some(c)) => reasons.push(format!(
                "prior evidence has no assets_manifest_hash (current={})",
                short_hash(c)
            )),
            (Some(p), None) => reasons.push(format!(
                "current host has no assets_manifest_hash to verify prior assets ({})",
                short_hash(p)
            )),
            (None, None) => {
                reasons.push("assets_manifest_hash missing on both prior and current runs".into())
            }
        }
    }

    if needs_vulkan {
        reasons.extend(renderer_env_mismatches(
            &prior.renderer_env,
            &current.renderer_env,
        ));
    }

    reasons
}

/// Returns human-readable mismatch reasons between a prior and current [`RendererEnvironment`].
pub fn renderer_env_mismatches(
    prior: &RendererEnvironment,
    current: &RendererEnvironment,
) -> Vec<String> {
    let mut mismatches = Vec::new();
    if prior.wgpu_backend != current.wgpu_backend {
        mismatches.push(format!(
            "changed WGPU_BACKEND (prior={}, current={})",
            opt_env(&prior.wgpu_backend),
            opt_env(&current.wgpu_backend)
        ));
    }
    if prior.vk_driver_files != current.vk_driver_files {
        mismatches.push(format!(
            "changed VK_DRIVER_FILES (prior={}, current={})",
            opt_env(&prior.vk_driver_files),
            opt_env(&current.vk_driver_files)
        ));
    }
    if prior.vk_icd_filenames != current.vk_icd_filenames {
        mismatches.push(format!(
            "changed VK_ICD_FILENAMES (prior={}, current={})",
            opt_env(&prior.vk_icd_filenames),
            opt_env(&current.vk_icd_filenames)
        ));
    }
    if prior.wgpu_adapter_name != current.wgpu_adapter_name {
        mismatches.push(format!(
            "changed WGPU_ADAPTER_NAME (prior={}, current={})",
            opt_env(&prior.wgpu_adapter_name),
            opt_env(&current.wgpu_adapter_name)
        ));
    }
    if prior.detected_vulkan.is_empty() || prior.detected_vulkan.starts_with("missing") {
        mismatches.push(format!(
            "prior Vulkan renderer was unavailable ({})",
            prior.detected_vulkan
        ));
    } else if current.detected_vulkan.is_empty() || current.detected_vulkan.starts_with("missing") {
        mismatches.push(format!(
            "current Vulkan renderer is unavailable ({})",
            current.detected_vulkan
        ));
    } else if prior.detected_vulkan != current.detected_vulkan {
        mismatches.push(format!(
            "changed Vulkan ICD environment (prior={}, current={})",
            prior.detected_vulkan, current.detected_vulkan
        ));
    }

    match (&prior.observed_adapter, &current.observed_adapter) {
        (Some(p), Some(c)) if p != c => {
            mismatches.push(format!("changed observed_adapter (prior={p}, current={c})"))
        }
        (None, Some(c)) => mismatches.push(format!(
            "prior evidence has no observed_adapter (current expects {c})"
        )),
        (Some(p), None) => {
            if let Some(req) = &current.wgpu_adapter_name
                && !p.to_ascii_lowercase().contains(&req.to_ascii_lowercase())
            {
                mismatches.push(format!(
                    "prior observed_adapter ({p}) does not match requested WGPU_ADAPTER_NAME ({req})"
                ));
            }
        }
        _ => {}
    }

    mismatches
}

fn evaluate_full_record(
    record: &EvidenceRecord,
    current: &DeliveryFingerprint,
    due_checks: &[&DeliveryCheck],
    rebase_root: Option<&Path>,
    eval: &mut EvidenceEvaluation,
) {
    let mut global_reasons = check_run_conditions(record);
    let same_suite = suite_inputs_match(&record.fingerprint, current);
    let rebase = if !same_suite
        && global_reasons.is_empty()
        && record.verdict.as_deref() == Some("passed")
        && due_checks
            .iter()
            .any(|check| check.tier == ObligationTier::EquippedNative)
    {
        rebase_root
            .and_then(|root| verified_documentation_rebase(root, &record.fingerprint, current))
    } else {
        None
    };
    if !same_suite && rebase.is_none() {
        global_reasons.push(stale_suite_inputs(&record.fingerprint, current));
    }
    if !global_reasons.is_empty() {
        eval.rejections.push(EvidenceRejection {
            source: record_label(record),
            affected_obligations: vec!["all".into()],
            reasons: global_reasons,
        });
        return;
    }

    let covered: BTreeSet<&str> = record.covered_checks.iter().map(String::as_str).collect();
    if covered.is_empty() {
        eval.rejections.push(EvidenceRejection {
            source: record_label(record),
            affected_obligations: vec!["all".into()],
            reasons: vec!["prior record lists zero passing covered checks".into()],
        });
        return;
    }

    let mut check_rejected_ids = Vec::new();
    let mut check_rejection_reasons: BTreeSet<String> = BTreeSet::new();
    let mut hw_rejected_checks = Vec::new();
    let mut hw_rejection_reasons: BTreeSet<String> = BTreeSet::new();

    let scope = if record.detached {
        "full (finished detached run)"
    } else {
        "full"
    };
    let scope_summary = if let Some(paths) = &rebase {
        let hosted: Vec<_> = due_checks
            .iter()
            .filter(|check| check.tier != ObligationTier::EquippedNative)
            .map(|check| check.id.clone())
            .collect();
        if !hosted.is_empty() {
            eval.rejections.push(EvidenceRejection {
                source: record_label(record),
                affected_obligations: hosted,
                reasons: vec![stale_suite_inputs(&record.fingerprint, current)],
            });
        }
        format!(
            "{scope} across documentation-only rebase ({})",
            paths.join(", ")
        )
    } else {
        scope.into()
    };

    for check in due_checks {
        if rebase.is_some() && check.tier != ObligationTier::EquippedNative {
            continue;
        }
        if let Some(bad_status) = non_passing_recorded_status(record, &check.id) {
            if covered.contains(check.id.as_str()) || bad_status != "skipped_unrelated" {
                check_rejected_ids.push(check.id.clone());
                check_rejection_reasons.insert(format!(
                    "recorded check '{}' has non-passing status '{bad_status}'",
                    check.id
                ));
            }
            continue;
        }
        if !covered.contains(check.id.as_str()) {
            continue;
        }
        if rebase.is_some()
            && !record.checks.iter().any(|recorded| {
                recorded.id == check.id
                    && recorded.tier == check.tier
                    && recorded.command_summary == check.command_summary
                    && recorded.status == "passed"
            })
        {
            check_rejected_ids.push(check.id.clone());
            check_rejection_reasons.insert(format!(
                "documentation-only rebase requires a fresh recorded pass of '{}' with its current command",
                check.id
            ));
            continue;
        }
        let hw_reasons = check_hardware_conditions(check, &record.fingerprint, current);
        if !hw_reasons.is_empty() {
            hw_rejected_checks.push(check.id.clone());
            hw_rejection_reasons.extend(hw_reasons);
            continue;
        }
        if eval.reused.contains_key(&check.id) {
            continue;
        }
        let verified = verified_from_record(record);
        eval.reused.insert(
            check.id.clone(),
            ReusedObligation {
                run_id: record.run_id.clone(),
                source_paths: record.source_path.iter().cloned().collect(),
                scope_summary: scope_summary.clone(),
                shard_summary: None,
                verified,
                detail: if let Some(paths) = &rebase {
                    format!(
                        "reused from prior run {} (finished, exit 0) across documentation-only rebase ({})",
                        record.run_id,
                        paths.join(", ")
                    )
                } else {
                    format!("reused from prior run {} (finished, exit 0)", record.run_id)
                },
                passed_tests: recorded_passed_tests(record, &check.id),
            },
        );
    }

    if !check_rejected_ids.is_empty() {
        eval.rejections.push(EvidenceRejection {
            source: record_label(record),
            affected_obligations: check_rejected_ids,
            reasons: check_rejection_reasons.into_iter().collect(),
        });
    }

    if !hw_rejected_checks.is_empty() {
        eval.rejections.push(EvidenceRejection {
            source: record_label(record),
            affected_obligations: hw_rejected_checks,
            reasons: hw_rejection_reasons.into_iter().collect(),
        });
    }
}

fn shard_covers_assets(
    record: &EvidenceRecord,
    due_by_id: &BTreeMap<&str, &DeliveryCheck>,
) -> bool {
    record.covered_checks.iter().any(|id| {
        if let Some(check) = due_by_id.get(id.as_str()) {
            check_needs_assets(check)
        } else {
            record
                .checks
                .iter()
                .any(|c| c.id == *id && c.tier == ObligationTier::EquippedNative)
                || id.starts_with("native:")
        }
    })
}

fn shard_covers_vulkan(
    record: &EvidenceRecord,
    due_by_id: &BTreeMap<&str, &DeliveryCheck>,
) -> bool {
    record.covered_checks.iter().any(|id| {
        if let Some(check) = due_by_id.get(id.as_str()) {
            check_needs_vulkan(check)
        } else {
            record
                .checks
                .iter()
                .any(|c| c.id == *id && c.tier == ObligationTier::EquippedNative)
                || id.starts_with("native:")
        }
    })
}

fn evaluate_shard_group(
    group_key: &str,
    shards: &[&EvidenceRecord],
    current: &DeliveryFingerprint,
    due_checks: &[&DeliveryCheck],
    eval: &mut EvidenceEvaluation,
) {
    let mut reasons = Vec::new();
    let mut totals: BTreeSet<u32> = BTreeSet::new();
    let due_by_id: BTreeMap<&str, &DeliveryCheck> =
        due_checks.iter().map(|c| (c.id.as_str(), *c)).collect();

    for record in shards {
        let tag = record
            .shard
            .as_ref()
            .map(|s| format!("shard {}/{} ({})", s.index, s.total, record.run_id))
            .unwrap_or_else(|| record.run_id.clone());
        if record.scope != EvidenceScope::Full {
            reasons.push(format!(
                "shard {} has non-full scope '{}'",
                record.run_id,
                record.scope.as_str()
            ));
        }
        if let Some(s) = &record.shard {
            if s.total == 0 {
                reasons.push(format!(
                    "shard {} declares invalid shard_total=0",
                    record.run_id
                ));
            } else {
                totals.insert(s.total);
                if s.index == 0 || s.index > s.total {
                    reasons.push(format!(
                        "shard {} declares out-of-range index {}/{}",
                        record.run_id, s.index, s.total
                    ));
                }
            }
        }
        for r in check_global_record_conditions(record, current) {
            reasons.push(format!("{tag}: {r}"));
        }
        for c in &record.checks {
            if !is_passing_check_status(&c.status) {
                reasons.push(format!(
                    "{tag}: recorded check '{}' did not pass (status='{}')",
                    c.id, c.status
                ));
            }
        }
    }

    if totals.len() > 1 {
        reasons.push(format!(
            "shards disagree on shard_total ({:?})",
            totals.iter().collect::<Vec<_>>()
        ));
    }

    // Require matching suite_inputs_hash across ALL shards; require matching
    // assets_manifest_hash and renderer_env ONLY among shards covering obligations
    // that depend on assets or Vulkan, so split-host shards (headless hosted shard +
    // equipped native shard) qualify cleanly.
    if let Some(first) = shards.first() {
        for other in shards.iter().skip(1) {
            if other.fingerprint.suite_inputs_hash != first.fingerprint.suite_inputs_hash {
                reasons.push(format!(
                    "shards {} and {} disagree on suite_inputs_hash ({} vs {})",
                    first.run_id,
                    other.run_id,
                    short_hash(&first.fingerprint.suite_inputs_hash),
                    short_hash(&other.fingerprint.suite_inputs_hash)
                ));
            }
        }
    }

    let asset_shards: Vec<&EvidenceRecord> = shards
        .iter()
        .copied()
        .filter(|s| shard_covers_assets(s, &due_by_id))
        .collect();
    if let Some(first) = asset_shards.first() {
        for other in asset_shards.iter().skip(1) {
            if other.fingerprint.assets_manifest_hash != first.fingerprint.assets_manifest_hash {
                reasons.push(format!(
                    "shards {} and {} disagree on assets_manifest_hash",
                    first.run_id, other.run_id
                ));
            }
        }
    }

    let vulkan_shards: Vec<&EvidenceRecord> = shards
        .iter()
        .copied()
        .filter(|s| shard_covers_vulkan(s, &due_by_id))
        .collect();
    if let Some(first) = vulkan_shards.first() {
        for other in vulkan_shards.iter().skip(1) {
            if other.fingerprint.renderer_env != first.fingerprint.renderer_env {
                reasons.push(format!(
                    "shards {} and {} disagree on renderer/environment",
                    first.run_id, other.run_id
                ));
            }
        }
    }

    let expected_total = totals.iter().next().copied().unwrap_or(0);
    let mut by_index: BTreeMap<u32, &EvidenceRecord> = BTreeMap::new();
    for record in shards {
        if let Some(s) = &record.shard
            && s.index >= 1
            && s.index <= expected_total
            && let Some(existing) = by_index.insert(s.index, record)
        {
            reasons.push(format!(
                "duplicate shard {}/{} ({} and {})",
                s.index, expected_total, existing.run_id, record.run_id
            ));
        }
    }

    if expected_total > 0 {
        let missing_indices: Vec<String> = (1..=expected_total)
            .filter(|i| !by_index.contains_key(i))
            .map(|i| format!("{i}/{expected_total}"))
            .collect();
        if !missing_indices.is_empty() {
            reasons.push(format!(
                "incomplete shard set (missing shard(s) {})",
                missing_indices.join(", ")
            ));
        }
    }

    if !reasons.is_empty() {
        eval.rejections.push(EvidenceRejection {
            source: format!("shard group '{group_key}'"),
            affected_obligations: vec!["all".into()],
            reasons,
        });
        return;
    }

    // Complete passing shard set 1/N..N/N with matching inputs across every shard!
    let mut covering_shards: BTreeMap<&str, Vec<&EvidenceRecord>> = BTreeMap::new();
    let mut all_paths = Vec::new();
    let mut shard_ids = Vec::new();
    let mut all_detached = true;
    for (idx, record) in &by_index {
        for c in &record.covered_checks {
            covering_shards.entry(c.as_str()).or_default().push(record);
        }
        if let Some(p) = &record.source_path {
            all_paths.push(p.clone());
        }
        shard_ids.push(format!("{idx}/{expected_total}:{}", record.run_id));
        if !record.detached {
            all_detached = false;
        }
    }

    let mut hw_rejected_checks = Vec::new();
    let mut hw_rejection_reasons: BTreeSet<String> = BTreeSet::new();

    for check in due_checks {
        let Some(covering) = covering_shards.get(check.id.as_str()) else {
            continue;
        };
        let mut hw_reasons = Vec::new();
        for shard in covering {
            hw_reasons.extend(check_hardware_conditions(
                check,
                &shard.fingerprint,
                current,
            ));
        }
        if !hw_reasons.is_empty() {
            hw_rejected_checks.push(check.id.clone());
            hw_rejection_reasons.extend(hw_reasons);
            continue;
        }
        if eval.reused.contains_key(&check.id) {
            continue;
        }
        let owner = covering[0];
        let mut verified = verified_from_record(owner);
        verified.detached = all_detached;
        let shard_summary = format!(
            "complete shard set 1/{expected_total}..{expected_total}/{expected_total} [{}]",
            shard_ids.join(", ")
        );
        eval.reused.insert(
            check.id.clone(),
            ReusedObligation {
                run_id: format!(
                    "{group_key} (shards 1/{expected_total}..{expected_total}/{expected_total})"
                ),
                source_paths: all_paths.clone(),
                scope_summary: format!(
                    "full (complete shard set {expected_total}/{expected_total})"
                ),
                shard_summary: Some(shard_summary.clone()),
                verified,
                detail: format!("reused from {shard_summary}"),
                passed_tests: recorded_passed_tests(owner, &check.id),
            },
        );
    }

    if !hw_rejected_checks.is_empty() {
        eval.rejections.push(EvidenceRejection {
            source: format!("shard group '{group_key}'"),
            affected_obligations: hw_rejected_checks,
            reasons: hw_rejection_reasons.into_iter().collect(),
        });
    }
}

fn evaluate_focused_record(
    record: &EvidenceRecord,
    current: &DeliveryFingerprint,
    due_checks: &[&DeliveryCheck],
    eval: &mut EvidenceEvaluation,
) {
    let global_reasons = check_global_record_conditions(record, current);
    if !global_reasons.is_empty() {
        eval.rejections.push(EvidenceRejection {
            source: record_label(record),
            affected_obligations: vec!["all".into()],
            reasons: global_reasons,
        });
        return;
    }

    let covered_checks: BTreeSet<&str> = record.covered_checks.iter().map(String::as_str).collect();
    let covered_tests: BTreeSet<&str> = record.covered_tests.iter().map(String::as_str).collect();
    let mut matched_ids = Vec::new();
    let mut uncovered_ids = Vec::new();
    let mut check_rejected_ids = Vec::new();
    let mut check_rejection_reasons: BTreeSet<String> = BTreeSet::new();
    let mut hw_rejected_checks = Vec::new();
    let mut hw_rejection_reasons: BTreeSet<String> = BTreeSet::new();

    for check in due_checks {
        if let Some(bad_status) = non_passing_recorded_status(record, &check.id) {
            check_rejected_ids.push(check.id.clone());
            check_rejection_reasons.insert(format!(
                "recorded check '{}' has non-passing status '{bad_status}'",
                check.id
            ));
            continue;
        }
        let explicitly_exercised = covered_checks.contains(check.id.as_str())
            || matches!(
                &check.kind,
                CheckKind::XvfbExactTest { test_name, .. } if covered_tests.contains(test_name.as_str())
            );
        if !explicitly_exercised {
            uncovered_ids.push(check.id.clone());
            continue;
        }
        let hw_reasons = check_hardware_conditions(check, &record.fingerprint, current);
        if !hw_reasons.is_empty() {
            hw_rejected_checks.push(check.id.clone());
            hw_rejection_reasons.extend(hw_reasons);
            continue;
        }
        matched_ids.push(check.id.clone());
        if eval.reused.contains_key(&check.id) {
            continue;
        }
        let verified = verified_from_record(record);
        eval.reused.insert(
            check.id.clone(),
            ReusedObligation {
                run_id: record.run_id.clone(),
                source_paths: record.source_path.iter().cloned().collect(),
                scope_summary: format!("focused (exact check {})", check.id),
                shard_summary: None,
                verified,
                detail: format!(
                    "reused exact check {} from focused prior run {} (does not cover remaining \
                     delivery suite)",
                    check.id, record.run_id
                ),
                passed_tests: recorded_passed_tests(record, &check.id),
            },
        );
    }

    let exercised_desc = if !record.covered_checks.is_empty() {
        format!("checks [{}]", record.covered_checks.join(", "))
    } else if !record.covered_tests.is_empty() {
        format!("tests [{}]", record.covered_tests.join(", "))
    } else {
        "no named delivery obligations".into()
    };

    eval.focused_notes.push(format!(
        "prior run {} has focused scope (exercised ONLY {exercised_desc}); accounts only for its \
         own exercised scope and NEVER satisfies the complete delivery suite or uncovered \
         obligations",
        record_label(record)
    ));

    if !check_rejected_ids.is_empty() {
        eval.rejections.push(EvidenceRejection {
            source: record_label(record),
            affected_obligations: check_rejected_ids,
            reasons: check_rejection_reasons.into_iter().collect(),
        });
    }

    if !hw_rejected_checks.is_empty() {
        eval.rejections.push(EvidenceRejection {
            source: record_label(record),
            affected_obligations: hw_rejected_checks,
            reasons: hw_rejection_reasons.into_iter().collect(),
        });
    }

    if !uncovered_ids.is_empty() {
        eval.rejections.push(EvidenceRejection {
            source: record_label(record),
            affected_obligations: uncovered_ids,
            reasons: vec![format!(
                "focused prior pass exercised only {exercised_desc}; cannot satisfy uncovered \
                 delivery obligations"
            )],
        });
    }
}

fn verified_from_record(record: &EvidenceRecord) -> VerifiedConditions {
    VerifiedConditions {
        commit: record.fingerprint.commit.clone(),
        working_tree_clean: !record.fingerprint.working_tree_dirty,
        suite_inputs_hash: record.fingerprint.suite_inputs_hash.clone(),
        assets_manifest_hash: record.fingerprint.assets_manifest_hash.clone(),
        renderer_env: record.fingerprint.renderer_env.clone(),
        job_status: record.job_status,
        exit_code: record.exit_code.unwrap_or(-1),
        detached: record.detached,
    }
}

fn shard_group_key(record: &EvidenceRecord, shard: &ShardInfo) -> String {
    if let Some(group) = &shard.group {
        return group.clone();
    }
    if let Some(path) = &record.source_path
        && let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        return parent.display().to_string();
    }
    format!("shards-of-{}", shard.total)
}

fn candidate_label(cand: &CandidateLoad) -> String {
    match cand {
        CandidateLoad::Loaded(r) => record_label(r),
        CandidateLoad::Missing { path, .. }
        | CandidateLoad::Invalid { path, .. }
        | CandidateLoad::EmptyDirectory { path } => path.display().to_string(),
    }
}

fn record_label(record: &EvidenceRecord) -> String {
    match &record.source_path {
        Some(p) => format!("{} ({})", record.run_id, p.display()),
        None => record.run_id.clone(),
    }
}

fn short_hash(hash: &str) -> &str {
    if hash.is_empty() {
        "<empty>"
    } else {
        &hash[..hash.len().min(12)]
    }
}

fn opt_env(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("<unset>")
}
