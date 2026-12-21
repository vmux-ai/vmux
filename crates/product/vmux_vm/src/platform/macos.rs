use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use super::VmPlatform;
use crate::Settings;

pub(crate) struct Platform;

impl Platform {
    fn profile(helper: &Path, settings: &Settings) -> io::Result<String> {
        Ok(format!(
            "(version 1)\n(allow default)\n(deny file-read-data)\n(deny file-write*)\n(allow file-read-data (literal \"/\") (subpath \"/System\") (subpath \"/usr\") (subpath \"/Library\") (subpath \"/opt/homebrew\") (subpath \"/dev\") (subpath {data}) (subpath {project}) (literal {binary}))\n(allow file-write* (subpath {data}) (subpath {project}) (literal \"/dev/null\"))\n(deny file-read* (literal {key}))\n(deny file-write* (literal {key}))\n(deny file-link (literal {key}))\n(deny file-clone (literal {key}))\n",
            data = Self::literal(&settings.directory)?,
            project = Self::literal(&settings.shared_directory)?,
            binary = Self::literal(helper)?,
            key = Self::literal(&settings.directory.join("ssh-key"))?,
        ))
    }

    fn literal(path: &Path) -> io::Result<String> {
        let path = path.to_str().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "sandbox path must be UTF-8")
        })?;
        if path.chars().any(char::is_control) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sandbox path must not contain control characters",
            ));
        }
        let mut out = String::with_capacity(path.len() + 2);
        out.push('"');
        for ch in path.chars() {
            if matches!(ch, '\\' | '"') {
                out.push('\\');
            }
            out.push(ch);
        }
        out.push('"');
        Ok(out)
    }
}

impl VmPlatform for Platform {
    fn machine_command(
        helper: &Path,
        settings: &Settings,
        configuration: &Path,
    ) -> io::Result<Command> {
        let helper = helper.canonicalize()?;
        let profile = Self::profile(&helper, settings)?;
        let mut command = Command::new("/usr/bin/sandbox-exec");
        command.env("TMPDIR", &settings.directory);
        command
            .arg("-p")
            .arg(profile)
            .arg(helper)
            .arg("native")
            .arg(configuration);
        Ok(command)
    }

    fn set_owner_only_permissions(path: &Path) -> io::Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }

    fn require_native_backend() -> io::Result<()> {
        if cfg!(target_arch = "aarch64") {
            return Ok(());
        }
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the native VM backend currently requires Apple Silicon macOS",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seatbelt_profile_denies_reads_writes_links_and_clones_on_ssh_key() {
        let directory = tempfile::tempdir().unwrap();
        let helper = directory.path().join("helper");
        std::fs::write(&helper, b"").unwrap();
        let settings = Settings::new(
            directory.path().join("data"),
            directory.path().join("share"),
        );

        let profile = Platform::profile(&helper, &settings).unwrap();
        let key = Platform::literal(&settings.directory.join("ssh-key")).unwrap();
        let allow_write_pos = profile
            .find("(allow file-write*")
            .expect("profile allows data/project writes");
        let deny_read = format!("(deny file-read* (literal {key}))");
        let deny_write = format!("(deny file-write* (literal {key}))");
        let deny_link = format!("(deny file-link (literal {key}))");
        let deny_clone = format!("(deny file-clone (literal {key}))");

        for rule in [&deny_read, &deny_write, &deny_link, &deny_clone] {
            let pos = profile
                .find(rule)
                .unwrap_or_else(|| panic!("missing rule {rule} in profile:\n{profile}"));
            assert!(
                pos > allow_write_pos,
                "deny rule {rule} must appear after allow file-write*"
            );
        }
    }
}
