#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Product {
    pub build_profile: &'static str,
    pub git_hash: &'static str,
}

impl Product {
    pub const fn current() -> Self {
        Self {
            build_profile: crate::BUILD_PROFILE,
            git_hash: crate::GIT_HASH,
        }
    }

    pub fn display_name() -> String {
        let current = Self::current();
        match current.build_profile {
            "release" => Self::name().into(),
            "local" => format!("{} ({})", Self::name(), current.git_hash),
            "dev" => format!("{} Dev ({})", Self::name(), current.git_hash),
            other => format!("{} ({other})", Self::name()),
        }
    }

    pub const fn name() -> &'static str {
        env!("VMUX_HOST_NAME")
    }

    pub const fn namespace() -> &'static str {
        env!("VMUX_HOST_NAMESPACE")
    }

    pub const fn tray_icon() -> &'static [u8] {
        include_bytes!(env!("VMUX_HOST_TRAY_ICON"))
    }

    pub const fn data_name() -> &'static str {
        env!("VMUX_HOST_DATA_NAME")
    }

    pub const fn config_name() -> &'static str {
        env!("VMUX_HOST_CONFIG_NAME")
    }

    pub const fn service_name() -> &'static str {
        env!("VMUX_HOST_SERVICE_NAME")
    }

    pub const fn bundle_id() -> &'static str {
        env!("VMUX_HOST_BUNDLE_ID")
    }

    pub const fn mobile_id() -> &'static str {
        env!("VMUX_HOST_MOBILE_ID")
    }

    pub const fn remote_data_name() -> &'static str {
        env!("VMUX_HOST_REMOTE_DATA_NAME")
    }

    pub const fn service_id() -> &'static str {
        env!("VMUX_HOST_SERVICE_ID")
    }

    pub const fn service_bundle() -> &'static str {
        env!("VMUX_HOST_SERVICE_BUNDLE")
    }

    pub const fn agent_plist() -> &'static str {
        env!("VMUX_HOST_AGENT_PLIST")
    }

    pub const fn runtime_stem() -> &'static str {
        env!("VMUX_HOST_RUNTIME_STEM")
    }

    pub const fn cli_id() -> &'static str {
        env!("VMUX_HOST_CLI_ID")
    }

    pub const fn keychain_service() -> &'static str {
        env!("VMUX_HOST_KEYCHAIN_SERVICE")
    }

    pub const fn keychain_label() -> &'static str {
        env!("VMUX_HOST_KEYCHAIN_LABEL")
    }

    pub const fn stable_endpoint() -> &'static str {
        env!("VMUX_HOST_STABLE_ENDPOINT")
    }

    pub const fn preview_endpoint() -> &'static str {
        env!("VMUX_HOST_PREVIEW_ENDPOINT")
    }

    pub const fn camera() -> bool {
        matches!(env!("VMUX_HOST_CAMERA").as_bytes(), b"true")
    }

    pub const fn microphone() -> bool {
        matches!(env!("VMUX_HOST_MICROPHONE").as_bytes(), b"true")
    }

    pub const fn screen() -> bool {
        matches!(env!("VMUX_HOST_SCREEN").as_bytes(), b"true")
    }
}
