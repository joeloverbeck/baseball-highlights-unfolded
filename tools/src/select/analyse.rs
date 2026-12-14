//! Rust AST change analysis for `scripts/check --changed-since` (#214).
//!
//! A test is selected when it is new, when its own item changed, or when it names a
//! changed or removed item in test sources (including imports), directly or transitively
//! through other test items. Plain comments and formatting do not change token streams.
//! Changes that cannot safely map to tests — deleted files, changed or removed trait
//! impl items, glob imports / item macros, changed or removed `mod` declarations, and
//! changed test helpers no test names anywhere in the workspace — are reported as
//! uncertain. Changes outside test sources (non-test/game code, docs, scripts, data)
//! are reported in `other`.
use anyhow::{Context, Result};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::path::Path;
pub use unfolded_dev_tools::source_analysis::Sources;
use unfolded_dev_tools::source_analysis::{
    ItemName, Module, ModuleTree, TargetAnalysis, TestChange, Uncertain,
};

/// A Cargo test target checked by `scripts/check`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Target {
    Lib,
    Test(String),
    TabletopTest(String),
    Example(String),
    Bin(String),
    ToolsLib,
    ToolsTest(String),
}

impl Target {
    /// Cargo arguments to execute tests in this target (before `--`).
    pub fn cargo_args(&self, tools_package: &str) -> Vec<String> {
        let mut args: Vec<String> = vec!["test".into(), "--locked".into()];
        match self {
            Target::Lib => {
                args.extend(["--no-default-features".into(), "--lib".into()]);
            }
            Target::Test(name) => {
                args.extend([
                    "--no-default-features".into(),
                    "--test".into(),
                    name.clone(),
                ]);
            }
            Target::TabletopTest(name) => {
                args.extend(["--test".into(), name.clone()]);
            }
            Target::Example(name) => {
                args.extend([
                    "--no-default-features".into(),
                    "--example".into(),
                    name.clone(),
                ]);
            }
            Target::Bin(name) => {
                args.extend(["--bin".into(), name.clone()]);
            }
            Target::ToolsLib => {
                args.extend(["-p".into(), tools_package.into(), "--lib".into()]);
            }
            Target::ToolsTest(name) => {
                args.extend([
                    "-p".into(),
                    tools_package.into(),
                    "--test".into(),
                    name.clone(),
                ]);
            }
        }
        args
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Lib => f.write_str("lib"),
            Target::Test(name) | Target::TabletopTest(name) => write!(f, "test:{name}"),
            Target::Example(name) => write!(f, "example:{name}"),
            Target::Bin(name) => write!(f, "bin:{name}"),
            Target::ToolsLib => f.write_str("tools:lib"),
            Target::ToolsTest(name) => write!(f, "tools:test:{name}"),
        }
    }
}

/// Root file and scope kind for a single test target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetSpec {
    pub target: Target,
    pub root_file: String,
    /// True for integration test crates (`tests/*.rs`, `tools/tests/*.rs`); false for
    /// library/binary/example crates where tests live inside `#[cfg(test)]` modules.
    pub whole_crate_is_tests: bool,
}

/// Discovered test targets for a repository workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceLayout {
    pub root_package: String,
    pub tools_package: String,
    pub targets: Vec<TargetSpec>,
}

