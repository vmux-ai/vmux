use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use super::archive::UpdateArchiveUnpacker;

pub(crate) struct UpdateBundleInstaller {
    pub(crate) archive: Vec<u8>,
    pub(crate) version: String,
}

impl TryFrom<UpdateBundleInstaller> for String {
    type Error = Self;

    fn try_from(installer: UpdateBundleInstaller) -> Result<Self, Self::Error> {
        let exe = env::current_exe().map_err(|error| format!("install failed: {error}"))?;
        let target_bundle = exe
            .ancestors()
            .find(|ancestor| ancestor.extension().is_some_and(|ext| ext == "app"))
            .map(Path::to_path_buf)
            .ok_or_else(|| {
                "install failed: cannot locate installed app bundle for self-update".to_string()
            })?;
        let parent = target_bundle
            .parent()
            .ok_or_else(|| "install failed: app bundle has no parent directory".to_string())?;
        let stamp = process::id();
        let stage_dir = parent.join(format!(".vmux-update-stage-{stamp}"));
        let backup_dir = parent.join(format!(".vmux-update-backup-{stamp}"));
        let _ = fs::remove_dir_all(&stage_dir);
        let _ = fs::remove_dir_all(&backup_dir);
        let staged_bundle = PathBuf::try_from(UpdateArchiveUnpacker(
            installer.archive.as_slice(),
            &stage_dir,
        ))?;
        fs::rename(&target_bundle, &backup_dir).map_err(|error| {
            let _ = fs::remove_dir_all(&stage_dir);
            format!("install failed: {error}")
        })?;
        if let Err(error) = fs::rename(&staged_bundle, &target_bundle) {
            let _ = fs::rename(&backup_dir, &target_bundle);
            let _ = fs::remove_dir_all(&stage_dir);
            return Err(format!("install failed: {error}"));
        }
        let _ = fs::remove_dir_all(&backup_dir);
        let _ = fs::remove_dir_all(&stage_dir);
        Ok(installer.version)
    }
}
