use super::*;

#[test]
fn read_wrappers_name_the_read_file_instead_of_script_identifiers() {
    let call = ChatToolCall {
        kind: ChatToolKind::ReadFile,
        file_path: Some("x.name".into()),
        arguments: ChatToolArguments::Raw(r#"const matches = ALL_TOOLS.filter(x => /skill.*read/.test(x.name));
text(matches);
text(await tools.exec_command({cmd:"cat /work/skills/caveman/SKILL.md",shell:"/bin/bash",login:false}));"#.into()),
        ..Default::default()
    };
    assert_eq!(
        Vec::<String>::from(&call),
        ["/work/skills/caveman/SKILL.md"]
    );
}

#[test]
fn file_arguments_keep_all_files_and_exclude_the_working_directory() {
    let call = ChatToolChildCall {
        kind: ChatToolKind::ReadFile,
        arguments: ChatToolArguments::Fields(vec![
            ChatToolArgument {
                name: "files".into(),
                label: String::new(),
                value: ChatToolArgumentValue::List(vec![
                    ChatToolArgument {
                        name: "1".into(),
                        label: String::new(),
                        value: ChatToolArgumentValue::Text("src/one.rs".into()),
                    },
                    ChatToolArgument {
                        name: "2".into(),
                        label: String::new(),
                        value: ChatToolArgumentValue::Path("src/two.rs".into()),
                    },
                ]),
            },
            ChatToolArgument {
                name: "cwd".into(),
                label: String::new(),
                value: ChatToolArgumentValue::Path("/work/project".into()),
            },
            ChatToolArgument {
                name: "path".into(),
                label: String::new(),
                value: ChatToolArgumentValue::Path("src/one.rs".into()),
            },
        ]),
        ..Default::default()
    };
    assert_eq!(
        Vec::<String>::from(&call),
        ["/work/project/src/one.rs", "/work/project/src/two.rs"]
    );
}

#[test]
fn shell_reads_resolve_the_directory_and_keep_every_sed_input() {
    let call = ChatToolCall {
        kind: ChatToolKind::Command,
        arguments: ChatToolArguments::Raw(
            r#"bash -c "cd /work/project && sed -n '1,20p' src/one.rs src/two.rs""#.into(),
        ),
        ..Default::default()
    };
    assert_eq!(
        Vec::<String>::from(&call),
        ["/work/project/src/one.rs", "/work/project/src/two.rs"]
    );
}

#[test]
fn wrapped_reads_keep_each_calls_working_directory() {
    let call = ChatToolCall {
        kind: ChatToolKind::ReadFile,
        arguments: ChatToolArguments::Raw(
            r#"text(await tools.exec_command({cmd:"cat src/one.rs",workdir:"/work/one"}));
text(await tools.exec_command({cmd:"cat src/two.rs",workdir:"/work/two"}));"#
                .into(),
        ),
        ..Default::default()
    };
    assert_eq!(
        Vec::<String>::from(&call),
        ["/work/one/src/one.rs", "/work/two/src/two.rs"]
    );
}

#[test]
fn command_preview_handles_multibyte_utf8_tokens_and_redacts_attached_flags() {
    for cmd in ["echo 日本語", "echo 🚀", "echo -é"] {
        let preview = ChatCommand::try_from((
            ChatToolKind::Command,
            &ChatToolArguments::Value(ChatToolArgumentValue::Text(cmd.into())),
        ))
        .unwrap();
        assert!(preview.preview.contains("echo"));
    }
    let redacted = ChatCommand::try_from((
        ChatToolKind::Command,
        &ChatToolArguments::Value(ChatToolArgumentValue::Text(
            "curl -uadmin:hunter2 -H\"X-Secret: s3cr3t\" https://example.com".into(),
        )),
    ))
    .unwrap();
    assert!(!redacted.preview.contains("hunter2"));
    assert!(!redacted.preview.contains("s3cr3t"));
}

#[test]
fn direct_reads_resolve_paths_against_the_supplied_working_directory() {
    let call = ChatToolCall {
        kind: ChatToolKind::ReadFile,
        arguments: ChatToolArguments::Fields(vec![
            ChatToolArgument {
                name: "path".into(),
                label: String::new(),
                value: ChatToolArgumentValue::Path("src/main.rs".into()),
            },
            ChatToolArgument {
                name: "cwd".into(),
                label: String::new(),
                value: ChatToolArgumentValue::Path("/work/feature".into()),
            },
        ]),
        ..Default::default()
    };
    assert_eq!(Vec::<String>::from(&call), ["/work/feature/src/main.rs"]);
}

#[test]
fn nonreading_commands_do_not_turn_path_shaped_arguments_into_file_links() {
    for arguments in [
        ChatToolArguments::Value(ChatToolArgumentValue::Path("/usr/bin/git status".into())),
        ChatToolArguments::Fields(vec![
            ChatToolArgument {
                name: "cmd".into(),
                label: String::new(),
                value: ChatToolArgumentValue::Code("git status".into()),
            },
            ChatToolArgument {
                name: "log".into(),
                label: String::new(),
                value: ChatToolArgumentValue::Path("/work/not-read.log".into()),
            },
        ]),
    ] {
        let call = ChatToolCall {
            kind: ChatToolKind::Command,
            arguments,
            ..Default::default()
        };
        assert!(ChatCommand::try_from(&call).is_ok());
        assert!(Vec::<String>::from(&call).is_empty());
    }
    let read = ChatToolCall {
        kind: ChatToolKind::ReadFile,
        arguments: ChatToolArguments::Value(ChatToolArgumentValue::Path("/work/read.rs".into())),
        ..Default::default()
    };
    assert_eq!(Vec::<String>::from(&read), ["/work/read.rs"]);
}

#[test]
fn command_shell_icons_follow_the_execution_shell_instead_of_file_arguments() {
    for (shell, expected) in [
        ("/bin/bash", Some(crate::BuiltinIcon::Bash)),
        ("/bin/zsh", Some(crate::BuiltinIcon::Zsh)),
        ("/opt/homebrew/bin/nu", Some(crate::BuiltinIcon::Nushell)),
        ("/usr/bin/fish", None),
    ] {
        let arguments = ChatToolArguments::Raw(format!(
            "{{\"cmd\":\"tail -10 /tmp/build.log\",\"shell\":\"{shell}\"}}"
        ));
        let command = ChatCommand::try_from((ChatToolKind::Command, &arguments)).unwrap();
        assert_eq!(Option::<crate::BuiltinIcon>::from(&command), expected);
    }
    let arguments = ChatToolArguments::Raw(
        r#"text(await tools.exec_command({cmd:"tail -10 /tmp/build.log",shell:"/bin/bash"}));"#
            .into(),
    );
    assert_eq!(
        Option::<crate::BuiltinIcon>::from(
            &ChatCommand::try_from((ChatToolKind::Command, &arguments)).unwrap()
        ),
        Some(crate::BuiltinIcon::Bash)
    );
    let arguments = ChatToolArguments::Raw("bash -c 'cargo test'".into());
    assert_eq!(
        Option::<crate::BuiltinIcon>::from(
            &ChatCommand::try_from((ChatToolKind::Command, &arguments)).unwrap()
        ),
        Some(crate::BuiltinIcon::Bash)
    );
}

#[test]
fn command_call_accepts_path_arguments() {
    let call = ChatToolCall {
        kind: ChatToolKind::Command,
        arguments: ChatToolArguments::Value(ChatToolArgumentValue::Path(
            "/usr/bin/git status".into(),
        )),
        ..Default::default()
    };

    let command = ChatCommand::try_from(&call).unwrap();
    assert_eq!(command.preview, "/usr/bin/git status");
}

#[test]
fn command_call_redacts_secrets_and_ignores_later_lines() {
    let call = ChatToolCall {
        kind: ChatToolKind::Command,
        arguments: ChatToolArguments::Raw(
            "token=secret curl https://example.com/file?signature=secret --password hunter2\necho leaked"
                .into(),
        ),
        ..Default::default()
    };

    let command = ChatCommand::try_from(&call).unwrap();
    assert_eq!(
        command.preview,
        "token=••• curl https://example.com/file?… --password •••"
    );
}

#[test]
fn command_call_does_not_expose_authorization_credentials() {
    let call = ChatToolCall {
        kind: ChatToolKind::Command,
        arguments: ChatToolArguments::Raw(
            "curl -H 'Authorization: Bearer exposed' https://example.com".into(),
        ),
        ..Default::default()
    };

    let command = ChatCommand::try_from(&call).unwrap();
    assert_eq!(command.preview, "curl -H •••");
}

#[test]
fn command_call_extracts_the_shell_command_from_a_codex_wrapper() {
    let call = ChatToolCall {
        kind: ChatToolKind::Command,
        arguments: ChatToolArguments::Raw(
            r#"const result = await tools.exec_command({"cmd":"git status && cargo test","workdir":"/work"});"#
                .into(),
        ),
        ..Default::default()
    };

    let command = ChatCommand::try_from(&call).unwrap();
    assert_eq!(command.source, "git status && cargo test");
    assert_eq!(command.preview, "git status && cargo test");
    assert_eq!(command.metadata, ChatToolArguments::None);
}

#[test]
fn command_call_keeps_embedded_command_json_in_a_shell_command() {
    let call = ChatToolCall {
        kind: ChatToolKind::Command,
        arguments: ChatToolArguments::Raw(
            r#"curl -d '{"cmd":"status"}' https://example.com"#.into(),
        ),
        ..Default::default()
    };

    let command = ChatCommand::try_from(&call).unwrap();
    assert_eq!(
        command.source,
        r#"curl -d '{"cmd":"status"}' https://example.com"#
    );
}

#[test]
fn command_call_redacts_credentials_in_flags_headers_and_urls() {
    let user = ChatToolCall {
        kind: ChatToolKind::Command,
        arguments: ChatToolArguments::Raw("curl -u user:password https://example.com".into()),
        ..Default::default()
    };
    let header = ChatToolCall {
        kind: ChatToolKind::Command,
        arguments: ChatToolArguments::Raw(
            "curl -H 'X-Api-Key: exposed' https://example.com".into(),
        ),
        ..Default::default()
    };
    let url = ChatToolCall {
        kind: ChatToolKind::Command,
        arguments: ChatToolArguments::Raw(
            "curl https://user:password@example.com/path?token=exposed".into(),
        ),
        ..Default::default()
    };

    assert_eq!(ChatCommand::try_from(&user).unwrap().preview, "curl -u •••");
    assert_eq!(
        ChatCommand::try_from(&header).unwrap().preview,
        "curl -H •••"
    );
    assert_eq!(
        ChatCommand::try_from(&url).unwrap().preview,
        "curl https://•••@example.com/path?…"
    );
}

#[test]
fn child_command_calls_share_command_extraction() {
    let call = ChatToolChildCall {
        kind: ChatToolKind::Command,
        arguments: ChatToolArguments::Fields(vec![ChatToolArgument {
            name: "cmd".into(),
            label: "Command".into(),
            value: ChatToolArgumentValue::Code("cargo test".into()),
        }]),
        ..Default::default()
    };

    assert_eq!(ChatCommand::try_from(&call).unwrap().source, "cargo test");
}

#[test]
fn slash_command_entries_translate_descriptions_and_toggle_model() {
    let base = SlashCommands::from((false, |key: &str| format!("t:{key}"))).commands;
    assert_eq!(base.len(), 3);
    assert_eq!(base[0].command, SlashCommand::Upload);
    assert_eq!(base[0].description, "t:slash-command-upload-description");
    assert!(!base[0].delegated);
    assert_eq!(base[1].command, SlashCommand::Resume);
    assert!(base[1].delegated);
    assert_eq!(base[2].command, SlashCommand::Mcp);
    assert!(base[2].delegated);

    let with_model = SlashCommands::from((true, |key: &str| format!("t:{key}"))).commands;
    assert_eq!(with_model.len(), 4);
    assert_eq!(with_model[3].command, SlashCommand::Model);
    assert_eq!(
        with_model[3].description,
        "t:slash-command-model-description"
    );
    assert!(!with_model[3].delegated);
}

#[test]
fn non_command_call_has_no_command_preview() {
    let call = ChatToolCall {
        kind: ChatToolKind::Other,
        arguments: ChatToolArguments::Raw("echo visible".into()),
        ..Default::default()
    };

    assert_eq!(ChatCommand::try_from(&call).ok(), None);
}
