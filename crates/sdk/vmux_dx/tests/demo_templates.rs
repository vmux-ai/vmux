use std::fs;
use std::path::PathBuf;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::template::EntityTemplate;
use vmux_dx::demo::{DemoOptions, DemoPlugin, DemoRunSpec, DemoRunSpecTemplate};
use vmux_ecs::OperationPlugin;
use vmux_ecs::time::TimePlugin;
use vmux_job::JobsPlugin;

#[derive(Resource, Clone)]
struct DemoFixtureRoot(PathBuf);

#[test]
fn demo_run_spec_template_builds_clones_patches_and_validates_entity() {
    let mut world = World::new();
    let root_op = world.spawn_empty().id();

    let missing_entity = DemoRunSpecTemplate {
        root_op: EntityTemplate::None,
        attempt: 1,
        root: PathBuf::from("/tmp/base"),
        options: DemoOptions::default(),
    };
    assert!(world.spawn_empty().build_template(&missing_entity).is_err());

    let base = DemoRunSpecTemplate {
        root_op: EntityTemplate::from(root_op),
        attempt: 1,
        root: PathBuf::from("/tmp/base"),
        options: DemoOptions {
            jobs: 1,
            screenshots: false,
            ..Default::default()
        },
    };
    let mut patched = base.clone_template();
    patched.attempt = 2;
    patched.options.jobs = 4;
    patched.options.screenshots = true;

    let original_spec = world
        .spawn_empty()
        .build_template(&base)
        .expect("build base DemoRunSpec");
    let patched_spec = world
        .spawn_empty()
        .build_template(&patched)
        .expect("build patched DemoRunSpec");

    assert_eq!(original_spec.root_op, root_op);
    assert_eq!(original_spec.attempt, 1);
    assert_eq!(original_spec.options.jobs, 1);
    assert!(!original_spec.options.screenshots);

    assert_eq!(patched_spec.root_op, root_op);
    assert_eq!(patched_spec.attempt, 2);
    assert_eq!(patched_spec.options.jobs, 4);
    assert!(patched_spec.options.screenshots);
}

#[test]
fn fn_template_builds_demo_run_spec_from_world_resource_and_feeds_demo_plugin() {
    let dir = tempfile::tempdir().expect("tempdir");
    let spec_path = dir.path().join("scenarios.ron");
    fs::write(
        &spec_path,
        r#"(
            defaults: (
                target_duration_sec: 20.0,
                max_width: 1440,
                profile: "gregor",
                appearance_mode: "light",
                appearance_preset: "default",
                locale: "en-US",
                desktop_binary: "vmux_desktop",
                cli_binary: "vmux",
                internal_scheme: "app://",
            ),
            agents: [],
            demos: [],
            screenshots: [],
        )"#,
    )
    .expect("write scenarios");

    let mut app = App::new();
    app.insert_resource(DemoFixtureRoot(dir.path().to_path_buf()))
        .add_plugins((TimePlugin, OperationPlugin, JobsPlugin, DemoPlugin));
    let root_op = app.world_mut().spawn_empty().id();
    let blueprint = template(move |ctx| {
        let root = ctx.resource::<DemoFixtureRoot>().0.clone();
        Ok(DemoRunSpec {
            root_op,
            attempt: 3,
            root: root.clone(),
            options: DemoOptions {
                spec: root.join("scenarios.ron"),
                demos_ron: root.join("demos.ron"),
                out_dir: root.join("out"),
                jobs: 2,
                screenshots: true,
                ..Default::default()
            },
        })
    });
    let mut entity = app.world_mut().spawn_empty();
    let spec = entity
        .build_template(&blueprint)
        .expect("build spec via fn template");
    assert_eq!(spec.attempt, 3);
    assert_eq!(spec.root, dir.path());
    entity.insert(spec);
    let run_entity = entity.id();

    app.update();
    assert!(app.world().get::<DemoRunSpec>(run_entity).is_none());
}
