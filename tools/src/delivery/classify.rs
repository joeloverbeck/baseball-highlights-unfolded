//! Delivery impact classification: inspects what the game executable, native harness,
//! examples, and build scripts actually build or embed (#215).
use crate::select::ast::{
    CollectedItems, ModuleAt, Owner, attributes_text, collect_items, describe_symbol, inline_items,
    is_cfg_test, normalize,
};
use crate::select::{Sources, Target, WorkspaceLayout};
use anyhow::Result;
use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

/// Whether a comparison base commit could be resolved for delivery classification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BaseResolution {
    Resolved { label: String, commit: String },
    Missing { reason: String },
}

/// Overall delivery impact verdict deciding whether equipped-machine native obligations
/// may be skipped with explanation or must run in full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryImpact {
    /// Neither the game executable nor the native harness/runtime assets/pins changed;
    /// hosted CI still applies, while equipped-machine native checks may be skipped.
    Unrelated,
    /// Production game code, shaders, consumed runtime assets, embedded files, harness
    /// code, or shared pins/build inputs changed; full required delivery suite is due.
    NativeImpacting,
    /// Deleted files, non-literal includes, unknown files, changed scripts or workflows, or
    /// a missing/unresolvable comparison base prevent safe skips; full delivery suite due.
    Uncertain,
}

impl std::fmt::Display for DeliveryImpact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            DeliveryImpact::Unrelated => "UNRELATED (native runtime unchanged)",
            DeliveryImpact::NativeImpacting => "NATIVE-IMPACTING",
            DeliveryImpact::Uncertain => "UNCERTAIN (requires full delivery suite)",
        })
    }
}

/// Detailed delivery impact classification report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImpactClassification {
    pub impact: DeliveryImpact,
    pub base: BaseResolution,
    pub working_tree_dirty: bool,
    pub changed_paths: Vec<String>,
    pub native_reasons: Vec<String>,
    pub uncertain_reasons: Vec<String>,
    pub unrelated_reasons: Vec<String>,
    pub hosted_notes: Vec<String>,
    pub embedded_files: BTreeMap<String, String>,
    pub opaque_include_files: Vec<String>,
}

impl ImpactClassification {
    /// Whether equipped-machine native obligations are required by this classification.
    pub fn requires_native(&self) -> bool {
        !matches!(self.impact, DeliveryImpact::Unrelated)
    }
}

/// What kind of crate builds a Rust module file. Higher priority wins if reached twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    Test,
    Example,
    Game,
    Harness,
}

impl Class {
    fn is_production(self) -> bool {
        matches!(self, Class::Example | Class::Game | Class::Harness)
    }

    fn label(self) -> &'static str {
        match self {
            Class::Test => "test code",
            Class::Example => "example crate",
            Class::Game => "game code",
            Class::Harness => "native harness code",
        }
    }
}

fn module_display(at: &ModuleAt) -> String {
    if at.module.is_empty() {
        format!("the crate root ({})", at.file)
    } else {
        format!("module `{}` ({})", at.module.join("::"), at.file)
    }
}

struct Trees<'a> {
    sources: &'a dyn Sources,
    parsed: HashMap<String, syn::File>,
    class: HashMap<String, Class>,
    production_modules: Vec<(ModuleAt, Class)>,
    unparsed: BTreeSet<String>,
    embedded: BTreeMap<String, String>,
    hosted_test_includes: BTreeMap<String, String>,
    opaque: BTreeSet<String>,
    visited: HashMap<(String, Vec<String>), Class>,
}

impl<'a> Trees<'a> {
    fn new(sources: &'a dyn Sources) -> Self {
        Self {
            sources,
            parsed: HashMap::new(),
            class: HashMap::new(),
            production_modules: Vec::new(),
            unparsed: BTreeSet::new(),
            embedded: BTreeMap::new(),
            hosted_test_includes: BTreeMap::new(),
            opaque: BTreeSet::new(),
            visited: HashMap::new(),
        }
    }

    fn items(&mut self, at: &ModuleAt) -> Result<Option<Vec<syn::Item>>> {
        if !self.parsed.contains_key(&at.file) {
            let Some(text) = self.sources.current(&at.file)? else {
                return Ok(None);
            };
            let Ok(file) = syn::parse_file(&text) else {
                return Ok(None);
            };
            self.parsed.insert(at.file.clone(), file);
        }
        Ok(inline_items(&self.parsed[&at.file].items, &at.inline))
    }

