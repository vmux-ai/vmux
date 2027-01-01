#![cfg(feature = "ecs")]

use std::collections::BTreeMap;
use std::ffi::OsString;

use bevy_app::App;
use bevy_ecs::prelude::Component;
use vmux_ecs::cli::CliInvocation;
use vmux_manifest::CliCommandPlugin;
use vmux_manifest::cli::RegisteredCliCommand;
use vmux_manifest::manifest::{FeatureManifest, ManifestPlugin};

#[vmux_manifest::manifest("fixtures/codegen.ron")]
struct CodegenFeature;

#[vmux_manifest::cli_command("sample.explicit")]
#[derive(Component, Debug, PartialEq, Eq)]
struct ExplicitSampleCommand {
    label: String,
}

fn invocation(command: &str, pairs: &[(&str, &[&str])]) -> CliInvocation {
    let mut arguments = BTreeMap::new();
    for (key, values) in pairs {
        arguments.insert(
            (*key).to_string(),
            values.iter().map(OsString::from).collect(),
        );
    }
    CliInvocation {
        command: command.to_string(),
        arguments,
    }
}

#[test]
fn generated_cli_components_parse_typed_arguments_and_register_per_app() {
    let manifest = <&FeatureManifest>::from(CodegenFeature::MANIFEST);
    assert!(manifest.cli.is_some());
    assert_eq!(
        cli_commands::SampleBookmarkList::COMMAND,
        "sample.bookmark.list"
    );
    assert_eq!(
        cli_commands::SampleBookmarkPin::COMMAND,
        "sample.bookmark.pin"
    );
    assert_eq!(cli_commands::SampleAsk::COMMAND, "sample.ask");

    let list_inv = invocation("sample.bookmark.list", &[]);
    assert_eq!(
        cli_commands::SampleBookmarkList::try_from(&list_inv),
        Ok(cli_commands::SampleBookmarkList)
    );

    let pin_inv = invocation(
        "sample.bookmark.pin",
        &[
            ("target", &["https://example.com"]),
            ("ref", &["9"]),
            ("delta", &["-42"]),
            ("strict", &["true"]),
            ("force", &["true"]),
            ("json", &["true"]),
        ],
    );
    let parsed = cli_commands::SampleBookmarkPin::try_from(&pin_inv).unwrap();
    assert_eq!(parsed.target.as_deref(), Some("https://example.com"));
    assert_eq!(parsed.r#ref, Some(9));
    assert_eq!(parsed.delta, Some(-42));
    assert_eq!(parsed.strict, Some(true));
    assert!(parsed.force);

    let bad_uint = invocation("sample.bookmark.pin", &[("ref", &["-1"])]);
    assert!(
        cli_commands::SampleBookmarkPin::try_from(&bad_uint)
            .unwrap_err()
            .to_string()
            .contains("invalid ref value: -1")
    );

    let ask_inv = invocation(
        "sample.ask",
        &[("question", &["Pick"]), ("options", &["A", "B"])],
    );
    let ask = cli_commands::SampleAsk::try_from(&ask_inv).unwrap();
    assert_eq!(ask.question, "Pick");
    assert_eq!(ask.options, vec!["A".to_string(), "B".to_string()]);

    let missing_question = invocation("sample.ask", &[("options", &["A"])]);
    assert!(
        cli_commands::SampleAsk::try_from(&missing_question)
            .unwrap_err()
            .to_string()
            .contains("missing required argument: question")
    );

    let declared: Vec<&'static str> = CodegenFeature::CLI_COMMANDS
        .iter()
        .map(|entry| entry.command)
        .collect();
    assert_eq!(
        declared,
        vec!["sample.bookmark.list", "sample.bookmark.pin", "sample.ask"]
    );

    let mut feature_app = App::new();
    feature_app.add_plugins((
        vmux_manifest::RegistryPlugin,
        ManifestPlugin::new(CodegenFeature::MANIFEST),
        CliCommandPlugin {
            registrations: &[cli_commands::SampleBookmarkList::REGISTRATION],
        },
    ));
    let feature_registered: Vec<&'static str> = feature_app
        .world_mut()
        .query::<&RegisteredCliCommand>()
        .iter(feature_app.world())
        .map(|entry| entry.command)
        .collect();
    assert_eq!(feature_registered.len(), 3);
    assert!(feature_registered.contains(&"sample.bookmark.list"));
    assert!(feature_registered.contains(&"sample.bookmark.pin"));
    assert!(feature_registered.contains(&"sample.ask"));
    assert!(!feature_registered.contains(&"sample.bookmark.add"));
    assert!(!feature_registered.contains(&"sample.explicit"));

    let mut explicit_app = App::new();
    explicit_app.add_plugins((
        CliCommandPlugin {
            registrations: &[ExplicitSampleCommand::REGISTRATION],
        },
        CliCommandPlugin {
            registrations: &[ExplicitSampleCommand::REGISTRATION],
        },
    ));
    let explicit_registered: Vec<&'static str> = explicit_app
        .world_mut()
        .query::<&RegisteredCliCommand>()
        .iter(explicit_app.world())
        .map(|entry| entry.command)
        .collect();
    assert_eq!(explicit_registered, vec!["sample.explicit"]);
}
