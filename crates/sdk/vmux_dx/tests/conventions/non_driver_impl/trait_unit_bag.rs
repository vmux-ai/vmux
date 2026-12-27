use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, Expr, ExprLit, Fields, File, ImplItem, Item, ItemImpl, ItemTrait, Lit, Meta, Token,
    TraitItem, Type, Visibility,
};

use super::cross_file::resolve_owner_file;
use super::is_driver_source;
use crate::support::ast::{cfg_requires_test, is_platform_path, is_test_only_cfg_or_test};
use crate::support::workspace_index;

#[derive(Default)]
struct ParsedTraitFile {
    is_driver: bool,
    defined_types: BTreeSet<String>,
    unit_structs: BTreeSet<String>,
    traits: BTreeMap<String, TraitDefInfo>,
    trait_impls: Vec<TraitImplInfo>,
    os_gated_child_mods: BTreeSet<String>,
}

#[derive(Clone, Debug)]
struct TraitDefInfo {
    is_private: bool,
    default_methods: usize,
}

#[derive(Clone, Debug)]
struct TraitImplInfo {
    trait_name: String,
    self_type: String,
    explicit_remote: bool,
    methods: usize,
    has_os_cfg: bool,
}

#[test]
fn non_driver_unit_structs_do_not_add_private_or_non_divergent_trait_bags() {
    let violations: Vec<String> = collect_workspace_trait_unit_bags()
        .into_iter()
        .map(|((rel, target), count)| {
            format!("{rel} (`{target}`): trait-on-unit-struct method bag has {count} method(s)")
        })
        .collect();

    assert!(
        violations.is_empty(),
        "private, single-impl, or non-OS-divergent trait-on-unit-struct method bags are forbidden (VMX-987); keep domain logic in private Bevy systems and reserve platform traits for genuine OS-divergent shims:\n{}",
        violations.join("\n")
    );
}

#[test]
fn trait_unit_bag_flags_private_and_non_divergent_bags_and_allows_os_divergent_and_framework_traits()
 {
    let flagged = parse_fixture_crate(&[
        (
            "crates/demo/src/glass.rs",
            r#"
            struct Platform;
            trait GlassSupport {
                fn apply();
            }
            impl GlassSupport for Platform {
                fn apply() {}
            }
            "#,
        ),
        (
            "crates/demo/src/platform.rs",
            r#"
            pub(crate) struct HttpHost;
            pub(crate) trait HttpPlatform {
                fn bind();
                fn serve();
            }
            impl HttpPlatform for HttpHost {
                fn bind() {}
                fn serve() {}
            }
            "#,
        ),
    ]);
    let flagged_counts = collect_crate_trait_unit_bags("crates/demo", &flagged);
    assert_eq!(
        flagged_counts,
        BTreeMap::from([
            (
                (
                    "crates/demo/src/glass.rs".to_string(),
                    "GlassSupport::Platform".to_string(),
                ),
                1,
            ),
            (
                (
                    "crates/demo/src/platform.rs".to_string(),
                    "HttpPlatform::HttpHost".to_string(),
                ),
                2,
            ),
        ])
    );

    let allowed = parse_fixture_crate(&[
        (
            "crates/demo/src/platform.rs",
            r#"
            #[cfg(target_os = "macos")]
            mod macos;
            #[cfg(not(target_os = "macos"))]
            mod fallback;

            pub(crate) trait AccountPlatform {
                fn supported() -> bool;
            }
            "#,
        ),
        (
            "crates/demo/src/platform/macos.rs",
            r#"
            use super::AccountPlatform;
            pub(crate) struct Platform;
            impl AccountPlatform for Platform {
                fn supported() -> bool { true }
            }
            "#,
        ),
        (
            "crates/demo/src/platform/fallback.rs",
            r#"
            use super::AccountPlatform;
            pub(crate) struct Platform;
            impl AccountPlatform for Platform {
                fn supported() -> bool { false }
            }
            "#,
        ),
        (
            "crates/demo/src/plugin.rs",
            r#"
            struct DemoPlugin;
            impl Plugin for DemoPlugin {
                fn build(&self) {}
            }
            impl Default for DemoPlugin {
                fn default() -> Self { Self }
            }
            "#,
        ),
        (
            "crates/demo/src/work.rs",
            r#"
            pub(super) trait Work {
                fn run(self);
            }
            struct UnitWork;
            struct PayloadWork(u32);
            impl Work for UnitWork {
                fn run(self) {}
            }
            impl Work for PayloadWork {
                fn run(self) {}
            }
            "#,
        ),
    ]);
    assert!(collect_crate_trait_unit_bags("crates/demo", &allowed).is_empty());
}

