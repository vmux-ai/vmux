#![cfg(feature = "ecs")]

use std::collections::BTreeMap;
use std::ffi::OsString;

use serde_json::json;
use vmux_ecs::cli::CliInvocation;
use vmux_feature::CliCommandInput;

#[vmux_feature::manifest("fixtures/codegen.ron", gen(cli, tools, commands))]
struct CodegenFeature;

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
fn generated_cli_components_parse_typed_arguments_and_register_inventory() {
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
            .contains("missing required argument: question")
    );

    let registered: Vec<&'static str> =
        vmux_feature::__private::inventory::iter::<vmux_feature::CliCommandRegistration>
            .into_iter()
            .map(|entry| entry.command)
            .collect();
    assert!(registered.contains(&"sample.bookmark.list"));
    assert!(registered.contains(&"sample.bookmark.pin"));
    assert!(registered.contains(&"sample.ask"));
    assert!(!registered.contains(&"sample.bookmark.add"));
}

#[test]
fn generated_tool_inputs_deserialize_typed_fields_keywords_and_one_of() {
    assert_eq!(tool_inputs::BookmarkList::NAME, "bookmark_list");
    assert_eq!(tool_inputs::names::BROWSER_CLICK, "browser_click");
    assert_eq!(tool_inputs::BookmarkPin::NAME, "bookmark_pin");

    let empty: tool_inputs::BookmarkList = serde_json::from_value(json!({})).unwrap();
    assert_eq!(empty, tool_inputs::BookmarkList {});

    let click: tool_inputs::BrowserClick = serde_json::from_value(json!({
        "ref": 7,
        "target": "pane:1",
        "tags": ["primary", "cta"],
    }))
    .unwrap();
    assert_eq!(click.r#ref, 7);
    assert_eq!(click.target.as_deref(), Some("pane:1"));
    assert_eq!(
        click.tags,
        Some(vec!["primary".to_string(), "cta".to_string()])
    );
    assert!(
        serde_json::from_value::<tool_inputs::BrowserClick>(json!({ "ref": 1, "extra": true }))
            .is_err()
    );

    let pin_uuid: tool_inputs::BookmarkPin =
        serde_json::from_value(json!({ "uuid": "bm-1" })).unwrap();
    assert_eq!(pin_uuid.uuid.as_deref(), Some("bm-1"));
    assert_eq!(pin_uuid.url, None);

    let pin_url: tool_inputs::BookmarkPin = serde_json::from_value(json!({
        "url": "https://example.com",
        "type": "web",
    }))
    .unwrap();
    assert_eq!(pin_url.url.as_deref(), Some("https://example.com"));
    assert_eq!(pin_url.r#type.as_deref(), Some("web"));
}

#[test]
fn generated_command_markers_expose_canonical_ids() {
    let manifest = vmux_feature::manifest::FeatureManifestOps::of::<CodegenFeature>();
    assert_eq!(manifest.commands.len(), 2);
    assert_eq!(commands::BrowserReload::ID, "browser_reload");
    assert_eq!(commands::ids::BROWSER_RELOAD, "browser_reload");
    assert_eq!(commands::TabCloseAll::ID, "tab.close-all");
    assert_eq!(commands::ids::TAB_CLOSE_ALL, "tab.close-all");
    assert_eq!(commands::BrowserReload, commands::BrowserReload);
}
