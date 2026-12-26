use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};

use super::{
    DemoCliCheck, DemoCliParsed, DemoCliPublish, DemoCliRecord, DemoCliReview, DemoCliSet,
};

pub(super) struct ParsePlugin;

impl Plugin for ParsePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (check_review, record_publish).in_set(DemoCliSet::Parse),
        );
    }
}

fn check_review(
    requests: Query<(Entity, &CliInvocation), (Without<DemoCliParsed>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        if !matches!(
            invocation.command.as_str(),
            "dx.demo.check" | "dx.demo.review"
        ) {
            continue;
        }
        let root = match CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .map_or_else(std::env::current_dir, Ok)
        {
            Ok(root) => root,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((DemoCliParsed, CliOutcome(Err(error.to_string()))));
                continue;
            }
        };
        let spec = CliArgOsValue::from((invocation, "spec"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demo-scenarios.ron"));
        let demos_ron = CliArgOsValue::from((invocation, "demos-ron"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demos.ron"));
        let slugs = CliArgValue::from((invocation, "slug"))
            .0
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let json = CliFlag::from((invocation, "json")).0;
        if invocation.command == "dx.demo.check" {
            commands.entity(entity).insert((
                DemoCliParsed,
                DemoCliCheck {
                    root,
                    spec,
                    demos_ron,
                    slugs,
                    stale: CliFlag::from((invocation, "stale")).0,
                    warn_only: CliFlag::from((invocation, "warn-only")).0,
                    json,
                },
            ));
        } else {
            let out_dir = CliArgOsValue::from((invocation, "out"))
                .0
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp/vmux-demos-review"));
            let media_dir = CliArgOsValue::from((invocation, "media-dir"))
                .0
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp/vmux-demos-out"));
            commands.entity(entity).insert((
                DemoCliParsed,
                DemoCliReview {
                    root,
                    spec,
                    demos_ron,
                    media_dir,
                    out_dir,
                    slugs,
                    json,
                },
            ));
        }
    }
}

fn record_publish(
    requests: Query<(Entity, &CliInvocation), (Without<DemoCliParsed>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        if !matches!(
            invocation.command.as_str(),
            "dx.demo.record" | "dx.demo.publish"
        ) {
            continue;
        }
        let root = match CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .map_or_else(std::env::current_dir, Ok)
        {
            Ok(root) => root,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((DemoCliParsed, CliOutcome(Err(error.to_string()))));
                continue;
            }
        };
        let spec = CliArgOsValue::from((invocation, "spec"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demo-scenarios.ron"));
        let demos_ron = CliArgOsValue::from((invocation, "demos-ron"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demos.ron"));
        let slugs = CliArgValue::from((invocation, "slug"))
            .0
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if invocation.command == "dx.demo.record" {
            let out_dir = CliArgOsValue::from((invocation, "out-dir"))
                .0
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp/vmux-demos-out"));
            let jobs = CliArgValue::from((invocation, "jobs"))
                .0
                .and_then(|r| r.parse::<usize>().ok())
                .filter(|n| *n >= 1)
                .unwrap_or(2);
            commands.entity(entity).insert((
                DemoCliParsed,
                DemoCliRecord {
                    root,
                    spec,
                    demos_ron,
                    slugs,
                    out_dir,
                    app_bundle: CliArgOsValue::from((invocation, "app-bundle"))
                        .0
                        .map(PathBuf::from),
                    web_dist: CliArgOsValue::from((invocation, "web-dist"))
                        .0
                        .map(PathBuf::from),
                    wallpaper: CliArgOsValue::from((invocation, "wallpaper"))
                        .0
                        .map(PathBuf::from),
                    jobs,
                    screenshots: CliFlag::from((invocation, "screenshots")).0,
                    only_stale: CliFlag::from((invocation, "only-stale")).0,
                },
            ));
        } else {
            commands.entity(entity).insert((
                DemoCliParsed,
                DemoCliPublish {
                    root,
                    spec,
                    demos_ron,
                    slugs,
                    manifest: CliArgOsValue::from((invocation, "manifest"))
                        .0
                        .map(PathBuf::from),
                    verify_cdn: CliFlag::from((invocation, "verify-cdn")).0,
                },
            ));
        }
    }
}
