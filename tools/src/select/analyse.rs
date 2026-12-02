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
use anyhow::{Context, Result, bail};
use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};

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
            Target::Test(name) => write!(f, "test:{name}"),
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
            targets.push(TargetSpec {
                target: Target::Test(stem),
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

#[derive(Clone)]
struct ModuleAt {
    file: String,
    mod_rs: bool,
    inline: Vec<String>,
    module: Vec<String>,
}

impl ModuleAt {
    fn root(file: &str) -> Self {
        ModuleAt {
            file: file.to_string(),
            mod_rs: true,
            inline: Vec::new(),
            module: Vec::new(),
        }
    }

    fn inline_child(&self, name: &str) -> Self {
        let mut child = self.clone();
        child.inline.push(name.to_string());
        child.module.push(name.to_string());
        child
    }

    fn file_child(&self, name: &str, file: String, mod_rs: bool) -> Self {
        let mut module = self.module.clone();
        module.push(name.to_string());
        ModuleAt {
            file,
            mod_rs,
            inline: Vec::new(),
            module,
        }
    }

    fn display(&self) -> String {
        if self.module.is_empty() {
            "crate root".to_string()
        } else {
            self.module.join("::")
        }
    }
}

struct Unit {
    at: ModuleAt,
    items: Items,
}

#[derive(Default)]
struct Items {
    symbols: Vec<Symbol>,
    rest: String,
    declarations: BTreeMap<String, String>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Owner {
    Impl(String),
    Use,
}

struct Symbol {
    name: String,
    owner: Option<Owner>,
    tokens: String,
    public: bool,
    traited: bool,
    test: bool,
    ignored: bool,
    names: HashSet<String>,
}

impl Symbol {
    fn new(name: String, tokens: &TokenStream, public: bool, attrs: &[syn::Attribute]) -> Self {
        let mut names = HashSet::new();
        identifiers(tokens.clone(), &mut names);
        Symbol {
            name,
            owner: None,
            tokens: tokens.to_string(),
            public,
            traited: false,
            test: has_attribute(attrs, "test"),
            ignored: has_attribute(attrs, "ignore"),
            names,
        }
    }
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
            let Some(child) = self.child(at, declared)? else {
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

    fn child(&mut self, at: &ModuleAt, declared: &syn::ItemMod) -> Result<Option<ModuleAt>> {
        let name = declared.ident.to_string();
        if declared.content.is_some() {
            return Ok(Some(at.inline_child(&name)));
        }
        let parent = Path::new(&at.file).parent().unwrap_or(Path::new(""));
        let mut directory = if at.mod_rs {
            parent.to_path_buf()
        } else {
            parent.join(Path::new(&at.file).file_stem().unwrap_or_default())
        };
        for m in &at.inline {
            directory = directory.join(m);
        }
        if let Some(path) = path_attribute(&declared.attrs) {
            let base = if at.inline.is_empty() {
                parent.to_path_buf()
            } else {
                directory
            };
            let resolved = normalize(&base.join(path));
            if self.sources.current(&resolved)?.is_some() {
                return Ok(Some(at.file_child(&name, resolved, true)));
            }
            return Ok(None);
        }
        let flat = slash(&directory.join(format!("{name}.rs")));
        if self.sources.current(&flat)?.is_some() {
            return Ok(Some(at.file_child(&name, flat, false)));
        }
        let nested = slash(&directory.join(&name).join("mod.rs"));
        if self.sources.current(&nested)?.is_some() {
            return Ok(Some(at.file_child(&name, nested, true)));
        }
        Ok(None)
    }

    fn unit(&mut self, at: &ModuleAt) -> Result<()> {
        let items = self.items(at)?;
        self.units.push(Unit {
            at: at.clone(),
            items: collect(&items),
        });
        for item in &items {
            let syn::Item::Mod(declared) = item else {
                continue;
            };
            let Some(child) = self.child(at, declared)? else {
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

fn normalize(path: &Path) -> String {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    slash(&out)
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn inline_items(items: &[syn::Item], inline: &[String]) -> Option<Vec<syn::Item>> {
    let Some((first, others)) = inline.split_first() else {
        return Some(items.to_vec());
    };
    items.iter().find_map(|item| match item {
        syn::Item::Mod(m) if m.ident == first => m
            .content
            .as_ref()
            .and_then(|(_, inner)| inline_items(inner, others)),
        _ => None,
    })
}

fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("cfg")
            && matches!(&a.meta, syn::Meta::List(list) if list.tokens.to_string() == "test")
    })
}

fn path_attribute(attrs: &[syn::Attribute]) -> Option<String> {
    attrs.iter().find_map(|a| match &a.meta {
        syn::Meta::NameValue(nv) if nv.path.is_ident("path") => match &nv.value {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) => Some(s.value()),
            _ => None,
        },
        _ => None,
    })
}

fn has_attribute(attrs: &[syn::Attribute], name: &str) -> bool {
    attrs.iter().any(|a| a.path().is_ident(name))
}

fn attributes_text(attrs: &[syn::Attribute]) -> String {
    attrs
        .iter()
        .map(|a| a.to_token_stream().to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

fn collect(items: &[syn::Item]) -> Items {
    let mut out = Items::default();
    let public = |v: &syn::Visibility| !matches!(v, syn::Visibility::Inherited);
    for item in items {
        let tokens = item.to_token_stream();
        let named: Option<(&syn::Ident, bool, &[syn::Attribute])> = match item {
            syn::Item::Fn(f) => Some((&f.sig.ident, public(&f.vis), &f.attrs)),
            syn::Item::Const(c) => Some((&c.ident, public(&c.vis), &[])),
            syn::Item::Static(s) => Some((&s.ident, public(&s.vis), &[])),
            syn::Item::Struct(s) => Some((&s.ident, public(&s.vis), &[])),
            syn::Item::Enum(e) => Some((&e.ident, public(&e.vis), &[])),
            syn::Item::Union(u) => Some((&u.ident, public(&u.vis), &[])),
            syn::Item::Type(t) => Some((&t.ident, public(&t.vis), &[])),
            syn::Item::Trait(t) => Some((&t.ident, public(&t.vis), &[])),
            syn::Item::Macro(syn::ItemMacro {
                ident: Some(ident), ..
            }) => Some((ident, true, &[])),
            _ => None,
        };
        if let Some((ident, public, attrs)) = named {
            out.symbols
                .push(Symbol::new(ident.to_string(), &tokens, public, attrs));
            continue;
        }
        match item {
            syn::Item::Impl(i) => {
                let mut header = i.clone();
                header.items.clear();
                let header = header.to_token_stream().to_string();
                let owner = match &i.trait_ {
                    Some((_, path, _)) => format!(
                        "impl {} for {}",
                        path.to_token_stream(),
                        i.self_ty.to_token_stream()
                    ),
                    None => format!("impl {}", i.self_ty.to_token_stream()),
                };
                let traited = i.trait_.is_some();
                for inner in &i.items {
                    let (ident, vis) = match inner {
                        syn::ImplItem::Fn(f) => (&f.sig.ident, &f.vis),
                        syn::ImplItem::Const(c) => (&c.ident, &c.vis),
                        syn::ImplItem::Type(t) => (&t.ident, &t.vis),
                        _ => {
                            out.rest.push_str(&inner.to_token_stream().to_string());
                            continue;
                        }
                    };
                    let mut s = Symbol::new(
                        ident.to_string(),
                        &inner.to_token_stream(),
                        traited || public(vis),
                        &[],
                    );
                    s.tokens = format!("{header} {}", s.tokens);
                    s.owner = Some(Owner::Impl(owner.clone()));
                    s.traited = traited;
                    out.symbols.push(s);
                }
            }
            syn::Item::Use(u) => {
                let mut leaves = Vec::new();
                let mut globs = Vec::new();
                let leading = if u.leading_colon.is_some() { "::" } else { "" };
                use_leaves(&u.tree, leading.to_string(), &mut leaves, &mut globs);
                let prefix = format!(
                    "{} {} use",
                    attributes_text(&u.attrs),
                    u.vis.to_token_stream()
                );
                for (name, path) in leaves {
                    let text: TokenStream = path.parse().unwrap_or_default();
                    let mut s = Symbol::new(name, &text, public(&u.vis), &[]);
                    s.tokens = format!("{prefix} {path}");
                    s.owner = Some(Owner::Use);
                    out.symbols.push(s);
                }
                for glob in globs {
                    out.rest.push_str(&format!("{prefix} {glob};"));
                }
            }
            syn::Item::Mod(m) => {
                let declaration = format!(
                    "{} {} mod {}",
                    attributes_text(&m.attrs),
                    m.vis.to_token_stream(),
                    m.ident
                );
                out.declarations.insert(m.ident.to_string(), declaration);
            }
            _ => out.rest.push_str(&tokens.to_string()),
        }
    }
    out
}

fn use_leaves(
    tree: &syn::UseTree,
    prefix: String,
    leaves: &mut Vec<(String, String)>,
    globs: &mut Vec<String>,
) {
    match tree {
        syn::UseTree::Path(p) => {
            use_leaves(&p.tree, format!("{prefix}{}::", p.ident), leaves, globs)
        }
        syn::UseTree::Name(n) => {
            let name = match n.ident.to_string().as_str() {
                "self" => prefix
                    .trim_end_matches("::")
                    .rsplit("::")
                    .next()
                    .unwrap_or_default()
                    .to_string(),
                other => other.to_string(),
            };
            leaves.push((name, format!("{prefix}{}", n.ident)))
        }
        syn::UseTree::Rename(r) => leaves.push((
            r.rename.to_string(),
            format!("{prefix}{} as {}", r.ident, r.rename),
        )),
        syn::UseTree::Glob(_) => globs.push(format!("{prefix}*")),
        syn::UseTree::Group(g) => {
            for t in &g.items {
                use_leaves(t, prefix.clone(), leaves, globs);
            }
        }
    }
}

fn identifiers(tokens: TokenStream, names: &mut HashSet<String>) {
    for tree in tokens {
        match tree {
            TokenTree::Ident(ident) => {
                names.insert(ident.to_string());
            }
            TokenTree::Group(g) => identifiers(g.stream(), names),
            _ => {}
        }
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

type At = (usize, usize);

struct Graph<'u> {
    units: &'u [Unit],
    changed: HashMap<At, Change>,
    removed: Vec<Removed>,
    by_name: HashMap<&'u str, Vec<At>>,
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
            let base = collect(&base_items);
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
                        description: format!("removed {} ({})", describe(s), unit.at.file),
                    });
                }
            }
            if base.rest != unit.items.rest {
                uncertain.insert(format!(
                    "{}: module `{}` changed outside its named items (an item-level macro call, \
                     a glob import or similar); affected tests may not be listed",
                    unit.at.file,
                    unit.at.display()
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
        let mut by_name: HashMap<&str, Vec<At>> = HashMap::new();
        for (u, unit) in units.iter().enumerate() {
            for (i, s) in unit.items.symbols.iter().enumerate() {
                by_name.entry(&s.name).or_default().push((u, i));
            }
        }
        Ok(Graph {
            units,
            changed,
            removed,
            by_name,
        })
    }

    fn symbol(&self, at: At) -> &Symbol {
        &self.units[at.0].items.symbols[at.1]
    }

    fn module(&self, at: At) -> &[String] {
        &self.units[at.0].at.module
    }

    fn helper_key(&self, at: At) -> HelperKey {
        let s = self.symbol(at);
        HelperKey {
            file: self.units[at.0].at.file.clone(),
            owner: s.owner.clone(),
            name: s.name.clone(),
        }
    }

    fn references(&self, from: At) -> Vec<At> {
        let module = self.module(from);
        let mut out = Vec::new();
        for name in &self.symbol(from).names {
            for &to in self.by_name.get(name.as_str()).into_iter().flatten() {
                if to != from && (self.symbol(to).public || module.starts_with(self.module(to))) {
                    out.push(to);
                }
            }
        }
        out
    }

    fn reached(&self, start: At) -> (BTreeSet<At>, BTreeSet<usize>) {
        let mut seen = HashSet::from([start]);
        let mut stack = vec![start];
        let mut found = BTreeSet::new();
        let mut gone = BTreeSet::new();
        while let Some(at) = stack.pop() {
            let (names, module) = (&self.symbol(at).names, self.module(at));
            for (r, removed) in self.removed.iter().enumerate() {
                if names.contains(&removed.name)
                    && (removed.public || module.starts_with(&removed.module))
                {
                    gone.insert(r);
                }
            }
            for to in self.references(at) {
                if seen.insert(to) {
                    if self.changed.contains_key(&to) && !self.symbol(to).test {
                        found.insert(to);
                    }
                    stack.push(to);
                }
            }
        }
        (found, gone)
    }

    fn describe(&self, at: At) -> String {
        format!(
            "{} ({})",
            describe(self.symbol(at)),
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
                let (reached, gone) = self.reached((u, i));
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

fn describe(s: &Symbol) -> String {
    match &s.owner {
        Some(Owner::Use) => format!("import `{}`", s.name),
        Some(Owner::Impl(owner)) => format!("`{}` in `{owner}`", s.name),
        None => format!("`{}`", s.name),
    }
}
