use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::{self, Write};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ops;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProductMetadataError {
    CustomIdentityMismatch,
    CustomNameAliasesDefault,
    CustomDirectoryConflict,
    AssetCanonicalize { path: PathBuf, detail: String },
    AssetNotAFile(PathBuf),
    AssetPathNotUtf8,
    AssetPathControlChar,
    InvalidBooleanFlag(&'static str),
    InvalidSegment(String),
    InvalidNamespace(String),
    NamespaceRequiresReverseDomain,
    InvalidEndpoint(String),
}

impl fmt::Display for ProductMetadataError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CustomIdentityMismatch => formatter.write_str(
                "A custom host requires a distinct VMUX_HOST_NAME and VMUX_HOST_NAMESPACE together",
            ),
            Self::CustomNameAliasesDefault => formatter
                .write_str("A custom host name cannot alias Vmux on a case-insensitive filesystem"),
            Self::CustomDirectoryConflict => formatter
                .write_str("A custom host cannot share the Vmux data or configuration directory"),
            Self::AssetCanonicalize { path, detail } => {
                write!(formatter, "Host asset {}: {detail}", path.display())
            }
            Self::AssetNotAFile(path) => {
                write!(formatter, "Host asset is not a file: {}", path.display())
            }
            Self::AssetPathNotUtf8 => formatter.write_str("Host asset path must be UTF-8"),
            Self::AssetPathControlChar => {
                formatter.write_str("Host asset path contains a control character")
            }
            Self::InvalidBooleanFlag(key) => write!(formatter, "{key} must be true or false"),
            Self::InvalidSegment(value) => {
                write!(formatter, "Invalid host name or path segment: {value:?}")
            }
            Self::InvalidNamespace(value) => {
                write!(
                    formatter,
                    "Invalid reverse-domain VMUX_HOST_NAMESPACE: {value:?}"
                )
            }
            Self::NamespaceRequiresReverseDomain => {
                formatter.write_str("VMUX_HOST_NAMESPACE requires a reverse-domain identifier")
            }
            Self::InvalidEndpoint(key) => write!(
                formatter,
                "{key} must be an HTTPS URL or empty to disable the channel"
            ),
        }
    }
}

impl Error for ProductMetadataError {}

pub struct ProductMetadata {
    pub values: BTreeMap<&'static str, String>,
}

impl ops::Index<&str> for ProductMetadata {
    type Output = str;

    fn index(&self, key: &str) -> &Self::Output {
        self.values.get(key).expect("accepted host metadata key")
    }
}

impl fmt::Display for ProductMetadata {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("{")?;
        for (index, (key, value)) in self.values.iter().enumerate() {
            if index != 0 {
                formatter.write_str(",")?;
            }
            write!(formatter, "{}:{}", QuotedJson(key), QuotedJson(value))?;
        }
        formatter.write_str("}")
    }
}

impl TryFrom<(&Path, &BTreeMap<String, String>)> for ProductMetadata {
    type Error = ProductMetadataError;

    fn try_from((root, input): (&Path, &BTreeMap<String, String>)) -> Result<Self, Self::Error> {
        let name = input
            .get("VMUX_HOST_NAME")
            .cloned()
            .unwrap_or_else(|| "Vmux".into());
        let namespace = input
            .get("VMUX_HOST_NAMESPACE")
            .cloned()
            .unwrap_or_else(|| "ai.vmux".into());
        ValidSegment::try_from(name.as_str())?;
        ValidNamespace::try_from(namespace.as_str())?;
        let custom = namespace != "ai.vmux";
        if custom != (name != "Vmux") {
            return Err(ProductMetadataError::CustomIdentityMismatch);
        }
        if custom && name.eq_ignore_ascii_case("Vmux") {
            return Err(ProductMetadataError::CustomNameAliasesDefault);
        }
        let mut values =
            IdentityValues::try_from((input, name.as_str(), namespace.as_str(), custom))?.0;
        let assets = AssetValues::try_from((input, root, custom))?.0;
        values.extend(assets);
        Ok(Self { values })
    }
}

