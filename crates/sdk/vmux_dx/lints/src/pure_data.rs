use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use rustc_errors::DiagDecorator;
use rustc_hir::def::DefKind;
use rustc_hir::def_id::{DefId, LOCAL_CRATE};
use rustc_hir::{Expr, ExprKind};
use rustc_lint::LateContext;
use rustc_middle::ty::{AssocKind, Mutability, Ty, TyKind};

use crate::VMUX_ECS_PURE_DATA;
use crate::ownership::Ownership;

static FROZEN_DEBT: OnceLock<HashSet<&'static str>> = OnceLock::new();

#[derive(Default)]
pub(super) struct PureData {
    driver_spawns: HashMap<DefId, Vec<rustc_span::Span>>,
    reported: HashSet<(DefId, &'static str)>,
}

impl PureData {
    fn debt() -> &'static HashSet<&'static str> {
        FROZEN_DEBT.get_or_init(|| {
            include_str!("../pure_data.debt")
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect()
        })
    }

    fn is_debt_allowed(key: &str) -> bool {
        Self::debt().contains(key)
    }

    fn current_crate_name(cx: &LateContext<'_>) -> String {
        cx.tcx.crate_name(LOCAL_CRATE).as_str().to_owned()
    }

    fn is_active_crate(cx: &LateContext<'_>) -> bool {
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
        let mut mutable_driver_structs = HashSet::new();
        for local in cx.tcx.hir_crate_items(()).definitions() {
            let def_id = local.to_def_id();
            if !matches!(cx.tcx.def_kind(def_id), DefKind::Impl { of_trait: false })
                || cx.tcx.def_span(def_id).from_expansion()
            {
                continue;
            }
            let ty = cx
                .tcx
                .type_of(def_id)
                .instantiate_identity()
                .skip_norm_wip();
            let TyKind::Adt(adt, _) = ty.kind() else {
                continue;
            };
            if !adt.did().is_local() {
                continue;
            }
            let mut has_method = false;
            let mut has_mut_self = false;
            for item in cx.tcx.associated_items(def_id).in_definition_order() {
                if !matches!(item.kind, AssocKind::Fn { .. })
                    || cx.tcx.def_span(item.def_id).from_expansion()
                {
                    continue;
                }
                has_method = true;
                if Self::takes_mut_self(cx, item.def_id, adt.did()) {
                    has_mut_self = true;
                }
            }
            if !has_method {
                continue;
            }
            if Self::is_ecs_data_type(ownership, adt.did()) {
                let key = format!("impl|{crate_name}::{}", cx.tcx.def_path_str(adt.did()));
                if !Self::is_debt_allowed(&key) {
                    self.emit(
                        cx,
                        def_id,
                        "impl",
                        format!(
                            "ECS data type `{}` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters",
                            cx.tcx.item_name(adt.did())
                        ),
                        "keep Component/Resource/Message types as pure data; use From/TryFrom or required traits for conversions and private Bevy systems for behavior",
                        &key,
                    );
                }
            } else if has_mut_self
                && Ownership::is_driver_file(cx, adt.did())
                && Self::is_auditable_driver_struct(cx, ownership, adt.did())
            {
                mutable_driver_structs.insert(adt.did());
            }
        }
        mutable_driver_structs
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
            if !Self::is_debt_allowed(&key) {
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
    }

    fn check_driver_spawns(&mut self, cx: &LateContext<'_>, crate_name: &str) {
        let spawns: Vec<DefId> = self.driver_spawns.keys().copied().collect();
        for caller in spawns {
            let key = format!("driver_spawn|{crate_name}::{}", cx.tcx.def_path_str(caller));
            if !Self::is_debt_allowed(&key) {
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
    }

    fn is_ecs_data_type(ownership: &Ownership<'_>, def_id: DefId) -> bool {
        let is_data = ownership.has_role(def_id, "component")
            || ownership.has_role(def_id, "resource")
            || ownership.has_role(def_id, "message");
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