fn parse_fixture_crate(sources: &[(&str, &str)]) -> BTreeMap<String, ParsedTraitFile> {
    let mut files = BTreeMap::new();
    for (rel, source) in sources {
        let parsed = syn::parse_file(source).expect("parse fixture");
        files.insert(
            (*rel).to_string(),
            parse_trait_file(&parsed, is_driver_source(Path::new(rel))),
        );
    }
    files
}

fn collect_workspace_trait_unit_bags() -> BTreeMap<(String, String), usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut crates: BTreeMap<String, BTreeMap<String, ParsedTraitFile>> = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            let parsed = parse_trait_file(file, is_driver_source(Path::new(&meta.rel_path)));
            crates
                .entry(meta.crate_root.clone())
                .or_default()
                .insert(meta.rel_path.clone(), parsed);
        }
        let mut counts = BTreeMap::new();
        for (crate_dir, files) in &crates {
            counts.extend(collect_crate_trait_unit_bags(crate_dir, files));
        }
        counts
    })
}

fn collect_crate_trait_unit_bags(
    crate_dir: &str,
    files: &BTreeMap<String, ParsedTraitFile>,
) -> BTreeMap<(String, String), usize> {
    let mut defs_by_type: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut unit_owners: BTreeSet<(String, String)> = BTreeSet::new();
    let mut os_gated_files: BTreeSet<String> = BTreeSet::new();
    let mut impl_count_by_trait: BTreeMap<String, usize> = BTreeMap::new();
    let mut os_divergent_impls_by_trait: BTreeMap<String, usize> = BTreeMap::new();

    for (rel, parsed) in files {
        for ty in &parsed.defined_types {
            defs_by_type
                .entry(ty.clone())
                .or_default()
                .insert(rel.clone());
        }
        for unit in &parsed.unit_structs {
            unit_owners.insert((rel.clone(), unit.clone()));
        }
        if let Some(parent_dir) = rel.strip_suffix(".rs") {
            for child in &parsed.os_gated_child_mods {
                let prefix = format!("{parent_dir}/{child}");
                for candidate in files.keys() {
                    if candidate == &format!("{prefix}.rs")
                        || candidate.starts_with(&format!("{prefix}/"))
                    {
                        os_gated_files.insert(candidate.clone());
                    }
                }
            }
        }
    }

    for (rel, parsed) in files {
        let file_is_os_gated = os_gated_files.contains(rel);
        for imp in &parsed.trait_impls {
            *impl_count_by_trait
                .entry(imp.trait_name.clone())
                .or_insert(0) += 1;
            if file_is_os_gated || imp.has_os_cfg {
                *os_divergent_impls_by_trait
                    .entry(imp.trait_name.clone())
                    .or_insert(0) += 1;
            }
        }
    }

    let mut counts = BTreeMap::new();
    for (rel, parsed) in files {
        if parsed.is_driver {
            continue;
        }
        let in_platform = is_platform_path(Path::new(rel));
        for imp in &parsed.trait_impls {
            if is_exempt_framework_trait(&imp.trait_name) {
                continue;
            }
            let owner = resolve_owner_file(
                crate_dir,
                rel,
                &imp.self_type,
                imp.explicit_remote,
                &defs_by_type,
            );
            if !unit_owners.contains(&(owner, imp.self_type.clone())) {
                continue;
            }
            let same_file_trait = parsed.traits.get(&imp.trait_name);
            let effective_methods = if imp.methods > 0 {
                imp.methods
            } else {
                same_file_trait.map_or(0, |info| info.default_methods)
            };
            if effective_methods == 0 {
                continue;
            }

            let is_private_same_file = same_file_trait.is_some_and(|info| info.is_private);
            let impl_count = impl_count_by_trait
                .get(&imp.trait_name)
                .copied()
                .unwrap_or(0);
            let os_divergent_count = os_divergent_impls_by_trait
                .get(&imp.trait_name)
                .copied()
                .unwrap_or(0);
            let has_os_divergence = os_divergent_count >= 2;
            let is_single_impl_same_file =
                same_file_trait.is_some() && impl_count <= 1 && !has_os_divergence;
            let is_non_divergent_platform = in_platform && !has_os_divergence;

            if is_private_same_file || is_single_impl_same_file || is_non_divergent_platform {
                let key = (
                    rel.clone(),
                    format!("{}::{}", imp.trait_name, imp.self_type),
                );
                *counts.entry(key).or_insert(0) += effective_methods;
            }
        }
    }
    counts
}