impl WorkspaceLayout {
    /// Discovers Cargo test targets in `root`: library, integration `tests/*.rs`,
    /// testable `[[example]]` targets, binary `src/main.rs`, and (when present)
    /// the `tools/` workspace member's library and `tools/tests/*.rs`.
    pub fn discover(root: &Path) -> Result<Self> {
        let root_manifest = std::fs::read_to_string(root.join("Cargo.toml"))
            .with_context(|| format!("reading {}", root.join("Cargo.toml").display()))?;
        let root_package = parse_package_name(&root_manifest)
            .context("finding [package] name in root Cargo.toml")?;
        let mut targets = Vec::new();

        if root.join("src/lib.rs").is_file() {
            targets.push(TargetSpec {
                target: Target::Lib,
                root_file: "src/lib.rs".into(),
                whole_crate_is_tests: false,
            });
        }
        for (stem, rel) in discover_integration_tests(root, "tests")? {
            let needs_tabletop = std::fs::read_to_string(root.join(&rel))
                .is_ok_and(|src| src.contains("feature = \"tabletop\""));
            let target = if needs_tabletop {
                Target::TabletopTest(stem)
            } else {
                Target::Test(stem)
            };
            targets.push(TargetSpec {
                target,
                root_file: rel,
                whole_crate_is_tests: true,
            });
        }
        for (name, rel) in parse_testable_examples(&root_manifest, root) {
            targets.push(TargetSpec {
                target: Target::Example(name),
                root_file: rel,
                whole_crate_is_tests: false,
            });
        }
        if root.join("src/main.rs").is_file() {
            targets.push(TargetSpec {
                target: Target::Bin(root_package.clone()),
                root_file: "src/main.rs".into(),
                whole_crate_is_tests: false,
            });
        }

        let mut tools_package = String::new();
        let tools_manifest_path = root.join("tools/Cargo.toml");
        if tools_manifest_path.is_file() {
            let tools_manifest = std::fs::read_to_string(&tools_manifest_path)
                .with_context(|| format!("reading {}", tools_manifest_path.display()))?;
            tools_package = parse_package_name(&tools_manifest)
                .context("finding [package] name in tools/Cargo.toml")?;
            if root.join("tools/src/lib.rs").is_file() {
                targets.push(TargetSpec {
                    target: Target::ToolsLib,
                    root_file: "tools/src/lib.rs".into(),
                    whole_crate_is_tests: false,
                });
            }
            for (stem, rel) in discover_integration_tests(root, "tools/tests")? {
                targets.push(TargetSpec {
                    target: Target::ToolsTest(stem),
                    root_file: rel,
                    whole_crate_is_tests: true,
                });
            }
        }

        Ok(Self {
            root_package,
            tools_package,
            targets,
        })
    }
}

fn parse_package_name(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if in_package && let Some(value) = parse_toml_string_field(line, "name") {
            return Some(value);
        }
    }
    None
}

fn parse_testable_examples(manifest: &str, root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut in_example = false;
    let mut name: Option<String> = None;
    let mut path: Option<String> = None;
    let mut test = false;

    let flush = |out: &mut Vec<(String, String)>,
                 name: &mut Option<String>,
                 path: &mut Option<String>,
                 test: &mut bool| {
        if *test && let Some(example_name) = name.take() {
            let resolved = path.take().unwrap_or_else(|| {
                let nested = format!("examples/{example_name}/main.rs");
                if root.join(&nested).is_file() {
                    nested
                } else {
                    format!("examples/{example_name}.rs")
                }
            });
            if root.join(&resolved).is_file() {
                out.push((example_name, resolved));
            }
        } else {
            *name = None;
            *path = None;
        }
        *test = false;
    };

    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            if in_example {
                flush(&mut out, &mut name, &mut path, &mut test);
            }
            in_example = line == "[[example]]";
            continue;
        }
        if !in_example {
            continue;
        }
        if let Some(v) = parse_toml_string_field(line, "name") {
            name = Some(v);
        } else if let Some(v) = parse_toml_string_field(line, "path") {
            path = Some(v);
        } else if let Some((k, v)) = line.split_once('=')
            && k.trim() == "test"
            && v.trim() == "true"
        {
            test = true;
        }
    }
    if in_example {
        flush(&mut out, &mut name, &mut path, &mut test);
    }
    out.sort();
    out
}

fn parse_toml_string_field(line: &str, key: &str) -> Option<String> {
    let (k, v) = line.split_once('=')?;
    if k.trim() != key {
        return None;
    }
    let v = v.trim();
    v.strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .map(String::from)
}

