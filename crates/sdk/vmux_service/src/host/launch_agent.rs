use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use vmux_profile::GIT_HASH;
use vmux_profile::Product;
use vmux_profile::ServicePaths;

#[derive(Clone, Debug)]
pub struct LaunchAgent {
    pub service_id: String,
    pub profile: String,
}

impl Default for LaunchAgent {
    fn default() -> Self {
        Self::from(ServicePaths::build_profile())
    }
}

impl From<&str> for LaunchAgent {
    fn from(profile: &str) -> Self {
        Self {
            service_id: Product::SERVICE_ID.to_string(),
            profile: profile.to_string(),
        }
    }
}

impl From<String> for LaunchAgent {
    fn from(profile: String) -> Self {
        Self {
            service_id: Product::SERVICE_ID.to_string(),
            profile,
        }
    }
}

impl From<(&str, &str)> for LaunchAgent {
    fn from((service_id, profile): (&str, &str)) -> Self {
        Self {
            service_id: service_id.to_string(),
            profile: profile.to_string(),
        }
    }
}

impl AsRef<str> for LaunchAgent {
    fn as_ref(&self) -> &str {
        &self.profile
    }
}

impl fmt::Display for LaunchAgent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let product = self.service_id.as_str();
        match self.profile.as_str() {
            "release" => f.write_str(product),
            "local" => write!(f, "{product}.{GIT_HASH}"),
            profile => write!(f, "{product}.{profile}"),
        }
    }
}

impl TryFrom<&LaunchAgent> for PathBuf {
    type Error = io::Error;

    fn try_from(agent: &LaunchAgent) -> io::Result<Self> {
        let home = vmux_path::UserHome::current().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "HOME environment variable is not set",
            )
        })?;
        Ok(Self::from(home)
            .join("Library/LaunchAgents")
            .join(format!("{agent}.plist")))
    }
}

pub type PlistXmlFn<'a> = Box<dyn FnOnce(&Path, &Path) -> String + 'a>;

impl<'a> From<&'a LaunchAgent> for PlistXmlFn<'a> {
    fn from(agent: &'a LaunchAgent) -> Self {
        Box::new(move |binary_path, log_path| {
            let plist_string = |value: &str| {
                value
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('"', "&quot;")
                    .replace('\'', "&apos;")
            };
            let label = format!("{agent}");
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
                label = plist_string(&label),
                binary = plist_string(&binary_path.to_string_lossy()),
                log = plist_string(&log_path.to_string_lossy()),
                profile = plist_string(agent.as_ref()),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn launchd_label_includes_profile() {
        assert_eq!(LaunchAgent::from("dev").to_string(), "ai.vmux.service.dev");
        assert_eq!(LaunchAgent::from("release").to_string(), "ai.vmux.service");
        assert_eq!(
            LaunchAgent::from(("com.example.service", "dev")).to_string(),
            "com.example.service.dev"
        );
        assert_eq!(
            LaunchAgent::from(("com.example.service", "release")).to_string(),
            "com.example.service"
        );
        let local = LaunchAgent::from("local").to_string();
        assert!(local.starts_with("ai.vmux.service."));
        assert_ne!(local, "ai.vmux.service.local");
    }

    #[test]
    fn plist_path_lives_in_user_launchagents() {
        let path = PathBuf::try_from(&LaunchAgent::from("dev")).unwrap();
        let path = path.to_string_lossy();
        assert!(path.contains("Library/LaunchAgents"));
        assert!(path.ends_with("ai.vmux.service.dev.plist"));
    }

    #[test]
    fn launchd_parses_paths_with_xml_metacharacters_without_changing_arguments() {
        let directory = vmux_test::TempDir::new("vmux-svc-launchd").unwrap();
        let binary =
            PathBuf::from("/Applications/Atlas & \"Lab\" <dev>.app/Contents/MacOS/Atlas Service");
        let log = PathBuf::from("/tmp/Atlas & \"Lab\" <dev>.log");
        let agent = LaunchAgent::from("dev");
        let plist = directory
            .write_file("service.plist", PlistXmlFn::from(&agent)(&binary, &log))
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
        let agent = LaunchAgent::from("dev");
        let xml = PlistXmlFn::from(&agent)(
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
