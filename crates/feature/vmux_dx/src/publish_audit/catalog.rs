#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LicenseTier {
    Sdk,
    Product,
}

impl LicenseTier {
    pub const fn spdx(self) -> &'static str {
        match self {
            Self::Sdk => "MIT OR Apache-2.0",
            Self::Product => "GPL-3.0-or-later",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CrateSpec {
    pub name: &'static str,
    pub dir: &'static str,
    pub tier: LicenseTier,
    pub in_sdk_closure: bool,
}

impl CrateSpec {
    const fn sdk(name: &'static str, dir: &'static str) -> Self {
        Self {
            name,
            dir,
            tier: LicenseTier::Sdk,
            in_sdk_closure: true,
        }
    }

    const fn cef(name: &'static str, dir: &'static str) -> Self {
        Self {
            name,
            dir,
            tier: LicenseTier::Sdk,
            in_sdk_closure: false,
        }
    }

    const fn product(name: &'static str, dir: &'static str) -> Self {
        Self {
            name,
            dir,
            tier: LicenseTier::Product,
            in_sdk_closure: false,
        }
    }
}

pub const ALL_CRATES: &[CrateSpec] = &[
    CrateSpec::cef("vmux_cef_core", "patches/bevy_cef_core-0.5.2"),
    CrateSpec::sdk("vmux_macro", "crates/sdk/vmux_macro"),
    CrateSpec::sdk("vmux_time", "crates/sdk/vmux_time"),
    CrateSpec::sdk("vmux_task", "crates/sdk/vmux_task"),
    CrateSpec::sdk("vmux_flex", "crates/sdk/vmux_flex"),
    CrateSpec::sdk("vmux_clipboard", "crates/sdk/vmux_clipboard"),
    CrateSpec::sdk("vmux_path", "crates/sdk/vmux_path"),
    CrateSpec::sdk("vmux_markdown", "crates/sdk/vmux_markdown"),
    CrateSpec::sdk("vmux_syntax", "crates/sdk/vmux_syntax"),
    CrateSpec::sdk("vmux_spawn", "crates/sdk/vmux_spawn"),
    CrateSpec::sdk("vmux_api", "crates/sdk/vmux_api"),
    CrateSpec::sdk("vmux_channel", "crates/sdk/vmux_channel"),
    CrateSpec::sdk("vmux_menu", "crates/sdk/vmux_menu"),
    CrateSpec::sdk("vmux_tray", "crates/sdk/vmux_tray"),
    CrateSpec::sdk("vmux_store", "crates/sdk/vmux_store"),
    CrateSpec::sdk("vmux_watch", "crates/sdk/vmux_watch"),
    CrateSpec::sdk("vmux_profile", "crates/sdk/vmux_profile"),
    CrateSpec::product("vmux_vm", "crates/product/vmux_vm"),
    CrateSpec::cef("vmux_cef", "patches/bevy_cef-0.5.2"),
    CrateSpec::sdk("vmux_transport", "crates/sdk/vmux_transport"),
    CrateSpec::sdk("vmux_ecs", "crates/sdk/vmux_ecs"),
    CrateSpec::sdk("vmux_nav", "crates/sdk/vmux_nav"),
    CrateSpec::sdk("vmux_job", "crates/sdk/vmux_job"),
    CrateSpec::sdk("vmux_artifact", "crates/sdk/vmux_artifact"),
    CrateSpec::sdk("vmux_runner", "crates/sdk/vmux_runner"),
    CrateSpec::sdk("vmux_http", "crates/sdk/vmux_http"),
    CrateSpec::sdk("vmux_quic", "crates/sdk/vmux_quic"),
    CrateSpec::sdk("vmux_lsp", "crates/sdk/vmux_lsp"),
    CrateSpec::sdk("vmux_test", "crates/sdk/vmux_test"),
    CrateSpec::sdk("vmux_ui", "crates/sdk/vmux_ui"),
    CrateSpec::sdk("vmux_update", "crates/sdk/vmux_update"),
    CrateSpec::sdk("vmux_page", "crates/sdk/vmux_page"),
    CrateSpec::sdk("vmux_window", "crates/sdk/vmux_window"),
    CrateSpec::sdk("vmux_capture", "crates/sdk/vmux_capture"),
    CrateSpec::sdk("vmux_qr", "crates/sdk/vmux_qr"),
    CrateSpec::product("vmux_process", "crates/product/vmux_process"),
    CrateSpec::sdk("vmux_feature", "crates/sdk/vmux_feature"),
    CrateSpec::sdk("vmux_inspect", "crates/sdk/vmux_inspect"),
    CrateSpec::sdk("vmux_project", "crates/sdk/vmux_project"),
    CrateSpec::product("vmux_account", "crates/feature/vmux_account"),
    CrateSpec::product("vmux_container", "crates/feature/vmux_container"),
    CrateSpec::sdk("vmux_tui_dom", "crates/sdk/vmux_tui_dom"),
    CrateSpec::sdk("vmux_git", "crates/sdk/vmux_git"),
    CrateSpec::sdk("vmux_sdk", "crates/sdk/vmux_sdk"),
    CrateSpec::product("vmux_history", "crates/feature/vmux_history"),
    CrateSpec::product("vmux_service", "crates/feature/vmux_service"),
    CrateSpec::product("vmux_tool", "crates/feature/vmux_tool"),
    CrateSpec::product("vmux_command", "crates/feature/vmux_command"),
    CrateSpec::product("vmux_mcp", "crates/product/vmux_mcp"),
    CrateSpec::product("vmux_input", "crates/feature/vmux_input"),
    CrateSpec::product("vmux_session", "crates/feature/vmux_session"),
    CrateSpec::product("vmux_layout", "crates/feature/vmux_layout"),
    CrateSpec::product("vmux_gallery", "crates/feature/vmux_gallery"),
    CrateSpec::product("vmux_inspector", "crates/feature/vmux_inspector"),
    CrateSpec::product("vmux_knowledge", "crates/feature/vmux_knowledge"),
    CrateSpec::product("vmux_setting", "crates/feature/vmux_setting"),
    CrateSpec::product("vmux_simulator", "crates/feature/vmux_simulator"),
    CrateSpec::product("vmux_vault", "crates/feature/vmux_vault"),
    CrateSpec::product("vmux_workflow", "crates/feature/vmux_workflow"),
    CrateSpec::product("vmux_shortcut", "crates/feature/vmux_shortcut"),
    CrateSpec::product("vmux_space", "crates/feature/vmux_space"),
    CrateSpec::product("vmux_bookmark", "crates/feature/vmux_bookmark"),
    CrateSpec::product("vmux_editor", "crates/feature/vmux_editor"),
    CrateSpec::product("vmux_start", "crates/feature/vmux_start"),
    CrateSpec::product("vmux_team", "crates/feature/vmux_team"),
    CrateSpec::product("vmux_remote", "crates/feature/vmux_remote"),
    CrateSpec::product("vmux_terminal", "crates/feature/vmux_terminal"),
    CrateSpec::product("vmux_acp", "crates/feature/vmux_acp"),
    CrateSpec::product("vmux_browser", "crates/product/vmux_browser"),
    CrateSpec::product("vmux_extension", "crates/feature/vmux_extension"),
    CrateSpec::product("vmux_app", "crates/product/vmux_app"),
    CrateSpec::product("vmux_tui_core", "crates/product/vmux_tui"),
    CrateSpec::product("vmux_desktop", "crates/app/vmux_desktop"),
    CrateSpec::product("vmux_mobile", "crates/app/vmux_mobile"),
    CrateSpec::product("vmux_dx", "crates/feature/vmux_dx"),
    CrateSpec::product("vmux_cli", "crates/app/vmux_cli"),
];
