use bevy_app::{App, Plugin};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::RelatedSpawner;
use bevy_ecs::template::{EntityTemplate, OptionTemplate, VecTemplate};
use bevy_ecs::world::DeferredWorld;
use vmux_test::App as TestApp;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct Tag(&'static str);

#[derive(Component)]
#[relationship(relationship_target = Members)]
struct MemberOf(Entity);

#[derive(Component)]
#[relationship_target(relationship = MemberOf)]
struct Members(Vec<Entity>);

#[test]
fn declarative_children_related_spawn_iter_and_spawn_with_build_hierarchies() {
    let mut harness = TestApp::new(1_000);
    let existing = harness.app.world_mut().spawn(Tag("existing")).id();
    let batch_a = harness.app.world_mut().spawn(Tag("batch-a")).id();
    let batch_b = harness.app.world_mut().spawn(Tag("batch-b")).id();

    let root = harness
        .app
        .world_mut()
        .spawn((
            Name::new("Workspace"),
            children![
                Name::new("Header"),
                (
                    Name::new("Body"),
                    Children::spawn((
                        Spawn(Name::new("Sidebar")),
                        SpawnIter(["Editor", "Terminal"].into_iter().map(Name::new)),
                        SpawnWith(|parent: &mut RelatedSpawner<ChildOf>| {
                            parent.spawn(Name::new("Footer"));
                        }),
                    )),
                ),
            ],
        ))
        .id();

    let root_children: Vec<Entity> = harness
        .app
        .world()
        .get::<Children>(root)
        .expect("root children")
        .iter()
        .collect();
    assert_eq!(root_children.len(), 2);
    assert_eq!(
        harness
            .app
            .world()
            .get::<Name>(root_children[0])
            .map(Name::as_str),
        Some("Header")
    );
    let body_names: Vec<&str> = harness
        .app
        .world()
        .get::<Children>(root_children[1])
        .expect("body children")
        .iter()
        .filter_map(|child| harness.app.world().get::<Name>(child).map(Name::as_str))
        .collect();
    assert_eq!(body_names, vec!["Sidebar", "Editor", "Terminal", "Footer"]);

    let group = harness
        .app
        .world_mut()
        .spawn((
            Name::new("Cluster"),
            related!(Members[Tag("inline-0"), Tag("inline-1")]),
        ))
        .id();
    let group_tags: Vec<&str> = harness
        .app
        .world()
        .get::<Members>(group)
        .expect("group members")
        .iter()
        .filter_map(|member| harness.app.world().get::<Tag>(member).map(|tag| tag.0))
        .collect();
    assert_eq!(group_tags, vec!["inline-0", "inline-1"]);

    let linked_group = harness
        .app
        .world_mut()
        .spawn(Members::spawn((
            WithOneRelated(existing),
            WithRelated::new([batch_a, batch_b]),
        )))
        .id();
    let linked_tags: Vec<&str> = harness
        .app
        .world()
        .get::<Members>(linked_group)
        .expect("linked members")
        .iter()
        .filter_map(|member| harness.app.world().get::<Tag>(member).map(|tag| tag.0))
        .collect();
    assert_eq!(linked_tags, vec!["existing", "batch-a", "batch-b"]);
}

#[derive(Resource, Clone)]
struct DefaultPrefix(String);

#[derive(Component, Clone, Debug, PartialEq, Eq, FromTemplate)]
struct BoundSlot {
    owner: Entity,
    label: String,
    #[template(built_in)]
    fallback: Option<Entity>,
    #[template(built_in)]
    watchers: Vec<Entity>,
}

#[test]
fn from_template_and_fn_template_support_entity_resolution_cloning_and_patching() {
    let mut harness = TestApp::new(2_000);
    harness
        .app
        .insert_resource(DefaultPrefix("pane".to_string()));
    let owner = harness.app.world_mut().spawn(Name::new("Owner")).id();
    let fallback = harness.app.world_mut().spawn(Name::new("Fallback")).id();
    let watcher_a = harness.app.world_mut().spawn(Name::new("WatcherA")).id();
    let watcher_b = harness.app.world_mut().spawn(Name::new("WatcherB")).id();

    let base = BoundSlotTemplate {
        owner: EntityTemplate::from(owner),
        label: "primary".into(),
        fallback: OptionTemplate::Some(EntityTemplate::from(fallback)),
        watchers: VecTemplate(vec![EntityTemplate::from(watcher_a)]),
    };

    let mut patched = base.clone_template();
    patched.label = "secondary".into();
    patched.fallback = OptionTemplate::None;
    patched.watchers.0.push(EntityTemplate::from(watcher_b));

    let built_base = harness
        .app
        .world_mut()
        .spawn_empty()
        .build_template(&base)
        .expect("build base slot");
    let built_patched = harness
        .app
        .world_mut()
        .spawn_empty()
        .build_template(&patched)
        .expect("build patched slot");

    assert_eq!(
        built_base,
        BoundSlot {
            owner,
            label: "primary".into(),
            fallback: Some(fallback),
            watchers: vec![watcher_a],
        }
    );
    assert_eq!(
        built_patched,
        BoundSlot {
            owner,
            label: "secondary".into(),
            fallback: None,
            watchers: vec![watcher_a, watcher_b],
        }
    );

    let dynamic = template(move |ctx| {
        let prefix = ctx.resource::<DefaultPrefix>().0.clone();
        Ok(BoundSlot {
            owner,
            label: format!("{prefix}-dynamic"),
            fallback: None,
            watchers: Vec::new(),
        })
    });
    let built_dynamic = harness
        .app
        .world_mut()
        .spawn_empty()
        .build_template(&dynamic)
        .expect("build fn template");
    assert_eq!(built_dynamic.label, "pane-dynamic");
    assert_eq!(built_dynamic.owner, owner);
}

#[derive(Resource, Default)]
struct LifecycleLog(Vec<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[component(
    on_discard = hook_on_discard,
    on_remove = hook_on_remove,
    on_despawn = hook_on_despawn
)]
struct AttachedBinding(&'static str);

fn hook_on_discard(mut world: DeferredWorld, context: HookContext) {
    let label = world
        .get::<AttachedBinding>(context.entity)
        .map_or("missing", |binding| binding.0);
    world
        .resource_mut::<LifecycleLog>()
        .0
        .push(format!("hook:discard:{label}"));
}

fn hook_on_remove(mut world: DeferredWorld, context: HookContext) {
    let label = world
        .get::<AttachedBinding>(context.entity)
        .map_or("missing", |binding| binding.0);
    world
        .resource_mut::<LifecycleLog>()
        .0
        .push(format!("hook:remove:{label}"));
}

fn hook_on_despawn(mut world: DeferredWorld, context: HookContext) {
    let label = world
        .get::<AttachedBinding>(context.entity)
        .map_or("missing", |binding| binding.0);
    world
        .resource_mut::<LifecycleLog>()
        .0
        .push(format!("hook:despawn:{label}"));
}

fn observe_discard(
    trigger: On<Discard<AttachedBinding>>,
    bindings: Query<&AttachedBinding>,
    mut log: ResMut<LifecycleLog>,
) {
    if let Ok(binding) = bindings.get(trigger.event_target()) {
        log.0.push(format!("observer:discard:{}", binding.0));
    }
}

fn observe_remove(
    trigger: On<Remove<AttachedBinding>>,
    bindings: Query<&AttachedBinding>,
    mut log: ResMut<LifecycleLog>,
) {
    if let Ok(binding) = bindings.get(trigger.event_target()) {
        log.0.push(format!("observer:remove:{}", binding.0));
    }
}

fn observe_despawn(
    trigger: On<Despawn<AttachedBinding>>,
    bindings: Query<&AttachedBinding>,
    mut log: ResMut<LifecycleLog>,
) {
    if let Ok(binding) = bindings.get(trigger.event_target()) {
        log.0.push(format!("observer:despawn:{}", binding.0));
    }
}

struct LifecycleProbePlugin;

impl Plugin for LifecycleProbePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LifecycleLog>()
            .add_observer(observe_discard)
            .add_observer(observe_remove)
            .add_observer(observe_despawn);
    }
}

#[test]
fn discard_fires_on_replace_remove_and_despawn_with_previous_value_visible() {
    let mut harness = TestApp::new(3_000).with_plugin(LifecycleProbePlugin);
    let entity = harness.app.world_mut().spawn(AttachedBinding("v1")).id();
    assert!(harness.assert_resource::<LifecycleLog>().0.is_empty());

    harness
        .app
        .world_mut()
        .entity_mut(entity)
        .insert(AttachedBinding("v2"));
    assert_eq!(
        harness.assert_resource::<LifecycleLog>().0,
        vec!["observer:discard:v1", "hook:discard:v1"]
    );

    harness
        .app
        .world_mut()
        .resource_mut::<LifecycleLog>()
        .0
        .clear();
    harness
        .app
        .world_mut()
        .entity_mut(entity)
        .remove::<AttachedBinding>();
    assert_eq!(
        harness.assert_resource::<LifecycleLog>().0,
        vec![
            "observer:discard:v2",
            "hook:discard:v2",
            "observer:remove:v2",
            "hook:remove:v2",
        ]
    );

    harness
        .app
        .world_mut()
        .resource_mut::<LifecycleLog>()
        .0
        .clear();
    harness
        .app
        .world_mut()
        .entity_mut(entity)
        .insert(AttachedBinding("v3"));
    harness.app.world_mut().entity_mut(entity).despawn();
    assert_eq!(
        harness.assert_resource::<LifecycleLog>().0,
        vec![
            "observer:despawn:v3",
            "hook:despawn:v3",
            "observer:discard:v3",
            "hook:discard:v3",
            "observer:remove:v3",
            "hook:remove:v3",
        ]
    );
}
