use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;

pub(crate) const DEFAULT_APP_ID: &str = "ai.vmux.Vmux";
pub(crate) const WINDOWS_MAX_AUMID_LEN: usize = 128;
pub(crate) const WINDOWS_HELPER_EXE: &str = "Vmux Helper.exe";
pub(crate) const WINDOWS_CEF_RENDER_EXE: &str = "bevy_cef_render_process.exe";
pub(crate) const WINDOWS_DESKTOP_EXE: &str = "vmux_desktop.exe";
pub(crate) const LINUX_HELPER_BIN: &str = "vmux-helper";
pub(crate) const LINUX_HELPER_DISPLAY_BIN: &str = "Vmux Helper";
pub(crate) const LINUX_CEF_RENDER_BIN: &str = "bevy_cef_render_process";

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct DesktopRuntimeConfig {
    pub app_id: String,
    pub cef_runtime_dir: Option<PathBuf>,
    pub cef_subprocess_exe: Option<PathBuf>,
    pub cef_library_search_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CefRuntimeLayout {
    pub runtime_dir: Option<PathBuf>,
    pub subprocess_exe: Option<PathBuf>,
    pub library_search_paths: Vec<PathBuf>,
}

#[cfg(test)]
impl CefRuntimeLayout {
    pub fn merged_ld_library_path(&self, existing: Option<&str>) -> Option<String> {
        let runtime_dir = self.runtime_dir.as_deref()?;
        let mut parts = vec![runtime_dir.to_string_lossy().into_owned()];
        if let Some(ld) = existing {
            for seg in ld.split(':').map(str::trim).filter(|s| !s.is_empty()) {
                if !parts.iter().any(|item| item == seg) {
                    parts.push(seg.to_string());
                }
            }
        }
        Some(parts.join(":"))
    }
}

impl Extend<PathBuf> for CefRuntimeLayout {
    fn extend<T: IntoIterator<Item = PathBuf>>(&mut self, iter: T) {
        for candidate in iter {
            if !self
                .library_search_paths
                .iter()
                .any(|existing| existing == &candidate)
            {
                self.library_search_paths.push(candidate);
            }
        }
    }
}

impl<'a> Extend<(Option<&'a str>, &'a str)> for CefRuntimeLayout {
    fn extend<T: IntoIterator<Item = (Option<&'a str>, &'a str)>>(&mut self, iter: T) {
        for (base, suffix) in iter {
            let Some(raw) = base.map(str::trim).filter(|v| !v.is_empty()) else {
                continue;
            };
            let path = if suffix.is_empty() {
                PathBuf::from(raw)
            } else {
                PathBuf::from(raw).join(suffix)
            };
            self.extend([path]);
        }
    }
}

