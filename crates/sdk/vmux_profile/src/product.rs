#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Product {
    pub build_profile: &'static str,
    pub git_hash: &'static str,
}

impl Product {
    pub const DATA_NAME: &'static str = env!("VMUX_HOST_DATA_NAME");
    pub const REMOTE_DATA_NAME: &'static str = env!("VMUX_HOST_REMOTE_DATA_NAME");
    pub const RUNTIME_STEM: &'static str = env!("VMUX_HOST_RUNTIME_STEM");
    pub const KEYCHAIN_SERVICE: &'static str = env!("VMUX_HOST_KEYCHAIN_SERVICE");
    pub const KEYCHAIN_LABEL: &'static str = env!("VMUX_HOST_KEYCHAIN_LABEL");
    pub const STABLE_ENDPOINT: &'static str = env!("VMUX_HOST_STABLE_ENDPOINT");
    pub const PREVIEW_ENDPOINT: &'static str = env!("VMUX_HOST_PREVIEW_ENDPOINT");
    pub const CAMERA: bool = matches!(env!("VMUX_HOST_CAMERA").as_bytes(), b"true");
    pub const MICROPHONE: bool = matches!(env!("VMUX_HOST_MICROPHONE").as_bytes(), b"true");
    pub const SCREEN: bool = matches!(env!("VMUX_HOST_SCREEN").as_bytes(), b"true");

    pub const fn name() -> &'static str {
        env!("VMUX_HOST_NAME")
    }

    pub const fn tray_icon() -> &'static [u8] {
        include_bytes!(env!("VMUX_HOST_TRAY_ICON"))
    }

    pub const fn config_name() -> &'static str {
        env!("VMUX_HOST_CONFIG_NAME")
    }

    pub const fn service_name() -> &'static str {
        env!("VMUX_HOST_SERVICE_NAME")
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
}