struct IdentityValues(BTreeMap<&'static str, String>);

impl TryFrom<(&BTreeMap<String, String>, &str, &str, bool)> for IdentityValues {
    type Error = ProductMetadataError;

    fn try_from(
        (input, name, namespace, custom): (&BTreeMap<String, String>, &str, &str, bool),
    ) -> Result<Self, Self::Error> {
        let config = if custom {
            format!(".{}", namespace.replace('.', "-"))
        } else {
            ".vmux".into()
        };
        let data_default = if custom { namespace } else { name };
        let remote_data = if custom {
            format!("{namespace} Remote")
        } else {
            "Vmux Remote".into()
        };
        let runtime_stem = if custom {
            namespace.replace('.', "-")
        } else {
            "vmux".into()
        };
        let data_name = input
            .get("VMUX_HOST_DATA_NAME")
            .cloned()
            .unwrap_or_else(|| data_default.into());
        let config_name = input
            .get("VMUX_HOST_CONFIG_NAME")
            .cloned()
            .unwrap_or(config);
        let mut values = BTreeMap::new();
        for (key, value) in [
            ("VMUX_HOST_NAME", name.to_string()),
            ("VMUX_HOST_NAMESPACE", namespace.to_string()),
            ("VMUX_HOST_DATA_NAME", data_name),
            ("VMUX_HOST_CONFIG_NAME", config_name),
            ("VMUX_HOST_SERVICE_NAME", format!("{name} Service")),
            ("VMUX_HOST_SERVICE_BUNDLE", format!("{name} Service.app")),
            ("VMUX_HOST_BUNDLE_ID", format!("{namespace}.desktop")),
            ("VMUX_HOST_MOBILE_ID", format!("{namespace}.mobile")),
            ("VMUX_HOST_REMOTE_DATA_NAME", remote_data),
            ("VMUX_HOST_SERVICE_ID", format!("{namespace}.service")),
            (
                "VMUX_HOST_AGENT_PLIST",
                format!("{namespace}.service.plist"),
            ),
            ("VMUX_HOST_RUNTIME_STEM", runtime_stem),
            ("VMUX_HOST_CLI_ID", format!("{namespace}.cli")),
            (
                "VMUX_HOST_KEYCHAIN_SERVICE",
                format!("{namespace}.safe-storage"),
            ),
            ("VMUX_HOST_KEYCHAIN_LABEL", format!("{name} Safe Storage")),
        ] {
            ValidSegment::try_from(value.as_str())?;
            values.insert(key, value);
        }
        if custom
            && (values
                .get("VMUX_HOST_DATA_NAME")
                .is_some_and(|v| v.eq_ignore_ascii_case("Vmux"))
                || values
                    .get("VMUX_HOST_CONFIG_NAME")
                    .is_some_and(|v| v.eq_ignore_ascii_case(".vmux")))
        {
            return Err(ProductMetadataError::CustomDirectoryConflict);
        }
        Ok(Self(values))
    }
}

struct AssetValues(BTreeMap<&'static str, String>);

impl TryFrom<(&BTreeMap<String, String>, &Path, bool)> for AssetValues {
    type Error = ProductMetadataError;

    fn try_from(
        (input, root, custom): (&BTreeMap<String, String>, &Path, bool),
    ) -> Result<Self, Self::Error> {
        let mut values = BTreeMap::new();
        for (key, default) in [
            ("VMUX_HOST_ICON", "packaging/macos/Vmux.icns"),
            ("VMUX_HOST_TRAY_ICON", "packaging/macos/tray.png"),
            (
                "VMUX_HOST_ENTITLEMENTS",
                "packaging/macos/Vmux.entitlements",
            ),
            (
                "VMUX_HOST_DEV_ENTITLEMENTS",
                "packaging/macos/VmuxDev.entitlements",
            ),
            (
                "VMUX_HOST_USAGE_DESCRIPTIONS",
                "packaging/macos/usage-descriptions.plist",
            ),
            (
                "VMUX_HOST_DMG_BACKGROUND",
                "packaging/macos/dmg-background.png",
            ),
            (
                "VMUX_HOST_MOBILE_ICON",
                "packaging/ios/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png",
            ),
            ("VMUX_HOST_MOBILE_PLIST", "packaging/ios/Info.plist"),
            (
                "VMUX_HOST_MOBILE_LAUNCH",
                "packaging/ios/LaunchScreen.storyboard",
            ),
            (
                "VMUX_HOST_MOBILE_PRIVACY",
                "packaging/ios/PrivacyInfo.xcprivacy",
            ),
            (
                "VMUX_HOST_MOBILE_ENTITLEMENTS",
                "packaging/ios/Vmux.entitlements",
            ),
        ] {
            let value = input.get(key).cloned().unwrap_or_else(|| default.into());
            let path = PathBuf::from(&value);
            let full = if path.is_absolute() {
                path
            } else {
                root.join(path)
            };
            let canonical =
                full.canonicalize()
                    .map_err(|error| ProductMetadataError::AssetCanonicalize {
                        path: full,
                        detail: error.to_string(),
                    })?;
            if !canonical.is_file() {
                return Err(ProductMetadataError::AssetNotAFile(canonical));
            }
            let text = canonical
                .to_str()
                .ok_or(ProductMetadataError::AssetPathNotUtf8)?;
            if text.chars().any(char::is_control) {
                return Err(ProductMetadataError::AssetPathControlChar);
            }
            values.insert(key, text.into());
        }
        for (key, default) in [
            ("VMUX_HOST_STABLE_ENDPOINT", "https://vmux.ai/updates.json"),
            (
                "VMUX_HOST_PREVIEW_ENDPOINT",
                "https://github.com/vmux-ai/vmux/releases/download/nightly/updates-preview.json",
            ),
        ] {
            let fallback = if custom { "" } else { default };
            let endpoint = input.get(key).cloned().unwrap_or_else(|| fallback.into());
            ValidEndpoint::try_from((key, endpoint.as_str()))?;
            values.insert(key, endpoint);
        }
        for key in [
            "VMUX_HOST_CAMERA",
            "VMUX_HOST_MICROPHONE",
            "VMUX_HOST_SCREEN",
        ] {
            let fallback = if custom { "false" } else { "true" };
            let value = input.get(key).cloned().unwrap_or_else(|| fallback.into());
            if !matches!(value.as_str(), "true" | "false") {
                return Err(ProductMetadataError::InvalidBooleanFlag(key));
            }
            values.insert(key, value);
        }
        Ok(Self(values))
    }
}

struct QuotedJson<'a>(&'a str);

impl fmt::Display for QuotedJson<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("\"")?;
        for character in self.0.chars() {
            match character {
                '"' => formatter.write_str("\\\"")?,
                '\\' => formatter.write_str("\\\\")?,
                other => formatter.write_char(other)?,
            }
        }
        formatter.write_str("\"")
    }
}

