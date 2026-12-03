//! Delivery impact classification: inspects what the game executable, native harness,
//! examples, and build scripts actually build or embed (#215).
use crate::select::{Sources, Target, WorkspaceLayout};
use anyhow::Result;
use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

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

#[derive(Clone)]
struct ModuleAt {
    file: String,
    mod_rs: bool,
    inline: Vec<String>,
    module: Vec<String>,
}

impl ModuleAt {
    fn root(file: &str) -> Self {
        Self {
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
        Self {
            file,
            mod_rs,
            inline: Vec::new(),
            module,
        }
    }

    fn display(&self) -> String {
        if self.module.is_empty() {
            format!("the crate root ({})", self.file)
        } else {
            format!("module `{}` ({})", self.module.join("::"), self.file)
        }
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

    fn child(&self, at: &ModuleAt, declared: &syn::ItemMod) -> Result<Option<ModuleAt>> {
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
            if let Some(child) = self.child(at, declared)? {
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
        let place = at.display();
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
    let mut trees = Trees::new(sources);

    let mut roots: Vec<(String, Class)> = Vec::new();
    for spec in &layout.targets {
        let class = match &spec.target {
            Target::Lib | Target::Bin(_) => Class::Game,
            Target::ToolsLib => Class::Harness,
            Target::Example(_) => Class::Example,
            Target::Test(_) | Target::ToolsTest(_) => Class::Test,
        };
        roots.push((spec.root_file.clone(), class));
    }
    // Optional build scripts and tools binary entry point (#215).
    for (extra, class) in [
        ("build.rs", Class::Game),
        ("tools/src/main.rs", Class::Harness),
        ("tools/build.rs", Class::Harness),
    ] {
        if sources.current(extra)?.is_some() {
            roots.push((extra.into(), class));
        }
    }
    for (root, class) in roots {
        trees.visit(&ModuleAt::root(&root), class)?;
    }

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
        || path.starts_with(".claude/")
        || path.starts_with(".agents/")
        || path.starts_with(".codex/")
        || matches!(path, ".mcp.json" | ".gitignore")
}

fn is_unrelated_doc(path: &str) -> bool {
    path == "LICENSE"
        || Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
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

fn attributes_text(attrs: &[syn::Attribute]) -> String {
    attrs
        .iter()
        .map(|a| a.to_token_stream().to_string())
        .collect::<Vec<_>>()
        .join(" ")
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

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Owner {
    Impl(String),
    Use,
}

struct Symbol {
    name: String,
    owner: Option<Owner>,
    tokens: String,
}

#[derive(Default)]
struct CollectedItems {
    symbols: Vec<Symbol>,
    rest: String,
    declarations: BTreeMap<String, String>,
}

fn collect_items(items: &[syn::Item]) -> CollectedItems {
    let mut out = CollectedItems::default();
    for item in items {
        let tokens = item.to_token_stream();
        let named: Option<&syn::Ident> = match item {
            syn::Item::Fn(f) => Some(&f.sig.ident),
            syn::Item::Const(c) => Some(&c.ident),
            syn::Item::Static(s) => Some(&s.ident),
            syn::Item::Struct(s) => Some(&s.ident),
            syn::Item::Enum(e) => Some(&e.ident),
            syn::Item::Union(u) => Some(&u.ident),
            syn::Item::Type(t) => Some(&t.ident),
            syn::Item::Trait(t) => Some(&t.ident),
            syn::Item::Macro(syn::ItemMacro {
                ident: Some(ident), ..
            }) => Some(ident),
            _ => None,
        };
        if let Some(ident) = named {
            out.symbols.push(Symbol {
                name: ident.to_string(),
                owner: None,
                tokens: tokens.to_string(),
            });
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
                for inner in &i.items {
                    let ident = match inner {
                        syn::ImplItem::Fn(f) => &f.sig.ident,
                        syn::ImplItem::Const(c) => &c.ident,
                        syn::ImplItem::Type(t) => &t.ident,
                        _ => {
                            out.rest.push_str(&inner.to_token_stream().to_string());
                            continue;
                        }
                    };
                    out.symbols.push(Symbol {
                        name: ident.to_string(),
                        owner: Some(Owner::Impl(owner.clone())),
                        tokens: format!("{header} {}", inner.to_token_stream()),
                    });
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
                    out.symbols.push(Symbol {
                        name,
                        owner: Some(Owner::Use),
                        tokens: format!("{prefix} {path}"),
                    });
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

fn describe_symbol(s: &Symbol) -> String {
    match &s.owner {
        Some(Owner::Use) => format!("import `{}`", s.name),
        Some(Owner::Impl(owner)) => format!("`{}` in `{owner}`", s.name),
        None => format!("`{}`", s.name),
    }
}