impl<F: Fn(&Path) -> bool> From<(CefRuntimeLayout, Option<&Path>, &str, &[&str], F)>
    for CefRuntimeLayout
{
    fn from(
        (mut layout, exe_path, lib, helpers, is_file): (
            CefRuntimeLayout,
            Option<&Path>,
            &str,
            &[&str],
            F,
        ),
    ) -> Self {
        let runtime_dir = layout
            .library_search_paths
            .iter()
            .find(|d| is_file(&d.join(lib)))
            .cloned();
        if let Some(resolved) = &runtime_dir {
            layout.library_search_paths.retain(|item| item != resolved);
            layout.library_search_paths.insert(0, resolved.clone());
        }
        let exe_dir = exe_path.and_then(Path::parent);
        let subprocess_exe = exe_dir
            .and_then(|d| helpers.iter().map(|n| d.join(n)).find(|p| is_file(p)))
            .or_else(|| exe_path.map(Path::to_path_buf));
        Self {
            runtime_dir,
            subprocess_exe,
            library_search_paths: layout.library_search_paths,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppIdentityConfig {
    pub override_id: Option<String>,
    pub profile_id: Option<String>,
}

impl From<&AppIdentityConfig> for String {
    fn from(config: &AppIdentityConfig) -> Self {
        let sanitize = |raw: &str, max_len: usize| -> Self {
            let mut out = Self::new();
            let mut prev_dot = false;
            for ch in raw.trim().chars() {
                if ch.is_control() || ch.is_whitespace() {
                    continue;
                }
                if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                    out.push(ch);
                    prev_dot = false;
                } else if ch == '.' && !out.is_empty() && !prev_dot {
                    out.push('.');
                    prev_dot = true;
                }
                if out.len() >= max_len {
                    break;
                }
            }
            while out.ends_with('.') {
                out.pop();
            }
            out
        };
        if let Some(raw) = config.override_id.as_deref() {
            let clean = sanitize(raw, WINDOWS_MAX_AUMID_LEN);
            if !clean.is_empty() {
                return clean;
            }
        }
        let mut base = DEFAULT_APP_ID.to_string();
        if let Some(profile) = config.profile_id.as_deref().map(str::trim)
            && !profile.is_empty()
            && !profile.eq_ignore_ascii_case("personal")
        {
            let suffix = sanitize(profile, 48);
            if !suffix.is_empty() {
                base.push('.');
                base.push_str(&suffix);
            }
        }
        sanitize(&base, WINDOWS_MAX_AUMID_LEN)
    }
}

impl From<&AppIdentityConfig> for Vec<u16> {
    fn from(config: &AppIdentityConfig) -> Self {
        let mut wide: Self = String::from(config).encode_utf16().collect();
        wide.push(0);
        wide
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchArgv {
    pub args: Vec<String>,
}

impl From<&LaunchArgv> for bool {
    fn from(argv: &LaunchArgv) -> Self {
        argv.args
            .iter()
            .skip(1)
            .any(|arg| arg.starts_with("--type="))
    }
}

impl From<&LaunchArgv> for Vec<String> {
    fn from(argv: &LaunchArgv) -> Self {
        if bool::from(argv) {
            return Self::new();
        }
        let mut urls = Self::new();
        let mut push_candidate = |raw: &str| {
            let trimmed = raw.trim();
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .or_else(|| {
                    trimmed
                        .strip_prefix('\'')
                        .and_then(|value| value.strip_suffix('\''))
                })
                .unwrap_or(trimmed)
                .trim();
            if unquoted.chars().any(char::is_control) {
                return;
            }
            if unquoted
                .get(..7)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("vmux://"))
                && !urls.iter().any(|existing| existing == unquoted)
            {
                urls.push(unquoted.to_string());
            }
        };
        let mut after_separator = false;
        let mut expect_value = false;
        for raw in argv.args.iter().skip(1) {
            if expect_value {
                expect_value = false;
                push_candidate(raw);
                continue;
            }
            if !after_separator {
                if raw == "--" {
                    after_separator = true;
                    continue;
                }
                if matches!(raw.as_str(), "--url" | "--open-url" | "--deep-link") {
                    expect_value = true;
                    continue;
                }
                if let Some(value) = raw
                    .strip_prefix("--url=")
                    .or_else(|| raw.strip_prefix("--open-url="))
                    .or_else(|| raw.strip_prefix("--deep-link="))
                {
                    push_candidate(value);
                    continue;
                }
            }
            push_candidate(raw);
        }
        urls
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CefLayoutQuery {
    pub exe_path: Option<PathBuf>,
    pub cef_path_env: Option<String>,
    pub ld_library_path: Option<String>,
    pub xdg_data_home: Option<String>,
    pub local_app_data: Option<String>,
    pub home: Option<String>,
    pub arch: String,
}

impl<F: Fn(&Path) -> bool> From<(&CefLayoutQuery, &str, F)> for CefRuntimeLayout {
    fn from((query, target, is_file): (&CefLayoutQuery, &str, F)) -> Self {
        let mut layout = Self::default();
        layout.extend([(query.cef_path_env.as_deref(), "")]);
        if target == "windows" {
            if let Some(dir) = query.exe_path.as_deref().and_then(Path::parent) {
                layout.extend([dir.to_path_buf()]);
                let arch = if query.arch == "aarch64" {
                    "arm64"
                } else {
                    &query.arch
                };
                if !arch.is_empty() {
                    layout.extend([dir.join(format!("cef_windows_{arch}"))]);
                }
                layout.extend([dir.join("cef")]);
            }
            if query
                .local_app_data
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
            {
                layout.extend([(query.local_app_data.as_deref(), "Vmux/cef")]);
            } else {
                layout.extend([(query.home.as_deref(), "AppData/Local/Vmux/cef")]);
            }
            let helpers = [
                WINDOWS_HELPER_EXE,
                WINDOWS_CEF_RENDER_EXE,
                WINDOWS_DESKTOP_EXE,
            ];
            return Self::from((
                layout,
                query.exe_path.as_deref(),
                "libcef.dll",
                helpers.as_slice(),
                is_file,
            ));
        }
        if let Some(ld) = query.ld_library_path.as_deref() {
            layout.extend(ld.split(':').map(|seg| (Some(seg), "")));
        }
        if let Some(dir) = query.exe_path.as_deref().and_then(Path::parent) {
            layout.extend([dir.to_path_buf()]);
            if !query.arch.is_empty() {
                layout.extend([dir.join(format!("cef_linux_{}", query.arch))]);
                if query.arch == "aarch64" {
                    layout.extend([dir.join("cef_linux_arm64")]);
                }
            }
            layout.extend([dir.join("cef")]);
        }
        let xdg = query
            .xdg_data_home
            .as_deref()
            .filter(|v| v.trim().starts_with('/'));
        if xdg.is_some_and(|v| !v.trim().is_empty()) {
            layout.extend([(xdg, "vmux/cef")]);
        } else {
            layout.extend([(query.home.as_deref(), ".local/share/vmux/cef")]);
        }
        let helpers = [
            LINUX_HELPER_BIN,
            LINUX_HELPER_DISPLAY_BIN,
            LINUX_CEF_RENDER_BIN,
        ];
        Self::from((
            layout,
            query.exe_path.as_deref(),
            "libcef.so",
            helpers.as_slice(),
            is_file,
        ))
    }
}

impl From<&CefLayoutQuery> for CefRuntimeLayout {
    fn from(query: &CefLayoutQuery) -> Self {
        let mut layout = Self::default();
        layout.extend([(query.cef_path_env.as_deref(), "")]);
        if let Some(base) = query
            .exe_path
            .as_deref()
            .and_then(Path::parent)
            .and_then(Path::parent)
        {
            layout.extend([base.join("Frameworks")]);
        }
        layout.runtime_dir = layout.library_search_paths.first().cloned();
        layout
    }
}

#[cfg(test)]
mod tests;
