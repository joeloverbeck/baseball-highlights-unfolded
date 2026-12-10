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
use super::ast::{
    CollectedItems, ModuleAt, Owner, Symbol, collect_items, describe_symbol, inline_items,
    is_cfg_test,
};
use anyhow::{Context, Result, bail};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::path::Path;
use unfolded_dev_tools::helper_reachability::{
    Item, ItemId as At, Reached, ReferenceIndex, Removed as RemovedItem,
};

/// Reads the current working tree and a base revision for comparison.
pub trait Sources {
    /// Current file text, or `None` when absent.
    fn current(&self, path: &str) -> Result<Option<String>>;
    /// Base revision file text, or `None` when absent there.
    fn base(&self, path: &str) -> Result<Option<String>>;
    /// Whether a file or symlink exists at `path` now (without reading binary contents).
    fn present(&self, path: &str) -> Result<bool>;
    /// Whether `path` differs from the base revision (without requiring UTF-8).
    fn differs(&self, path: &str) -> Result<bool>;
}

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
    for spec in &layout.targets {
        if sources.current(&spec.root_file)?.is_none() {
            continue;
        }
        let mut walk = Walk::new(sources);
        walk.collect_target(spec)?;
        for unit in &walk.units {
            for s in &unit.items.symbols {
                if !(s.test && s.owner.is_none()) {
                    continue;
                }
                let name = qualified_name(&unit.at.module, &s.name);
                entries.push(TestEntry {
                    target: spec.target.clone(),
                    name,
                    ignored: s.ignored,
                });
            }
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

    for spec in &layout.targets {
        if sources.current(&spec.root_file)?.is_none() {
            continue;
        }
        let mut walk = Walk::new(sources);
        walk.collect_target(spec)?;

        for unit in &walk.units {
            if unit.at.inline.is_empty() {
                test_files.insert(unit.at.file.clone());
            }
        }
        for (file, mods) in &walk.scoped_inline {
            mixed_files
                .entry(file.clone())
                .or_default()
                .extend(mods.iter().cloned());
        }

        // A library parses its production modules too, so only whole-crate test targets
        // (`tests/`, `tools/tests/`) count as scanners.
        if spec.whole_crate_is_tests
            && walk
                .parsed
                .values()
                .any(|file| names_ls_files(file.to_token_stream()))
        {
            for unit in &walk.units {
                for s in &unit.items.symbols {
                    if s.test && s.owner.is_none() && !s.ignored {
                        scanner_tests.push(SelectedTest {
                            target: spec.target.clone(),
                            name: qualified_name(&unit.at.module, &s.name),
                            reason: spec.root_file.clone(),
                        });
                    }
                }
            }
        }

        let graph = Graph::new(&walk.units, &changed_set, sources, &mut uncertain_set)?;
        graph.select(
            &spec.target,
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
        if changed_set.contains(file.as_str())
            && outside_text(sources.current(&file)?, &mods)?
                != outside_text(sources.base(&file)?, &mods)?
        {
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

fn qualified_name(module: &[String], name: &str) -> String {
    if module.is_empty() {
        name.to_string()
    } else {
        format!("{}::{name}", module.join("::"))
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct HelperKey {
    file: String,
    owner: Option<Owner>,
    name: String,
}

fn module_display(at: &ModuleAt) -> String {
    if at.module.is_empty() {
        "crate root".to_string()
    } else {
        at.module.join("::")
    }
}

struct Unit {
    at: ModuleAt,
    items: CollectedItems,
}

struct Walk<'a> {
    sources: &'a dyn Sources,
    parsed: HashMap<String, syn::File>,
    units: Vec<Unit>,
    scoped_inline: BTreeMap<String, Vec<Vec<String>>>,
}

impl<'a> Walk<'a> {
    fn new(sources: &'a dyn Sources) -> Self {
        Walk {
            sources,
            parsed: HashMap::new(),
            units: Vec::new(),
            scoped_inline: BTreeMap::new(),
        }
    }

    fn collect_target(&mut self, spec: &TargetSpec) -> Result<()> {
        let root = ModuleAt::root(&spec.root_file);
        if spec.whole_crate_is_tests {
            self.unit(&root)
        } else {
            self.find_cfg_test_roots(&root)
        }
    }

    fn items(&mut self, at: &ModuleAt) -> Result<Vec<syn::Item>> {
        if !self.parsed.contains_key(&at.file) {
            let Some(text) = self.sources.current(&at.file)? else {
                bail!("{} is declared as a module but does not exist", at.file);
            };
            let file = syn::parse_file(&text).with_context(|| format!("parsing {}", at.file))?;
            self.parsed.insert(at.file.clone(), file);
        }
        inline_items(&self.parsed[&at.file].items, &at.inline)
            .with_context(|| format!("{} has no inline module {}", at.file, at.inline.join("::")))
    }

    /// Walks a library/binary crate to locate every `#[cfg(test)]` module (inline or file)
    /// and collects its entire subtree into `self.units`.
    fn find_cfg_test_roots(&mut self, at: &ModuleAt) -> Result<()> {
        let items = self.items(at)?;
        for item in &items {
            let syn::Item::Mod(declared) = item else {
                continue;
            };
            let Some(child) = at.resolve_child(self.sources, declared)? else {
                continue;
            };
            if is_cfg_test(&declared.attrs) {
                if !child.inline.is_empty() {
                    self.scoped_inline
                        .entry(child.file.clone())
                        .or_default()
                        .push(child.inline.clone());
                }
                self.unit(&child)?;
            } else {
                self.find_cfg_test_roots(&child)?;
            }
        }
        Ok(())
    }

    fn unit(&mut self, at: &ModuleAt) -> Result<()> {
        let items = self.items(at)?;
        self.units.push(Unit {
            at: at.clone(),
            items: collect_items(&items),
        });
        for item in &items {
            let syn::Item::Mod(declared) = item else {
                continue;
            };
            let Some(child) = at.resolve_child(self.sources, declared)? else {
                bail!(
                    "cannot find the file of module `{}` declared in {}",
                    declared.ident,
                    at.file
                );
            };
            self.unit(&child)?;
        }
        Ok(())
    }
}

fn outside_text(text: Option<String>, mods: &[Vec<String>]) -> Result<String> {
    let Some(text) = text else {
        return Ok(String::new());
    };
    let mut file = syn::parse_file(&text)?;
    for path in mods {
        remove_inline(&mut file.items, path);
    }
    Ok(file.to_token_stream().to_string())
}

fn remove_inline(items: &mut Vec<syn::Item>, path: &[String]) {
    let Some((first, others)) = path.split_first() else {
        return;
    };
    if others.is_empty() {
        items.retain(
            |item| !matches!(item, syn::Item::Mod(m) if m.ident == first && m.content.is_some()),
        );
        return;
    }
    for item in items {
        if let syn::Item::Mod(m) = item
            && m.ident == first
            && let Some((_, inner)) = &mut m.content
        {
            remove_inline(inner, others);
        }
    }
}

#[derive(Clone, Copy)]
enum Change {
    New,
    Body,
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Change::New => "new test",
            Change::Body => "body changed",
        })
    }
}

struct Removed {
    module: Vec<String>,
    name: String,
    public: bool,
    traited: bool,
    description: String,
}

struct Graph<'u> {
    units: &'u [Unit],
    changed: HashMap<At, Change>,
    removed: Vec<Removed>,
    references: ReferenceIndex<'u>,
}

impl<'u> Graph<'u> {
    fn new(
        units: &'u [Unit],
        changed_paths: &BTreeSet<&str>,
        sources: &dyn Sources,
        uncertain: &mut BTreeSet<String>,
    ) -> Result<Self> {
        let mut changed = HashMap::new();
        let mut removed = Vec::new();
        let mut bases: HashMap<&str, Option<syn::File>> = HashMap::new();
        for (u, unit) in units.iter().enumerate() {
            if !changed_paths.contains(unit.at.file.as_str()) {
                continue;
            }
            if !bases.contains_key(unit.at.file.as_str()) {
                let parsed = match sources.base(&unit.at.file)? {
                    Some(text) => syn::parse_file(&text).ok(),
                    None => None,
                };
                bases.insert(&unit.at.file, parsed);
            }
            let base_items = bases[unit.at.file.as_str()]
                .as_ref()
                .and_then(|f| inline_items(&f.items, &unit.at.inline))
                .unwrap_or_default();
            let base = collect_items(&base_items);
            let base_symbols: HashMap<(&Option<Owner>, &str), &Symbol> = base
                .symbols
                .iter()
                .map(|s| ((&s.owner, s.name.as_str()), s))
                .collect();
            let mut current = HashSet::new();
            for (i, s) in unit.items.symbols.iter().enumerate() {
                current.insert((&s.owner, s.name.as_str()));
                match base_symbols.get(&(&s.owner, s.name.as_str())) {
                    None => {
                        changed.insert((u, i), Change::New);
                    }
                    Some(b) if b.tokens != s.tokens => {
                        changed.insert((u, i), Change::Body);
                    }
                    Some(_) => {}
                }
            }
            for s in &base.symbols {
                if !current.contains(&(&s.owner, s.name.as_str())) {
                    removed.push(Removed {
                        module: unit.at.module.clone(),
                        name: s.name.clone(),
                        public: s.public,
                        traited: s.traited,
                        description: format!("removed {} ({})", describe_symbol(s), unit.at.file),
                    });
                }
            }
            if base.rest != unit.items.rest {
                uncertain.insert(format!(
                    "{}: module `{}` changed outside its named items (an item-level macro call, \
                     a glob import or similar); affected tests may not be listed",
                    unit.at.file,
                    module_display(&unit.at)
                ));
            }
            for (name, declaration) in &unit.items.declarations {
                if base
                    .declarations
                    .get(name)
                    .is_some_and(|before| before != declaration)
                {
                    uncertain.insert(format!(
                        "{}: the declaration of module `{name}` changed (such as its `#[path]` \
                         or `cfg`); affected tests may not be listed",
                        unit.at.file
                    ));
                }
            }
            for name in base.declarations.keys() {
                if !unit.items.declarations.contains_key(name) {
                    uncertain.insert(format!(
                        "{}: the declaration of module `{name}` was removed; tests that reached \
                         its items under other names may not be listed",
                        unit.at.file
                    ));
                }
            }
        }
        let references = ReferenceIndex::new(units.iter().enumerate().flat_map(|(u, unit)| {
            unit.items
                .symbols
                .iter()
                .enumerate()
                .map(move |(i, symbol)| ((u, i), symbol.name.as_str()))
        }));
        Ok(Graph {
            units,
            changed,
            removed,
            references,
        })
    }

    fn symbol(&self, at: At) -> &Symbol {
        &self.units[at.0].items.symbols[at.1]
    }

    fn helper_key(&self, at: At) -> HelperKey {
        let s = self.symbol(at);
        HelperKey {
            file: self.units[at.0].at.file.clone(),
            owner: s.owner.clone(),
            name: s.name.clone(),
        }
    }

    fn reached(&self, start: At) -> Reached {
        let item = |at: At| {
            let symbol = self.symbol(at);
            Item {
                module: &self.units[at.0].at.module,
                names: &symbol.names,
                public: symbol.public,
                changed_helper: self.changed.contains_key(&at) && !symbol.test,
            }
        };
        let removed = self.removed.iter().map(|removed| RemovedItem {
            name: &removed.name,
            module: &removed.module,
            public: removed.public,
        });
        self.references.reached(start, item, removed)
    }

    fn describe(&self, at: At) -> String {
        format!(
            "{} ({})",
            describe_symbol(self.symbol(at)),
            self.units[at.0].at.file
        )
    }

    fn select(
        &self,
        target: &Target,
        report: &mut SelectionReport,
        uncertain: &mut BTreeSet<String>,
        changed_helpers: &mut BTreeMap<HelperKey, String>,
        globally_used_helpers: &mut HashSet<HelperKey>,
    ) {
        for (u, unit) in self.units.iter().enumerate() {
            for (i, s) in unit.items.symbols.iter().enumerate() {
                if !(s.test && s.owner.is_none()) {
                    continue;
                }
                let name = qualified_name(&unit.at.module, &s.name);
                let Reached {
                    changed_helpers: reached,
                    removed_items: gone,
                } = self.reached((u, i));
                for &h in &reached {
                    globally_used_helpers.insert(self.helper_key(h));
                }
                let reason = match self.changed.get(&(u, i)) {
                    Some(own) => own.to_string(),
                    None if reached.is_empty() && gone.is_empty() => continue,
                    None => {
                        let mut items: Vec<String> =
                            reached.iter().map(|&h| self.describe(h)).collect();
                        items.extend(gone.iter().map(|&r| self.removed[r].description.clone()));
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
                    name,
                    reason,
                };
                if s.ignored {
                    report.ignored.push(selected);
                } else {
                    report.run.push(selected);
                }
            }
        }

        let mut changed: Vec<At> = self.changed.keys().copied().collect();
        changed.sort();
        for at in changed {
            let s = self.symbol(at);
            if s.test {
                continue;
            }
            if s.traited {
                uncertain.insert(format!(
                    "changed {}: the compiler can call a trait's item where no code names it, so \
                     tests that reach it only that way may not be listed",
                    self.describe(at)
                ));
            } else {
                changed_helpers
                    .entry(self.helper_key(at))
                    .or_insert_with(|| self.describe(at));
            }
        }
        for removed in &self.removed {
            if removed.traited {
                uncertain.insert(format!(
                    "{}: the compiler could call a trait's item where no code names it, so tests \
                     that reached it only that way may not be listed",
                    removed.description
                ));
            }
        }
    }
}
