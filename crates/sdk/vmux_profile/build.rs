use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.join("../../..");
    let in_monorepo = root.join("packaging/macos/Vmux.icns").is_file();
    emit_git_env(in_monorepo);
    emit_platform_cfg();
    ProductMetadata::current(&root)
        .unwrap_or_else(|error| panic!("Invalid product host configuration: {error}"))
        .emit();
}

fn emit_platform_cfg() {
    println!("cargo::rustc-check-cfg=cfg(host)");
    println!("cargo::rustc-check-cfg=cfg(ui)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let phone = os == "ios";
    if phone || os == "macos" {
        println!("cargo::rustc-cfg=ui");
    }
    if !phone {
        println!("cargo::rustc-cfg=host");
    }
}

fn emit_git_env(in_monorepo: bool) {
    println!("cargo::rerun-if-env-changed=VMUX_CI_VALIDATION");
    println!("cargo::rerun-if-env-changed=VMUX_TARGET_DESTINATION");
    println!("cargo::rerun-if-env-changed=VMUX_HOST_NAME");
    let identity = BuildIdentity::read(in_monorepo);
    println!("cargo::rustc-env=VMUX_GIT_HASH={}", identity.hash);
    println!("cargo::rustc-env=VMUX_GIT_BRANCH={}", identity.branch);
    let worktree = if !in_monorepo {
        "external".to_string()
    } else if BuildIdentity::validation() {
        "ci-validation".to_string()
    } else {
        git_stdout(&["rev-parse", "--show-toplevel"]).unwrap_or_else(|| "unknown".to_string())
    };
    println!(
        "cargo::rustc-env=VMUX_WORKTREE_ID={:016x}",
        stable_hash(&worktree)
    );
    let profile = std::env::var("VMUX_BUILD_PROFILE").unwrap_or_else(|_| {
        match std::env::var("PROFILE").as_deref() {
            Ok("release") => "release".to_string(),
            _ => "dev".to_string(),
        }
    });
    println!("cargo::rustc-env=VMUX_BUILD_PROFILE={profile}");
    println!(
        "cargo::rustc-env=VMUX_BUILD_TITLE={}",
        identity.title(&profile)
    );
    println!("cargo::rerun-if-env-changed=VMUX_BUILD_PROFILE");
    if !in_monorepo || BuildIdentity::validation() {
        return;
    }
    let mut refs = vec!["HEAD".to_string(), "logs/HEAD".to_string()];
    if let Some(head_ref) = git_stdout(&["symbolic-ref", "--quiet", "HEAD"]) {
        refs.push(head_ref);
    }
    for rel in refs {
        if let Some(path) = git_stdout(&["rev-parse", "--git-path", &rel])
            && Path::new(&path).exists()
        {
            println!("cargo::rerun-if-changed={path}");
        }
    }
}

struct BuildIdentity {
    hash: String,
    branch: String,
    name: String,
}

impl BuildIdentity {
    fn read(in_monorepo: bool) -> Self {
        if !in_monorepo {
            return Self {
                hash: env!("CARGO_PKG_VERSION").to_string(),
                branch: String::new(),
                name: std::env::var("VMUX_HOST_NAME").unwrap_or_else(|_| "Vmux".to_string()),
            };
        }
        if Self::validation() {
            return Self {
                hash: "ci-validation".to_string(),
                branch: String::new(),
                name: std::env::var("VMUX_HOST_NAME").unwrap_or_else(|_| "Vmux".to_string()),
            };
        }
        Self {
            hash: git_stdout(&["rev-parse", "--short=7", "HEAD"])
                .unwrap_or_else(|| "unknown".to_string()),
            branch: git_stdout(&["symbolic-ref", "--quiet", "--short", "HEAD"]).unwrap_or_default(),
            name: std::env::var("VMUX_HOST_NAME").unwrap_or_else(|_| "Vmux".to_string()),
        }
    }

    fn validation() -> bool {
        if std::env::var("VMUX_CI_VALIDATION").as_deref() != Ok("1") {
            return false;
        }
        if std::env::var("PROFILE").as_deref() == Ok("release") {
            return false;
        }
        !matches!(
            std::env::var("VMUX_BUILD_PROFILE").as_deref(),
            Ok("local" | "release")
        )
    }

    fn title(&self, profile: &str) -> String {
        let source = if self.branch.is_empty() {
            &self.hash
        } else {
            &self.branch
        };
        match profile {
            "release" => self.name.clone(),
            "local" => format!("{} ({source})", self.name),
            "dev" => format!("{} Dev ({source})", self.name),
            other => format!("{} ({other})", self.name),
        }
    }
}

fn stable_hash(value: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in value.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn git_stdout(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

struct ProductMetadata {
    values: BTreeMap<&'static str, String>,
}

impl ProductMetadata {
    fn current(root: &Path) -> Result<Self, String> {
        let mut values = BTreeMap::new();
        for (key, value) in std::env::vars_os() {
            let Some(name) = key.to_str() else {
                continue;
            };
            if !name.starts_with("VMUX_HOST_") {
                continue;
            }
            let value = value
                .into_string()
                .map_err(|_| format!("{name} must be UTF-8"))?;
            values.insert(name.into(), value);
        }
        Self::parse(root, &values)
    }

    fn parse(root: &Path, input: &BTreeMap<String, String>) -> Result<Self, String> {
        let name = Self::input(input, "VMUX_HOST_NAME", "Vmux");
        let namespace = Self::input(input, "VMUX_HOST_NAMESPACE", "ai.vmux");
        Self::segment(&name)?;
        Self::namespace(&namespace)?;
        let custom = namespace != "ai.vmux";
        if custom != (name != "Vmux") {
            return Err(
                "A custom host requires a distinct VMUX_HOST_NAME and VMUX_HOST_NAMESPACE together"
                    .into(),
            );
        }
        if custom && name.eq_ignore_ascii_case("Vmux") {
            return Err(
                "A custom host name cannot alias Vmux on a case-insensitive filesystem".into(),
            );
        }
        let mut product = Self {
            values: BTreeMap::new(),
        };
        product.parse_identity(input, &name, &namespace, custom)?;
        product.parse_assets(root, input)?;
        product.parse_endpoints(input, custom)?;
        product.parse_capabilities(input, custom)?;
        Ok(product)
    }

    fn parse_identity(
        &mut self,
        input: &BTreeMap<String, String>,
        name: &str,
        namespace: &str,
        custom: bool,
    ) -> Result<(), String> {
        let config = if custom {
            format!(".{}", namespace.replace('.', "-"))
        } else {
            ".vmux".into()
        };
        for (key, value) in [
            ("VMUX_HOST_NAME", name.to_string()),
            ("VMUX_HOST_NAMESPACE", namespace.to_string()),
            (
                "VMUX_HOST_DATA_NAME",
                Self::input(
                    input,
                    "VMUX_HOST_DATA_NAME",
                    if custom { namespace } else { name },
                ),
            ),
            (
                "VMUX_HOST_CONFIG_NAME",
                Self::input(input, "VMUX_HOST_CONFIG_NAME", &config),
            ),
            ("VMUX_HOST_SERVICE_NAME", format!("{name} Service")),
            ("VMUX_HOST_SERVICE_BUNDLE", format!("{name} Service.app")),
            ("VMUX_HOST_BUNDLE_ID", format!("{namespace}.desktop")),
            ("VMUX_HOST_MOBILE_ID", format!("{namespace}.mobile")),
            (
                "VMUX_HOST_REMOTE_DATA_NAME",
                if custom {
                    format!("{namespace} Remote")
                } else {
                    "Vmux Remote".into()
                },
            ),
            ("VMUX_HOST_SERVICE_ID", format!("{namespace}.service")),
            (
                "VMUX_HOST_AGENT_PLIST",
                format!("{namespace}.service.plist"),
            ),
            (
                "VMUX_HOST_RUNTIME_STEM",
                if custom {
                    namespace.replace('.', "-")
                } else {
                    "vmux".into()
                },
            ),
            ("VMUX_HOST_CLI_ID", format!("{namespace}.cli")),
            (
                "VMUX_HOST_KEYCHAIN_SERVICE",
                format!("{namespace}.safe-storage"),
            ),
            ("VMUX_HOST_KEYCHAIN_LABEL", format!("{name} Safe Storage")),
        ] {
            Self::segment(&value)?;
            self.values.insert(key, value);
        }
        if custom
            && (self
                .value("VMUX_HOST_DATA_NAME")
                .eq_ignore_ascii_case("Vmux")
                || self
                    .value("VMUX_HOST_CONFIG_NAME")
                    .eq_ignore_ascii_case(".vmux"))
        {
            return Err(
                "A custom host cannot share the Vmux data or configuration directory".into(),
            );
        }
        Ok(())
    }

    fn parse_assets(
        &mut self,
        root: &Path,
        input: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let in_monorepo = root.join("packaging/macos/Vmux.icns").is_file();
        let fallback = if in_monorepo {
            None
        } else {
            let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
            let placeholder = out_dir.join("tray.png");
            if !placeholder.exists() {
                std::fs::write(&placeholder, b"").map_err(|error| error.to_string())?;
            }
            Some(placeholder.to_string_lossy().into_owned())
        };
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
            let resolved = match (input.get(key), &fallback) {
                (Some(explicit), _) => Self::asset(root, explicit)?,
                (None, Some(placeholder)) if key == "VMUX_HOST_TRAY_ICON" => placeholder.clone(),
                (None, Some(_)) => String::new(),
                (None, None) => Self::asset(root, default)?,
            };
            self.values.insert(key, resolved);
        }
        Ok(())
    }

    fn parse_endpoints(
        &mut self,
        input: &BTreeMap<String, String>,
        custom: bool,
    ) -> Result<(), String> {
        for (key, default) in [
            ("VMUX_HOST_STABLE_ENDPOINT", "https://vmux.ai/updates.json"),
            (
                "VMUX_HOST_PREVIEW_ENDPOINT",
                "https://github.com/vmux-ai/vmux/releases/download/nightly/updates-preview.json",
            ),
        ] {
            let endpoint = Self::input(input, key, if custom { "" } else { default });
            if !Self::endpoint(&endpoint) {
                return Err(format!(
                    "{key} must be an HTTPS URL or empty to disable the channel"
                ));
            }
            self.values.insert(key, endpoint);
        }
        Ok(())
    }

    fn parse_capabilities(
        &mut self,
        input: &BTreeMap<String, String>,
        custom: bool,
    ) -> Result<(), String> {
        for key in [
            "VMUX_HOST_CAMERA",
            "VMUX_HOST_MICROPHONE",
            "VMUX_HOST_SCREEN",
        ] {
            let value = Self::input(input, key, if custom { "false" } else { "true" });
            if !matches!(value.as_str(), "true" | "false") {
                return Err(format!("{key} must be true or false"));
            }
            self.values.insert(key, value);
        }
        Ok(())
    }

    fn value(&self, key: &str) -> &str {
        self.values.get(key).expect("accepted host metadata key")
    }

    fn emit(&self) {
        for (key, value) in &self.values {
            println!("cargo::rerun-if-env-changed={key}");
            println!("cargo::rustc-env={key}={value}");
            if !value.is_empty()
                && matches!(
                    *key,
                    "VMUX_HOST_ICON"
                        | "VMUX_HOST_TRAY_ICON"
                        | "VMUX_HOST_ENTITLEMENTS"
                        | "VMUX_HOST_DEV_ENTITLEMENTS"
                        | "VMUX_HOST_USAGE_DESCRIPTIONS"
                        | "VMUX_HOST_DMG_BACKGROUND"
                        | "VMUX_HOST_MOBILE_ICON"
                        | "VMUX_HOST_MOBILE_PLIST"
                        | "VMUX_HOST_MOBILE_LAUNCH"
                        | "VMUX_HOST_MOBILE_PRIVACY"
                        | "VMUX_HOST_MOBILE_ENTITLEMENTS"
                )
            {
                println!("cargo::rerun-if-changed={value}");
            }
        }
    }

    fn input(input: &BTreeMap<String, String>, key: &str, default: &str) -> String {
        match input.get(key) {
            Some(value) => value.clone(),
            None => default.into(),
        }
    }

    fn segment(value: &str) -> Result<(), String> {
        if value.is_empty()
            || value.len() > 255
            || matches!(value, "." | "..")
            || value.trim() != value
            || value
                .chars()
                .any(|character| character.is_control() || matches!(character, '/' | '\\' | ':'))
        {
            return Err(format!("Invalid host name or path segment: {value:?}"));
        }
        Ok(())
    }

    fn namespace(value: &str) -> Result<(), String> {
        let mut count = 0;
        for segment in value.split('.') {
            let mut bytes = segment.bytes();
            if !bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
                || !bytes
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            {
                return Err(format!(
                    "Invalid reverse-domain VMUX_HOST_NAMESPACE: {value:?}"
                ));
            }
            count += 1;
        }
        if count < 2 {
            return Err("VMUX_HOST_NAMESPACE requires a reverse-domain identifier".into());
        }
        Ok(())
    }

    fn endpoint(value: &str) -> bool {
        if value.is_empty() {
            return true;
        }
        let Some(rest) = value.strip_prefix("https://") else {
            return false;
        };
        if value.bytes().any(|byte| {
            !byte.is_ascii_graphic()
                || matches!(byte, b'\\' | b'"' | b'<' | b'>' | b'`' | b'{' | b'}' | b'#')
        }) {
            return false;
        }
        let mut bytes = value.bytes();
        while let Some(byte) = bytes.next() {
            if byte == b'%'
                && (!bytes.next().is_some_and(|byte| byte.is_ascii_hexdigit())
                    || !bytes.next().is_some_and(|byte| byte.is_ascii_hexdigit()))
            {
                return false;
            }
        }
        let authority = rest.split(['/', '?']).next().unwrap_or_default();
        Self::authority(authority)
    }

    fn authority(authority: &str) -> bool {
        let (host, port) = if let Some(ipv6) = authority.strip_prefix('[') {
            let Some((address, suffix)) = ipv6.split_once(']') else {
                return false;
            };
            if address.parse::<std::net::Ipv6Addr>().is_err() {
                return false;
            }
            let port = match suffix.strip_prefix(':') {
                Some(port) => Some(port),
                None if suffix.is_empty() => None,
                None => return false,
            };
            (address, port)
        } else {
            let (host, port) = match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            };
            if host.is_empty() || host.len() > 253 {
                return false;
            }
            if host
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'.')
            {
                if host.parse::<std::net::Ipv4Addr>().is_err() {
                    return false;
                }
            } else if !Self::domain(host) {
                return false;
            }
            (host, port)
        };
        if host.is_empty() {
            return false;
        }
        match port {
            Some(port) => {
                !port.is_empty()
                    && port.bytes().all(|byte| byte.is_ascii_digit())
                    && port.parse::<u16>().is_ok_and(|port| port != 0)
            }
            None => true,
        }
    }

    fn domain(host: &str) -> bool {
        for label in host.strip_suffix('.').unwrap_or(host).split('.') {
            if label.is_empty()
                || label.len() > 63
                || !label.as_bytes()[0].is_ascii_alphanumeric()
                || !label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                || !label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            {
                return false;
            }
        }
        true
    }

    fn asset(root: &Path, value: &str) -> Result<String, String> {
        let path = PathBuf::from(value);
        let path = if path.is_absolute() {
            path
        } else {
            root.join(path)
        };
        let path = path
            .canonicalize()
            .map_err(|error| format!("Host asset {}: {error}", path.display()))?;
        if !path.is_file() {
            return Err(format!("Host asset is not a file: {}", path.display()));
        }
        let value = path.to_str().ok_or("Host asset path must be UTF-8")?;
        if value.chars().any(char::is_control) {
            return Err("Host asset path contains a control character".into());
        }
        Ok(value.into())
    }
}