struct ValidSegment;

impl TryFrom<&str> for ValidSegment {
    type Error = ProductMetadataError;

    fn try_from(value: &str) -> Result<Self, ProductMetadataError> {
        if value.is_empty()
            || value.len() > 255
            || matches!(value, "." | "..")
            || value.trim() != value
            || value
                .chars()
                .any(|character| character.is_control() || matches!(character, '/' | '\\' | ':'))
        {
            return Err(ProductMetadataError::InvalidSegment(value.to_string()));
        }
        Ok(Self)
    }
}

struct ValidNamespace;

impl TryFrom<&str> for ValidNamespace {
    type Error = ProductMetadataError;

    fn try_from(value: &str) -> Result<Self, ProductMetadataError> {
        let mut count = 0;
        for segment in value.split('.') {
            let mut bytes = segment.bytes();
            if !bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
                || !bytes
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            {
                return Err(ProductMetadataError::InvalidNamespace(value.to_string()));
            }
            count += 1;
        }
        if count < 2 {
            return Err(ProductMetadataError::NamespaceRequiresReverseDomain);
        }
        Ok(Self)
    }
}

struct ValidEndpoint;

impl TryFrom<(&str, &str)> for ValidEndpoint {
    type Error = ProductMetadataError;

    fn try_from((key, value): (&str, &str)) -> Result<Self, ProductMetadataError> {
        let invalid = || ProductMetadataError::InvalidEndpoint(key.to_string());
        if value.is_empty() {
            return Ok(Self);
        }
        let Some(rest) = value.strip_prefix("https://") else {
            return Err(invalid());
        };
        for byte in value.bytes() {
            if !byte.is_ascii_graphic()
                || matches!(byte, b'\\' | b'"' | b'<' | b'>' | b'`' | b'{' | b'}' | b'#')
            {
                return Err(invalid());
            }
        }
        let mut bytes = value.bytes();
        while let Some(byte) = bytes.next() {
            if byte == b'%'
                && (!bytes.next().is_some_and(|byte| byte.is_ascii_hexdigit())
                    || !bytes.next().is_some_and(|byte| byte.is_ascii_hexdigit()))
            {
                return Err(invalid());
            }
        }
        let authority = rest.split(['/', '?']).next().unwrap_or_default();
        let (host, port) = if let Some(ipv6) = authority.strip_prefix('[') {
            let Some((address, suffix)) = ipv6.split_once(']') else {
                return Err(invalid());
            };
            if address.parse::<Ipv6Addr>().is_err() {
                return Err(invalid());
            }
            let port = match suffix.strip_prefix(':') {
                Some(port) => Some(port),
                None if suffix.is_empty() => None,
                None => return Err(invalid()),
            };
            (address, port)
        } else {
            let (host, port) = match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            };
            if host.is_empty() || host.len() > 253 {
                return Err(invalid());
            }
            if host
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'.')
            {
                if host.parse::<Ipv4Addr>().is_err() {
                    return Err(invalid());
                }
            } else {
                for label in host.strip_suffix('.').unwrap_or(host).split('.') {
                    if label.is_empty()
                        || label.len() > 63
                        || !label.as_bytes()[0].is_ascii_alphanumeric()
                        || !label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                        || !label
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                    {
                        return Err(invalid());
                    }
                }
            }
            (host, port)
        };
        if host.is_empty() {
            return Err(invalid());
        }
        if let Some(port) = port
            && (port.is_empty()
                || !port.bytes().all(|byte| byte.is_ascii_digit())
                || !port.parse::<u16>().is_ok_and(|port| port != 0))
        {
            return Err(invalid());
        }
        Ok(Self)
    }
}