fn parse_trait_file(file: &File, is_driver: bool) -> ParsedTraitFile {
    let mut parsed = ParsedTraitFile {
        is_driver,
        ..Default::default()
    };
    if is_test_only_cfg_or_test(&file.attrs) {
        return parsed;
    }
    collect_items(&file.items, &mut parsed);
    parsed
}

fn collect_items(items: &[Item], parsed: &mut ParsedTraitFile) {
    for item in items {
        match item {
            Item::Mod(module) if !is_test_only_cfg_or_test(&module.attrs) => {
                if module.content.is_none() && attrs_reference_os_cfg(&module.attrs) {
                    parsed.os_gated_child_mods.insert(module.ident.to_string());
                } else if let Some((_, nested)) = &module.content {
                    collect_items(nested, parsed);
                }
            }
            Item::Struct(item_struct) if !is_test_only_cfg_or_test(&item_struct.attrs) => {
                let name = item_struct.ident.to_string();
                if matches!(item_struct.fields, Fields::Unit) {
                    parsed.unit_structs.insert(name.clone());
                }
                parsed.defined_types.insert(name);
            }
            Item::Enum(item_enum) if !is_test_only_cfg_or_test(&item_enum.attrs) => {
                parsed.defined_types.insert(item_enum.ident.to_string());
            }
            Item::Union(item_union) if !is_test_only_cfg_or_test(&item_union.attrs) => {
                parsed.defined_types.insert(item_union.ident.to_string());
            }
            Item::Type(item_type) if !is_test_only_cfg_or_test(&item_type.attrs) => {
                parsed.defined_types.insert(item_type.ident.to_string());
            }
            Item::Trait(item_trait) if !is_test_only_cfg_or_test(&item_trait.attrs) => {
                record_trait_def(item_trait, parsed);
            }
            Item::Impl(item_impl)
                if !is_test_only_cfg_or_test(&item_impl.attrs) && item_impl.trait_.is_some() =>
            {
                record_trait_impl(item_impl, parsed);
            }
            _ => {}
        }
    }
}

fn record_trait_def(item_trait: &ItemTrait, parsed: &mut ParsedTraitFile) {
    let default_methods = item_trait
        .items
        .iter()
        .filter(|member| {
            matches!(
                member,
                TraitItem::Fn(func)
                    if func.default.is_some() && !is_test_only_cfg_or_test(&func.attrs)
            )
        })
        .count();
    parsed.traits.insert(
        item_trait.ident.to_string(),
        TraitDefInfo {
            is_private: matches!(item_trait.vis, Visibility::Inherited),
            default_methods,
        },
    );
}

fn record_trait_impl(item_impl: &ItemImpl, parsed: &mut ParsedTraitFile) {
    let Some((_, trait_path, _)) = &item_impl.trait_ else {
        return;
    };
    let Some(trait_name) = trait_path
        .segments
        .last()
        .map(|segment| segment.ident.to_string())
    else {
        return;
    };
    let Some((self_type, explicit_remote)) = impl_type_target(&item_impl.self_ty) else {
        return;
    };
    let methods = item_impl
        .items
        .iter()
        .filter(|member| {
            matches!(
                member,
                ImplItem::Fn(func) if !is_test_only_cfg_or_test(&func.attrs)
            )
        })
        .count();
    parsed.trait_impls.push(TraitImplInfo {
        trait_name,
        self_type,
        explicit_remote,
        methods,
        has_os_cfg: attrs_reference_os_cfg(&item_impl.attrs),
    });
}

