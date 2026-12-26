use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, File, FnArg, GenericArgument, Item, ItemFn, Meta, PathArguments, ReturnType, Token,
    Type,
};

use super::Workspace;

const BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/system_composability.baseline";
const MAX_SYSTEM_PARAMS: usize = 8;
const MAX_SYSTEM_MESSAGE_READERS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ComposabilityKind {
    MessageReaders,
    Params,
}

impl ComposabilityKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::MessageReaders => "message_readers",
            Self::Params => "params",
        }
    }

    fn limit(self) -> usize {
        match self {
            Self::MessageReaders => MAX_SYSTEM_MESSAGE_READERS,
            Self::Params => MAX_SYSTEM_PARAMS,
        }
    }

    fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "message_readers" => Ok(Self::MessageReaders),
            "params" => Ok(Self::Params),
            _ => Err(format!(
                "unknown composability kind `{raw}` (expected `params` or `message_readers`)"
            )),
        }
    }
}

type BaselineKey = (String, String, ComposabilityKind);

#[test]
fn bevy_systems_stay_within_composability_limits() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_text).expect("valid system_composability.baseline");
    let current = collect_workspace_system_composability(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "Bevy systems must have <= {MAX_SYSTEM_PARAMS} parameters and <= {MAX_SYSTEM_MESSAGE_READERS} MessageReader(s) (VMX-990); split into smaller parallel systems or cohesive SystemParam capabilities:\n{}",
        violations.join("\n")
    );
}

#[test]
fn system_composability_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current = parse_baseline(&current_text).expect("valid system_composability.baseline");

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base system_composability.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn system_composability_allows_clean_systems_helpers_impls_components_and_tests() {
    let clean_source = r#"
        fn clean_eight_params(
            mut commands: Commands,
            q1: Query<&A>,
            q2: Single<&B>,
            r1: Res<C>,
            r2: ResMut<D>,
            mr1: MessageReader<E>,
            mr2: MessageReader<F>,
            local: Local<bool>,
        ) {}

        fn clean_observer(
            trigger: On<MyEvent>,
            mut commands: Commands,
            r1: NonSend<A>,
            r2: NonSendMut<B>,
            ew: EventWriter<C>,
            er: EventReader<D>,
            mw: MessageWriter<E>,
            opt: Option<Res<F>>,
        ) {}

        fn helper_with_references(
            commands: &mut Commands,
            q: &Query<&A>,
            a: u32,
            b: u32,
            c: u32,
            d: u32,
            e: u32,
            f: u32,
            g: u32,
            h: u32,
        ) {}

        fn plain_non_bevy_fn(
            a: u32,
            b: u32,
            c: u32,
            d: u32,
            e: u32,
            f: u32,
            g: u32,
            h: u32,
            i: u32,
        ) {}

        #[component]
        fn DioxusComponent(
            a: Query<&A>,
            b: u32,
            c: u32,
            d: u32,
            e: u32,
            f: u32,
            g: u32,
            h: u32,
            i: u32,
        ) -> Element {
            todo!()
        }

        fn element_returning_fn(
            a: Res<A>,
            b: u32,
            c: u32,
            d: u32,
            e: u32,
            f: u32,
            g: u32,
            h: u32,
            i: u32,
        ) -> dioxus::prelude::Element {
            todo!()
        }

        struct Container;

        impl Container {
            fn impl_method_ignored(
                mut commands: Commands,
                r1: MessageReader<A>,
                r2: MessageReader<B>,
                r3: MessageReader<C>,
                a: Res<D>,
                b: Res<E>,
                c: Res<F>,
                d: Res<G>,
                e: Res<H>,
            ) {}
        }

        #[cfg(test)]
        fn test_cfg_system(
            mut commands: Commands,
            r1: MessageReader<A>,
            r2: MessageReader<B>,
            r3: MessageReader<C>,
            a: Res<D>,
            b: Res<E>,
            c: Res<F>,
            d: Res<G>,
            e: Res<H>,
        ) {}

        #[cfg(test)]
        mod tests {
            fn in_test_mod(
                mut commands: Commands,
                r1: MessageReader<A>,
                r2: MessageReader<B>,
                r3: MessageReader<C>,
                a: Res<D>,
                b: Res<E>,
                c: Res<F>,
                d: Res<G>,
                e: Res<H>,
            ) {}
        }
    "#;
    let file = syn::parse_file(clean_source).expect("parse clean fixture");
    assert!(collect_file_composability(&file).is_empty());

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        fn test_file_system(
            r1: MessageReader<A>,
            r2: MessageReader<B>,
            r3: MessageReader<C>,
            a: Res<D>,
            b: Res<E>,
            c: Res<F>,
            d: Res<G>,
            e: Res<H>,
            f: Res<I>,
        ) {}
        "#,
    )
    .expect("parse test-only file");
    assert!(collect_file_composability(&test_only_file).is_empty());
}