    fn visit(&mut self, at: &ModuleAt, class: Class) -> Result<()> {
        let key = (at.file.clone(), at.inline.clone());
        if self.visited.get(&key).is_some_and(|&seen| seen >= class) {
            return Ok(());
        }
        self.visited.insert(key, class);
        if at.inline.is_empty() && self.sources.current(&at.file)?.is_none() {
            return Ok(());
        }
        let entry = self.class.entry(at.file.clone()).or_insert(class);
        *entry = (*entry).max(class);

        let Some(items) = self.items(at)? else {
            if class.is_production() {
                self.unparsed.insert(at.file.clone());
            }
            return Ok(());
        };

        let kept = if class.is_production() {
            self.production_modules.push((at.clone(), class));
            strip_cfg_test(&items)
        } else {
            items.clone()
        };

        let mut streams: Vec<TokenStream> = kept
            .iter()
            .map(|item| match item {
                syn::Item::Mod(m) => m.attrs.iter().map(ToTokens::to_token_stream).collect(),
                other => other.to_token_stream(),
            })
            .collect();
        if at.inline.is_empty()
            && let Some(file) = self.parsed.get(&at.file)
        {
            streams.extend(file.attrs.iter().map(ToTokens::to_token_stream));
        }

        let (mut found, mut opaque) = (Vec::new(), false);
        for stream in streams {
            scan_includes(stream, &mut found, &mut opaque);
        }
        let directory = Path::new(&at.file).parent().unwrap_or(Path::new(""));
        if class.is_production() {
            if opaque {
                self.opaque.insert(at.file.clone());
            }
            for path in found {
                self.embedded
                    .entry(normalize(&directory.join(path)))
                    .or_insert_with(|| at.file.clone());
            }
        } else {
            for path in found {
                self.hosted_test_includes
                    .entry(normalize(&directory.join(path)))
                    .or_insert_with(|| at.file.clone());
            }
        }

        for item in &items {
            let syn::Item::Mod(declared) = item else {
                continue;
            };
            let child_class = if !class.is_production() || is_cfg_test(&declared.attrs) {
                Class::Test
            } else {
                class
            };
            if let Some(child) = at.resolve_child(self.sources, declared)? {
                self.visit(&child, child_class)?;
            }
        }
        Ok(())
    }

    fn compare_production(
        &self,
        at: &ModuleAt,
        class: Class,
        base: Option<&syn::File>,
        out: &mut Vec<String>,
    ) {
        let Some(now_file) = self.parsed.get(&at.file) else {
            return;
        };
        let now = collect_items(&strip_cfg_test(
            &inline_items(&now_file.items, &at.inline).unwrap_or_default(),
        ));
        let was = collect_items(&strip_cfg_test(
            &base
                .and_then(|f| inline_items(&f.items, &at.inline))
                .unwrap_or_default(),
        ));
        let place = module_display(at);
        let kind = class.label();
        let (before, after) = (by_key(&was), by_key(&now));
        let mut reported = HashSet::new();
        for s in &now.symbols {
            let key = (&s.owner, s.name.as_str());
            if !reported.insert(key) {
                continue;
            }
            let change = match before.get(&key) {
                None => "new",
                Some(tokens) if *tokens != after[&key] => "changed",
                Some(_) => continue,
            };
            out.push(format!(
                "{change} {} in {place} ({kind})",
                describe_symbol(s)
            ));
        }
        for s in &was.symbols {
            let key = (&s.owner, s.name.as_str());
            if !after.contains_key(&key) && reported.insert(key) {
                out.push(format!(
                    "removed {} in {place} ({kind})",
                    describe_symbol(s)
                ));
            }
        }
        if now.rest != was.rest {
            out.push(format!(
                "{place} ({kind}) changed outside its named items (item macro or glob import)"
            ));
        }
        if now.declarations != was.declarations {
            out.push(format!("a module declaration changed in {place} ({kind})"));
        }
        if at.inline.is_empty() {
            let attrs =
                |f: Option<&syn::File>| f.map(|f| attributes_text(&f.attrs)).unwrap_or_default();
            if attrs(Some(now_file)) != attrs(base) {
                out.push(format!(
                    "the inner attributes of {} ({kind}) changed",
                    at.file
                ));
            }
        }
    }
}

