pub(crate) use crate::driver::shell_integration::ShellIntegrationIo;
use std::collections::VecDeque;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shell {
    Bash,
    Zsh,
    Fish,
    Nu,
}

impl Shell {
    pub(crate) fn detect(command: &str) -> Option<Self> {
        let base = Path::new(command).file_name()?.to_str()?;
        match base {
            "bash" => Some(Self::Bash),
            "zsh" => Some(Self::Zsh),
            "fish" => Some(Self::Fish),
            "nu" | "nushell" => Some(Self::Nu),
            _ => None,
        }
    }
}

pub(crate) struct ShellDirectory<'a>(pub(crate) &'a str);

impl ShellDirectory<'_> {
    pub(crate) fn command(&self, path: &Path) -> Result<String, String> {
        let path = path.to_str().ok_or("directory path is not UTF-8")?;
        if path.chars().any(char::is_control) {
            return Err("directory path contains control characters".into());
        }
        match Shell::detect(self.0) {
            Some(Shell::Nu) => {
                let path = path.replace('\\', "\\\\").replace('"', "\\\"");
                Ok(format!("cd \"{path}\"\r"))
            }
            Some(Shell::Fish) => {
                let path = path.replace('\\', "\\\\").replace('\'', "\\'");
                Ok(format!("cd -- '{path}'\r"))
            }
            Some(Shell::Bash | Shell::Zsh) => {
                let path = path.replace('\'', "'\\''");
                Ok(format!("cd -- '{path}'\r"))
            }
            None => Err("directory switching requires a supported shell".into()),
        }
    }
}

#[derive(Default)]
pub(crate) struct ShellInput {
    revision: u64,
    submitted: VecDeque<u64>,
    executing: Option<u64>,
    interrupted: Option<u64>,
    prompt_observed: bool,
    ready: bool,
    overflowed: bool,
    last_was_cr: bool,
}

impl ShellInput {
    pub(crate) fn typed(&mut self, bytes: &[u8]) {
        if bytes.is_empty() || bytes.iter().all(|byte| *byte == 0x0c) {
            return;
        }
        self.revision = self.revision.wrapping_add(1).max(1);
        self.ready = false;
        if bytes == b"\x03" {
            let confirmed = self.overflowed
                || self.executing.is_some()
                || (self.prompt_observed && self.submitted.is_empty());
            self.interrupted = confirmed.then_some(self.revision);
            if self.overflowed {
                self.submitted.clear();
                self.overflowed = false;
            }
        }
        for &byte in bytes {
            if byte == b'\n' && self.last_was_cr {
                self.last_was_cr = false;
                continue;
            }
            self.last_was_cr = byte == b'\r';
            if !matches!(byte, b'\r' | b'\n') {
                continue;
            }
            if self.submitted.len() == 256 {
                self.overflowed = true;
                return;
            }
            self.submitted.push_back(self.revision);
        }
    }

    pub(crate) fn started(&mut self) {
        self.ready = false;
        self.executing = self.submitted.pop_front();
    }

    pub(crate) fn finished(&mut self) {
        self.prompt_observed = true;
        let revision = self
            .executing
            .take()
            .or_else(|| self.submitted.pop_front())
            .unwrap_or(0);
        let interrupted = self.interrupted.take() == Some(self.revision);
        self.ready = !self.overflowed
            && self.submitted.is_empty()
            && (revision == self.revision || interrupted);
    }