#[test]
fn system_composability_flags_too_many_params_and_message_readers() {
    let flagged_source = r#"
        fn nine_params(
            mut commands: Commands,
            q1: Query<&A>,
            q2: Query<&B>,
            r1: Res<C>,
            r2: ResMut<D>,
            l1: Local<u32>,
            mw: MessageWriter<E>,
            opt: Option<Res<F>>,
            single: Single<&G>,
        ) {}

        fn three_readers(
            r1: MessageReader<A>,
            r2: Option<MessageReader<B>>,
            r3: bevy_ecs::message::MessageReader<C>,
        ) {}

        mod nested {
            fn both_limits_exceeded(
                trigger: On<MyEvent>,
                r1: MessageReader<A>,
                r2: MessageReader<B>,
                r3: MessageReader<C>,
                r4: ParamSet<(MessageReader<D>, Query<&E>)>,
                a: Res<F>,
                b: Res<G>,
                c: Res<H>,
                d: Res<I>,
                e: Res<J>,
            ) {}
        }
    "#;
    let file = syn::parse_file(flagged_source).expect("parse flagged fixture");
    let counts = collect_file_composability(&file);
    assert_eq!(
        counts,
        BTreeMap::from([
            (
                (
                    "both_limits_exceeded".to_string(),
                    ComposabilityKind::MessageReaders
                ),
                4
            ),
            (
                (
                    "both_limits_exceeded".to_string(),
                    ComposabilityKind::Params
                ),
                10
            ),
            (("nine_params".to_string(), ComposabilityKind::Params), 9),
            (
                (
                    "three_readers".to_string(),
                    ComposabilityKind::MessageReaders
                ),
                3
            ),
        ])
    );

    let empty = BTreeMap::new();
    let current = counts
        .into_iter()
        .map(|((fn_name, kind), count)| {
            (("crates/demo/src/lib.rs".to_string(), fn_name, kind), count)
        })
        .collect();
    let violations = evaluate_source_ratchet(&current, &empty);
    assert_eq!(violations.len(), 4);
}

#[test]
fn system_composability_ratchet_allows_shrinking_and_rejects_growth() {
    let baseline = parse_baseline(
        "crates/a/src/sys.rs|alpha|message_readers|4\n\
         crates/a/src/sys.rs|alpha|params|11\n\
         crates/b/src/sys.rs|beta|params|9\n",
    )
    .expect("valid baseline");

    let shrunk_current = BTreeMap::from([
        (
            (
                "crates/a/src/sys.rs".to_string(),
                "alpha".to_string(),
                ComposabilityKind::Params,
            ),
            10,
        ),
        (
            (
                "crates/a/src/sys.rs".to_string(),
                "alpha".to_string(),
                ComposabilityKind::MessageReaders,
            ),
            3,
        ),
    ]);
    assert!(evaluate_source_ratchet(&shrunk_current, &baseline).is_empty());

    let grown_current = BTreeMap::from([
        (
            (
                "crates/a/src/sys.rs".to_string(),
                "alpha".to_string(),
                ComposabilityKind::Params,
            ),
            12,
        ),
        (
            (
                "crates/c/src/new.rs".to_string(),
                "gamma".to_string(),
                ComposabilityKind::MessageReaders,
            ),
            3,
        ),
    ]);
    let violations = evaluate_source_ratchet(&grown_current, &baseline);
    assert_eq!(violations.len(), 2);
    assert!(
        violations.iter().any(|v| v.contains("crates/a/src/sys.rs")
            && v.contains("alpha")
            && v.contains("params"))
    );
    assert!(violations.iter().any(|v| v.contains("crates/c/src/new.rs")
        && v.contains("gamma")
        && v.contains("message_readers")));

    let shrunk_baseline =
        parse_baseline("crates/a/src/sys.rs|alpha|params|10\n").expect("valid shrunk baseline");
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/a/src/sys.rs|alpha|message_readers|4\n\
         crates/a/src/sys.rs|alpha|params|12\n\
         crates/b/src/sys.rs|beta|params|9\n\
         crates/c/src/new.rs|gamma|message_readers|3\n",
    )
    .expect("valid grown baseline");
    let growth = evaluate_baseline_growth(&grown_baseline, &baseline);
    assert_eq!(growth.len(), 2);

    assert!(
        parse_baseline("crates/b/src/a.rs|b|params|9\ncrates/a/src/a.rs|a|params|9\n").is_err()
    );
    assert!(
        parse_baseline("crates/a/src/a.rs|a|params|9\ncrates/a/src/a.rs|a|message_readers|3\n")
            .is_err()
    );
    assert!(
        parse_baseline("crates/a/src/a.rs|a|params|9\ncrates/a/src/a.rs|a|params|9\n").is_err()
    );
    assert!(parse_baseline("crates/a/src/a.rs|a|params|8\n").is_err());
    assert!(parse_baseline("crates/a/src/a.rs|a|message_readers|2\n").is_err());
    assert!(parse_baseline("crates/a/src/a.rs|a|unknown|9\n").is_err());
    assert!(parse_baseline("crates/a/src/a.rs|a|9\n").is_err());
}

