use std::path::{Path, PathBuf};

use vmux_profile::GIT_HASH;
use vmux_profile::Product;
use vmux_profile::ServicePaths;

#[derive(Clone, Debug)]
pub struct LaunchAgent {
    profile: String,
}

impl LaunchAgent {
    pub fn current() -> Self {
        Self::for_profile(ServicePaths::build_profile())
    }

    pub fn for_profile(profile: impl Into<String>) -> Self {
        Self {
            profile: profile.into(),
        }
    }

    pub fn profile(&self) -> &str {
        &self.profile
    }

    pub fn label(&self) -> String {
        let product = Product::service_id();
        match self.profile.as_str() {
            "release" => product.into(),
            "local" => format!("{product}.{GIT_HASH}"),
            profile => format!("{product}.{profile}"),
        }
    }

    pub fn plist_path(&self) -> std::io::Result<PathBuf> {
        let home = vmux_path::UserHome::current().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "HOME environment variable is not set",
            )
        })?;
        Ok(PathBuf::from(home)
            .join("Library/LaunchAgents")
            .join(format!("{}.plist", self.label())))
    }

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
        value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn launchd_label_includes_profile() {
        assert_eq!(
            LaunchAgent::for_profile("dev").label(),
            "ai.vmux.service.dev"
        );
        assert_eq!(
            LaunchAgent::for_profile("release").label(),
            "ai.vmux.service"
        );
        let local = LaunchAgent::for_profile("local").label();
        assert!(local.starts_with("ai.vmux.service."));
        assert_ne!(local, "ai.vmux.service.local");
    }

    #[test]
    fn plist_path_lives_in_user_launchagents() {
        let path = LaunchAgent::for_profile("dev").plist_path().unwrap();
        let path = path.to_string_lossy();
        assert!(path.contains("Library/LaunchAgents"));
        assert!(path.ends_with("ai.vmux.service.dev.plist"));
    }

    #[test]
    fn launchd_parses_paths_with_xml_metacharacters_without_changing_arguments() {
        let directory = vmux_test::TestTempDir::new("vmux-svc-launchd").unwrap();
        let binary =
            PathBuf::from("/Applications/Atlas & \"Lab\" <dev>.app/Contents/MacOS/Atlas Service");
        let log = PathBuf::from("/tmp/Atlas & \"Lab\" <dev>.log");
        let plist = directory
            .write_file(
                "service.plist",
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
}