fn impl_type_target(ty: &Type) -> Option<(String, bool)> {
    match ty {
        Type::Path(path) => {
            let type_name = path.path.segments.last()?.ident.to_string();
            let first = path.path.segments.first().map(|s| s.ident.to_string());
            let remote =
                path.path.segments.len() > 1 && matches!(first.as_deref(), Some("super" | "crate"));
            Some((type_name, remote))
        }
        Type::Group(group) => impl_type_target(&group.elem),
        Type::Paren(paren) => impl_type_target(&paren.elem),
        _ => None,
    }
}

fn is_exempt_framework_trait(name: &str) -> bool {
    matches!(
        name,
        "Plugin"
            | "PluginGroup"
            | "Default"
            | "Clone"
            | "Copy"
            | "Debug"
            | "PartialEq"
            | "Eq"
            | "PartialOrd"
            | "Ord"
            | "Hash"
            | "Display"
            | "Error"
            | "Drop"
            | "Send"
            | "Sync"
            | "Unpin"
            | "Command"
            | "EntityCommand"
            | "Job"
            | "SystemParam"
            | "QueryData"
            | "QueryFilter"
            | "Component"
            | "Resource"
            | "Message"
            | "Event"
            | "EntityEvent"
            | "Bundle"
            | "FromWorld"
            | "FeatureManifest"
            | "PageManifest"
            | "UiState"
            | "UiEvent"
            | "From"
            | "TryFrom"
            | "Into"
            | "TryInto"
            | "FromStr"
            | "AsRef"
            | "AsMut"
            | "Borrow"
            | "BorrowMut"
            | "Deref"
            | "DerefMut"
            | "Serialize"
            | "Deserialize"
            | "Serializer"
            | "Deserializer"
            | "Visitor"
            | "Read"
            | "Write"
            | "Seek"
            | "BufRead"
            | "Iterator"
            | "IntoIterator"
            | "Future"
            | "IntoFuture"
            | "Wake"
            | "ScheduleLabel"
            | "SystemSet"
            | "States"
            | "SubStates"
            | "ComputedStates"
            | "FreelyMutableState"
            | "Reflect"
            | "FromReflect"
            | "TypePath"
            | "Asset"
            | "AssetLoader"
            | "AssetSaver"
            | "Parser"
            | "Args"
            | "Subcommand"
            | "ValueEnum"
    )
}

fn attrs_reference_os_cfg(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| attr_meta_references_os(&attr.meta))
}

fn attr_meta_references_os(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("cfg") {
        if items.len() == 1 && cfg_requires_test(&items[0]) {
            return false;
        }
        return items.iter().any(meta_references_os);
    }
    if list.path.is_ident("cfg_attr") {
        let Some(condition) = items.first() else {
            return false;
        };
        if cfg_requires_test(condition) {
            return false;
        }
        return meta_references_os(condition) || items.iter().skip(1).any(attr_meta_references_os);
    }
    false
}

fn meta_references_os(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path.is_ident("unix") || path.is_ident("windows"),
        Meta::NameValue(nv) => {
            let Expr::Lit(ExprLit {
                lit: Lit::Str(_), ..
            }) = &nv.value
            else {
                return false;
            };
            nv.path.is_ident("target_os")
                || nv.path.is_ident("target_family")
                || nv.path.is_ident("target_arch")
        }
        Meta::List(list) => {
            if !list.path.is_ident("all")
                && !list.path.is_ident("any")
                && !list.path.is_ident("not")
            {
                return false;
            }
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            let Ok(items) = parser.parse2(list.tokens.clone()) else {
                return false;
            };
            items.iter().any(meta_references_os)
        }
    }
}