fn collect_workspace_system_composability(root: &Path) -> BTreeMap<BaselineKey, usize> {
    let mut counts = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        for ((fn_name, kind), count) in collect_file_composability(&file) {
            counts
                .entry((rel.clone(), fn_name, kind))
                .and_modify(|existing: &mut usize| *existing = (*existing).max(count))
                .or_insert(count);
        }
    });
    counts
}

fn collect_file_composability(file: &File) -> BTreeMap<(String, ComposabilityKind), usize> {
    let mut counts = BTreeMap::new();
    if is_test_only_cfg(&file.attrs) {
        return counts;
    }
    collect_module_items(&file.items, &mut counts);
    counts
}

fn collect_module_items(items: &[Item], counts: &mut BTreeMap<(String, ComposabilityKind), usize>) {
    for item in items {
        match item {
            Item::Fn(func) => {
                if let Some((params, message_readers)) = analyze_system_fn(func) {
                    let name = func.sig.ident.to_string();
                    if params > MAX_SYSTEM_PARAMS {
                        counts
                            .entry((name.clone(), ComposabilityKind::Params))
                            .and_modify(|existing| *existing = (*existing).max(params))
                            .or_insert(params);
                    }
                    if message_readers > MAX_SYSTEM_MESSAGE_READERS {
                        counts
                            .entry((name, ComposabilityKind::MessageReaders))
                            .and_modify(|existing| *existing = (*existing).max(message_readers))
                            .or_insert(message_readers);
                    }
                }
            }
            Item::Mod(module) => {
                if is_test_only_cfg(&module.attrs) || has_test_attr(&module.attrs) {
                    continue;
                }
                if let Some((_, nested)) = &module.content {
                    collect_module_items(nested, counts);
                }
            }
            _ => {}
        }
    }
}

fn analyze_system_fn(func: &ItemFn) -> Option<(usize, usize)> {
    if is_test_only_cfg(&func.attrs)
        || has_test_attr(&func.attrs)
        || func.sig.asyncness.is_some()
        || returns_element(&func.sig.output)
        || has_component_attr(&func.attrs)
    {
        return None;
    }

    let mut has_bevy_param = false;
    let mut param_count = 0usize;
    let mut message_readers = 0usize;

    for arg in &func.sig.inputs {
        match arg {
            FnArg::Receiver(_) => return None,
            FnArg::Typed(pat_type) => {
                if is_test_only_cfg(&pat_type.attrs) {
                    continue;
                }
                if is_reference_type(&pat_type.ty) {
                    return None;
                }
                param_count += 1;
                if type_has_bevy_system_param(&pat_type.ty) {
                    has_bevy_param = true;
                }
                message_readers += count_message_readers(&pat_type.ty);
            }
        }
    }

    if !has_bevy_param {
        return None;
    }

    Some((param_count, message_readers))
}

fn returns_element(output: &ReturnType) -> bool {
    let ReturnType::Type(_, ty) = output else {
        return false;
    };
    match ty.as_ref() {
        Type::Path(type_path) => type_path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "Element"),
        _ => false,
    }
}

fn has_component_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "component")
    })
}

fn is_reference_type(ty: &Type) -> bool {
    match ty {
        Type::Reference(_) => true,
        Type::Group(group) => is_reference_type(&group.elem),
        Type::Paren(paren) => is_reference_type(&paren.elem),
        _ => false,
    }
}

fn type_has_bevy_system_param(ty: &Type) -> bool {
    match ty {
        Type::Group(group) => type_has_bevy_system_param(&group.elem),
        Type::Paren(paren) => type_has_bevy_system_param(&paren.elem),
        Type::Tuple(tuple) => tuple.elems.iter().any(type_has_bevy_system_param),
        Type::Path(type_path) => {
            let Some(segment) = type_path.path.segments.last() else {
                return false;
            };
            if matches!(
                segment.ident.to_string().as_str(),
                "Query"
                    | "Single"
                    | "Populated"
                    | "Commands"
                    | "Res"
                    | "ResMut"
                    | "MessageReader"
                    | "PopulatedMessageReader"
                    | "MessageWriter"
                    | "MessageMutator"
                    | "EventReader"
                    | "EventWriter"
                    | "Local"
                    | "NonSend"
                    | "NonSendMut"
            ) {
                return true;
            }
            if segment.ident == "On"
                && matches!(segment.arguments, PathArguments::AngleBracketed(_))
            {
                return true;
            }
            if matches!(
                segment.ident.to_string().as_str(),
                "Option" | "ParamSet" | "If" | "StaticSystemParam"
            ) && let PathArguments::AngleBracketed(args) = &segment.arguments
            {
                return args.args.iter().any(|arg| match arg {
                    GenericArgument::Type(inner) => type_has_bevy_system_param(inner),
                    _ => false,
                });
            }
            false
        }
        _ => false,
    }
}

