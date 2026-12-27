use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use syn::{File, Item, UseTree, Visibility};

use super::ratchet_baseline::{
    assert_counts_baseline_shrink_only, evaluate_count_ratchet, evaluate_set_ratchet,
    read_counts_baseline, relative_path, sdk_crate_dirs,
};
use super::{Workspace, cfg_test, test_source, walk};

const WILDCARD_BASELINE_REL: &str =
    "crates/sdk/vmux_dx/tests/conventions/sdk_wildcard_reexports.baseline";

const ALLOWED_PUB_INTERNAL_MODULES: &[&str] = &[
    "crates/sdk/vmux_dx/src/lib.rs|platform",
    "crates/sdk/vmux_profile/src/lib.rs|driver",
];

const INTERNAL_MODULE_NAMES: &[&str] = &["driver", "ffi", "internal", "platform", "sys"];

#[test]
fn sdk_no_pub_internal_modules() {
    let root = Workspace::current().0;
    let mut actual = BTreeSet::new();
    for (_, dir) in sdk_crate_dirs(&root) {
        walk(&dir.join("src"), &mut |path, source| {
            if test_source(path) {
                return;
            }
            let Ok(file) = syn::parse_file(source) else {
                return;
            };
            let rel = relative_path(&root, path);
            collect_pub_internal_mods(&rel, &file.items, &mut actual);
        });
    }
    let allowed = ALLOWED_PUB_INTERNAL_MODULES
        .iter()
        .map(|entry| (*entry).to_string())
        .collect::<BTreeSet<_>>();
    assert_eq!(allowed.len(), ALLOWED_PUB_INTERNAL_MODULES.len());

    let violations = evaluate_set_ratchet(&actual, &allowed, "ALLOWED_PUB_INTERNAL_MODULES");
    assert!(
        violations.is_empty(),
        "SDK crates must not expose `pub mod driver|platform|internal|ffi|sys`:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_no_unreachable_pub_plugins() {
    let root = Workspace::current().0;
    let mut violations = Vec::new();
    for (_, dir) in sdk_crate_dirs(&root) {
        violations.extend(audit_crate_unreachable_plugins(&root, &dir));
    }
    assert!(
        violations.is_empty(),
        "SDK crates must not declare unreachable `pub struct *Plugin` in private modules; narrow visibility to `pub(crate)` / `pub(super)` or re-export it:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_no_wildcard_root_reexports() {
    let root = Workspace::current().0;
    let baseline = read_counts_baseline(&root.join(WILDCARD_BASELINE_REL));
    let mut current = BTreeMap::new();
    for (name, dir) in sdk_crate_dirs(&root) {
        let lib_path = dir.join("src/lib.rs");
        let Ok(source) = fs::read_to_string(&lib_path) else {
            continue;
        };
        let Ok(file) = syn::parse_file(&source) else {
            continue;
        };
        let count = count_wildcard_pub_uses(&file.items);
        if count > 0 {
            current.insert(name, count);
        }
    }
    let violations = evaluate_count_ratchet(&current, &baseline, WILDCARD_BASELINE_REL);
    assert!(
        violations.is_empty(),
        "SDK crate roots must not add `pub use ...::*;` wildcard re-exports above {WILDCARD_BASELINE_REL}:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_wildcard_reexports_baseline_is_sorted_and_shrink_only() {
    let root = Workspace::current().0;
    assert_counts_baseline_shrink_only(&root, WILDCARD_BASELINE_REL);
}

fn collect_pub_internal_mods(rel: &str, items: &[Item], out: &mut BTreeSet<String>) {
    for item in items {
        let Item::Mod(item_mod) = item else {
            continue;
        };
        if cfg_test(&item_mod.attrs) {
            continue;
        }
        let name = item_mod.ident.to_string();
        if matches!(item_mod.vis, Visibility::Public(_))
            && INTERNAL_MODULE_NAMES.contains(&name.as_str())
        {
            out.insert(format!("{rel}|{name}"));
        }
        if let Some((_, inner)) = &item_mod.content {
            collect_pub_internal_mods(rel, inner, out);
        }
    }
}

fn audit_crate_unreachable_plugins(root: &Path, crate_dir: &Path) -> Vec<String> {
    let src_dir = crate_dir.join("src");
    if !src_dir.join("lib.rs").is_file() {
        return Vec::new();
    }
    let mut mod_decl_pub: BTreeMap<(Vec<String>, String), bool> = BTreeMap::new();
    let mut reexported_names = BTreeSet::new();
    let mut glob_modules = BTreeSet::new();
    let mut module_files: Vec<(Vec<String>, String, File)> = Vec::new();

    walk(&src_dir, &mut |path, source| {
        if test_source(path) {
            return;
        }
        let Ok(rel_src) = path.strip_prefix(&src_dir) else {
            return;
        };
        if rel_src
            .components()
            .next()
            .is_some_and(|part| part.as_os_str() == "bin")
        {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let parts = module_path_parts(rel_src);
        collect_mod_decls(&parts, &file.items, &mut mod_decl_pub);
        collect_pub_use_targets(&file.items, &mut reexported_names, &mut glob_modules);
        module_files.push((parts, relative_path(root, path), file));
    });

    let mut violations = Vec::new();
    for (parts, rel, file) in module_files {
        if parts.is_empty() || is_module_path_public(&parts, &mod_decl_pub) {
            continue;
        }
        let last_seg = parts.last().map(String::as_str).unwrap_or_default();
        for item in &file.items {
            let Item::Struct(item_struct) = item else {
                continue;
            };
            if cfg_test(&item_struct.attrs) || !matches!(item_struct.vis, Visibility::Public(_)) {
                continue;
            }
            let ident = item_struct.ident.to_string();
            if !ident.ends_with("Plugin") {
                continue;
            }
            let reachable = reexported_names.contains(&ident)
                || reexported_names.contains(last_seg)
                || glob_modules.contains(last_seg);
            if !reachable {
                violations.push(format!(
                    "{rel}: unreachable `pub struct {ident}` in private module `{}`",
                    parts.join("::")
                ));
            }
        }
    }
    violations
}

fn module_path_parts(rel_src: &Path) -> Vec<String> {
    if rel_src == Path::new("lib.rs") {
        return Vec::new();
    }
    let mut parts = rel_src
        .iter()
        .map(|part| part.to_string_lossy().to_string())
        .collect::<Vec<_>>();
    if let Some(last) = parts.last_mut()
        && let Some(stem) = last.strip_suffix(".rs")
    {
        *last = stem.to_string();
    }
    parts
}

fn collect_mod_decls(
    parent: &[String],
    items: &[Item],
    out: &mut BTreeMap<(Vec<String>, String), bool>,
) {
    for item in items {
        let Item::Mod(item_mod) = item else {
            continue;
        };
        if cfg_test(&item_mod.attrs) {
            continue;
        }
        let name = item_mod.ident.to_string();
        if name == "tests" {
            continue;
        }
        let is_pub = matches!(item_mod.vis, Visibility::Public(_));
        let key = (parent.to_vec(), name.clone());
        let entry = out.entry(key).or_insert(false);
        *entry |= is_pub;
        if let Some((_, inner)) = &item_mod.content {
            let mut child = parent.to_vec();
            child.push(name);
            collect_mod_decls(&child, inner, out);
        }
    }
}

fn is_module_path_public(
    parts: &[String],
    mod_decl_pub: &BTreeMap<(Vec<String>, String), bool>,
) -> bool {
    let mut cur = Vec::new();
    for seg in parts {
        if !mod_decl_pub
            .get(&(cur.clone(), seg.clone()))
            .copied()
            .unwrap_or(false)
        {
            return false;
        }
        cur.push(seg.clone());
    }
    true
}

fn collect_pub_use_targets(
    items: &[Item],
    names: &mut BTreeSet<String>,
    globs: &mut BTreeSet<String>,
) {
    for item in items {
        match item {
            Item::Use(item_use)
                if !cfg_test(&item_use.attrs) && matches!(item_use.vis, Visibility::Public(_)) =>
            {
                collect_use_tree_targets(&item_use.tree, None, names, globs);
            }
            Item::Mod(item_mod) if !cfg_test(&item_mod.attrs) => {
                if let Some((_, inner)) = &item_mod.content {
                    collect_pub_use_targets(inner, names, globs);
                }
            }
            _ => {}
        }
    }
}

fn collect_use_tree_targets(
    tree: &UseTree,
    parent_seg: Option<&str>,
    names: &mut BTreeSet<String>,
    globs: &mut BTreeSet<String>,
) {
    match tree {
        UseTree::Path(path) => {
            let seg = path.ident.to_string();
            collect_use_tree_targets(&path.tree, Some(&seg), names, globs);
        }
        UseTree::Name(name) => {
            names.insert(name.ident.to_string());
        }
        UseTree::Rename(rename) => {
            names.insert(rename.ident.to_string());
        }
        UseTree::Glob(_) => {
            if let Some(seg) = parent_seg {
                globs.insert(seg.to_string());
            }
        }
        UseTree::Group(group) => {
            for item in &group.items {
                collect_use_tree_targets(item, parent_seg, names, globs);
            }
        }
    }
}

fn count_wildcard_pub_uses(items: &[Item]) -> usize {
    let mut count = 0;
    for item in items {
        match item {
            Item::Use(item_use)
                if !cfg_test(&item_use.attrs) && matches!(item_use.vis, Visibility::Public(_)) =>
            {
                count += count_tree_globs(&item_use.tree);
            }
            Item::Mod(item_mod)
                if !cfg_test(&item_mod.attrs) && matches!(item_mod.vis, Visibility::Public(_)) =>
            {
                if let Some((_, inner)) = &item_mod.content {
                    count += count_wildcard_pub_uses(inner);
                }
            }
            _ => {}
        }
    }
    count
}

fn count_tree_globs(tree: &UseTree) -> usize {
    match tree {
        UseTree::Glob(_) => 1,
        UseTree::Path(path) => count_tree_globs(&path.tree),
        UseTree::Group(group) => group.items.iter().map(count_tree_globs).sum(),
        UseTree::Name(_) | UseTree::Rename(_) => 0,
    }
}

#[test]
fn sdk_api_visibility_detectors_catch_internal_mods_and_wildcards() {
    let bad_src = syn::parse_file(
        r#"
        pub mod platform;
        pub mod ffi;
        pub use crate::inner::*;
        "#,
    )
    .expect("parse fixture");
    let mut internal_mods = BTreeSet::new();
    collect_pub_internal_mods("src/lib.rs", &bad_src.items, &mut internal_mods);
    assert_eq!(
        internal_mods,
        BTreeSet::from([
            "src/lib.rs|ffi".to_string(),
            "src/lib.rs|platform".to_string()
        ])
    );
    assert_eq!(count_wildcard_pub_uses(&bad_src.items), 1);

    let clean_src = syn::parse_file(
        r#"
        mod platform;
        pub use crate::inner::FooPlugin;
        "#,
    )
    .expect("parse clean fixture");
    let mut clean_mods = BTreeSet::new();
    collect_pub_internal_mods("src/lib.rs", &clean_src.items, &mut clean_mods);
    assert!(clean_mods.is_empty());
    assert_eq!(count_wildcard_pub_uses(&clean_src.items), 0);
}