fn discover_integration_tests(root: &Path, dir_rel: &str) -> Result<Vec<(String, String)>> {
    let dir = root.join(dir_rel);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file()
            && path.extension().and_then(|e| e.to_str()) == Some("rs")
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            found.push((stem.to_string(), format!("{dir_rel}/{stem}.rs")));
        } else if path.is_dir()
            && path.join("main.rs").is_file()
            && let Some(stem) = path.file_name().and_then(|s| s.to_str())
        {
            found.push((stem.to_string(), format!("{dir_rel}/{stem}/main.rs")));
        }
    }
    found.sort();
    Ok(found)
}

/// A discovered test function in the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestEntry {
    pub target: Target,
    pub name: String,
    pub ignored: bool,
}

/// A selected test and the reason it was chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedTest {
    pub target: Target,
    pub name: String,
    pub reason: String,
}

/// Analysis or selector-matching outcome before execution.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectionReport {
    /// Runnable tests selected for execution, ordered deterministically by target and name.
    pub run: Vec<SelectedTest>,
    /// Changed `#[ignore]` tests not executed by ordinary CPU-only `scripts/check`.
    pub ignored: Vec<SelectedTest>,
    /// Changes that cannot be mapped reliably to individual tests.
    pub uncertain: Vec<String>,
    /// Changed paths outside test sources (non-test/game code, docs, scripts, data).
    pub other: Vec<String>,
}

/// Discovers every `#[test]` function across the workspace targets.
pub fn discover_tests(sources: &dyn Sources, layout: &WorkspaceLayout) -> Result<Vec<TestEntry>> {
    let mut entries = Vec::new();
    let mut tree = ModuleTree::new(sources);
    let empty = BTreeSet::new();
    for spec in &layout.targets {
        if sources.current(&spec.root_file)?.is_none() {
            continue;
        }
        let roots = target_roots(&mut tree, spec)?;
        let analysis = tree.analyse_target(&roots, &empty)?;
        for test in analysis.tests {
            entries.push(TestEntry {
                target: spec.target.clone(),
                name: test.qualified_name(),
                ignored: test.ignored,
            });
        }
    }
    entries.sort_by(|a, b| a.target.cmp(&b.target).then_with(|| a.name.cmp(&b.name)));
    Ok(entries)
}

