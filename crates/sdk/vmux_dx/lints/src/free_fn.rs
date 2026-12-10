use std::collections::HashSet;
use std::sync::OnceLock;

use rustc_abi::ExternAbi;
use rustc_errors::DiagDecorator;
use rustc_hir::def::DefKind;
use rustc_hir::def_id::{DefId, LOCAL_CRATE};
use rustc_lint::LateContext;
use rustc_middle::middle::codegen_fn_attrs::CodegenFnAttrFlags;
use rustc_middle::ty::{Ty, TyKind};

use crate::VMUX_ECS_FREE_FN;
use crate::ownership::Ownership;
use crate::pure_data::PureData;

static FROZEN_DEBT: OnceLock<HashSet<&'static str>> = OnceLock::new();

#[derive(Default)]
pub(super) struct FreeFn {
    reported: HashSet<DefId>,
}

impl FreeFn {
    fn debt() -> &'static HashSet<&'static str> {
        FROZEN_DEBT.get_or_init(|| {
            include_str!(concat!(env!("OUT_DIR"), "/free_fn.debt"))
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect()
        })
    }

    fn is_debt_allowed(key: &str) -> bool {
        Self::debt().contains(key)
    }

    pub(super) fn finish(
        &mut self,
        cx: &LateContext<'_>,
        ownership: &Ownership<'_>,
        systems: &HashSet<DefId>,
    ) {
        if !PureData::is_active_crate(cx) {
            return;
        }
        let crate_name = cx.tcx.crate_name(LOCAL_CRATE).as_str().to_owned();
        let entry_fn = cx.tcx.entry_fn(()).map(|(def_id, _)| def_id);
        for local in cx.tcx.hir_crate_items(()).definitions() {
            let def_id = local.to_def_id();
            if !matches!(cx.tcx.def_kind(def_id), DefKind::Fn)
                || cx.tcx.def_span(def_id).from_expansion()
                || systems.contains(&def_id)
                || entry_fn == Some(def_id)
                || Self::is_ffi_or_exported(cx, def_id)
                || Self::is_dioxus_component(cx, def_id)
                || Self::is_dioxus_hook(cx, ownership, def_id)
                || Self::is_bevy_component_hook(cx, def_id)
            {
                continue;
            }
            let key = format!("free_fn|{crate_name}::{}", cx.tcx.def_path_str(def_id));
            if Self::is_ui_framework_primitive(&key) || Self::is_debt_allowed(&key) {
                continue;
            }
            self.emit(cx, def_id, &key);
        }
    }

    fn is_ui_framework_primitive(key: &str) -> bool {
        matches!(
            key,
            "free_fn|vmux_ui::cn::cn"
                | "free_fn|vmux_ui::i18n::translate"
                | "free_fn|vmux_ui::i18n::translate_humanized"
                | "free_fn|vmux_ui::i18n::translate_with"
                | "free_fn|vmux_ui::transport::event_listener::send"
        )
    }

    fn is_dioxus_hook(cx: &LateContext<'_>, ownership: &Ownership<'_>, def_id: DefId) -> bool {
        cx.tcx.item_name(def_id).as_str().starts_with("use_") && ownership.calls_dioxus(def_id)
    }

    fn is_bevy_component_hook(cx: &LateContext<'_>, def_id: DefId) -> bool {
        let sig = cx.tcx.fn_sig(def_id).instantiate_identity().skip_norm_wip();
        let sig = cx.tcx.instantiate_bound_regions_with_erased(sig);
        let inputs = sig.inputs();
        if inputs.len() != 2 {
            return false;
        }
        let is_deferred_world = matches!(
            inputs[0].kind(),
            TyKind::Adt(adt, _)
                if cx.tcx.crate_name(adt.did().krate).as_str() == "bevy_ecs"
                    && cx.tcx.item_name(adt.did()).as_str() == "DeferredWorld"
        );
        let is_hook_context = matches!(
            inputs[1].kind(),
            TyKind::Adt(adt, _)
                if cx.tcx.crate_name(adt.did().krate).as_str() == "bevy_ecs"
                    && cx.tcx.item_name(adt.did()).as_str() == "HookContext"
        );
        is_deferred_world && is_hook_context
    }

    fn is_ffi_or_exported(cx: &LateContext<'_>, def_id: DefId) -> bool {
        let attrs = cx.tcx.codegen_fn_attrs(def_id);
        if attrs.flags.contains(CodegenFnAttrFlags::NO_MANGLE) || attrs.symbol_name.is_some() {
            return true;
        }
        let sig = cx.tcx.fn_sig(def_id).instantiate_identity().skip_norm_wip();
        sig.abi() != ExternAbi::Rust
    }

    fn is_dioxus_component(cx: &LateContext<'_>, def_id: DefId) -> bool {
        let name = cx.tcx.item_name(def_id);
        if !name.as_str().starts_with(|c: char| c.is_ascii_uppercase()) {
            return false;
        }
        let sig = cx.tcx.fn_sig(def_id).instantiate_identity().skip_norm_wip();
        let output = cx.tcx.instantiate_bound_regions_with_erased(sig).output();
        Self::is_dioxus_element_ty(cx, output)
    }

    fn is_dioxus_element_ty(cx: &LateContext<'_>, ty: Ty<'_>) -> bool {
        let TyKind::Adt(adt, args) = ty.kind() else {
            return false;
        };
        let krate = cx.tcx.crate_name(adt.did().krate);
        let name = cx.tcx.item_name(adt.did());
        if krate.as_str() == "dioxus_core" && name.as_str() == "VNode" {
            return true;
        }
        if krate.as_str() == "core" && name.as_str() == "Result" {
            return args
                .types()
                .next()
                .is_some_and(|ok_ty| Self::is_dioxus_element_ty(cx, ok_ty));
        }
        false
    }

    fn emit(&mut self, cx: &LateContext<'_>, def_id: DefId, key: &str) {
        if !def_id.is_local() || !self.reported.insert(def_id) {
            return;
        }
        let name = cx.tcx.item_name(def_id);
        let note = format!("free-fn key: {key}");
        cx.tcx.emit_node_span_lint(
            VMUX_ECS_FREE_FN,
            cx.tcx.local_def_id_to_hir_id(def_id.expect_local()),
            cx.tcx.def_span(def_id),
            DiagDecorator(|diagnostic| {
                diagnostic.primary_message(format!(
                    "free function `{name}` is not a registered Bevy system, observer, hook, or framework entry point"
                ));
                diagnostic.help(
                    "move logic into a registered Bevy system, a SystemParam method, a From/TryFrom or init/builder method on its owning type, or a driver struct method",
                );
                diagnostic.note(note);
            }),
        );
    }
}
