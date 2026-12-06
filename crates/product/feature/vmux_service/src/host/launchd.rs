use std::path::{Path, PathBuf};

use super::LaunchAgent;
use vmux_profile::ServicePaths;

impl LaunchAgent {
    pub fn plist_xml(&self, binary_path: &Path, log_path: &Path) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{binary}</string>
  </array>
  <key>RunAtLoad</key>
  <false/>
  <key>KeepAlive</key>
  <dict>
    <key>Crashed</key>
    <true/>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>ProcessType</key>
  <string>Interactive</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>VMUX_BUILD_PROFILE</key>
    <string>{profile}</string>
  </dict>
  <key>StandardOutPath</key>
  <string>{log}</string>
  <key>StandardErrorPath</key>
  <string>{log}</string>
</dict>
</plist>
"#,
            label = Self::plist_string(&self.label()),
            binary = Self::plist_string(&binary_path.to_string_lossy()),
            log = Self::plist_string(&log_path.to_string_lossy()),
            profile = Self::plist_string(self.profile()),
        )
    }

    fn plist_string(value: &str) -> String {
        let mut escaped = String::with_capacity(value.len());
        for character in value.chars() {
            match character {
                '&' => escaped.push_str("&amp;"),
                '<' => escaped.push_str("&lt;"),
                '>' => escaped.push_str("&gt;"),
                '"' => escaped.push_str("&quot;"),
                '\'' => escaped.push_str("&apos;"),
                other => escaped.push(other),
            }
        }
        escaped
    }

    pub fn install(&self, binary_path: &Path) -> std::io::Result<PathBuf> {
        let plist = self.plist_path();
        crate::driver::service::ServiceFsIo::create_dir_all(&ServicePaths::dir())?;
        crate::driver::service::ServiceFsIo::create_dir_all(&ServicePaths::log_dir())?;
        let log = ServicePaths::current().log();
        self.reconcile_plist_at(&plist, binary_path, &log)?;
        self.bootstrap(&plist)?;
        Ok(plist)
    }

    pub fn uninstall(&self) -> std::io::Result<()> {
        let plist = self.plist_path();
        if plist.exists() {
            let _ = self.bootout();
            crate::driver::service::ServiceFsIo::remove_file(&plist)?;
        }
        Ok(())
    }

    pub fn bootout(&self) -> std::io::Result<()> {
        let uid = self.uid();
        let label = self.label();
        let target = format!("gui/{uid}/{label}");
        let status = crate::driver::service::ServiceFsIo::run_launchctl(&[
            std::ffi::OsStr::new("bootout"),
            std::ffi::OsStr::new(&target),
        ])?;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl bootout exited nonzero");
        }
        Ok(())
    }

    pub fn ensure_running(&self, binary_path: &Path) -> std::io::Result<()> {
        crate::driver::service::ServiceFsIo::create_dir_all(&ServicePaths::dir())?;
        crate::driver::service::ServiceFsIo::create_dir_all(&ServicePaths::log_dir())?;
        let plist = self.plist_path();
        let log = ServicePaths::current().log();
        let rewrote = self.reconcile_plist_at(&plist, binary_path, &log)?;
        if rewrote {
            let _ = self.bootout();
        }
        self.bootstrap(&plist)?;
        self.kickstart()
    }

    fn reconcile_plist_at(
        &self,
        plist: &Path,
        binary_path: &Path,
        log_path: &Path,
    ) -> std::io::Result<bool> {
        let desired = self.plist_xml(binary_path, log_path);
        let current = match crate::driver::service::ServiceFsIo::read_to_string(plist) {
            Ok(s) => Some(s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if current.as_deref() == Some(desired.as_str()) {
            return Ok(false);
        }
        if let Some(parent) = plist.parent() {
            crate::driver::service::ServiceFsIo::create_dir_all(parent)?;
        }
        crate::driver::service::ServiceFsIo::write(plist, desired)?;
        Ok(true)
    }

    pub fn kickstart(&self) -> std::io::Result<()> {
        let uid = self.uid();
        let label = self.label();
        let target = format!("gui/{uid}/{label}");
        let status = crate::driver::service::ServiceFsIo::run_launchctl(&[
            std::ffi::OsStr::new("kickstart"),
            std::ffi::OsStr::new("-k"),
            std::ffi::OsStr::new(&target),
        ])?;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl kickstart exited nonzero");
        }
        Ok(())
    }

    fn uid(&self) -> u32 {
        unsafe { libc::getuid() }
    }

    fn bootstrap(&self, plist: &Path) -> std::io::Result<()> {
        let uid = self.uid();
        let domain = format!("gui/{uid}");
        let status = crate::driver::service::ServiceFsIo::run_launchctl(&[
            std::ffi::OsStr::new("bootstrap"),
            std::ffi::OsStr::new(&domain),
            plist.as_os_str(),
        ])?;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl bootstrap exited nonzero");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    #[test]
    fn launchd_parses_paths_with_xml_metacharacters_without_changing_arguments() {
        let directory = tempfile::tempdir().unwrap();
        let plist = directory.path().join("service.plist");
        let binary =
            PathBuf::from("/Applications/Atlas & \"Lab\" <dev>.app/Contents/MacOS/Atlas Service");
        let log = PathBuf::from("/tmp/Atlas & \"Lab\" <dev>.log");
        std::fs::write(
            &plist,
            LaunchAgent::for_profile("dev").plist_xml(&binary, &log),
        )
        .unwrap();
        let output = Command::new("python3")
            .arg("-c")
            .arg("import plistlib,sys; p=plistlib.load(open(sys.argv[1],'rb')); assert p['ProgramArguments']==[sys.argv[2]]; assert p['StandardOutPath']==sys.argv[3]; assert p['StandardErrorPath']==sys.argv[3]; assert p['EnvironmentVariables']=={'VMUX_BUILD_PROFILE':'dev'}; assert p['KeepAlive']=={'Crashed':True,'SuccessfulExit':False}; assert p['RunAtLoad'] is False")
            .arg(plist)
            .arg(binary)
            .arg(log)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn generated_plist_contains_label_binary_log_profile() {
        let xml = LaunchAgent::for_profile("dev").plist_xml(
            &PathBuf::from("/usr/local/bin/vmux_service"),
            &PathBuf::from("/tmp/vmux-dev.log"),
        );
        assert!(xml.contains("<string>ai.vmux.service.dev</string>"));
        assert!(xml.contains("<string>/usr/local/bin/vmux_service</string>"));
        assert!(xml.contains("<string>/tmp/vmux-dev.log</string>"));
        assert!(xml.contains("<key>VMUX_BUILD_PROFILE</key>"));
        assert!(xml.contains("<string>dev</string>"));
        assert!(xml.contains("<key>RunAtLoad</key>\n  <false/>"));
        assert!(xml.contains("<key>KeepAlive</key>"));
        assert!(xml.contains("<key>Crashed</key>\n    <true/>"));
    }

    #[test]
    fn reconcile_plist_at_writes_when_missing() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = tempfile::tempdir().unwrap();
        let plist = directory.path().join("service.plist");
        let _ = std::fs::remove_file(&plist);
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");

        let rewrote = agent
            .reconcile_plist_at(&plist, &bin, &log)
            .expect("reconcile");

        assert!(rewrote, "expected reconcile to report write");
        let on_disk = std::fs::read_to_string(&plist).expect("plist exists");
        assert_eq!(on_disk, agent.plist_xml(&bin, &log));
        let _ = std::fs::remove_file(&plist);
    }

    #[test]
    fn reconcile_plist_at_rewrites_when_binary_path_drifts() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = tempfile::tempdir().unwrap();
        let plist = directory.path().join("service.plist");
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let old_bin = PathBuf::from("/old/worktree/target/debug/vmux_service");
        let new_bin = PathBuf::from("/new/worktree/target/debug/vmux_service");
        std::fs::write(&plist, agent.plist_xml(&old_bin, &log)).expect("seed plist");

        let rewrote = agent
            .reconcile_plist_at(&plist, &new_bin, &log)
            .expect("reconcile");

        assert!(rewrote, "expected reconcile to rewrite drifted plist");
        let on_disk = std::fs::read_to_string(&plist).expect("plist exists");
        assert!(
            on_disk.contains("/new/worktree/target/debug/vmux_service"),
            "expected new binary path in {on_disk}"
        );
        assert!(
            !on_disk.contains("/old/worktree/target/debug/vmux_service"),
            "expected old binary path gone from {on_disk}"
        );
        let _ = std::fs::remove_file(&plist);
    }

    #[test]
    fn reconcile_plist_at_rewrites_when_env_var_key_drifts() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = tempfile::tempdir().unwrap();
        let plist = directory.path().join("service.plist");
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let legacy_xml = agent
            .plist_xml(&bin, &log)
            .replace("VMUX_BUILD_PROFILE", "VMUX_PROFILE");
        std::fs::write(&plist, &legacy_xml).expect("seed legacy plist");

        let rewrote = agent
            .reconcile_plist_at(&plist, &bin, &log)
            .expect("reconcile");

        assert!(
            rewrote,
            "expected reconcile to rewrite legacy env-var plist"
        );
        let on_disk = std::fs::read_to_string(&plist).expect("plist exists");
        assert!(
            on_disk.contains("<key>VMUX_BUILD_PROFILE</key>"),
            "expected new env var key in {on_disk}"
        );
        assert!(
            !on_disk.contains("<key>VMUX_PROFILE</key>"),
            "expected legacy env var key gone from {on_disk}"
        );
        let _ = std::fs::remove_file(&plist);
    }

    #[test]
    fn reconcile_plist_at_no_op_when_matching() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = tempfile::tempdir().unwrap();
        let plist = directory.path().join("service.plist");
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let xml = agent.plist_xml(&bin, &log);
        std::fs::write(&plist, &xml).expect("seed matching plist");
        let mtime_before = std::fs::metadata(&plist)
            .expect("metadata")
            .modified()
            .expect("mtime");

        std::thread::sleep(std::time::Duration::from_millis(10));
        let rewrote = agent
            .reconcile_plist_at(&plist, &bin, &log)
            .expect("reconcile");

        assert!(!rewrote, "expected reconcile to skip matching plist");
        let mtime_after = std::fs::metadata(&plist)
            .expect("metadata")
            .modified()
            .expect("mtime");
        assert_eq!(
            mtime_before, mtime_after,
            "plist should not have been touched"
        );
        let _ = std::fs::remove_file(&plist);
    }
}
