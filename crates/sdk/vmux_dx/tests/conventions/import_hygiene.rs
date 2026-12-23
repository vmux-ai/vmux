use std::collections::BTreeMap;
use std::path::Path;

use syn::visit::{self, Visit};
use syn::{Block, Item, Stmt, UseTree};

use super::{Workspace, walk};

#[test]
fn files_do_not_mix_imported_and_qualified_paths_for_one_type() {
    let workspace = Workspace::current().0;
    let mut violations = Vec::new();

    for root in [workspace.join("crates"), workspace.join("website")] {
        walk(&root, &mut |path, source| {
            let file = match syn::parse_file(source) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(format!("{}: {error}", path.display()));
                    return;
                }
            };
            audit_imports(path, &file.items, "crate", &mut violations);
        });
    }

    assert!(
        violations.is_empty(),
        "use either an import or a qualified path for one type within a file:\n{}",
        violations.join("\n")
    );
}

#[test]
fn imports_are_declared_at_module_top() {
    let workspace = Workspace::current().0;
    let mut violations = Vec::new();

    for root in [workspace.join("crates"), workspace.join("website")] {
        walk(&root, &mut |path, source| {
            let file = match syn::parse_file(source) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(format!("{}: {error}", path.display()));
                    return;
                }
            };
            audit_import_placement(path, &file.items, "crate", &mut violations);
        });
    }

    assert!(
        violations.is_empty(),
        "imports must appear before every other item in their module and never inside a function:\n{}",
        violations.join("\n")
    );
}

fn audit_import_placement(path: &Path, items: &[Item], scope: &str, violations: &mut Vec<String>) {
    let mut body_started = false;
    for item in items {
        match item {
            Item::Use(import) => {
                if body_started {
                    violations.push(format!(
                        "{}:{} ({scope}): import follows another item",
                        path.display(),
                        import.use_token.span.start().line
                    ));
                }
            }
            Item::ExternCrate(_) => {}
            _ => body_started = true,
        }

        let Item::Mod(module) = item else {
            continue;
        };
        let Some((_, nested)) = &module.content else {
            continue;
        };
        let nested_scope = format!("{scope}::{}", module.ident);
        audit_import_placement(path, nested, &nested_scope, violations);
    }

    let mut block_imports = BlockImports {
        path,
        scope,
        violations,
    };
    for item in items {
        if !matches!(item, Item::Mod(_) | Item::Use(_)) {
            block_imports.visit_item(item);
        }
    }
}

struct BlockImports<'a> {
    path: &'a Path,
    scope: &'a str,
    violations: &'a mut Vec<String>,
}

impl<'ast> Visit<'ast> for BlockImports<'_> {
    fn visit_block(&mut self, block: &'ast Block) {
        for statement in &block.stmts {
            let Stmt::Item(Item::Use(import)) = statement else {
                continue;
            };
            self.violations.push(format!(
                "{}:{} ({}): import inside a function or block",
                self.path.display(),
                import.use_token.span.start().line,
                self.scope
            ));
        }
        visit::visit_block(self, block);
    }
}

fn audit_imports(path: &Path, items: &[Item], scope: &str, violations: &mut Vec<String>) {
    let mut imports = BTreeMap::<String, Vec<Vec<String>>>::new();
    for item in items {
        if let Item::Use(item) = item {
            collect_imports(Vec::new(), &item.tree, &mut imports);
        }
    }

    let mut paths = QualifiedPaths::default();
    for item in items {
        if !matches!(item, Item::Use(_) | Item::Mod(_)) {
            paths.visit_item(item);
        }
    }

    for (name, imported_paths) in imports {
        for imported in imported_paths {
            if paths
                .0
                .iter()
                .any(|qualified| qualified.starts_with(&imported))
            {
                violations.push(format!(
                    "{} ({scope}): `{name}` is both imported and written as `{}`",
                    path.display(),
                    imported.join("::")
                ));
            }
        }
    }

    for item in items {
        let Item::Mod(module) = item else {
            continue;
        };
        let Some((_, items)) = &module.content else {
            continue;
        };
        let nested = format!("{scope}::{}", module.ident);
        audit_imports(path, items, &nested, violations);
    }
}

fn collect_imports(
    mut prefix: Vec<String>,
    tree: &UseTree,
    imports: &mut BTreeMap<String, Vec<Vec<String>>>,
) {
    match tree {
        UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            collect_imports(prefix, &path.tree, imports);
        }
        UseTree::Name(name) => {
            let local = name.ident.to_string();
            if local == "self" {
                if let Some(local) = prefix.last() {
                    imports.entry(local.clone()).or_default().push(prefix);
                }
                return;
            }
            prefix.push(local.clone());
            imports.entry(local).or_default().push(prefix);
        }
        UseTree::Group(group) => {
            for item in &group.items {
                collect_imports(prefix.clone(), item, imports);
            }
        }
        UseTree::Glob(_) | UseTree::Rename(_) => {}
    }
}

#[derive(Default)]
struct QualifiedPaths(Vec<Vec<String>>);

impl<'ast> Visit<'ast> for QualifiedPaths {
    fn visit_item_mod(&mut self, _module: &'ast syn::ItemMod) {}

    fn visit_item_use(&mut self, _item: &'ast syn::ItemUse) {}

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if path.segments.len() > 1 {
            self.0.push(
                path.segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect(),
            );
        }
        visit::visit_path(self, path);
    }
}