fn count_message_readers(ty: &Type) -> usize {
    match ty {
        Type::Group(group) => count_message_readers(&group.elem),
        Type::Paren(paren) => count_message_readers(&paren.elem),
        Type::Tuple(tuple) => tuple.elems.iter().map(count_message_readers).sum(),
        Type::Path(type_path) => {
            let Some(segment) = type_path.path.segments.last() else {
                return 0;
            };
            if matches!(
                segment.ident.to_string().as_str(),
                "MessageReader" | "PopulatedMessageReader"
            ) {
                return 1;
            }
            if matches!(
                segment.ident.to_string().as_str(),
                "Option" | "ParamSet" | "If" | "StaticSystemParam"
            ) && let PathArguments::AngleBracketed(args) = &segment.arguments
            {
                return args
                    .args
                    .iter()
                    .map(|arg| match arg {
                        GenericArgument::Type(inner) => count_message_readers(inner),
                        _ => 0,
                    })
                    .sum();
            }
            0
        }
        _ => 0,
    }
}

fn evaluate_source_ratchet(
    current: &BTreeMap<BaselineKey, usize>,
    baseline: &BTreeMap<BaselineKey, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        let allowed = baseline.get(key).copied().unwrap_or(key.2.limit());
        if count > allowed {
            violations.push(format!(
                "{}|{}|{}|{} (baseline allows {allowed})",
                key.0,
                key.1,
                key.2.as_str(),
                count
            ));
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeMap<BaselineKey, usize>,
    base: &BTreeMap<BaselineKey, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        match base.get(key).copied() {
            None => violations.push(format!(
                "{}|{}|{}|{count}: new baseline entry",
                key.0,
                key.1,
                key.2.as_str()
            )),
            Some(base_count) if count > base_count => violations.push(format!(
                "{}|{}|{}: baseline count increased from {base_count} to {count}",
                key.0,
                key.1,
                key.2.as_str()
            )),
            Some(_) => {}
        }
    }
    violations
}

fn parse_baseline(content: &str) -> Result<BTreeMap<BaselineKey, usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 4 || parts[0].is_empty() || parts[1].is_empty() {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<fn_name>|<kind>|<count>`)",
                index + 1
            ));
        }
        let path = parts[0];
        let fn_name = parts[1];
        let kind = ComposabilityKind::parse(parts[2])
            .map_err(|error| format!("line {}: {error} in `{line}`", index + 1))?;
        let count: usize = parts[3].parse().map_err(|_| {
            format!(
                "line {}: invalid count `{}` in `{line}`",
                index + 1,
                parts[3]
            )
        })?;
        if count <= kind.limit() {
            return Err(format!(
                "line {}: baseline count must be > {} for `{path}|{fn_name}|{}`",
                index + 1,
                kind.limit(),
                kind.as_str()
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(line);
        let key = (path.to_string(), fn_name.to_string(), kind);
        if entries.insert(key, count).is_some() {
            return Err(format!(
                "line {}: duplicate baseline key `{path}|{fn_name}|{}`",
                index + 1,
                kind.as_str()
            ));
        }
    }
    Ok(entries)
}

fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let base_ref = resolve_base_ref(root);
    let output = Command::new("git")
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    if output.status.success() {
        return String::from_utf8(output.stdout).ok();
    }
    None
}

fn resolve_base_ref(root: &Path) -> String {
    Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("origin/main"))
}

fn has_test_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "test")
    })
}

fn is_test_only_cfg(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        items.len() == 1 && cfg_requires_test(&items[0])
    })
}

fn cfg_requires_test(meta: &Meta) -> bool {
    if meta.path().is_ident("test") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    if list.path.is_ident("not") {
        return false;
    }
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("all") {
        return items.iter().any(cfg_requires_test);
    }
    if list.path.is_ident("any") {
        return !items.is_empty() && items.iter().all(cfg_requires_test);
    }
    false
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(
                name,
                "target" | "tests" | "examples" | "benches" | "patches" | "lints"
            ) {
                continue;
            }
            walk_production_sources(&path, root, visit_file);
            continue;
        }
        if !name.ends_with(".rs")
            || name == "build.rs"
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if let Ok(source) = fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}
