use std::io::Read;
use std::path::{Path, PathBuf};

use bevy_asset::io::embedded::EmbeddedAssetRegistry;
use bevy_ecs::prelude::{Command, World};

use crate::page::PageManifest;
use crate::storage::{DirectoryEntries, NofollowNonblockFile, SymlinkMetadata};

pub(super) struct EmbedPageAssets {
    pub(super) asset_host: &'static str,
    pub(super) root: PathBuf,
}

impl EmbedPageAssets {
    const MAX_EMBED_DEPTH: usize = 32;
    const MAX_EMBED_ASSET_BYTES: u64 = 32 * 1024 * 1024;

    pub(super) fn resources_from_exe(exe: &Path) -> Option<PathBuf> {
        let macos = exe
            .parent()
            .filter(|p| p.file_name() == Some("MacOS".as_ref()))?;
        let contents = macos
            .parent()
            .filter(|p| p.file_name() == Some("Contents".as_ref()))?;
        Some(contents.join("Resources"))
    }

    pub(super) fn packaged_root(resources: Option<&Path>, host: &str) -> Option<PathBuf> {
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

    pub(super) fn page_root(manifest: &PageManifest, resources: Option<&Path>) -> PathBuf {
        Self::packaged_root(resources, manifest.asset_host)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../vmux_ui/dist"))
    }
}

impl Command for EmbedPageAssets {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(registry) = world.get_resource::<EmbeddedAssetRegistry>() else {
            return;
        };
        if !self.root.is_dir() {
            tracing::warn!("PagePlugin: skip {:?}: not a directory", self.root);
            return;
        }
        let host = self.asset_host.trim().trim_matches('/');
        let prefix = (!host.is_empty()).then(|| PathBuf::from(host));
        let mut dirs = vec![(self.root.clone(), 0usize)];
        while let Some((current, depth)) = dirs.pop() {
            if depth > Self::MAX_EMBED_DEPTH {
                continue;
            }
            let entries = match DirectoryEntries::try_from(current.as_path()) {
                Ok(DirectoryEntries(entries)) => entries,
                Err(error) if current == self.root => {
                    tracing::error!("PagePlugin: failed to embed {:?}: {error}", self.root);
                    return;
                }
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(SymlinkMetadata(meta)) = SymlinkMetadata::try_from(path.as_path()) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                if meta.file_type().is_dir() {
                    dirs.push((path, depth + 1));
                    continue;
                }
                if !meta.file_type().is_file() || meta.len() > Self::MAX_EMBED_ASSET_BYTES {
                    continue;
                }
                let Ok(relative) = path.strip_prefix(&self.root) else {
                    continue;
                };
                let relative = PathBuf::from(relative.to_string_lossy().replace('\\', "/"));
                let embedded = prefix
                    .as_deref()
                    .map_or(relative.clone(), |p| p.join(&relative));
                let Ok(NofollowNonblockFile(file)) = NofollowNonblockFile::try_from(path.as_path())
                else {
                    continue;
                };
                let Ok(opened) = file.metadata() else {
                    continue;
                };
                if !opened.file_type().is_file() || opened.len() > Self::MAX_EMBED_ASSET_BYTES {
                    continue;
                }
                let mut bytes = Vec::with_capacity(opened.len() as usize);
                let read = file
                    .take(Self::MAX_EMBED_ASSET_BYTES.saturating_add(1))
                    .read_to_end(&mut bytes);
                if read.is_err() || bytes.len() as u64 > Self::MAX_EMBED_ASSET_BYTES {
                    continue;
                }
                registry.insert_asset(path, embedded.as_path(), bytes);
            }
        }
    }
}
