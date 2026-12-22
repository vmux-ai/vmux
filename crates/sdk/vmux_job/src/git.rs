use std::process::Command;

pub const GIT_ISOLATED_ENV_VARS: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_ASKPASS",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_EXEC_PATH",
    "GIT_EXTERNAL_DIFF",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_TEMPLATE_DIR",
    "GIT_WORK_TREE",
    "SSH_ASKPASS",
];

pub trait GitEnv {
    fn scrub(&mut self);
}

impl GitEnv for Command {
    fn scrub(&mut self) {
        for variable in GIT_ISOLATED_ENV_VARS {
            self.env_remove(variable);
        }
        self.env("GIT_TERMINAL_PROMPT", "0");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_git_env_clears_inherited_repo_vars_and_disables_prompts() {
        let mut command = Command::new("git");
        for variable in GIT_ISOLATED_ENV_VARS {
            command.env(variable, "leaked");
        }
        GitEnv::scrub(&mut command);
        let envs: std::collections::BTreeMap<_, _> = command.get_envs().collect();
        for variable in GIT_ISOLATED_ENV_VARS {
            assert_eq!(
                envs.get(std::ffi::OsStr::new(variable)),
                Some(&None),
                "expected {variable} to be scrubbed"
            );
        }
        assert_eq!(
            envs.get(std::ffi::OsStr::new("GIT_TERMINAL_PROMPT")),
            Some(&Some(std::ffi::OsStr::new("0")))
        );

        #[cfg(unix)]
        {
            let mut command = Command::new("/usr/bin/env");
            for variable in GIT_ISOLATED_ENV_VARS {
                command.env(variable, "leaked");
            }
            GitEnv::scrub(&mut command);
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
}
