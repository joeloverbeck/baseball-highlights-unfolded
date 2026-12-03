//! Shared Rust AST inspection helpers used by both changed-test selection
//! (`select::analyse`) and delivery impact classification (`delivery::classify`).
use super::analyse::Sources;
use anyhow::Result;
use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// Position of a Rust module within its source file and crate module path.
#[derive(Clone)]
pub(crate) struct ModuleAt {
    pub(crate) file: String,
    pub(crate) mod_rs: bool,
    pub(crate) inline: Vec<String>,
    pub(crate) module: Vec<String>,
}

impl ModuleAt {
    pub(crate) fn root(file: &str) -> Self {
        Self {
            file: file.to_string(),
            mod_rs: true,
            inline: Vec::new(),
            module: Vec::new(),
        }
    }

    pub(crate) fn inline_child(&self, name: &str) -> Self {
        let mut child = self.clone();
        child.inline.push(name.to_string());
        child.module.push(name.to_string());
        child
    }

    pub(crate) fn file_child(&self, name: &str, file: String, mod_rs: bool) -> Self {
        let mut module = self.module.clone();
        module.push(name.to_string());
        Self {
            file,
            mod_rs,
            inline: Vec::new(),
            module,
        }
    }

    /// Resolves a `mod <name>;` or inline `mod <name> { ... }` declaration relative to `self`.
    pub(crate) fn resolve_child(
        &self,
        sources: &dyn Sources,
        declared: &syn::ItemMod,
    ) -> Result<Option<Self>> {
        let name = declared.ident.to_string();
        if declared.content.is_some() {
            return Ok(Some(self.inline_child(&name)));
        }
        let parent = Path::new(&self.file).parent().unwrap_or(Path::new(""));
        let mut directory = if self.mod_rs {
            parent.to_path_buf()
        } else {
            parent.join(Path::new(&self.file).file_stem().unwrap_or_default())
        };
        for m in &self.inline {
            directory = directory.join(m);
        }
        if let Some(path) = path_attribute(&declared.attrs) {
            let base = if self.inline.is_empty() {
                parent.to_path_buf()
            } else {
                directory
            };
            let resolved = normalize(&base.join(path));
            if sources.current(&resolved)?.is_some() {
                return Ok(Some(self.file_child(&name, resolved, true)));
            }
            return Ok(None);
        }
        let flat = slash(&directory.join(format!("{name}.rs")));
        if sources.current(&flat)?.is_some() {
            return Ok(Some(self.file_child(&name, flat, false)));
        }
        let nested = slash(&directory.join(&name).join("mod.rs"));
        if sources.current(&nested)?.is_some() {
            return Ok(Some(self.file_child(&name, nested, true)));
        }
        Ok(None)
    }
}

/// Container that owns a collected symbol (`impl ...` block or `use` import).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Owner {
    Impl(String),
    Use,
}

/// One named item, impl member, or imported leaf extracted from a module's AST.
pub(crate) struct Symbol {
    pub(crate) name: String,
    pub(crate) owner: Option<Owner>,
    pub(crate) tokens: String,
    pub(crate) public: bool,
    pub(crate) traited: bool,
    pub(crate) test: bool,
    pub(crate) ignored: bool,
    pub(crate) names: HashSet<String>,
}

impl Symbol {
    fn new(name: String, tokens: &TokenStream, public: bool, attrs: &[syn::Attribute]) -> Self {
        let mut names = HashSet::new();
        identifiers(tokens.clone(), &mut names);
        Self {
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

/// Partitioned AST summary of one module's items.
#[derive(Default)]
pub(crate) struct CollectedItems {
    pub(crate) symbols: Vec<Symbol>,
    pub(crate) rest: String,
    pub(crate) declarations: BTreeMap<String, String>,
}

pub(crate) fn normalize(path: &Path) -> String {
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

pub(crate) fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub(crate) fn inline_items(items: &[syn::Item], inline: &[String]) -> Option<Vec<syn::Item>> {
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

pub(crate) fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("cfg")
            && matches!(&a.meta, syn::Meta::List(list) if list.tokens.to_string() == "test")
    })
}

pub(crate) fn path_attribute(attrs: &[syn::Attribute]) -> Option<String> {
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

pub(crate) fn has_attribute(attrs: &[syn::Attribute], name: &str) -> bool {
    attrs.iter().any(|a| a.path().is_ident(name))
}

pub(crate) fn attributes_text(attrs: &[syn::Attribute]) -> String {
    attrs
        .iter()
        .map(|a| a.to_token_stream().to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn collect_items(items: &[syn::Item]) -> CollectedItems {
    let mut out = CollectedItems::default();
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
        if let Some((ident, is_pub, attrs)) = named {
            out.symbols
                .push(Symbol::new(ident.to_string(), &tokens, is_pub, attrs));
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

pub(crate) fn use_leaves(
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

pub(crate) fn identifiers(tokens: TokenStream, names: &mut HashSet<String>) {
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

pub(crate) fn describe_symbol(s: &Symbol) -> String {
    match &s.owner {
        Some(Owner::Use) => format!("import `{}`", s.name),
        Some(Owner::Impl(owner)) => format!("`{}` in `{owner}`", s.name),
        None => format!("`{}`", s.name),
    }
}
