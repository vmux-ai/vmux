use vmux_ui::components::manager::ManagerButtonVariant;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use vmux_tool::state::{
    ToolAdoptRequest, ToolApplyRequest, ToolForgetRequest, ToolImportRequest, ToolInstallRequest,
    ToolItem, ToolLinkRequest, ToolOpenRequest, ToolOperationKind, ToolOperationNotice,
    ToolProvider, ToolProviderMetadata, ToolStatus, ToolUninstallRequest, ToolUnlinkRequest,
    ToolUpdateRequest,
};

pub(super) trait ToolProviderMetadataUiExt {
    fn localized_title(&self) -> String;
    fn localized_route_title(&self) -> String;
}

impl ToolProviderMetadataUiExt for ToolProviderMetadata {
    fn localized_title(&self) -> String {
        if self.title_message_id.is_empty() {
            self.title.clone()
        } else {
            translate(&self.title_message_id)
        }
    }

    fn localized_route_title(&self) -> String {
        if self.route_title_message_id.is_empty() {
            self.route_title.clone()
        } else {
            translate(&self.route_title_message_id)
        }
    }
}

pub(super) trait ToolItemUiExt {
    fn installed(&self) -> bool;
    fn installable(&self) -> bool;
}

impl ToolItemUiExt for ToolItem {
    fn installed(&self) -> bool {
        matches!(self.status, ToolStatus::Installed | ToolStatus::Outdated)
    }

    fn installable(&self) -> bool {
        self.operations.contains(&ToolOperationKind::Install)
    }
}

pub(super) trait ToolOperationKindUiExt {
    fn send(self, provider: ToolProvider, id: String, value: String);
    fn label(self) -> String;
    fn variant(self) -> ManagerButtonVariant;
}

impl ToolOperationKindUiExt for ToolOperationKind {
    fn send(self, provider: ToolProvider, id: String, value: String) {
        let _ = match self {
            Self::Install => send(&ToolInstallRequest { provider, id }),
            Self::Update => send(&ToolUpdateRequest { provider, id }),
            Self::Uninstall => send(&ToolUninstallRequest { provider, id }),
            Self::Forget => send(&ToolForgetRequest { provider, id }),
            Self::Adopt => send(&ToolAdoptRequest {
                provider,
                id,
                value,
            }),
            Self::Link => send(&ToolLinkRequest { provider, id }),
            Self::Unlink => send(&ToolUnlinkRequest { provider, id }),
            Self::Apply => send(&ToolApplyRequest { provider }),
            Self::Import => send(&ToolImportRequest { provider, value }),
        };
    }

    fn label(self) -> String {
        translate(match self {
            Self::Install => "common-install",
            Self::Update => "common-update",
            Self::Uninstall => "common-uninstall",
            Self::Forget => "tools-forget",
            Self::Adopt => "tools-manage",
            Self::Link => "tools-link",
            Self::Unlink => "tools-unlink",
            Self::Apply => "tools-apply",
            Self::Import => "tools-import",
        })
    }

    fn variant(self) -> ManagerButtonVariant {
        match self {
            Self::Install | Self::Link => ManagerButtonVariant::Primary,
            Self::Uninstall | Self::Forget | Self::Unlink => ManagerButtonVariant::Danger,
            _ => ManagerButtonVariant::Secondary,
        }
    }
}

pub(super) trait ToolStatusUiExt {
    fn label(self) -> String;
    fn dot_class(self) -> &'static str;
}

impl ToolStatusUiExt for ToolStatus {
    fn label(self) -> String {
        translate(match self {
            Self::Available => "tools-status-available",
            Self::Installed => "common-installed",
            Self::Outdated => "lsp-status-outdated",
            Self::Missing => "tools-status-missing",
            Self::Conflict => "tools-status-conflict",
            Self::Failed => "common-failed",
        })
    }

    fn dot_class(self) -> &'static str {
        match self {
            Self::Installed => "bg-success",
            Self::Outdated => "bg-warning",
            Self::Conflict | Self::Failed => "bg-rose-500",
            Self::Missing => "bg-muted-foreground/40",
            Self::Available => "bg-primary/70",
        }
    }
}

pub(super) trait ToolOperationNoticeUiExt {
    fn result_message(&self) -> String;
}

impl ToolOperationNoticeUiExt for ToolOperationNotice {
    fn result_message(&self) -> String {
        let id = self.operation.item_id.as_str();
        match self.operation.kind {
            ToolOperationKind::Apply => translate("tools-result-applied"),
            ToolOperationKind::Import => translate("tools-result-imported"),
            kind => translate_with(
                match kind {
                    ToolOperationKind::Install => "tools-result-installed",
                    ToolOperationKind::Update => "tools-result-updated",
                    ToolOperationKind::Uninstall => "tools-result-uninstalled",
                    ToolOperationKind::Forget => "tools-result-forgotten",
                    ToolOperationKind::Adopt => "tools-result-managed",
                    ToolOperationKind::Link => "tools-result-linked",
                    ToolOperationKind::Unlink => "tools-result-unlinked",
                    ToolOperationKind::Apply | ToolOperationKind::Import => unreachable!(),
                },
                &[("name", TranslationValue::String(id))],
            ),
        }
    }
}

pub(super) trait ToolOpenRequestUiExt {
    fn send_path(path: String);
}

impl ToolOpenRequestUiExt for ToolOpenRequest {
    fn send_path(path: String) {
        let _ = send(&ToolOpenRequest { path });
    }
}