/// Classifies the candidate changes against `base` by inspecting Rust module trees,
/// literal and non-literal `include_*!` macros, runtime assets, shaders, and build pins.
pub fn classify_delivery(
    sources: &dyn Sources,
    layout: &WorkspaceLayout,
    base: BaseResolution,
    working_tree_dirty: bool,
    changed: &[String],
) -> Result<ImpactClassification> {
    let trees = workspace_trees(sources, layout)?;

    let mut native_reasons = Vec::new();
    let mut uncertain_reasons = Vec::new();
    let mut unrelated_reasons = Vec::new();
    let mut hosted_notes = Vec::new();

    match &base {
        BaseResolution::Missing { reason } => {
            uncertain_reasons.push(format!(
                "comparison base unavailable ({reason}); comparison-based skips are disabled and \
                 the full required delivery suite is due"
            ));
        }
        BaseResolution::Resolved { .. } => {
            for path in changed {
                classify_changed_path(
                    path,
                    sources,
                    &trees,
                    &mut native_reasons,
                    &mut uncertain_reasons,
                    &mut unrelated_reasons,
                    &mut hosted_notes,
                )?;
            }
        }
    }

    let opaque_include_files: Vec<String> = trees.opaque.iter().cloned().collect();
    for file in &opaque_include_files {
        uncertain_reasons.push(format!(
            "{file}: uses a non-literal include_str!/include_bytes!/include! path, so whether \
             that input changed cannot be determined"
        ));
    }

    let impact = if !native_reasons.is_empty() {
        DeliveryImpact::NativeImpacting
    } else if matches!(base, BaseResolution::Missing { .. }) || !uncertain_reasons.is_empty() {
        DeliveryImpact::Uncertain
    } else {
        DeliveryImpact::Unrelated
    };

    Ok(ImpactClassification {
        impact,
        base,
        working_tree_dirty,
        changed_paths: changed.to_vec(),
        native_reasons,
        uncertain_reasons,
        unrelated_reasons,
        hosted_notes,
        embedded_files: trees.embedded,
        opaque_include_files,
    })
}

/// Check the build-time input audit for the documents considered by the reuse trial.
pub(super) fn documentation_outside_native_inputs(
    sources: &dyn Sources,
    layout: &WorkspaceLayout,
    paths: &[String],
) -> Result<bool> {
    let trees = workspace_trees(sources, layout)?;
    Ok(trees.opaque.is_empty()
        && trees.unparsed.is_empty()
        && paths.iter().all(|path| !trees.embedded.contains_key(path)))
}

fn workspace_trees<'a>(sources: &'a dyn Sources, layout: &WorkspaceLayout) -> Result<Trees<'a>> {
    let mut trees = Trees::new(sources);
    for spec in &layout.targets {
        let class = match &spec.target {
            Target::Lib | Target::Bin(_) => Class::Game,
            Target::ToolsLib => Class::Harness,
            Target::Example(_) => Class::Example,
            Target::Test(_) | Target::TabletopTest(_) | Target::ToolsTest(_) => Class::Test,
        };
        trees.visit(&ModuleAt::root(&spec.root_file), class)?;
    }
    // Optional build scripts and tools binary entry point (#215).
    for (extra, class) in [
        ("build.rs", Class::Game),
        ("tools/src/main.rs", Class::Harness),
        ("tools/build.rs", Class::Harness),
    ] {
        if sources.current(extra)?.is_some() {
            trees.visit(&ModuleAt::root(extra), class)?;
        }
    }
    Ok(trees)
}

