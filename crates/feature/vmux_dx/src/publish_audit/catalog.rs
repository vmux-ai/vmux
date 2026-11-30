#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LicenseTier {
    Sdk,
    Product,
    NetworkServer,
}

impl LicenseTier {
    pub const fn spdx(self) -> &'static str {
        match self {
            Self::Sdk => "MIT OR Apache-2.0",
            Self::Product => "GPL-3.0-or-later",
            Self::NetworkServer => "AGPL-3.0-or-later",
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

    const fn server(name: &'static str, dir: &'static str) -> Self {
        Self {
            name,
            dir,
            tier: LicenseTier::NetworkServer,
            in_sdk_closure: false,
        }
    }
}

pub const ALL_CRATES: &[CrateSpec] = &[
    CrateSpec::cef("vmux_cef_core", "patches/bevy_cef_core-0.5.2"),
    CrateSpec::sdk("vmux_macro", "crates/util/vmux_macro"),
    CrateSpec::sdk("vmux_time", "crates/util/vmux_time"),
    CrateSpec::sdk("vmux_task", "crates/util/vmux_task"),
    CrateSpec::sdk("vmux_flex", "crates/util/vmux_flex"),
    CrateSpec::sdk("vmux_clipboard", "crates/util/vmux_clipboard"),
    CrateSpec::sdk("vmux_path", "crates/util/vmux_path"),
    CrateSpec::sdk("vmux_markdown", "crates/util/vmux_markdown"),
    CrateSpec::sdk("vmux_syntax", "crates/util/vmux_syntax"),
    CrateSpec::sdk("vmux_spawn", "crates/util/vmux_spawn"),
    CrateSpec::sdk("vmux_api", "crates/util/vmux_api"),
    CrateSpec::sdk("vmux_channel", "crates/util/vmux_channel"),
    CrateSpec::sdk("vmux_menu", "crates/util/vmux_menu"),
    CrateSpec::sdk("vmux_store", "crates/util/vmux_store"),
    CrateSpec::sdk("vmux_watch", "crates/util/vmux_watch"),
    CrateSpec::sdk("vmux_profile", "crates/util/vmux_profile"),
    CrateSpec::product("vmux_vm", "crates/util/vmux_vm"),
    CrateSpec::cef("vmux_cef", "patches/bevy_cef-0.5.2"),
    CrateSpec::sdk("vmux_transport", "crates/util/vmux_transport"),
    CrateSpec::sdk("vmux_ecs", "crates/util/vmux_ecs"),
    CrateSpec::sdk("vmux_job", "crates/util/vmux_job"),
    CrateSpec::sdk("vmux_runner", "crates/util/vmux_runner"),
    CrateSpec::sdk("vmux_http", "crates/util/vmux_http"),
    CrateSpec::sdk("vmux_quic", "crates/util/vmux_quic"),
    CrateSpec::sdk("vmux_lsp", "crates/util/vmux_lsp"),
    CrateSpec::sdk("vmux_test", "crates/util/vmux_test"),
    CrateSpec::sdk("vmux_ui", "crates/util/vmux_ui"),
    CrateSpec::sdk("vmux_page", "crates/util/vmux_page"),
    CrateSpec::sdk("vmux_window", "crates/util/vmux_window"),
    CrateSpec::sdk("vmux_sdk", "crates/util/vmux_sdk"),
    CrateSpec::product("vmux_process", "crates/util/vmux_process"),
    CrateSpec::product("vmux_feature", "crates/feature/vmux_feature"),
    CrateSpec::product("vmux_project", "crates/feature/vmux_project"),
    CrateSpec::product("vmux_account", "crates/feature/vmux_account"),
    CrateSpec::product("vmux_container", "crates/feature/vmux_container"),
    CrateSpec::product("vmux_git", "crates/feature/vmux_git"),
    CrateSpec::product("vmux_history", "crates/feature/vmux_history"),
    CrateSpec::server("vmux_service", "crates/feature/vmux_service"),
    CrateSpec::product("vmux_tool", "crates/feature/vmux_tool"),
    CrateSpec::server("vmux_remote", "crates/feature/vmux_remote"),
    CrateSpec::product("vmux_command", "crates/feature/vmux_command"),
    CrateSpec::server("vmux_mcp", "crates/util/vmux_mcp"),
    CrateSpec::product("vmux_input", "crates/feature/vmux_input"),
    CrateSpec::product("vmux_session", "crates/feature/vmux_session"),
    CrateSpec::product("vmux_layout", "crates/feature/vmux_layout"),
    CrateSpec::product("vmux_gallery", "crates/feature/vmux_gallery"),
    CrateSpec::product("vmux_knowledge", "crates/feature/vmux_knowledge"),
    CrateSpec::product("vmux_setting", "crates/feature/vmux_setting"),
    CrateSpec::product("vmux_simulator", "crates/feature/vmux_simulator"),
    CrateSpec::product("vmux_vault", "crates/feature/vmux_vault"),
    CrateSpec::product("vmux_shortcut", "crates/feature/vmux_shortcut"),
    CrateSpec::product("vmux_space", "crates/feature/vmux_space"),
    CrateSpec::product("vmux_bookmark", "crates/feature/vmux_bookmark"),
    CrateSpec::product("vmux_editor", "crates/feature/vmux_editor"),
    CrateSpec::product("vmux_start", "crates/feature/vmux_start"),
    CrateSpec::product("vmux_team", "crates/feature/vmux_team"),
    CrateSpec::product("vmux_terminal", "crates/feature/vmux_terminal"),
    CrateSpec::product("vmux_acp", "crates/feature/vmux_acp"),
    CrateSpec::product("vmux_browser", "crates/util/vmux_browser"),
    CrateSpec::product("vmux_extension", "crates/feature/vmux_extension"),
    CrateSpec::product("vmux_app", "crates/util/vmux_app"),
    CrateSpec::product("vmux_desktop", "crates/app/vmux_desktop"),
    CrateSpec::product("vmux_mobile", "crates/app/vmux_mobile"),
    CrateSpec::product("vmux_tui_core", "crates/util/vmux_tui"),
    CrateSpec::product("vmux_dx", "crates/feature/vmux_dx"),
    CrateSpec::product("vmux_cli", "crates/app/vmux_cli"),
];
