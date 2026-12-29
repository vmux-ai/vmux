#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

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
    root: PathBuf,
    path: PathBuf,
}

impl DirectoryFixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("vmux-directory-{}", vmux_api::ProcessId::default()));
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
    ShellIntegration(&dir).inject("/bin/bash", &mut args, &mut env);
    assert_eq!(args, vec!["-c".to_string(), "echo hi".to_string()]);
    assert!(env.is_empty());
}

#[test]
fn skips_unknown_shell() {
    let dir = std::env::temp_dir().join("vmux-si-test-unknown");
    let mut args: Vec<String> = vec![];
    let mut env = vec![];
    ShellIntegration(&dir).inject("/bin/sh", &mut args, &mut env);
    assert!(args.is_empty());
    assert!(env.is_empty());
}

#[test]
fn bash_injects_rcfile_arg() {
    let dir = std::env::temp_dir().join(format!("vmux-si-bash-{}", std::process::id()));
    let mut args: Vec<String> = vec![];
    let mut env = vec![];
    ShellIntegration(&dir).inject("/bin/bash", &mut args, &mut env);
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
    ShellIntegration(&dir).inject("/usr/bin/zsh", &mut args, &mut env);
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
    ShellIntegration(&dir).inject("/opt/homebrew/bin/fish", &mut args, &mut env);
    assert_eq!(args.first().map(String::as_str), Some("--init-command"));
    assert!(args[1].contains("fish_preexec"));
    assert!(args[1].contains("133;C"));
}

#[test]
fn nu_injects_config_arg() {
    let dir = std::env::temp_dir().join(format!("vmux-si-nu-{}", std::process::id()));
    let mut args: Vec<String> = vec![];
    let mut env = vec![];
    ShellIntegration(&dir).inject("/opt/homebrew/bin/nu", &mut args, &mut env);
    assert_eq!(args.first().map(String::as_str), Some("--config"));
    assert!(args[1].ends_with("config.nu"));
    assert!(
        std::fs::read_to_string(dir.join("config.nu"))
            .unwrap()
            .contains("pre_prompt")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shell_integration_writes_atomically_and_skips_unchanged_files() {
    let directory = tempfile::tempdir().unwrap();
    let rc = directory.path().join("bashrc");
    let mut args = Vec::new();
    let mut env = Vec::new();
    ShellIntegration(directory.path()).inject("/bin/bash", &mut args, &mut env);
    assert_eq!(std::fs::read_to_string(&rc).unwrap(), BASH_RC);

    #[cfg(unix)]
    let initial_inode = std::fs::metadata(&rc).unwrap().ino();

    args.clear();
    ShellIntegration(directory.path()).inject("/bin/bash", &mut args, &mut env);
    assert_eq!(std::fs::read_to_string(&rc).unwrap(), BASH_RC);

    #[cfg(unix)]
    assert_eq!(std::fs::metadata(&rc).unwrap().ino(), initial_inode);

    std::fs::write(&rc, "stale").unwrap();
    #[cfg(unix)]
    let stale_inode = std::fs::metadata(&rc).unwrap().ino();

    args.clear();
    ShellIntegration(directory.path()).inject("/bin/bash", &mut args, &mut env);
    assert_eq!(std::fs::read_to_string(&rc).unwrap(), BASH_RC);
    #[cfg(unix)]
    assert_ne!(std::fs::metadata(&rc).unwrap().ino(), stale_inode);

    let leftovers: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn concurrent_shell_integration_inject_never_exposes_truncated_files() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path().to_path_buf();
    let mut init_args = Vec::new();
    let mut init_env = Vec::new();
    ShellIntegration(&dir).inject("/usr/bin/zsh", &mut init_args, &mut init_env);

    let barrier = std::sync::Arc::new(std::sync::Barrier::new(5));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let dir = dir.clone();
        let barrier = std::sync::Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            for _ in 0..25 {
                let mut args = Vec::new();
                let mut env = Vec::new();
                ShellIntegration(&dir).inject("/usr/bin/zsh", &mut args, &mut env);
                let content = std::fs::read_to_string(dir.join("zsh/.zshrc")).unwrap();
                assert_eq!(content, ZSH_ZSHRC);
            }
        }));
    }
    barrier.wait();
    for _ in 0..50 {
        let content = std::fs::read_to_string(dir.join("zsh/.zshrc")).unwrap();
        assert_eq!(content, ZSH_ZSHRC);
    }
    for handle in handles {
        handle.join().unwrap();
    }
}
