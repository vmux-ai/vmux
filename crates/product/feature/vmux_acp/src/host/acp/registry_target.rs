use std::env::consts;
use std::str::FromStr;

#[cfg(test)]
use super::registry::RegistryAgent;
use super::registry::{BinaryTarget, Distribution, Registry, Runtime};

impl FromStr for Registry {
    type Err = String;

    fn from_str(json: &str) -> Result<Self, Self::Err> {
        serde_json::from_str(json).map_err(|error| format!("acp registry: parse failed: {error}"))
    }
}

impl Distribution {
    #[cfg(test)]
    pub fn host_target() -> Option<&'static str> {
        match (consts::OS, consts::ARCH) {
            ("macos", "aarch64") => Some("darwin-aarch64"),
            ("macos", "x86_64") => Some("darwin-x86_64"),
            ("linux", "aarch64") => Some("linux-aarch64"),
            ("linux", "x86_64") => Some("linux-x86_64"),
            ("windows", "aarch64") => Some("windows-aarch64"),
            ("windows", "x86_64") => Some("windows-x86_64"),
            _ => None,
        }
    }

    pub fn binary_for_host(&self) -> Option<&BinaryTarget> {
        let target = match (consts::OS, consts::ARCH) {
            ("macos", "aarch64") => "darwin-aarch64",
            ("macos", "x86_64") => "darwin-x86_64",
            ("linux", "aarch64") => "linux-aarch64",
            ("linux", "x86_64") => "linux-x86_64",
            ("windows", "aarch64") => "windows-aarch64",
            ("windows", "x86_64") => "windows-x86_64",
            _ => return None,
        };
        self.binary.as_ref()?.get(target)
    }

    pub fn installable(&self) -> bool {
        self.binary_for_host().is_some() || self.npx.is_some() || self.uvx.is_some()
    }

    pub fn preferred_runtime(&self) -> Runtime {
        if self.binary_for_host().is_some() {
            Runtime::None
        } else if self.npx.is_some() {
            Runtime::Node
        } else if self.uvx.is_some() {
            Runtime::Uv
        } else {
            Runtime::None
        }
    }
}

#[cfg(test)]
impl RegistryAgent {
    pub(crate) fn test(id: &str, name: &str, icon: Option<&str>) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            version: None,
            description: None,
            icon: icon.map(str::to_string),
            distribution: Default::default(),
        }
    }
}
