//! Architectural conventions for the rule kernel. Compile tests without
//! default features also check the dependency graph. These source checks
//! protect a few named mutation sites, not arbitrary Rust alias analysis.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use syn::visit::Visit;
use syn::UseTree;

fn sources(root: &Path, dir: &Path, visit: &mut impl FnMut(&str, &str)) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(root, &path, visit);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let name = path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/");
            let contents = fs::read_to_string(&path).unwrap();
            let code = contents
                .lines()
                .map(|line| line.split("//").next().unwrap())
                .flat_map(str::split_whitespace)
                .collect::<String>();
            visit(&name, &code);
        }
    }
}

fn each_source(mut visit: impl FnMut(&str, &str)) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    sources(&root, &root, &mut visit);
}

fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("test") {
                found = true;
            }
            Ok(())
        });
        found
    })
}

/// Collect first-party module edges from Rust paths. In particular,
/// `use crate::{env as policy, batch::{self, Slot}}` is not two text matches.
struct Imports {
    deps: BTreeSet<String>,
    depth: usize,
    skip_cfg_test: bool,
}

impl Imports {
    fn new(top_level: bool, skip_cfg_test: bool) -> Self {
        Self { deps: BTreeSet::new(), depth: usize::from(!top_level), skip_cfg_test }
    }

    fn root(&mut self, tree: &UseTree, in_crate: bool) {
        match tree {
            UseTree::Group(group) => {
                for item in &group.items {
                    self.root(item, in_crate);
                }
            }
            UseTree::Path(path) if !in_crate && (path.ident == "crate" || (self.depth == 0 && path.ident == "super")) => {
                self.root(&path.tree, true);
            }
            UseTree::Path(path) if in_crate => {
                self.deps.insert(path.ident.to_string());
            }
            UseTree::Name(name) if in_crate => {
                self.deps.insert(name.ident.to_string());
            }
            UseTree::Rename(name) if in_crate => {
                self.deps.insert(name.ident.to_string());
            }
            UseTree::Glob(_) if in_crate => {
                self.deps.insert("*".into());
            }
            _ => {}
        }
    }
}

impl<'ast> Visit<'ast> for Imports {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if self.skip_cfg_test {
            let attrs = match item {
                syn::Item::Const(x) => &x.attrs[..],
                syn::Item::Enum(x) => &x.attrs[..],
                syn::Item::Fn(x) => &x.attrs[..],
                syn::Item::Impl(x) => &x.attrs[..],
                syn::Item::Mod(x) => &x.attrs[..],
                syn::Item::Static(x) => &x.attrs[..],
                syn::Item::Struct(x) => &x.attrs[..],
                syn::Item::Trait(x) => &x.attrs[..],
                syn::Item::Type(x) => &x.attrs[..],
                syn::Item::Use(x) => &x.attrs[..],
                _ => &[],
            };
            if is_cfg_test(attrs) {
                return;
            }
        }
        syn::visit::visit_item(self, item);
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.content.is_some() {
            self.depth += 1;
            syn::visit::visit_item_mod(self, item);
            self.depth -= 1;
        }
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        self.root(&item.tree, false);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let mut it = path.segments.iter();
        if let (Some(root), Some(module)) = (it.next(), it.next()) {
            if root.ident == "crate" || (self.depth == 0 && root.ident == "super") {
                self.deps.insert(module.ident.to_string());
            }
        }
        syn::visit::visit_path(self, path);
    }
}

fn is_top_level_file(path: &str) -> bool {
    !path.contains('/') || (path.ends_with("/mod.rs") && path.matches('/').count() == 1)
}

fn imports_in(code: &str, top_level: bool, skip_cfg_test: bool) -> BTreeSet<String> {
    let mut result = Imports::new(top_level, skip_cfg_test);
    result.visit_file(&syn::parse_file(code).unwrap());
    result.deps
}

fn imports(code: &str) -> BTreeSet<String> {
    imports_in(code, true, false)
}

#[test]
fn grouped_imports_aliases_and_nested_paths_are_visible() {
    let actual = imports(
        r#"
        use crate::{env as policy, batch::{self, Slot}, obs, search::plan::*};
        use super::talloc;
        pub use crate::py;
        fn f(a: Vec<crate::projection::Card>) { crate::obs_v4::encode(a); }
        mod inner { use super::noise_inner; }
        const S: &str = "use crate::noise;";
    "#,
    );
    assert_eq!(actual, ["batch", "env", "obs", "obs_v4", "projection", "py", "search", "talloc"].map(String::from).into());
}

