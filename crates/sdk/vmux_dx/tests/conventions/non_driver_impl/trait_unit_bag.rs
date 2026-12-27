use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use syn::{Fields, File, ImplItem, Item, ItemImpl, ItemTrait, TraitItem, Type, Visibility};

use super::cross_file::resolve_owner_file;
use super::is_driver_source;
use crate::support::ast::{is_platform_path, is_test_only_cfg_or_test};
use crate::support::ratchet::{
    assert_set_baseline_not_grown_vs_merge_base, evaluate_set_baseline_growth,
    parse_sorted_entries, read_baseline_file,
};
use crate::support::workspace_index;

const PLATFORM_UNIT_BAGS_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/platform_unit_bags.baseline";

#[derive(Default)]
struct ParsedTraitFile {
    is_driver: bool,
    defined_types: BTreeSet<String>,
    unit_structs: BTreeSet<String>,
    traits: BTreeMap<String, TraitDefInfo>,
    trait_impls: Vec<TraitImplInfo>,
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
}

#[derive(Default, Debug, PartialEq, Eq)]
struct TraitUnitBagAudit {
    non_platform: BTreeMap<(String, String), usize>,
    platform: BTreeSet<String>,
}

#[test]
fn non_driver_unit_structs_do_not_add_private_or_non_divergent_trait_bags() {
    let violations: Vec<String> = collect_workspace_trait_unit_bags()
        .non_platform
        .into_iter()
        .map(|((rel, target), count)| {
            format!("{rel} (`{target}`): trait-on-unit-struct method bag has {count} method(s)")
        })
        .collect();

    assert!(
        violations.is_empty(),
        "private or single-impl trait-on-unit-struct method bags are forbidden (VMX-987); keep domain logic in private Bevy systems:\n{}",
        violations.join("\n")
    );
}

#[test]
fn platform_unit_bags_do_not_exceed_baseline() {
    let baseline = parse_sorted_entries(
        &read_baseline_file(PLATFORM_UNIT_BAGS_BASELINE_REL_PATH),
        false,
        validate_platform_unit_bag_entry,
    )
    .expect("valid platform_unit_bags.baseline");
    let current = collect_workspace_trait_unit_bags().platform;
    let (added, stale) = evaluate_platform_unit_bag_ratchet(&current, &baseline);

    assert!(
        added.is_empty(),
        "new unit-struct trait-impl bags (`struct Platform;` / `struct Host;`) inside src/platform.rs or src/platform/** are banned; replace with OS-gated `Platform*Plugin` + private Bevy systems (shrink-only baseline in {PLATFORM_UNIT_BAGS_BASELINE_REL_PATH}):\n{}",
        added.join("\n")
    );
    assert!(
        stale.is_empty(),
        "stale entries in {PLATFORM_UNIT_BAGS_BASELINE_REL_PATH}; remove deleted/migrated platform unit-struct bags so the shrink-only baseline strictly shrinks:\n{}",
        stale.join("\n")
    );
}

#[test]
fn platform_unit_bags_baseline_is_sorted_valid_and_does_not_grow() {
    assert_set_baseline_not_grown_vs_merge_base(
        PLATFORM_UNIT_BAGS_BASELINE_REL_PATH,
        false,
        true,
        validate_platform_unit_bag_entry,
    );
}

