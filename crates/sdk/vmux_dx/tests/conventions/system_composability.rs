use std::collections::BTreeMap;

use syn::{Attribute, File, FnArg, GenericArgument, Item, ItemFn, PathArguments, ReturnType, Type};

use super::support::ast::{has_test_attr, is_test_only_cfg};
use super::support::workspace_index;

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
}

type ComposabilityKey = (String, String, ComposabilityKind);

#[test]
fn bevy_systems_stay_within_composability_limits() {
    let violations: Vec<String> = collect_workspace_system_composability()
        .into_iter()
        .map(|((rel, fn_name, kind), count)| {
            format!(
                "{rel}|{fn_name}|{}|{count} (max {})",
                kind.as_str(),
                kind.limit()
            )
        })
        .collect();

    assert!(
        violations.is_empty(),
        "Bevy systems must have <= {MAX_SYSTEM_PARAMS} parameters and <= {MAX_SYSTEM_MESSAGE_READERS} MessageReader(s) (VMX-990); split into smaller parallel systems or cohesive SystemParam capabilities:\n{}",
        violations.join("\n")
    );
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
}

fn collect_workspace_system_composability() -> BTreeMap<ComposabilityKey, usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut counts = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            for ((fn_name, kind), count) in collect_file_composability(file) {
                counts
                    .entry((meta.rel_path.clone(), fn_name, kind))
                    .and_modify(|existing: &mut usize| *existing = (*existing).max(count))
                    .or_insert(count);
            }
        }
        counts
    })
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

    has_bevy_param.then_some((param_count, message_readers))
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
