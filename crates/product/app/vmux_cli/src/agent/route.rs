use super::AgentCliSet;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use capture::CaptureRoutePlugin;
use content::ContentRoutePlugin;
use declarative::DeclarativeRoutePlugin;
use interaction::InteractionRoutePlugin;
use vmux_feature::manifest::FeaturePlugin;
use workspace::WorkspaceRoutePlugin;

mod capture;
mod content;
mod declarative;
mod interaction;
mod workspace;

pub(super) struct RoutePlugin;

impl Plugin for RoutePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                AgentCliSet::Decode,
                AgentCliSet::DecodeFlush,
                AgentCliSet::Route,
            )
                .chain(),
        )
        .add_plugins((
            FeaturePlugin::<crate::plugin::Feature>::default(),
            DeclarativeRoutePlugin,
            WorkspaceRoutePlugin,
            ContentRoutePlugin,
            CaptureRoutePlugin,
            InteractionRoutePlugin,
        ))
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(AgentCliSet::DecodeFlush),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::path::Path;

    use serde_json::{Value, json};
    use vmux_ecs::JsonArguments;
    use vmux_ecs::cli::{CliInvocation, CliResult};
    use vmux_tool::ToolCommandFallback;

    use super::*;

    fn dispatch(command: &str, pairs: &[(&str, &[&str])]) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(RoutePlugin);
        let mut arguments = BTreeMap::new();
        for (key, values) in pairs {
            arguments.insert(
                (*key).to_string(),
                values.iter().map(OsString::from).collect(),
            );
        }
        let invocation = app
            .world_mut()
            .spawn(CliInvocation {
                command: command.to_string(),
                arguments,
            })
            .id();
        app.update();
        (app, invocation)
    }

    fn routed_tool(app: &mut App) -> (String, Value, bool) {
        let mut query = app
            .world_mut()
            .query::<(&Name, &JsonArguments, Has<ToolCommandFallback>)>();
        let (name, args, fallback) = query.single(app.world()).unwrap();
        (name.as_str().to_string(), args.0.clone(), fallback)
    }

    #[test]
    fn open_page_folds_container_variants_and_rejects_conflicting_flags() {
        let (mut app, _) = dispatch(
            "agent.layout.open_page",
            &[
                ("url", &["https://example.com"]),
                ("target", &["auto"]),
                ("direction", &["right"]),
                ("focus", &["true"]),
            ],
        );
        let (tool, args, fallback) = routed_tool(&mut app);
        assert_eq!(tool, "open_page");
        assert!(!fallback);
        assert_eq!(args["url"], "https://example.com");
        assert_eq!(args["direction"], "right");
        assert_eq!(args["focus"], true);

        for (target, expected) in [
            ("place", "open_in_place"),
            ("stack", "open_in_new_stack"),
            ("tab", "open_in_new_tab"),
            ("space", "open_in_new_space"),
        ] {
            let (mut app, _) = dispatch(
                "agent.layout.open_page",
                &[("url", &["https://example.com"]), ("target", &[target])],
            );
            let (tool, _, fallback) = routed_tool(&mut app);
            assert_eq!(tool, expected);
            assert!(fallback);
        }

        let (app, invocation) = dispatch(
            "agent.layout.open_page",
            &[("target", &["tab"]), ("direction", &["left"])],
        );
        assert!(app.world().get::<CliResult>(invocation).unwrap().0.is_err());
    }

    #[test]
    fn ask_maps_question_and_multiple_options() {
        let (mut app, _) = dispatch(
            "agent.ask",
            &[
                ("question", &["Pick one"]),
                ("options", &["First", "Second", "Third"]),
            ],
        );
        let (tool, args, _) = routed_tool(&mut app);
        assert_eq!(tool, "request_user_choice");
        assert_eq!(args["question"], "Pick one");
        assert_eq!(args["options"], json!(["First", "Second", "Third"]));
    }

    #[test]
    fn settings_set_parses_json_or_falls_back_to_string() {
        let (mut app, _) = dispatch(
            "agent.settings.set",
            &[("path", &["auto_update"]), ("value", &["false"])],
        );
        assert_eq!(routed_tool(&mut app).1["value"], json!(false));

        let (mut app, _) = dispatch(
            "agent.settings.set",
            &[("path", &["appearance.mode"]), ("value", &["dark"])],
        );
        assert_eq!(routed_tool(&mut app).1["value"], json!("dark"));

        let (mut app, _) = dispatch(
            "agent.settings.set",
            &[
                ("path", &["custom.code"]),
                ("value", &["123"]),
                ("string", &["true"]),
            ],
        );
        assert_eq!(routed_tool(&mut app).1["value"], json!("123"));
    }

    #[test]
    fn bookmark_pin_accepts_uuid_or_url_positionally() {
        let (mut app, _) = dispatch(
            "agent.bookmark.pin",
            &[("target", &["https://vmux.ai"]), ("title", &["Vmux"])],
        );
        let (_, args, _) = routed_tool(&mut app);
        assert_eq!(args["url"], "https://vmux.ai");
        assert_eq!(args["title"], "Vmux");

        let (mut app, _) = dispatch("agent.bookmark.pin", &[("target", &["about:blank"])]);
        assert_eq!(routed_tool(&mut app).1["url"], "about:blank");

        let (mut app, _) = dispatch("agent.bookmark.pin", &[("target", &["bm-123"])]);
        assert_eq!(routed_tool(&mut app).1["uuid"], "bm-123");
    }

    #[test]
    fn project_select_and_record_stop_resolve_relative_paths_against_cli_cwd() {
        let (mut app, _) = dispatch("agent.project.select", &[("path", &["."])]);
        let resolved = routed_tool(&mut app).1["path"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(Path::new(&resolved).is_absolute());

        let (mut app, _) = dispatch("agent.project.select", &[]);
        assert!(routed_tool(&mut app).1.get("path").is_none());

        let (mut app, _) = dispatch("agent.record.stop", &[("dir", &["captures"])]);
        let dir = routed_tool(&mut app).1["dir"].as_str().unwrap().to_string();
        assert!(Path::new(&dir).is_absolute());
        assert!(dir.ends_with("captures"));

        let (mut app, _) = dispatch("agent.record.stop", &[]);
        assert!(routed_tool(&mut app).1.get("dir").is_none());
    }

    #[test]
    fn declarative_browser_routes_forward_typed_payloads() {
        let (mut app, _) = dispatch(
            "agent.browser.fill",
            &[
                ("ref", &["12"]),
                ("value", &["hello"]),
                ("submit", &["true"]),
                ("target", &["pane:2"]),
            ],
        );
        let (tool, args, _) = routed_tool(&mut app);
        assert_eq!(tool, "browser_fill");
        assert_eq!(
            args,
            json!({
                "ref": 12,
                "value": "hello",
                "submit": true,
                "target": "pane:2",
            })
        );

        let (mut app, _) = dispatch(
            "agent.browser.scroll",
            &[("delta", &["-300"]), ("ref", &["3"])],
        );
        let (tool, args, _) = routed_tool(&mut app);
        assert_eq!(tool, "browser_scroll");
        assert_eq!(args, json!({ "delta": -300, "ref": 3 }));
    }
}