fn classify_changed_path(
    path: &str,
    sources: &dyn Sources,
    trees: &Trees<'_>,
    native_reasons: &mut Vec<String>,
    uncertain_reasons: &mut Vec<String>,
    unrelated_reasons: &mut Vec<String>,
    hosted_notes: &mut Vec<String>,
) -> Result<()> {
    if !sources.present(path)? {
        uncertain_reasons.push(format!(
            "{path}: deleted, so whether the game executable or native harness built or read it \
             cannot be ruled out"
        ));
        return Ok(());
    }

    if is_build_manifest_or_pin(path) {
        native_reasons.push(format!(
            "{path}: build manifest, lockfile, shared dependency pin, or build script"
        ));
        return Ok(());
    }

    if let Some(by) = trees.embedded.get(path) {
        native_reasons.push(format!(
            "{path}: embedded via include_str!/include_bytes!/include! by {by}"
        ));
        return Ok(());
    }

    if is_runtime_asset_or_shader(path) {
        native_reasons.push(format!(
            "{path}: consumed runtime asset, shader, or native harness fixture"
        ));
        return Ok(());
    }

    if is_native_launcher_script(path) {
        native_reasons.push(format!("{path}: native smoke harness launcher script"));
        return Ok(());
    }

    if let Some(&class) = trees.class.get(path) {
        if class.is_production() {
            if trees.unparsed.contains(path) {
                native_reasons.push(format!("{path}: {} could not be parsed", class.label()));
                return Ok(());
            }
            let Some(base_text) = sources.base(path)? else {
                native_reasons.push(format!("{path}: new {} file", class.label()));
                return Ok(());
            };
            let base_ast = syn::parse_file(&base_text).ok();
            let before_len = native_reasons.len();
            for (at, mod_class) in &trees.production_modules {
                if at.file == path {
                    trees.compare_production(at, *mod_class, base_ast.as_ref(), native_reasons);
                }
            }
            if native_reasons.len() == before_len {
                unrelated_reasons.push(format!(
                    "{path}: only #[cfg(test)] code or plain comments/formatting changed; built \
                     executable and native harness are unchanged (verified by hosted CI)"
                ));
            }
            return Ok(());
        } else {
            unrelated_reasons.push(format!(
                "{path}: test-only Rust module; not built into the game executable or native \
                 harness routes (verified by hosted CI)"
            ));
            return Ok(());
        }
    }

    if is_agent_client_config(path) {
        unrelated_reasons.push(format!(
            "{path}: agent client configuration, read only by agent clients and never by the \
             build, the game executable or the native harness"
        ));
        hosted_notes.push(format!(
            "{path}: hosted CI still runs in full for this change"
        ));
        return Ok(());
    }

    if is_repo_script_or_config(path) {
        uncertain_reasons.push(format!(
            "{path}: repository script, workflow, or tooling configuration; treating as uncertain"
        ));
        return Ok(());
    }

    if is_unrelated_doc(path) {
        unrelated_reasons.push(format!(
            "{path}: documentation not embedded or read by the game executable or native harness"
        ));
        if let Some(by) = trees.hosted_test_includes.get(path) {
            hosted_notes.push(format!(
                "{path}: included by hosted test {by}; verified by hosted:core-tests"
            ));
        }
        hosted_notes.push(format!(
            "{path}: tracked text paths are still verified by hosted:core-tests \
             (tests/named_paths.rs) and hosted:no-python"
        ));
        return Ok(());
    }

    if path.starts_with("art/") {
        uncertain_reasons.push(format!(
            "{path}: art asset outside literal game includes; cannot rule out runtime/export impact"
        ));
        return Ok(());
    }

    uncertain_reasons.push(format!(
        "{path}: unrecognized file outside known test/documentation paths; treating as uncertain"
    ));
    Ok(())
}

// Build manifests, lockfiles, and optional build scripts (#215).
fn is_build_manifest_or_pin(path: &str) -> bool {
    matches!(
        path,
        "Cargo.toml"
            | "Cargo.lock"
            | "tools/Cargo.toml"
            | "build.rs"
            | "tools/build.rs" // Optional build script (#215).
            | "rust-toolchain"
            | "rust-toolchain.toml"
            | ".cargo/config.toml"
            | ".cargo/config"
    )
}

fn is_runtime_asset_or_shader(path: &str) -> bool {
    if path.starts_with("assets/") || path.starts_with("tests/fixtures/") {
        return true;
    }
    matches!(
        Path::new(path).extension().and_then(|e| e.to_str()),
        Some("wgsl" | "glsl" | "vert" | "frag" | "comp" | "spv")
    )
}

// Native smoke launcher scripts and shared harness helper (#215).
fn is_native_launcher_script(path: &str) -> bool {
    path == "scripts/harness.sh" || path.starts_with("scripts/native-")
}