/// Analyses changed repository-relative paths against the base revision and returns the
/// affected tests, ignored tests, uncertain changes, and non-test paths.
pub fn analyse(
    sources: &dyn Sources,
    layout: &WorkspaceLayout,
    changed: &[String],
) -> Result<SelectionReport> {
    let changed_set: BTreeSet<&str> = changed.iter().map(String::as_str).collect();
    let mut report = SelectionReport::default();
    let mut test_files = BTreeSet::new();
    let mut mixed_files: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
    let mut uncertain_set = BTreeSet::new();
    let mut changed_helpers: BTreeMap<HelperKey, String> = BTreeMap::new();
    let mut globally_used_helpers: HashSet<HelperKey> = HashSet::new();
    let mut scanner_tests = Vec::new();
    let mut tree = ModuleTree::new(sources);

    for spec in &layout.targets {
        if sources.current(&spec.root_file)?.is_none() {
            continue;
        }
        let roots = target_roots(&mut tree, spec)?;
        let analysis = tree.analyse_target(&roots, &changed_set)?;

        test_files.extend(analysis.test_files.iter().cloned());
        for (file, mods) in &analysis.mixed_files {
            mixed_files
                .entry(file.clone())
                .or_default()
                .extend(mods.iter().cloned());
        }

        // A library parses its production modules too, so only whole-crate test targets
        // (`tests/`, `tools/tests/`) count as scanners.
        if spec.whole_crate_is_tests
            && analysis.test_files.iter().any(|path| {
                tree.parsed_file(path)
                    .is_some_and(|file| names_ls_files(file.to_token_stream()))
            })
        {
            for test in &analysis.tests {
                if !test.ignored {
                    scanner_tests.push(SelectedTest {
                        target: spec.target.clone(),
                        name: test.qualified_name(),
                        reason: spec.root_file.clone(),
                    });
                }
            }
        }

        select_target(
            &spec.target,
            &analysis,
            &mut report,
            &mut uncertain_set,
            &mut changed_helpers,
            &mut globally_used_helpers,
        );
    }

    // Any changed non-test helper not referenced by ANY test across the entire workspace
    // is reported once as uncertain.
    for (key, description) in &changed_helpers {
        if !globally_used_helpers.contains(key) {
            uncertain_set.insert(format!(
                "changed {description}: no test's code names it, so the tests it affects, if any, \
                 are not listed"
            ));
        }
    }

    // Check mixed files (containing both non-test/game code and inline `#[cfg(test)]` modules).
    let mixed_file_names: BTreeSet<String> = mixed_files.keys().cloned().collect();
    for (file, mut mods) in mixed_files {
        mods.sort();
        mods.dedup();
        if changed_set.contains(file.as_str()) && tree.outside_changed(&file, &mods)? {
            report.other.push(file);
        }
    }

    for &path in &changed_set {
        if !sources.present(path)? {
            uncertain_set.insert(format!(
                "{path} was deleted; it is not compared, so tests that reached what it held are \
                 not listed"
            ));
        }
        if !test_files.contains(path) && !mixed_file_names.contains(path) {
            report.other.push(path.to_string());
        }
    }

    select_tracked_file_scanners(scanner_tests, &changed_set, &mut report);

    report
        .run
        .sort_by(|a, b| a.target.cmp(&b.target).then_with(|| a.name.cmp(&b.name)));
    report
        .ignored
        .sort_by(|a, b| a.target.cmp(&b.target).then_with(|| a.name.cmp(&b.name)));
    report.uncertain = uncertain_set.into_iter().collect();
    report.other.sort();
    report.other.dedup();
    Ok(report)
}

fn target_roots(tree: &mut ModuleTree<'_>, spec: &TargetSpec) -> Result<Vec<Module>> {
    let root = Module::root(&spec.root_file);
    if spec.whole_crate_is_tests {
        return Ok(vec![root]);
    }
    let mut roots = Vec::new();
    find_cfg_test_roots(tree, &root, &mut roots)?;
    Ok(roots)
}

/// Walks a library/binary crate to locate every `#[cfg(test)]` module (inline or file).
fn find_cfg_test_roots(
    tree: &mut ModuleTree<'_>,
    at: &Module,
    roots: &mut Vec<Module>,
) -> Result<()> {
    for declared in tree.children(at)? {
        let Some(child) = declared.module else {
            continue;
        };
        if declared.cfg_test {
            roots.push(child);
        } else {
            find_cfg_test_roots(tree, &child, roots)?;
        }
    }
    Ok(())
}

/// Whether the tokens hold the string literal `"ls-files"`: a test target that runs
/// `git ls-files`, such as `tests/named_paths.rs`, checks every tracked file. Comments
/// and longer strings that mention it are not calls.
fn names_ls_files(tokens: proc_macro2::TokenStream) -> bool {
    tokens.into_iter().any(|tree| match tree {
        proc_macro2::TokenTree::Literal(literal) => literal.to_string() == "\"ls-files\"",
        proc_macro2::TokenTree::Group(group) => names_ls_files(group.stream()),
        _ => false,
    })
}

