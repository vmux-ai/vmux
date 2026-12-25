use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use rustc_errors::DiagDecorator;
use rustc_hir::def::DefKind;
use rustc_hir::def_id::{DefId, LOCAL_CRATE};
use rustc_hir::{Expr, ExprKind};
use rustc_infer::infer::TyCtxtInferExt;
use rustc_lint::LateContext;
use rustc_middle::ty::{
    AliasTyKind, AssocItem, AssocKind, ClauseKind, Mutability, Ty, TyKind, TypingEnv,
};
use rustc_trait_selection::traits::type_known_to_meet_bound_modulo_regions;

use crate::VMUX_ECS_PURE_DATA;
use crate::ownership::Ownership;

static REF_WRAPPER_BASELINE: OnceLock<HashSet<&'static str>> = OnceLock::new();

#[derive(Default)]
struct EcsTraits {
    bundle: Option<DefId>,
    data: Vec<DefId>,
    excluded: Vec<DefId>,
}

#[derive(Default)]
pub(super) struct PureData {
    driver_spawns: HashMap<DefId, Vec<rustc_span::Span>>,
    reported: HashSet<(DefId, &'static str)>,
}

impl PureData {
    fn ref_wrapper_baseline() -> &'static HashSet<&'static str> {
        REF_WRAPPER_BASELINE.get_or_init(|| {
            include_str!("../ref_wrapper.baseline")
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect()
        })
    }

    fn is_baseline_ref_wrapper(key: &str) -> bool {
        Self::ref_wrapper_baseline().contains(key)
    }

    fn current_crate_name(cx: &LateContext<'_>) -> String {
        cx.tcx.crate_name(LOCAL_CRATE).as_str().to_owned()
    }

    pub(super) fn is_active_crate(cx: &LateContext<'_>) -> bool {
        let package = std::env::var("CARGO_PKG_NAME")
            .unwrap_or_else(|_| cx.tcx.crate_name(LOCAL_CRATE).as_str().to_owned());
        let local_crate = cx.tcx.crate_name(LOCAL_CRATE);
        let cargo_crate = std::env::var("CARGO_CRATE_NAME").unwrap_or_default();
        !cx.tcx.sess.opts.test
            && !Ownership::is_exempt_package(&package)
            && !local_crate.as_str().starts_with("build_script_")
            && !cargo_crate.starts_with("build_script_")
    }

    pub(super) fn check_expr<'tcx>(
        &mut self,
        cx: &LateContext<'tcx>,
        expression: &'tcx Expr<'tcx>,
    ) {
        if expression.span.from_expansion() || !Self::is_active_crate(cx) {
            return;
        }
        let caller = expression.hir_id.owner.def_id.to_def_id();
        if !Ownership::is_driver_file(cx, caller) {
            return;
        }
        let function = match expression.kind {
            ExprKind::Call(callee, _) => {
                let TyKind::FnDef(function, _) = cx.typeck_results().expr_ty(callee).kind() else {
                    return;
                };
                *function
            }
            ExprKind::MethodCall(..) => {
                let Some(function) = cx.typeck_results().type_dependent_def_id(expression.hir_id)
                else {
                    return;
                };
                function
            }
            _ => return,
        };
        if function.is_local() {
            return;
        }
        let krate = cx.tcx.crate_name(function.krate);
        let pretty = cx.tcx.def_path_str(function);
        if Self::is_unmanaged_driver_spawn(krate.as_str(), &pretty) {
            self.driver_spawns
                .entry(caller)
                .or_default()
                .push(expression.span);
        }
    }