fn is_repo_script_or_config(path: &str) -> bool {
    path.starts_with("scripts/")
        || path.starts_with(".github/")
        || path.starts_with(".githooks/")
        || path == ".gitignore"
}

/// Skills, hooks and settings for Claude Code, Codex and Antigravity: directories end
/// in `/`, files do not. Delivery classifies them unrelated to native checks; the
/// `only_known_files_name_agent_client_configuration` test fails if a script or harness
/// file starts naming them (#327).
pub const AGENT_CLIENT_CONFIG: [&str; 4] = [".claude/", ".agents/", ".codex/", ".mcp.json"];

fn is_agent_client_config(path: &str) -> bool {
    AGENT_CLIENT_CONFIG.iter().any(|entry| {
        if entry.ends_with('/') {
            path.starts_with(entry)
        } else {
            path == *entry
        }
    })
}

fn is_unrelated_doc(path: &str) -> bool {
    path == "LICENSE"
        || Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

fn strip_cfg_test(items: &[syn::Item]) -> Vec<syn::Item> {
    items
        .iter()
        .filter(|item| !is_cfg_test(item_attributes(item)))
        .cloned()
        .map(|mut item| {
            if let syn::Item::Impl(block) = &mut item {
                block.items.retain(|inner| {
                    let attrs: &[syn::Attribute] = match inner {
                        syn::ImplItem::Fn(f) => &f.attrs,
                        syn::ImplItem::Const(c) => &c.attrs,
                        syn::ImplItem::Type(t) => &t.attrs,
                        syn::ImplItem::Macro(m) => &m.attrs,
                        _ => &[],
                    };
                    !is_cfg_test(attrs)
                });
            }
            item
        })
        .collect()
}

fn item_attributes(item: &syn::Item) -> &[syn::Attribute] {
    match item {
        syn::Item::Const(i) => &i.attrs,
        syn::Item::Enum(i) => &i.attrs,
        syn::Item::ExternCrate(i) => &i.attrs,
        syn::Item::Fn(i) => &i.attrs,
        syn::Item::ForeignMod(i) => &i.attrs,
        syn::Item::Impl(i) => &i.attrs,
        syn::Item::Macro(i) => &i.attrs,
        syn::Item::Mod(i) => &i.attrs,
        syn::Item::Static(i) => &i.attrs,
        syn::Item::Struct(i) => &i.attrs,
        syn::Item::Trait(i) => &i.attrs,
        syn::Item::TraitAlias(i) => &i.attrs,
        syn::Item::Type(i) => &i.attrs,
        syn::Item::Union(i) => &i.attrs,
        syn::Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

fn scan_includes(tokens: TokenStream, found: &mut Vec<String>, opaque: &mut bool) {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    for (i, tree) in trees.iter().enumerate() {
        match tree {
            TokenTree::Ident(name)
                if matches!(
                    name.to_string().as_str(),
                    "include_str" | "include_bytes" | "include"
                ) =>
            {
                if let (Some(TokenTree::Punct(bang)), Some(TokenTree::Group(arguments))) =
                    (trees.get(i + 1), trees.get(i + 2))
                    && bang.as_char() == '!'
                {
                    match literal_path(arguments.stream()) {
                        Some(path) => found.push(path),
                        None => *opaque = true,
                    }
                }
            }
            TokenTree::Group(g) => scan_includes(g.stream(), found, opaque),
            _ => {}
        }
    }
}

fn literal_path(arguments: TokenStream) -> Option<String> {
    let mut tokens = arguments.into_iter();
    let TokenTree::Literal(literal) = tokens.next()? else {
        return None;
    };
    match tokens.next() {
        None => {}
        Some(TokenTree::Punct(p)) if p.as_char() == ',' && tokens.next().is_none() => {}
        Some(_) => return None,
    }
    syn::parse_str::<syn::LitStr>(&literal.to_string())
        .ok()
        .map(|s| s.value())
}

fn by_key(items: &CollectedItems) -> HashMap<(&Option<Owner>, &str), Vec<&str>> {
    let mut out: HashMap<(&Option<Owner>, &str), Vec<&str>> = HashMap::new();
    for s in &items.symbols {
        out.entry((&s.owner, s.name.as_str()))
            .or_default()
            .push(&s.tokens);
    }
    for tokens in out.values_mut() {
        tokens.sort_unstable();
    }
    out
}