    pub(crate) fn ready(&self) -> bool {
        self.ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fish_directory_command_escapes_backslashes_and_single_quotes() {
        let cmd = ShellDirectory("/opt/homebrew/bin/fish")
            .command(Path::new(r"/tmp/a\';id;#"))
            .unwrap();
        assert_eq!(cmd, "cd -- '/tmp/a\\\\\\';id;#'\r");
        let trailing = ShellDirectory("/opt/homebrew/bin/fish")
            .command(Path::new(r"/tmp/dir\"))
            .unwrap();
        assert_eq!(trailing, "cd -- '/tmp/dir\\\\'\r");
    }

    struct DirectoryFixture {
        root: std::path::PathBuf,
        path: std::path::PathBuf,
    }

    impl DirectoryFixture {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("vmux-directory-{}", vmux_api::ProcessId::new()));
            let path = root.join("space ' $name $(false) `false` \"quoted\" % # ? \\");
            std::fs::create_dir_all(&path).unwrap();
            Self { root, path }
        }

        fn enter(&self, shell: &str) -> String {
            let command = ShellDirectory(shell)
                .command(&self.path)
                .unwrap()
                .replace('\r', "\n");
            let output = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(format!("{command}printf '%s' \"$PWD\""))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap()
        }
    }

    impl Drop for DirectoryFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn directory_commands_keep_shell_metacharacters_inside_the_path() {
        let fixture = DirectoryFixture::new();
        for shell in ["/bin/bash", "/bin/zsh"] {
            assert_eq!(fixture.enter(shell), fixture.path.to_string_lossy());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn directory_commands_preserve_literal_metacharacters_in_nushell() {
        let fixture = DirectoryFixture::new();
        let command = ShellDirectory("nu")
            .command(&fixture.path)
            .unwrap()
            .replace('\r', "\n");
        let output = std::process::Command::new("/opt/homebrew/bin/nu")
            .args(["-n", "-c"])
            .arg(format!("{command}print -n (pwd)"))
            .output()
            .expect("Nushell is required on the development host");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            fixture.path.to_string_lossy()
        );
    }

    #[test]
    fn directory_switching_requires_an_empty_completed_prompt() {
        let mut input = ShellInput::default();
        assert!(!input.ready());
        input.finished();
        assert!(input.ready());
        input.typed(b"sleep 1\r");
        input.started();
        assert!(!input.ready());
        input.typed(b"draft");
        input.finished();
        assert!(!input.ready());
        input.typed(b"\r");
        input.started();
        input.finished();
        assert!(input.ready());
    }

    #[test]
    fn screen_redraw_preserves_directory_switching_readiness_and_existing_drafts() {
        let mut input = ShellInput::default();
        input.finished();
        input.typed(b"\x0c");
        assert!(input.ready());
        input.typed(b"unfinished command");
        input.typed(b"\x0c");
        assert!(!input.ready());
    }

    #[test]
    fn cancelled_drafts_restore_directory_switching_only_when_the_next_prompt_arrives() {
        let mut input = ShellInput::default();
        input.finished();
        input.typed(b"unfinished command");
        input.typed(b"\x03");
        assert!(!input.ready());
        input.finished();
        assert!(input.ready());
        input.typed(b"other draft");
        input.typed(b"\x03");
        input.typed(b"newer input");
        input.finished();
        assert!(!input.ready());
    }

    #[test]
    fn interrupted_running_commands_restore_directory_switching_after_completion() {
        let mut input = ShellInput::default();
        input.finished();
        input.typed(b"sleep 1\r");
        input.started();
        input.typed(b"\x03");
        assert!(!input.ready());
        input.finished();
        assert!(input.ready());
    }

    #[test]
    fn startup_markers_cannot_enable_directory_switching_for_cancelled_early_input() {
        let mut input = ShellInput::default();
        input.typed(b"early draft");
        input.typed(b"\x03");
        input.finished();
        assert!(!input.ready());
    }

    #[test]
    fn unacknowledged_submissions_cannot_be_mistaken_for_a_cancelled_directory_prompt() {
        let mut input = ShellInput::default();
        input.finished();
        input.typed(b"sleep 1\r");
        input.typed(b"\x03");
        input.finished();
        assert!(!input.ready());
    }

    #[test]
    fn queued_commands_cannot_be_interrupted_by_a_directory_change() {
        let mut input = ShellInput::default();
        input.finished();
        input.typed(b"one\rtwo\r");
        input.started();
        input.finished();
        assert!(!input.ready());
        input.started();
        input.finished();
        assert!(input.ready());
    }

    #[test]
    fn directory_commands_refuse_control_characters_and_unknown_shells() {
        assert!(
            ShellDirectory("bash")
                .command(Path::new("/tmp/path\rcommand"))
                .is_err()
        );
        assert!(
            ShellDirectory("nu")
                .command(Path::new("/tmp/path\ncommand"))
                .is_err()
        );
        assert!(
            ShellDirectory("python3")
                .command(Path::new("/tmp"))
                .is_err()
        );
    }

    #[test]
    fn detects_known_shells_by_basename() {
        assert_eq!(Shell::detect("/bin/bash"), Some(Shell::Bash));
        assert_eq!(Shell::detect("/usr/bin/zsh"), Some(Shell::Zsh));
        assert_eq!(Shell::detect("/opt/homebrew/bin/fish"), Some(Shell::Fish));
        assert_eq!(Shell::detect("/opt/homebrew/bin/nu"), Some(Shell::Nu));
        assert_eq!(Shell::detect("nu"), Some(Shell::Nu));
        assert_eq!(Shell::detect("/bin/sh"), None);
        assert_eq!(Shell::detect("/usr/bin/python3"), None);
    }

    #[test]
    fn skips_one_shot_dash_c_invocations() {
        let dir = std::env::temp_dir().join("vmux-si-test-dashc");
        let mut args = vec!["-c".to_string(), "echo hi".to_string()];
        let mut env = vec![];
        ShellIntegrationIo::inject("/bin/bash", &mut args, &mut env, &dir);
        assert_eq!(args, vec!["-c".to_string(), "echo hi".to_string()]);
        assert!(env.is_empty());
    }

    #[test]
    fn skips_unknown_shell() {
        let dir = std::env::temp_dir().join("vmux-si-test-unknown");
        let mut args: Vec<String> = vec![];
        let mut env = vec![];
        ShellIntegrationIo::inject("/bin/sh", &mut args, &mut env, &dir);
        assert!(args.is_empty());
        assert!(env.is_empty());
    }

    #[test]
    fn bash_injects_rcfile_arg() {
        let dir = std::env::temp_dir().join(format!("vmux-si-bash-{}", std::process::id()));
        let mut args: Vec<String> = vec![];
        let mut env = vec![];
        ShellIntegrationIo::inject("/bin/bash", &mut args, &mut env, &dir);
        assert_eq!(args.first().map(String::as_str), Some("--rcfile"));
        assert!(args[1].ends_with("bashrc"));
        assert!(
            std::fs::read_to_string(dir.join("bashrc"))
                .unwrap()
                .contains("133;C")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zsh_sets_zdotdir_env_and_preserves_original() {
        let dir = std::env::temp_dir().join(format!("vmux-si-zsh-{}", std::process::id()));
        let mut args: Vec<String> = vec![];
        let mut env = vec![("ZDOTDIR".to_string(), "/user/zdot".to_string())];
        ShellIntegrationIo::inject("/usr/bin/zsh", &mut args, &mut env, &dir);
        assert!(args.is_empty());
        let zdot = env.iter().find(|(k, _)| k == "ZDOTDIR").unwrap();
        assert!(zdot.1.ends_with("zsh"));
        let orig = env
            .iter()
            .find(|(k, _)| k == "__VMUX_ZDOTDIR_ORIG")
            .unwrap();
        assert_eq!(orig.1, "/user/zdot");
        assert!(
            std::fs::read_to_string(dir.join("zsh/.zshrc"))
                .unwrap()
                .contains("add-zsh-hook")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fish_injects_inline_init_command() {
        let dir = std::env::temp_dir().join("vmux-si-fish");
        let mut args: Vec<String> = vec![];
        let mut env = vec![];
        ShellIntegrationIo::inject("/opt/homebrew/bin/fish", &mut args, &mut env, &dir);
        assert_eq!(args.first().map(String::as_str), Some("--init-command"));
        assert!(args[1].contains("fish_preexec"));
        assert!(args[1].contains("133;C"));
    }

    #[test]
    fn nu_injects_config_arg() {
        let dir = std::env::temp_dir().join(format!("vmux-si-nu-{}", std::process::id()));
        let mut args: Vec<String> = vec![];
        let mut env = vec![];
        ShellIntegrationIo::inject("/opt/homebrew/bin/nu", &mut args, &mut env, &dir);
        assert_eq!(args.first().map(String::as_str), Some("--config"));
        assert!(args[1].ends_with("config.nu"));
        assert!(
            std::fs::read_to_string(dir.join("config.nu"))
                .unwrap()
                .contains("pre_prompt")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
