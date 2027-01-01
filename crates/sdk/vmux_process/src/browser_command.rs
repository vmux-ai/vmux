use std::path::Path;

pub struct BrowserCommand(String);

impl From<(&Path, &str, vmux_api::ProcessId)> for BrowserCommand {
    fn from((binary, source, anchor): (&Path, &str, vmux_api::ProcessId)) -> Self {
        let binary = binary.to_string_lossy().replace('\'', "'\\''");
        let source = source.replace('\'', "'\\''");
        let anchor = anchor.to_string().replace('\'', "'\\''");
        Self(format!(
            "'{binary}' open --source '{source}' --anchor '{anchor}' %s"
        ))
    }
}

impl From<BrowserCommand> for String {
    fn from(command: BrowserCommand) -> Self {
        command.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    #[test]
    fn browser_launcher_preserves_quoted_paths_and_url_arguments() {
        let fixture = tempfile::tempdir().unwrap();
        let binary = fixture.path().join("Vmux Dev 'test'.app").join("vmux");
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(
            &binary,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$VMUX_BROWSER_TEST_ARGS\"\n",
        )
        .unwrap();
        fs::set_permissions(&binary, Permissions::from_mode(0o755)).unwrap();
        let output = fixture.path().join("arguments");
        let source = "source with 'quotes'";
        let url = "https://example.test/auth?state=$(printf%20unsafe)&challenge=%2F%2B#`test`";
        let anchor = vmux_api::ProcessId::default();
        let status = Command::new("python3")
            .args(["-c", "import os,sys,webbrowser; b=webbrowser.get(os.environ['BROWSER']); sys.exit(0 if b.open(sys.argv[1]) else 1)"])
            .arg(url)
            .env(
                "BROWSER",
                String::from(BrowserCommand::from((binary.as_path(), source, anchor))),
            )
            .env("VMUX_BROWSER_TEST_ARGS", &output)
            .status()
            .expect("Python is required to verify the provider browser launcher");
        assert!(status.success());
        let arguments = fs::read_to_string(output).unwrap();
        assert_eq!(
            arguments.lines().collect::<Vec<_>>(),
            vec![
                "open".to_string(),
                "--source".into(),
                source.into(),
                "--anchor".into(),
                anchor.to_string(),
                url.into()
            ]
        );
    }
}
