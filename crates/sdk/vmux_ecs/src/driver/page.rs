use std::fs::OpenOptions;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use bevy_asset::io::embedded::EmbeddedAssetRegistry;

use crate::page::PageManifest;

pub(crate) struct PageAssets;

impl PageAssets {
    const MAX_EMBED_DEPTH: usize = 32;
    const MAX_EMBED_ASSET_BYTES: u64 = 32 * 1024 * 1024;
    pub(crate) fn default_document(host: &str, index: &str) -> String {
        let host = host.trim().trim_matches('/');
        if host.is_empty() {
            return index.to_string();
        }
        format!("{host}/{index}")
    }

    pub(crate) fn current_resources() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()
            .and_then(|exe| Self::resources_from_exe(&exe))
    }

    pub(crate) fn resources_from_exe(exe: &Path) -> Option<PathBuf> {
        let macos = exe.parent()?;
        if macos.file_name()? != "MacOS" {
            return None;
        }
        let contents = macos.parent()?;
        if contents.file_name()? != "Contents" {
            return None;
        }
        Some(contents.join("Resources"))
    }

    pub(crate) fn packaged_root(resources: Option<&Path>, host: &str) -> Option<PathBuf> {
        let host = host.trim().trim_matches('/');
        if host.is_empty() {
            return None;
        }
        let root = resources?.join("webview-apps");
        let feature = root.join(host);
        if feature.is_dir() {
            return Some(feature);
        }
        let shared = root.join("_shared");
        shared.is_dir().then_some(shared)
    }

    pub(crate) fn root(manifest: &PageManifest, resources: Option<&Path>) -> PathBuf {
        Self::packaged_root(resources, manifest.asset_host)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../vmux_ui/dist"))
    }

    pub(crate) fn embed(
        registry: &mut EmbeddedAssetRegistry,
        manifest: &PageManifest,
        root: &Path,
    ) -> std::io::Result<()> {
        let host = manifest.asset_host.trim().trim_matches('/');
        let prefix = (!host.is_empty()).then(|| PathBuf::from(host));
        Self::embed_dir(registry, root, root, prefix.as_deref(), 0)
    }

    fn embed_dir(
        registry: &mut EmbeddedAssetRegistry,
        root: &Path,
        current: &Path,
        prefix: Option<&Path>,
        depth: usize,
    ) -> std::io::Result<()> {
        if depth > Self::MAX_EMBED_DEPTH {
            return Ok(());
        }
        let entries = match std::fs::read_dir(current) {
            Ok(entries) => entries,
            Err(error) if current == root => return Err(error),
            Err(_) => return Ok(()),
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.file_type().is_dir() {
                Self::embed_dir(registry, root, &path, prefix, depth + 1)?;
                continue;
            }
            if !meta.file_type().is_file() || meta.len() > Self::MAX_EMBED_ASSET_BYTES {
                continue;
            }
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let relative = PathBuf::from(relative.to_string_lossy().replace('\\', "/"));
            let embedded = prefix.map_or(relative.clone(), |prefix| prefix.join(&relative));
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let Ok(file) = options.open(&path) else {
                continue;
            };
            let Ok(opened) = file.metadata() else {
                continue;
            };
            if !opened.file_type().is_file() || opened.len() > Self::MAX_EMBED_ASSET_BYTES {
                continue;
            }
            let mut bytes = Vec::with_capacity(opened.len() as usize);
            if file
                .take(Self::MAX_EMBED_ASSET_BYTES.saturating_add(1))
                .read_to_end(&mut bytes)
                .is_err()
                || bytes.len() as u64 > Self::MAX_EMBED_ASSET_BYTES
            {
                continue;
            }
            registry.insert_asset(path, embedded.as_path(), bytes);
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn embed_skips_symlink_loops_external_symlinks_and_fifos() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, b"secret").unwrap();
        std::fs::write(dir.path().join("index.html"), b"<html>ok</html>").unwrap();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("loop")).unwrap();
        std::os::unix::fs::symlink(&secret, dir.path().join("leak.txt")).unwrap();
        let fifo = dir.path().join("pipe.txt");
        let cname = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);

        let mut registry = EmbeddedAssetRegistry::default();
        let manifest = PageManifest {
            route: "test",
            url: "vmux://test/",
            asset_host: "test",
            owns_subtree: false,
            title: "Test",
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: None,
            command_bar: false,
            startup: false,
            reports_title: false,
            placement: crate::page::PagePlacement::DEFAULT,
        };
        PageAssets::embed(&mut registry, &manifest, dir.path()).unwrap();
    }
}
