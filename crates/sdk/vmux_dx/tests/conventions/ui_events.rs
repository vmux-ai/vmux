use std::collections::BTreeSet;
use std::fs;

use syn::visit::{self, Visit};
use syn::{Expr, ExprCall};
use vmux_feature::manifest::{FeatureManifest, ManifestLocation};

use super::{Workspace, walk};

#[test]
fn ui_events_are_declared_in_the_owning_feature_page_manifest() {
    let root = Workspace::current().0.join("crates");
    let mut violations = Vec::new();
    for group in ["product/feature", "product", "sdk"] {
        let entries = fs::read_dir(root.join(group)).expect("feature/sdk crates");
        for entry in entries.flatten() {
            let crate_dir = entry.path();
            let manifest_path = match ManifestLocation::try_from(crate_dir.as_path()) {
                Ok(ManifestLocation(Some(path))) => path,
                Ok(ManifestLocation(None)) => continue,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let source = fs::read_to_string(&manifest_path).expect("read feature manifest");
            let manifest = FeatureManifest::try_parse(&source).expect("parse feature manifest");
            if manifest.pages.is_empty() {
                continue;
            }
            let permissions = manifest
                .pages
                .into_iter()
                .flat_map(|page| page.permissions)
                .collect::<BTreeSet<_>>();
            let mut sends = UiSends::default();
            for path in [crate_dir.join("src/ui.rs"), crate_dir.join("src/ui")] {
                walk(&path, &mut |_, source| {
                    let Ok(file) = syn::parse_file(source) else {
                        return;
                    };
                    sends.visit_file(&file);
                });
            }
            for event in sends.0.difference(&permissions) {
                violations.push(format!("{}: {event}", manifest_path.display()));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "UI events sent by a feature must be declared in one of its page manifests:\n{}",
        violations.join("\n")
    );
}

#[derive(Default)]
struct UiSends(BTreeSet<String>);

impl<'ast> Visit<'ast> for UiSends {
    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        let Expr::Path(function) = call.func.as_ref() else {
            visit::visit_expr_call(self, call);
            return;
        };
        if function
            .path
            .segments
            .last()
            .is_none_or(|part| part.ident != "send")
        {
            visit::visit_expr_call(self, call);
            return;
        }
        if let Some(event) = call.args.first().and_then(sent_type)
            && event.starts_with(|character: char| character.is_ascii_uppercase())
        {
            self.0.insert(event);
        }
        visit::visit_expr_call(self, call);
    }
}

fn sent_type(expression: &Expr) -> Option<String> {
    match expression {
        Expr::Call(call) => {
            let Expr::Path(function) = call.func.as_ref() else {
                return None;
            };
            function
                .path
                .segments
                .iter()
                .rev()
                .nth(1)
                .map(|part| part.ident.to_string())
        }
        Expr::Group(group) => sent_type(&group.expr),
        Expr::Paren(paren) => sent_type(&paren.expr),
        Expr::Path(path) => path.path.segments.last().map(|part| part.ident.to_string()),
        Expr::Reference(reference) => sent_type(&reference.expr),
        Expr::Struct(value) => value
            .path
            .segments
            .last()
            .map(|part| part.ident.to_string()),
        _ => None,
    }
}