    pub(super) fn finish<'tcx>(&mut self, cx: &LateContext<'tcx>, ownership: &Ownership<'tcx>) {
        if !Self::is_active_crate(cx) {
            return;
        }
        let crate_name = Self::current_crate_name(cx);
        let mutable_driver_structs = self.check_inherent_impls(cx, ownership, &crate_name);
        self.check_driver_structs(cx, ownership, &crate_name, &mutable_driver_structs);
        self.check_driver_spawns(cx, &crate_name);
    }

    fn check_inherent_impls<'tcx>(
        &mut self,
        cx: &LateContext<'tcx>,
        ownership: &Ownership<'tcx>,
        crate_name: &str,
    ) -> HashSet<DefId> {
        let ecs_traits = Self::find_ecs_traits(cx);
        let mut mutable_driver_structs = HashSet::new();
        for local in cx.tcx.hir_crate_items(()).definitions() {
            let def_id = local.to_def_id();
            if !matches!(cx.tcx.def_kind(def_id), DefKind::Impl { of_trait: false })
                || cx.tcx.def_span(def_id).from_expansion()
            {
                continue;
            }
            if let Some(driver_struct) =
                self.check_inherent_impl(cx, ownership, crate_name, def_id, &ecs_traits)
            {
                mutable_driver_structs.insert(driver_struct);
            }
        }
        mutable_driver_structs
    }

    fn check_inherent_impl<'tcx>(
        &mut self,
        cx: &LateContext<'tcx>,
        ownership: &Ownership<'tcx>,
        crate_name: &str,
        def_id: DefId,
        ecs_traits: &EcsTraits,
    ) -> Option<DefId> {
        let ty = cx
            .tcx
            .type_of(def_id)
            .instantiate_identity()
            .skip_norm_wip();
        let TyKind::Adt(adt, _) = ty.kind() else {
            return None;
        };
        if !adt.did().is_local() {
            return None;
        }
        let is_ecs_data = Self::is_ecs_data_type(ownership, adt.did());
        let is_component = ownership.has_role(adt.did(), "component");
        let wrapped_ecs = if !is_ecs_data
            && !Ownership::is_driver_file(cx, adt.did())
            && !Ownership::is_driver_file(cx, def_id)
            && Self::is_auditable_ref_wrapper(cx, ownership, adt.did())
        {
            Self::wrapped_ecs_data_type(cx, ownership, adt.did(), ecs_traits)
        } else {
            None
        };
        let mut has_behavior_method = false;
        let mut has_wrapper_behavior = false;
        let mut has_mut_self = false;
        for item in cx.tcx.associated_items(def_id).in_definition_order() {
            if !matches!(item.kind, AssocKind::Fn { .. })
                || cx.tcx.def_span(item.def_id).from_expansion()
            {
                continue;
            }
            if is_ecs_data
                && !Self::is_init_or_builder_method(
                    cx,
                    item,
                    adt.did(),
                    is_component,
                    ecs_traits.bundle,
                )
            {
                has_behavior_method = true;
            }
            if wrapped_ecs.is_some() && !Self::is_ref_wrapper_constructor(cx, item, adt.did()) {
                has_wrapper_behavior = true;
            }
            if Self::takes_mut_self(cx, item.def_id, adt.did()) {
                has_mut_self = true;
            }
        }
        if is_ecs_data && has_behavior_method {
            let key = format!("impl|{crate_name}::{}", cx.tcx.def_path_str(adt.did()));
            self.emit(
                cx,
                def_id,
                "impl",
                format!(
                    "ECS data type `{}` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters",
                    cx.tcx.item_name(adt.did())
                ),
                "keep Component/Resource/Message types as pure data; constructors, `self -> Self` builders, and From/TryFrom conversions are allowed, while behavior belongs in private Bevy systems or SystemParam methods",
                &key,
            );
        } else if let Some(target) = wrapped_ecs
            && has_wrapper_behavior
        {
            self.emit_ref_wrapper(cx, crate_name, def_id, adt.did(), target);
        } else if !is_ecs_data
            && has_mut_self
            && Ownership::is_driver_file(cx, adt.did())
            && Self::is_auditable_driver_struct(cx, ownership, adt.did())
        {
            return Some(adt.did());
        }
        None
    }

    fn emit_ref_wrapper(
        &mut self,
        cx: &LateContext<'_>,
        crate_name: &str,
        def_id: DefId,
        wrapper: DefId,
        target: DefId,
    ) {
        let key = format!("ref_wrapper|{crate_name}::{}", cx.tcx.def_path_str(wrapper));
        if Self::is_baseline_ref_wrapper(&key) {
            return;
        }
        self.emit(
            cx,
            def_id,
            "ref_wrapper",
            format!(
                "borrowed-reference wrapper `{}` around ECS data type `{}` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters",
                cx.tcx.item_name(wrapper),
                cx.tcx.item_name(target)
            ),
            "do not bypass VMUX_ECS_PURE_DATA with borrowed-reference wrapper structs around Component/Resource/Message types; move behavior into private Bevy systems, SystemParam methods, or trait conversions",
            &key,
        );
    }

    fn find_ecs_traits(cx: &LateContext<'_>) -> EcsTraits {
        let mut traits = EcsTraits::default();
        for package in cx.tcx.crates(()).iter().copied() {
            let crate_name = cx.tcx.crate_name(package);
            match crate_name.as_str() {
                "bevy_ecs" => {
                    for interface in cx.tcx.traits(package) {
                        match cx.tcx.item_name(*interface).as_str() {
                            "Bundle" => traits.bundle = Some(*interface),
                            "Component" | "Resource" | "Message" | "Event" | "EntityEvent" => {
                                traits.data.push(*interface);
                            }
                            "SystemParam" | "QueryData" | "QueryFilter" | "Command" => {
                                traits.excluded.push(*interface);
                            }
                            _ => {}
                        }
                    }
                }
                "bevy_app" => {
                    for interface in cx.tcx.traits(package) {
                        if matches!(
                            cx.tcx.item_name(*interface).as_str(),
                            "Plugin" | "PluginGroup"
                        ) {
                            traits.excluded.push(*interface);
                        }
                    }
                }
                "bevy_state" => {
                    for interface in cx.tcx.traits(package) {
                        if matches!(
                            cx.tcx.item_name(*interface).as_str(),
                            "States" | "SubStates" | "ComputedStates"
                        ) {
                            traits.data.push(*interface);
                        }
                    }
                }
                "vmux_job" => {
                    for interface in cx.tcx.traits(package) {
                        if cx.tcx.item_name(*interface).as_str() == "Job" {
                            traits.excluded.push(*interface);
                        }
                    }
                }
                _ => {}
            }
        }
        traits
    }

    fn is_auditable_ref_wrapper(
        cx: &LateContext<'_>,
        ownership: &Ownership<'_>,
        def_id: DefId,
    ) -> bool {
        Self::is_auditable_driver_struct(cx, ownership, def_id)
            && !ownership.has_role(def_id, "query")
            && !ownership.has_role(def_id, "bundle")
    }

    fn wrapped_ecs_data_type<'tcx>(
        cx: &LateContext<'tcx>,
        ownership: &Ownership<'tcx>,
        def_id: DefId,
        traits: &EcsTraits,
    ) -> Option<DefId> {
        let ty = cx
            .tcx
            .type_of(def_id)
            .instantiate_identity()
            .skip_norm_wip();
        let TyKind::Adt(adt, args) = ty.kind() else {
            return None;
        };
        if !adt.is_struct() {
            return None;
        }
        let mut has_field = false;
        let mut wrapped = None;
        for field in adt.all_fields() {
            has_field = true;
            let field_ty = field.ty(cx.tcx, args).skip_norm_wip();
            let TyKind::Ref(_, inner, _) = field_ty.kind() else {
                return None;
            };
            if wrapped.is_none() {
                wrapped = Self::is_ecs_data_ty(cx, ownership, *inner, def_id, traits);
            }
        }
        if !has_field {
            return None;
        }
        wrapped
    }

    fn is_ecs_data_ty<'tcx>(
        cx: &LateContext<'tcx>,
        ownership: &Ownership<'tcx>,
        ty: Ty<'tcx>,
        context: DefId,
        traits: &EcsTraits,
    ) -> Option<DefId> {
        let TyKind::Adt(adt, _) = ty.kind() else {
            return None;
        };
        if adt.did().is_local() {
            return Self::is_ecs_data_type(ownership, adt.did()).then_some(adt.did());
        }
        if traits.data.is_empty() {
            return None;
        }
        let (inference, environment) = cx
            .tcx
            .infer_ctxt()
            .build_with_typing_env(TypingEnv::post_analysis(cx.tcx, context));
        let erased = cx.tcx.erase_and_anonymize_regions(ty);
        let is_data = traits.data.iter().any(|trait_id| {
            type_known_to_meet_bound_modulo_regions(&inference, environment, erased, *trait_id)
        });
        if !is_data {
            return None;
        }
        let is_excluded = traits.excluded.iter().any(|trait_id| {
            type_known_to_meet_bound_modulo_regions(&inference, environment, erased, *trait_id)
        });
        (!is_excluded).then_some(adt.did())
    }

    fn is_ref_wrapper_constructor<'tcx>(
        cx: &LateContext<'tcx>,
        item: &AssocItem,
        owner: DefId,
    ) -> bool {
        if item.is_method() {
            return false;
        }
        let sig = cx
            .tcx
            .fn_sig(item.def_id)
            .instantiate_identity()
            .skip_norm_wip();
        let sig = cx.tcx.instantiate_bound_regions_with_erased(sig);
        Self::is_init_return_ty(cx, item.def_id, sig.output(), owner, false, None)
    }

    fn is_init_or_builder_method<'tcx>(
        cx: &LateContext<'tcx>,
        item: &AssocItem,
        owner: DefId,
        is_component: bool,
        bundle_trait: Option<DefId>,
    ) -> bool {
        let sig = cx
            .tcx
            .fn_sig(item.def_id)
            .instantiate_identity()
            .skip_norm_wip();
        let sig = cx.tcx.instantiate_bound_regions_with_erased(sig);
        if item.is_method() {
            let Some(first) = sig.inputs().first() else {
                return false;
            };
            if !matches!(first.kind(), TyKind::Adt(adt, _) if adt.did() == owner) {
                return false;
            }
        }
        Self::is_init_return_ty(
            cx,
            item.def_id,
            sig.output(),
            owner,
            is_component,
            bundle_trait,
        )
    }

    fn is_init_return_ty<'tcx>(
        cx: &LateContext<'tcx>,
        method: DefId,
        ty: Ty<'tcx>,
        owner: DefId,
        is_component: bool,
        bundle_trait: Option<DefId>,
    ) -> bool {
        if let TyKind::Adt(adt, args) = ty.kind() {
            if adt.did() == owner {
                return true;
            }
            let krate = cx.tcx.crate_name(adt.did().krate);
            let name = cx.tcx.item_name(adt.did());
            if krate.as_str() == "core" && matches!(name.as_str(), "Option" | "Result") {
                return args.types().next().is_some_and(|inner| {
                    Self::is_init_return_ty(cx, method, inner, owner, is_component, bundle_trait)
                });
            }
        }
        if is_component
            && let Some(bundle) = bundle_trait
            && !matches!(ty.kind(), TyKind::Tuple(fields) if fields.is_empty())
        {
            if let TyKind::Alias(_, alias) = ty.kind()
                && let AliasTyKind::Opaque { def_id } = alias.kind
            {
                for clause in cx
                    .tcx
                    .item_bounds(def_id)
                    .instantiate_identity()
                    .skip_norm_wip()
                {
                    if let ClauseKind::Trait(pred) = clause.kind().skip_binder()
                        && pred.def_id() == bundle
                    {
                        return true;
                    }
                }
            }
            let (inference, environment) = cx
                .tcx
                .infer_ctxt()
                .build_with_typing_env(TypingEnv::post_analysis(cx.tcx, method));
            return type_known_to_meet_bound_modulo_regions(
                &inference,
                environment,
                cx.tcx.erase_and_anonymize_regions(ty),
                bundle,
            );
        }
        false
    }

    fn check_driver_structs<'tcx>(
        &mut self,
        cx: &LateContext<'tcx>,
        ownership: &Ownership<'tcx>,
        crate_name: &str,
        mutable_driver_structs: &HashSet<DefId>,
    ) {
        for local in cx.tcx.hir_crate_items(()).definitions() {
            let def_id = local.to_def_id();
            if !matches!(cx.tcx.def_kind(def_id), DefKind::Struct)
                || cx.tcx.def_span(def_id).from_expansion()
                || !Ownership::is_driver_file(cx, def_id)
                || !Self::is_auditable_driver_struct(cx, ownership, def_id)
            {
                continue;
            }
            if !mutable_driver_structs.contains(&def_id)
                && !Self::holds_unmanaged_handle(cx, def_id)
            {
                continue;
            }
            let key = format!("driver_state|{crate_name}::{}", cx.tcx.def_path_str(def_id));
            self.emit(
                cx,
                def_id,
                "driver_state",
                format!(
                    "driver struct `{}` retains mutable state or unmanaged thread/channel handles; collapse into a thin ECS handle component/resource driven by systems",
                    cx.tcx.item_name(def_id)
                ),
                "keep src/driver.rs and src/driver/ strictly to stateless Input -> Output IO/FFI functions or minimal foreign callback shims",
                &key,
            );
        }
    }

    fn check_driver_spawns(&mut self, cx: &LateContext<'_>, crate_name: &str) {
        let spawns: Vec<DefId> = self.driver_spawns.keys().copied().collect();
        for caller in spawns {
            let key = format!("driver_spawn|{crate_name}::{}", cx.tcx.def_path_str(caller));
            if key == "driver_spawn|vmux_task::driver::TokioRuntimeDriver::build" {
                continue;
            }
            self.emit(
                cx,
                caller,
                "driver_spawn",
                "driver spawns an unmanaged thread, mpsc channel, or secondary tokio runtime; use TokioTask, IoTask, JobPlugin, or AsyncChannelPlugin".to_owned(),
                "drive off-thread work through TokioRuntime/IoTask/JobPlugin and deliver foreign events via AsyncChannelPlugin",
                &key,
            );
        }
    }

    fn is_ecs_data_type(ownership: &Ownership<'_>, def_id: DefId) -> bool {
        let is_data = ownership.has_role(def_id, "component")
            || ownership.has_role(def_id, "resource")
            || ownership.has_role(def_id, "message")
            || ownership.has_role(def_id, "state");
        let is_executable_or_trait_role = ownership.has_role(def_id, "parameter")
            || ownership.has_role(def_id, "plugin")
            || ownership.has_role(def_id, "plugin_group")
            || ownership.has_role(def_id, "job")
            || ownership.has_role(def_id, "command")
            || ownership.has_role(def_id, "error");
        is_data && !is_executable_or_trait_role
    }

    fn is_auditable_driver_struct(
        cx: &LateContext<'_>,
        ownership: &Ownership<'_>,
        def_id: DefId,
    ) -> bool {
        matches!(cx.tcx.def_kind(def_id), DefKind::Struct)
            && !ownership.has_role(def_id, "component")
            && !ownership.has_role(def_id, "resource")
            && !ownership.has_role(def_id, "message")
            && !ownership.has_role(def_id, "state")
            && !ownership.has_role(def_id, "parameter")
            && !ownership.has_role(def_id, "plugin")
            && !ownership.has_role(def_id, "plugin_group")
            && !ownership.has_role(def_id, "job")
            && !ownership.has_role(def_id, "command")
            && !ownership.has_role(def_id, "error")
            && !ownership.has_role(def_id, "parser")
    }

    fn takes_mut_self<'tcx>(cx: &LateContext<'tcx>, method: DefId, owner: DefId) -> bool {
        let sig = cx.tcx.fn_sig(method).instantiate_identity().skip_norm_wip();
        let Some(first) = sig.skip_binder().inputs().first() else {
            return false;
        };
        matches!(
            first.kind(),
            TyKind::Ref(_, inner, Mutability::Mut)
                if matches!(inner.kind(), TyKind::Adt(adt, _) if adt.did() == owner)
        )
    }

    fn holds_unmanaged_handle<'tcx>(cx: &LateContext<'tcx>, def_id: DefId) -> bool {
        let ty = cx
            .tcx
            .type_of(def_id)
            .instantiate_identity()
            .skip_norm_wip();
        let TyKind::Adt(adt, args) = ty.kind() else {
            return false;
        };
        adt.all_fields().any(|field| {
            Self::ty_contains_unmanaged_handle(cx, field.ty(cx.tcx, args).skip_norm_wip())
        })
    }

    fn ty_contains_unmanaged_handle<'tcx>(cx: &LateContext<'tcx>, ty: Ty<'tcx>) -> bool {
        for arg in ty.walk() {
            let Some(inner) = arg.as_type() else {
                continue;
            };
            let TyKind::Adt(adt, _) = inner.kind() else {
                continue;
            };
            if adt.did().is_local() {
                continue;
            }
            let krate = cx.tcx.crate_name(adt.did().krate);
            let pretty = cx.tcx.def_path_str(adt.did());
            if Self::is_unmanaged_handle_type(krate.as_str(), &pretty) {
                return true;
            }
        }
        false
    }

    pub(crate) fn is_unmanaged_driver_spawn(krate: &str, pretty: &str) -> bool {
        if krate == "std" {
            return matches!(
                pretty,
                "std::thread::spawn"
                    | "std::thread::Builder::spawn"
                    | "std::sync::mpsc::channel"
                    | "std::sync::mpsc::sync_channel"
            ) || pretty.contains("::thread::spawn")
                || pretty.contains("::thread::Builder::spawn")
                || pretty.contains("::sync::mpsc::channel")
                || pretty.contains("::sync::mpsc::sync_channel");
        }
        if krate == "tokio" {
            return pretty.contains("::runtime::Builder::new_current_thread")
                || pretty.contains("::runtime::Builder::new_multi_thread")
                || pretty.contains("::runtime::Runtime::new");
        }
        false
    }

    pub(crate) fn is_unmanaged_handle_type(krate: &str, pretty: &str) -> bool {
        if krate == "std" {
            return pretty.contains("::sync::mpsc::Receiver")
                || pretty.contains("::sync::mpsc::Sender")
                || pretty.contains("::sync::mpsc::SyncSender")
                || pretty.contains("::thread::JoinHandle");
        }
        if krate == "tokio" {
            return pretty.ends_with("::runtime::Runtime");
        }
        false
    }

    fn emit(
        &mut self,
        cx: &LateContext<'_>,
        def_id: DefId,
        kind: &'static str,
        message: String,
        help: &'static str,
        key: &str,
    ) {
        if !def_id.is_local() || !self.reported.insert((def_id, kind)) {
            return;
        }
        let note = format!("pure-data key: {key}");
        cx.tcx.emit_node_span_lint(
            VMUX_ECS_PURE_DATA,
            cx.tcx.local_def_id_to_hir_id(def_id.expect_local()),
            cx.tcx.def_span(def_id),
            DiagDecorator(|diagnostic| {
                diagnostic.primary_message(message);
                diagnostic.help(help);
                diagnostic.note(note);
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::PureData;

    #[test]
    fn unmanaged_driver_spawn_matcher_covers_threads_mpsc_and_tokio_runtimes() {
        for (krate, path) in [
            ("std", "std::thread::spawn"),
            ("std", "std::thread::Builder::spawn"),
            ("std", "std::sync::mpsc::channel"),
            ("std", "std::sync::mpsc::sync_channel"),
            ("tokio", "tokio::runtime::Builder::new_current_thread"),
            ("tokio", "tokio::runtime::Builder::new_multi_thread"),
            ("tokio", "tokio::runtime::Runtime::new"),
        ] {
            assert!(
                PureData::is_unmanaged_driver_spawn(krate, path),
                "expected unmanaged driver spawn match for {krate} / {path}"
            );
        }
        for (krate, path) in [
            ("tokio", "tokio::runtime::Handle::current"),
            ("tokio", "tokio::runtime::Handle::spawn"),
            ("std", "std::thread::current"),
            ("std", "std::sync::Arc::new"),
        ] {
            assert!(
                !PureData::is_unmanaged_driver_spawn(krate, path),
                "unexpected unmanaged driver spawn match for {krate} / {path}"
            );
        }
    }

    #[test]
    fn unmanaged_handle_type_matcher_covers_mpsc_join_handle_and_tokio_runtime() {
        for (krate, path) in [
            ("std", "std::sync::mpsc::Receiver"),
            ("std", "std::sync::mpsc::Sender"),
            ("std", "std::sync::mpsc::SyncSender"),
            ("std", "std::thread::JoinHandle"),
            ("tokio", "tokio::runtime::Runtime"),
        ] {
            assert!(
                PureData::is_unmanaged_handle_type(krate, path),
                "expected unmanaged handle match for {krate} / {path}"
            );
        }
        for (krate, path) in [
            ("tokio", "tokio::runtime::Handle"),
            ("tokio", "tokio::task::JoinHandle"),
            ("std", "std::sync::Arc"),
        ] {
            assert!(
                !PureData::is_unmanaged_handle_type(krate, path),
                "unexpected unmanaged handle match for {krate} / {path}"
            );
        }
    }
}
