use std::fs::{self, Permissions};
#[cfg(feature = "development")]
use std::io::{Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
#[cfg(feature = "development")]
use std::process::{Command, Stdio};

#[cfg(feature = "development")]
use crate::Result;

pub(crate) struct DxFsIo;

impl DxFsIo {
    #[cfg(feature = "development")]
    pub(crate) fn read(path: &Path) -> std::io::Result<Vec<u8>> {
        fs::read(path)
    }

    pub(crate) fn read_to_string(path: &Path) -> std::io::Result<String> {
        fs::read_to_string(path)
    }

    #[cfg(feature = "development")]
    pub(crate) fn write(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        fs::write(path, contents)
    }

    #[cfg(feature = "development")]
    pub(crate) fn copy(from: &Path, to: &Path) -> std::io::Result<u64> {
        fs::copy(from, to)
    }

    #[cfg(feature = "development")]
    pub(crate) fn create_dir_all(path: &Path) -> std::io::Result<()> {
        fs::create_dir_all(path)
    }

    #[cfg(feature = "development")]
    pub(crate) fn read_dir_paths(path: &Path) -> std::io::Result<Vec<std::path::PathBuf>> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(path)? {
            paths.push(entry?.path());
        }
        Ok(paths)
    }

    pub(crate) fn create_private_dir(path: &Path) -> std::io::Result<()> {
        fs::create_dir(path)?;
        #[cfg(unix)]
        fs::set_permissions(path, Permissions::from_mode(0o700))?;
        Ok(())
    }

    #[cfg(feature = "development")]
    pub(crate) fn ensure_private_dir_all(path: &Path) -> Result<()> {
        if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err("Unsafe target lock root".into());
        }
        fs::create_dir_all(path)?;
        #[cfg(unix)]
        fs::set_permissions(path, Permissions::from_mode(0o700))?;
        Ok(())
    }

    pub(crate) fn is_regular_non_symlink_file(path: &Path) -> bool {
        fs::symlink_metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
    }

    #[cfg(feature = "development")]
    pub(crate) fn path_exists(path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok()
    }

    #[cfg(feature = "development")]
    pub(crate) fn is_empty_dir(path: &Path) -> std::io::Result<bool> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "Path is not a directory",
            ));
        }
        Ok(fs::read_dir(path)?.next().is_none())
    }

    #[cfg(feature = "development")]
    pub(crate) fn copy_dir_recursive(source: &Path, destination: &Path) -> Result<()> {
        fs::create_dir(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            let target = destination.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                Self::copy_dir_recursive(&entry.path(), &target)?;
            } else {
                fs::copy(entry.path(), target)?;
            }
        }
        Ok(())
    }

    #[cfg(feature = "development")]
    pub(crate) fn lock_holder_pid(path: &Path) -> Option<u32> {
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(
            &mut options,
            libc::O_NOFOLLOW | libc::O_NONBLOCK,
        );
        let file = options.open(path).ok()?;
        if !file.metadata().ok()?.file_type().is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(file, 65), &mut bytes).ok()?;
        if bytes.len() > 64 {
            return None;
        }
        std::str::from_utf8(&bytes).ok()?.trim().parse::<u32>().ok()
    }

    #[cfg(feature = "development")]
    pub(crate) fn write_lock_holder(file: &mut fs::File) {
        if file.set_len(0).is_ok() && file.seek(SeekFrom::Start(0)).is_ok() {
            let _ = writeln!(file, "{}", std::process::id());
        }
    }

    #[cfg(feature = "development")]
    pub(crate) fn clear_lock_holder(file: &fs::File) {
        let _ = file.set_len(0);
    }

    #[cfg(feature = "development")]
    pub(crate) fn process_command(pid: u32) -> Option<String> {
        let output = Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "command="])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let cmd = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if cmd.is_empty() {
            return None;
        }
        Some(match cmd.char_indices().nth(64) {
            Some((idx, _)) => format!("{}…", cmd.get(..idx).unwrap_or(&cmd)),
            None => cmd,
        })
    }

    #[cfg(feature = "development")]
    pub(crate) fn open_lock(path: &Path) -> std::io::Result<fs::File> {
        let mut options = fs::OpenOptions::new();
        options.create(true).write(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(
            &mut options,
            libc::O_NOFOLLOW | libc::O_NONBLOCK,
        );
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "lock path must be a regular file",
            ));
        }
        Ok(file)
    }

    #[cfg(feature = "development")]
    pub(crate) fn try_lock_file(file: &fs::File) -> std::io::Result<bool> {
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(true),
                Err(fs::TryLockError::WouldBlock) => return Ok(false),
                Err(fs::TryLockError::Error(error))
                    if error.kind() == std::io::ErrorKind::Interrupted =>
                {
                    continue;
                }
                Err(fs::TryLockError::Error(error)) => return Err(error),
            }
        }
    }

    #[cfg(feature = "development")]
    pub(crate) fn git_hash_target(root: &Path, target: &Path) -> Result<String> {
        let mut git = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["hash-object", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        {
            let mut input = git.stdin.take().ok_or("Missing lock hash input")?;
            input.write_all(target.as_os_str().as_encoded_bytes())?;
            input.write_all(b"\n")?;
        }
        let output = git.wait_with_output()?;
        if !output.status.success() {
            return Err("Cannot compute target lock key".into());
        }
        Ok(String::from_utf8(output.stdout)?)
    }

    #[cfg(feature = "development")]
    pub(crate) fn current_uid() -> Result<String> {
        let uid = Command::new("id").arg("-u").output()?;
        if !uid.status.success() {
            return Err("Cannot determine target lock owner".into());
        }
        Ok(String::from_utf8(uid.stdout)?)
    }

    #[cfg(feature = "development")]
    pub(crate) fn git_show_base_file(
        root: &Path,
        base_ref: Option<&str>,
        rel_path: &str,
    ) -> Option<String> {
        let candidates: Vec<&str> = match base_ref {
            Some(reference) => vec![reference],
            None => vec!["origin/main", "main"],
        };
        let mut resolved = None;
        for candidate in &candidates {
            let mut command = Command::new("git");
            vmux_job::process::GitEnv.scrub(&mut command);
            let output = command
                .args(["merge-base", candidate, "HEAD"])
                .current_dir(root)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok();
            if let Some(out) = output.filter(|item| item.status.success())
                && let Ok(text) = String::from_utf8(out.stdout)
            {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    resolved = Some(trimmed.to_string());
                    break;
                }
            }
        }
        let target_ref = resolved.or_else(|| candidates.first().map(|item| (*item).to_string()))?;
        let mut command = Command::new("git");
        vmux_job::process::GitEnv.scrub(&mut command);
        let output = command
            .args(["show", &format!("{target_ref}:{rel_path}")])
            .current_dir(root)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if output.status.success() {
            return String::from_utf8(output.stdout).ok();
        }
        None
    }
}
