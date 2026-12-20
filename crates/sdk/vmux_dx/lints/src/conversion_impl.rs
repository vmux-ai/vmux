use std::collections::HashSet;
use std::sync::OnceLock;

use rustc_errors::DiagDecorator;
use rustc_hir::def::DefKind;
use rustc_hir::def_id::{DefId, LOCAL_CRATE};
use rustc_lint::LateContext;
use rustc_middle::ty::{AssocKind, TyKind};

use crate::VMUX_ECS_CONVERSION_IMPL;
use crate::ownership::Ownership;
use crate::pure_data::PureData;

static CONVERSION_IMPL_BASELINE: OnceLock<HashSet<&'static str>> = OnceLock::new();

#[derive(Default)]
pub(super) struct ConversionImpl {
    reported: HashSet<DefId>,
}

impl ConversionImpl {
    fn baseline() -> &'static HashSet<&'static str> {
        CONVERSION_IMPL_BASELINE.get_or_init(|| {
            include_str!("../conversion_impl.baseline")
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect()
        })
    }

    fn is_baseline_entry(key: &str) -> bool {
        Self::baseline().contains(key)
    }

    pub(crate) fn is_conversion_or_codec_name(name: &str) -> bool {
        name == "encode"
            || name.starts_with("encode_")
            || name == "decode"
            || name.starts_with("decode_")
            || name.starts_with("into_")
            || name.starts_with("to_")
    }

    pub(super) fn finish<'tcx>(&mut self, cx: &LateContext<'tcx>, ownership: &Ownership<'tcx>) {
        if !PureData::is_active_crate(cx) {
            return;
        }
        let crate_name = cx.tcx.crate_name(LOCAL_CRATE).as_str().to_owned();
        for local in cx.tcx.hir_crate_items(()).definitions() {
            let def_id = local.to_def_id();
            if !matches!(cx.tcx.def_kind(def_id), DefKind::Impl { of_trait: false })
                || cx.tcx.def_span(def_id).from_expansion()
            {
                continue;
            }
            self.check_inherent_impl(cx, ownership, &crate_name, def_id);
        }
    }

    fn check_inherent_impl<'tcx>(
        &mut self,
        cx: &LateContext<'tcx>,
        ownership: &Ownership<'tcx>,
        crate_name: &str,
        def_id: DefId,
    ) {
        let ty = cx
            .tcx
            .type_of(def_id)
            .instantiate_identity()
            .skip_norm_wip();
        let TyKind::Adt(adt, _) = ty.kind() else {
            return;
        };
        if !adt.did().is_local() {
            return;
        }
        if Ownership::is_driver_file(cx, adt.did())
            || Ownership::is_driver_file(cx, def_id)
            || Self::is_exempt_owner(ownership, adt.did())
        {
            return;
        }
        let owner_path = cx.tcx.def_path_str(adt.did());
        let owner_name = cx.tcx.item_name(adt.did());
        for item in cx.tcx.associated_items(def_id).in_definition_order() {
            if !matches!(item.kind, AssocKind::Fn { .. })
                || cx.tcx.def_span(item.def_id).from_expansion()
            {
                continue;
            }
            let method_name = cx.tcx.item_name(item.def_id);
            if !Self::is_conversion_or_codec_name(method_name.as_str()) {
                continue;
            }
            let key = format!("conversion_impl|{crate_name}::{owner_path}::{method_name}");
            if Self::is_baseline_entry(&key) {
                continue;
            }
            self.emit(
                cx,
                item.def_id,
                format!(
                    "inherent conversion/codec method `{owner_name}::{method_name}` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems"
                ),
                "replace 1-to-1 conversions with From/TryFrom/Display/FromStr, inline single-caller codec wrappers into their owning Bevy system, or move heavy/stateful codecs into IoTask/JobPlugin ECS pipelines",
                &key,
            );
        }
    }

    fn is_exempt_owner(ownership: &Ownership<'_>, def_id: DefId) -> bool {
        ownership.has_role(def_id, "parameter")
            || ownership.has_role(def_id, "query")
            || ownership.has_role(def_id, "plugin")
            || ownership.has_role(def_id, "plugin_group")
            || ownership.has_role(def_id, "job")
            || ownership.has_role(def_id, "command")
            || ownership.has_role(def_id, "error")
            || ownership.has_role(def_id, "parser")
    }

    fn emit(
        &mut self,
        cx: &LateContext<'_>,
        def_id: DefId,
        message: String,
        help: &'static str,
        key: &str,
    ) {
        if !def_id.is_local() || !self.reported.insert(def_id) {
            return;
        }
        let note = format!("conversion-impl key: {key}");
        cx.tcx.emit_node_span_lint(
            VMUX_ECS_CONVERSION_IMPL,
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
    use super::ConversionImpl;

    #[test]
    fn conversion_or_codec_name_matcher_covers_expected_prefixes_and_ignores_constructors() {
        for name in [
            "encode",
            "encode_png",
            "encode_json",
            "decode",
            "decode_utf16",
            "into_hyper",
            "into_service_message",
            "to_url",
            "to_value",
        ] {
            assert!(
                ConversionImpl::is_conversion_or_codec_name(name),
                "expected conversion/codec match for `{name}`"
            );
        }
        for name in [
            "new",
            "from_png",
            "from_parts",
            "with_body",
            "as_str",
            "is_empty",
            "encoded_len",
            "decoded_len",
            "token",
            "total",
        ] {
            assert!(
                !ConversionImpl::is_conversion_or_codec_name(name),
                "unexpected conversion/codec match for `{name}`"
            );
        }
    }
}