#[test]
fn rule_code_stays_independent_of_views_policies_and_host_bindings() {
    each_source(|path, code| {
        let layer = path.split(['/', '.']).next().unwrap();
        if !matches!(
            layer,
            "engine"
                | "state"
                | "bundle"
                | "deck"
                | "forms"
                | "eval"
                | "kw"
                | "targeting"
                | "types"
                | "val"
                | "error"
                | "mt"
                | "refs"
                | "digest"
                | "strenum"
        ) {
            return;
        }
        let source = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(path)).unwrap();
        let deps = imports_in(&source, is_top_level_file(path), false);
        for consumer in ["env", "batch", "obs", "obs_v4", "search", "py", "projection", "fingerprint", "*"] {
            assert!(
                !deps.contains(consumer) && !code.contains(&format!("crate::{consumer}::")),
                "{path}: a rule cannot depend on its consumer {consumer}"
            );
        }
        assert!(!code.contains(".set_scenario_order("), "{path}: scenario edit used in a rule");
        let stem = Path::new(path).file_stem().unwrap().to_str().unwrap();
        assert!(
            !stem.strip_prefix("exec").is_some_and(|suffix| suffix.bytes().all(|c| c.is_ascii_digit())),
            "{path}: name the rule domain under engine/operations"
        );
    });
}

#[test]
fn top_level_module_graph_is_acyclic() {
    let mut raw_edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    each_source(|path, _| {
        let layer = path.split(['/', '.']).next().unwrap();
        if layer == "lib" || path.ends_with("_tests.rs") {
            return;
        }
        let source = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(path)).unwrap();
        let deps = imports_in(&source, is_top_level_file(path), true);
        raw_edges.entry(layer.to_string()).or_default().extend(deps);
    });
    let modules: BTreeSet<String> = raw_edges.keys().cloned().collect();
    let graph: BTreeMap<String, BTreeSet<String>> = raw_edges
        .into_iter()
        .map(|(node, deps)| {
            let filtered = deps.into_iter().filter(|d| d != &node && modules.contains(d)).collect();
            (node, filtered)
        })
        .collect();

    fn dfs(
        node: &str,
        graph: &BTreeMap<String, BTreeSet<String>>,
        state: &mut BTreeMap<String, u8>,
        stack: &mut Vec<String>,
    ) {
        state.insert(node.to_string(), 1);
        stack.push(node.to_string());
        if let Some(neighbors) = graph.get(node) {
            for next in neighbors {
                match state.get(next).copied().unwrap_or(0) {
                    0 => dfs(next, graph, state, stack),
                    1 => {
                        let start = stack.iter().position(|n| n == next).unwrap();
                        let mut cycle = stack[start..].to_vec();
                        cycle.push(next.clone());
                        panic!("top-level module dependency cycle: {}", cycle.join(" -> "));
                    }
                    _ => {}
                }
            }
        }
        stack.pop();
        state.insert(node.to_string(), 2);
    }

    let mut state = BTreeMap::new();
    let mut stack = Vec::new();
    for node in graph.keys() {
        if state.get(node).copied().unwrap_or(0) == 0 {
            dfs(node, &graph, &mut state, &mut stack);
        }
    }
}

#[test]
fn control_flow_writes_have_one_owner() {
    const WRITES: &[(&str, &str)] = &[
        (".advance_turn(", "engine/turns.rs"),
        (".finish_mulligan_seat(", "engine/mulligan.rs"),
        ("self.status=MatchStatus::", "state/status.rs"),
        ("&mutself.status,", "state/status.rs"),
        (".effect_stack.push(", "engine/frames.rs"),
        (".effect_stack.pop(", "engine/frames.rs"),
        (".next_index+=", "engine/effects.rs"),
        (".event_queue.pop_front(", "engine/events.rs"),
        (".resolution.continuation.take(", "engine/continuation.rs"),
        (".resolution.continuation=Some(", "engine/continuation.rs"),
    ];
    let mut found = [false; WRITES.len()];
    each_source(|path, code| {
        for (i, (write, owner)) in WRITES.iter().enumerate() {
            if code.contains(write) {
                assert_eq!(path, *owner, "{write} crosses a settlement boundary");
                found[i] = true;
            }
        }
    });
    for (i, (write, owner)) in WRITES.iter().enumerate() {
        assert!(found[i], "update the guard for {write} in {owner}");
    }
}

#[test]
fn every_effect_is_named_in_the_domain_dispatcher() {
    let dispatcher = include_str!("../src/engine/operations/mod.rs");
    let tags: Vec<_> = dispatcher
        .split("K::")
        .skip(1)
        .map(|s| s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap())
        .collect();
    for kind in swb_core::types::EffectKind::ALL {
        let name = format!("{kind:?}");
        assert!(tags.contains(&name.as_str()), "missing explicit dispatch for {name}");
    }
}

#[test]
fn settlement_errors_do_not_require_panic_unwinding() {
    each_source(|path, code| {
        let layer = path.split(['/', '.']).next().unwrap();
        if matches!(layer, "engine" | "state" | "eval" | "targeting" | "forms" | "bundle" | "deck" | "types" | "val") {
            for forbidden in ["panic_any(", "illegal!(", "unsupported!(", "internal!("] {
                assert!(!code.contains(forbidden), "{path} uses {forbidden}");
            }
        }
    });
}