#[test]
fn trait_unit_bag_flags_private_and_platform_bags_and_allows_plugins_and_framework_traits() {
    let fixture = parse_fixture_crate(&[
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
            #[cfg(target_os = "macos")]
            mod macos;
            #[cfg(not(target_os = "macos"))]
            mod fallback;

            pub(crate) struct HttpHost;
            pub(crate) trait HttpPlatform {
                fn bind();
                fn serve();
            }
            impl HttpPlatform for HttpHost {
                fn bind() {}
                fn serve() {}
            }

            pub(crate) trait AccountPlatform {
                fn supported() -> bool { false }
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

            pub(crate) struct PlatformFooPlugin;
            impl Plugin for PlatformFooPlugin {
                fn build(&self, _app: &mut App) {}
            }
            "#,
        ),
        (
            "crates/demo/src/platform/fallback.rs",
            r#"
            use super::AccountPlatform;
            pub(crate) struct Platform;
            impl AccountPlatform for Platform {}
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
    let audit = collect_crate_trait_unit_bags("crates/demo", &fixture);
    assert_eq!(
        audit.non_platform,
        BTreeMap::from([(
            (
                "crates/demo/src/glass.rs".to_string(),
                "GlassSupport::Platform".to_string(),
            ),
            1,
        )])
    );
    assert_eq!(
        audit.platform,
        BTreeSet::from([
            "crates/demo/src/platform.rs|HttpPlatform::HttpHost".to_string(),
            "crates/demo/src/platform/fallback.rs|AccountPlatform::Platform".to_string(),
            "crates/demo/src/platform/macos.rs|AccountPlatform::Platform".to_string(),
        ])
    );

    let baseline = parse_sorted_entries(
        "crates/demo/src/platform/fallback.rs|AccountPlatform::Platform\ncrates/demo/src/platform/macos.rs|AccountPlatform::Platform\n",
        false,
        validate_platform_unit_bag_entry,
    )
    .expect("valid baseline");
    let (added, stale) = evaluate_platform_unit_bag_ratchet(&audit.platform, &baseline);
    assert_eq!(
        added,
        vec!["crates/demo/src/platform.rs|HttpPlatform::HttpHost".to_string()]
    );
    assert!(stale.is_empty());

    let shrunk =
        BTreeSet::from(["crates/demo/src/platform/macos.rs|AccountPlatform::Platform".to_string()]);
    let (shrunk_added, shrunk_stale) = evaluate_platform_unit_bag_ratchet(&shrunk, &baseline);
    assert!(shrunk_added.is_empty());
    assert_eq!(
        shrunk_stale,
        vec!["crates/demo/src/platform/fallback.rs|AccountPlatform::Platform".to_string()]
    );
    assert!(evaluate_set_baseline_growth(&shrunk, &baseline, true).is_empty());
    assert_eq!(
        evaluate_set_baseline_growth(&audit.platform, &baseline, true),
        vec!["crates/demo/src/platform.rs|HttpPlatform::HttpHost: new baseline entry".to_string()]
    );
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

fn collect_workspace_trait_unit_bags() -> TraitUnitBagAudit {
    workspace_index().with_parsed_files(|workspace| {
        let mut crates: BTreeMap<String, BTreeMap<String, ParsedTraitFile>> = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            let parsed = parse_trait_file(file, is_driver_source(Path::new(&meta.rel_path)));
            crates
                .entry(meta.crate_root.clone())
                .or_default()
                .insert(meta.rel_path.clone(), parsed);
        }
        let mut audit = TraitUnitBagAudit::default();
        for (crate_dir, files) in &crates {
            let crate_audit = collect_crate_trait_unit_bags(crate_dir, files);
            audit.non_platform.extend(crate_audit.non_platform);
            audit.platform.extend(crate_audit.platform);
        }
        audit
    })
}

fn collect_crate_trait_unit_bags(
    crate_dir: &str,
    files: &BTreeMap<String, ParsedTraitFile>,
) -> TraitUnitBagAudit {
    let mut defs_by_type: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut unit_owners: BTreeSet<(String, String)> = BTreeSet::new();
    let mut impl_count_by_trait: BTreeMap<String, usize> = BTreeMap::new();
    let mut default_methods_by_trait: BTreeMap<String, usize> = BTreeMap::new();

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
        for (trait_name, info) in &parsed.traits {
            let entry = default_methods_by_trait
                .entry(trait_name.clone())
                .or_insert(0);
            *entry = (*entry).max(info.default_methods);
        }
        for imp in &parsed.trait_impls {
            *impl_count_by_trait
                .entry(imp.trait_name.clone())
                .or_insert(0) += 1;
        }
    }

    let mut audit = TraitUnitBagAudit::default();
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
                same_file_trait
                    .map(|info| info.default_methods)
                    .or_else(|| default_methods_by_trait.get(&imp.trait_name).copied())
                    .unwrap_or(0)
            };
            if effective_methods == 0 {
                continue;
            }

            if in_platform {
                audit
                    .platform
                    .insert(format!("{rel}|{}::{}", imp.trait_name, imp.self_type));
                continue;
            }

            let is_private_same_file = same_file_trait.is_some_and(|info| info.is_private);
            let impl_count = impl_count_by_trait
                .get(&imp.trait_name)
                .copied()
                .unwrap_or(0);
            let is_single_impl_same_file = same_file_trait.is_some() && impl_count <= 1;

            if is_private_same_file || is_single_impl_same_file {
                let key = (
                    rel.clone(),
                    format!("{}::{}", imp.trait_name, imp.self_type),
                );
                *audit.non_platform.entry(key).or_insert(0) += effective_methods;
            }
        }
    }
    audit
}

fn evaluate_platform_unit_bag_ratchet(
    current: &BTreeSet<String>,
    baseline: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let added = current.difference(baseline).cloned().collect();
    let stale = baseline.difference(current).cloned().collect();
    (added, stale)
}

fn validate_platform_unit_bag_entry(entry: &str) -> Result<(), String> {
    let Some((rel, target)) = entry.split_once('|') else {
        return Err(format!(
            "invalid platform unit-bag entry `{entry}` (expected `<rel_path>|<TraitName>::<TypeName>`)"
        ));
    };
    if !rel.starts_with("crates/") || !rel.ends_with(".rs") || !is_platform_path(Path::new(rel)) {
        return Err(format!(
            "invalid platform unit-bag path `{rel}` (expected `crates/**/src/platform*.rs`)"
        ));
    }
    let Some((trait_name, type_name)) = target.split_once("::") else {
        return Err(format!(
            "invalid platform unit-bag target `{target}` in `{entry}` (expected `<TraitName>::<TypeName>`)"
        ));
    };
    if trait_name.is_empty()
        || type_name.is_empty()
        || target.contains('|')
        || type_name.contains("::")
        || target.chars().any(char::is_whitespace)
    {
        return Err(format!(
            "invalid platform unit-bag target `{target}` in `{entry}`"
        ));
    }
    Ok(())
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
                if let Some((_, nested)) = &module.content {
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