/// Any change can break a test that checks every tracked file (a deleted or moved file,
/// a new line naming a missing path), so any change selects every runnable test of such
/// a target (#327). Each scanner test arrives with its target's root file as `reason`.
fn select_tracked_file_scanners(
    scanner_tests: Vec<SelectedTest>,
    changed: &BTreeSet<&str>,
    report: &mut SelectionReport,
) {
    let Some(trigger) = changed.first() else {
        return;
    };
    for mut test in scanner_tests {
        let selected = report
            .run
            .iter()
            .any(|s| s.target == test.target && s.name == test.name);
        if !selected {
            test.reason = format!(
                "{} runs `git ls-files`, so it checks every tracked file, and {trigger} changed",
                test.reason
            );
            report.run.push(test);
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct HelperKey {
    file: String,
    item: ItemName,
}

pub(crate) fn describe_item(item: &ItemName) -> String {
    match item {
        ItemName::Import(name) => format!("import `{name}`"),
        ItemName::Impl { owner, name } => format!("`{name}` in `{owner}`"),
        ItemName::Module(name) => format!("`{name}`"),
    }
}

fn describe_in_file(item: &ItemName, file: &str) -> String {
    format!("{} ({file})", describe_item(item))
}

fn select_target(
    target: &Target,
    analysis: &TargetAnalysis,
    report: &mut SelectionReport,
    uncertain: &mut BTreeSet<String>,
    changed_helpers: &mut BTreeMap<HelperKey, String>,
    globally_used_helpers: &mut HashSet<HelperKey>,
) {
    for case in &analysis.uncertain {
        uncertain.insert(match case {
            Uncertain::OutsideNamedItems { file, module } => {
                let display = if module.is_empty() {
                    "crate root".to_string()
                } else {
                    module.join("::")
                };
                format!(
                    "{file}: module `{display}` changed outside its named items (an item-level \
                     macro call, a glob import or similar); affected tests may not be listed"
                )
            }
            Uncertain::ModuleDeclarationChanged { file, name } => format!(
                "{file}: the declaration of module `{name}` changed (such as its `#[path]` \
                 or `cfg`); affected tests may not be listed"
            ),
            Uncertain::ModuleDeclarationRemoved { file, name } => format!(
                "{file}: the declaration of module `{name}` was removed; tests that reached \
                 its items under other names may not be listed"
            ),
        });
    }

    for test in &analysis.tests {
        for &idx in &test.reached_helpers {
            let helper = &analysis.changed_helpers[idx];
            globally_used_helpers.insert(HelperKey {
                file: helper.file.clone(),
                item: helper.item.clone(),
            });
        }
        let reason = match test.change {
            Some(TestChange::New) => "new test".to_string(),
            Some(TestChange::Body) => "body changed".to_string(),
            None if test.reached_helpers.is_empty() && test.reached_removed.is_empty() => continue,
            None => {
                let mut items: Vec<String> = test
                    .reached_helpers
                    .iter()
                    .map(|&idx| {
                        let helper = &analysis.changed_helpers[idx];
                        describe_in_file(&helper.item, &helper.file)
                    })
                    .collect();
                items.extend(test.reached_removed.iter().map(|&idx| {
                    let removed = &analysis.removed_items[idx];
                    format!("removed {}", describe_in_file(&removed.item, &removed.file))
                }));
                let more = items.len().saturating_sub(3);
                items.truncate(3);
                let mut text = format!("reaches {}", items.join(", "));
                if more > 0 {
                    text.push_str(&format!(" and {more} more"));
                }
                text
            }
        };
        let selected = SelectedTest {
            target: target.clone(),
            name: test.qualified_name(),
            reason,
        };
        if test.ignored {
            report.ignored.push(selected);
        } else {
            report.run.push(selected);
        }
    }

    for helper in &analysis.changed_helpers {
        let described = describe_in_file(&helper.item, &helper.file);
        if helper.trait_impl {
            uncertain.insert(format!(
                "changed {described}: the compiler can call a trait's item where no code names it, \
                 so tests that reach it only that way may not be listed"
            ));
        } else {
            changed_helpers
                .entry(HelperKey {
                    file: helper.file.clone(),
                    item: helper.item.clone(),
                })
                .or_insert(described);
        }
    }
    for removed in &analysis.removed_items {
        if removed.trait_impl {
            uncertain.insert(format!(
                "removed {}: the compiler could call a trait's item where no code names it, so \
                 tests that reached it only that way may not be listed",
                describe_in_file(&removed.item, &removed.file)
            ));
        }
    }
}
