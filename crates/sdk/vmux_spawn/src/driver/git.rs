use std::process::Command;

pub const GIT_ISOLATED_ENV_VARS: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

pub fn scrub_git_env(command: &mut Command) {
    for variable in GIT_ISOLATED_ENV_VARS {
        command.env_remove(variable);
    }
    command.env("GIT_TERMINAL_PROMPT", "0");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_git_env_clears_inherited_repo_vars_and_disables_prompts() {
        let mut command = Command::new("/usr/bin/env");
        for variable in GIT_ISOLATED_ENV_VARS {
            command.env(variable, "leaked");
        }
        scrub_git_env(&mut command);
        let output = command.output().unwrap();
        assert!(output.status.success());
        let text = String::from_utf8_lossy(&output.stdout);
        for variable in GIT_ISOLATED_ENV_VARS {
            let prefix = format!("{variable}=");
            assert!(
                !text.lines().any(|line| line.starts_with(&prefix)),
                "expected {variable} to be scrubbed"
            );
        }
        assert!(text.lines().any(|line| line == "GIT_TERMINAL_PROMPT=0"));
    }
}
