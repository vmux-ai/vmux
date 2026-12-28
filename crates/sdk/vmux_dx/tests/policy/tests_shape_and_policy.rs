use std::fs;
use std::panic::catch_unwind;

use super::inventory::find_policy_files;
use super::{Inventory, Repository, Workspace};

#[test]
fn workspace_inventory_cache_reuses_one_parse() {
    let first = Inventory::with_workspace(|inventory| inventory.entries.len());
    let second = Inventory::with_workspace(|inventory| inventory.entries.len());
    assert!(first > 0);
    assert_eq!(first, second);
}

#[test]
fn zero_policy_files_rejects_root_and_subdirectory_policy_files() {
    let repository = Repository::new();
    assert!(
        find_policy_files(repository.0.path())
            .expect("empty workspace without policy files")
            .is_empty()
    );
    repository.write("ecs-policy.ron", "()");
    assert_eq!(find_policy_files(repository.0.path()).unwrap().len(), 1);
    fs::remove_file(repository.0.path().join("ecs-policy.ron")).unwrap();
    repository.write("crates/feature/demo/ecs-policy.ron", "()");
    assert_eq!(find_policy_files(repository.0.path()).unwrap().len(), 1);
}

#[test]
fn new_declarations_have_canonical_ownership_or_an_explicit_boundary() {
    let root = Workspace::root();
    let policy_files = find_policy_files(root).expect("scan workspace for ecs-policy.ron");
    assert!(
        policy_files.is_empty(),
        "ecs-policy.ron files have been retired:\n{}",
        policy_files
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let architecture =
        fs::read_to_string(root.join("docs/dx/architecture.md")).expect("architecture boundary");
    assert!(
        architecture
            .lines()
            .any(|line| line == "### ECS ownership boundaries"),
        "document the policy's adapter boundary"
    );
    let errors = Inventory::with_workspace(Inventory::audit_workspace_shape);
    assert!(
        errors.is_empty(),
        "ECS workspace invariants failed:\n{}",
        errors.join("\n")
    );
}

#[test]
fn invalid_source_is_an_error_instead_of_missing_inventory() {
    assert!(catch_unwind(|| Inventory::fixture("struct")).is_err());
}

#[test]
fn body_budget_counts_code_tokens_and_excludes_comments_and_test_only_blocks() {
    let source = "fn read() {\n let value = 1;\n // ignored comment\n\n #[cfg(test)] {\n  let a = 2;\n  let b = 3;\n }\n let other = 4;\n}\n";
    let inventory = Inventory::fixture(source);
    let entry = &inventory.entries[&inventory.key("fn:read")];
    assert_eq!(entry.bodies[0].lines, 4);
    let changed = Inventory::fixture(
        "fn read() {\n let value = 1;\n /* many\n comment\n lines */\n let other = 4;\n}\n",
    );
    assert_eq!(changed.entries[&changed.key("fn:read")].bodies[0].lines, 4);
}

#[test]
fn body_budget_preserves_production_tokens_on_test_only_shared_lines() {
    let statements = "let production = 1; #[cfg(test)] { let testing = 2; }\n".repeat(101);
    let inventory = Inventory::fixture(&format!("fn read() {{\n{statements}}}"));
    assert!(
        inventory
            .audit_workspace_shape()
            .iter()
            .any(|error| error.contains("fn:read: body"))
    );
}

#[test]
fn trait_default_bodies_share_the_budget_without_counting_test_only_defaults() {
    let statements = "let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "trait Behavior {{ fn required(); fn dispatch(&self) {{\n{statements}}} #[cfg(test)] fn fixture(&self) {{\n{statements}}} }} struct Owner; impl Behavior for Owner {{ fn dispatch(&self) {{\n{statements}}} }}"
    ));
    let errors = inventory.audit_workspace_shape();
    assert!(
        errors
            .iter()
            .any(|error| error.contains("trait:Behavior::dispatch: body"))
    );
    assert!(
        errors
            .iter()
            .any(|error| error.contains("impl:Behavior for Owner::dispatch: body"))
    );
    assert!(!errors.iter().any(|error| error.contains("::fixture: body")));
}

#[test]
fn installation_arguments_cannot_hide_oversized_computation() {
    let statements = "let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "use bevy_app::Plugin; struct Root; struct State; impl Plugin for Root {{ fn build(&self,app:&mut bevy_app::App) {{ app.insert_resource({{\n{statements}State }}); }} }}"
    ));
    assert!(
        inventory
            .audit_workspace_shape()
            .iter()
            .any(|error| error.contains("::build: body"))
    );
}

#[test]
fn body_budget_rejects_oversized_registered_systems_and_associated_dispatchers() {
    let statements = " let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "fn read(state: Query<&State>) {{\n{statements}}}\n#[derive(Component)] struct State; struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, read); }} }} impl State {{ fn dispatch(&self) {{\n{statements}}} }}"
    ));
    let errors = inventory.audit_workspace_shape();
    assert!(errors.iter().any(|error| error.contains("fn:read: body")));
    assert!(
        errors
            .iter()
            .any(|error| error.contains("::dispatch: body"))
    );
}

#[test]
fn plugin_and_renderer_names_do_not_bypass_body_budgets_without_framework_bindings() {
    let statements = " let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "trait Plugin {{}} struct Root; impl Plugin for Root {{ fn build(&self) {{\n{statements}}} }} #[component] fn Screen() {{\n{statements}}}"
    ));
    let errors = inventory.audit_workspace_shape();
    assert!(errors.iter().any(|error| error.contains("::build: body")));
    assert!(errors.iter().any(|error| error.contains("fn:Screen: body")));
}

#[test]
fn real_plugin_build_only_exempts_framework_installation_statements() {
    let installations = "app.init_resource::<State>();\n".repeat(101);
    let business = "let value = 1;\n".repeat(101);
    for (body, rejected) in [(installations, false), (business, true)] {
        let inventory = Inventory::fixture(&format!(
            "use bevy_app::Plugin; struct Root; struct State; impl Plugin for Root {{ fn build(&self, app: &mut bevy_app::App) {{\n{body}}} }}"
        ));
        assert_eq!(
            inventory
                .audit_workspace_shape()
                .iter()
                .any(|error| error.contains("::build: body")),
            rejected
        );
    }
}

#[test]
fn inline_system_closures_cannot_hide_inside_large_plugin_installation_bodies() {
    let statements = "let value = 1;\n".repeat(101);
    let inventory = Inventory::fixture(&format!(
        "use bevy_app::Plugin; struct Root; impl Plugin for Root {{ fn build(&self, app: &mut bevy_app::App) {{ app.add_systems(Update, || {{\n{statements}}}); }} }}"
    ));
    assert!(
        inventory
            .audit_workspace_shape()
            .iter()
            .any(|error| error.contains("::build: body"))
    );
}

#[test]
fn registered_component_renderer_does_not_bypass_body_budget() {
    let statements = "let value = 1;\n".repeat(101);
    let unregistered = Inventory::fixture(&format!(
        "use dioxus::prelude::component; #[component] fn Screen() {{\n{statements}}}"
    ));
    assert!(unregistered.audit_workspace_shape().is_empty());

    let registered = Inventory::fixture(&format!(
        "use bevy_app::{{App, Plugin, Update}}; use dioxus::prelude::component; #[component] fn Screen() {{\n{statements}}} struct Root; impl Plugin for Root {{ fn build(&self, app: &mut App) {{ app.add_systems(Update, Screen); }} }}"
    ));
    assert!(
        registered
            .audit_workspace_shape()
            .iter()
            .any(|error| error.contains("fn:Screen: body"))
    );
}

#[test]
fn generated_query_data_name_collisions_are_detected() {
    let collision = Inventory::fixture(
        "use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position { value: u32 } #[derive(QueryData)] struct View { position: &'static Position } #[derive(Component)] struct ViewItem { owned: Vec<Position> }",
    );
    assert!(
        collision
            .audit_workspace_shape()
            .iter()
            .any(|error| error.contains("generated QueryData identity collides"))
    );

    let mutable_collision = Inventory::fixture(
        "use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position { value: u32 } #[derive(QueryData)] #[query_data(mutable)] struct View { position: &'static mut Position } struct ViewReadOnly;",
    );
    assert!(
        mutable_collision
            .audit_workspace_shape()
            .iter()
            .any(|error| error.contains("ViewReadOnly"))
    );

    let clean = Inventory::fixture(
        "use bevy_ecs::prelude::*; use bevy_ecs::query::QueryData; #[derive(Component)] struct Position { value: u32 } #[derive(QueryData)] struct View { position: &'static Position }",
    );
    assert!(clean.audit_workspace_shape().is_empty());
}

#[cfg(all(test, feature = "ci-runtime"))]
mod query_data_behavior_oracle {
    use bevy_app::{App, Plugin, Update};
    use bevy_ecs::prelude::{
        ChildOf, Component, IntoScheduleConfigs, Name, Query, ResMut, Resource,
    };
    use bevy_ecs::query::QueryData;

    #[derive(Component)]
    struct Counter(i32);

    #[derive(Component)]
    struct Offset(i32);

    #[derive(QueryData)]
    #[query_data(mutable)]
    struct Inner {
        counter: &'static mut Counter,
    }

    #[derive(QueryData)]
    #[query_data(mutable)]
    struct View {
        inner: Inner,
        offset: Option<&'static Offset>,
        parent: Option<&'static ChildOf>,
        name: Option<&'static Name>,
    }

    impl ViewItem<'_, '_> {
        fn advance(&mut self) {
            self.inner.counter.0 += self.offset.map_or(1, |offset| offset.0);
        }
    }

    impl ViewReadOnlyItem<'_, '_> {
        fn observed(&self) -> i32 {
            self.inner.counter.0
        }
    }

    fn advance(mut views: Query<View>) {
        for mut view in &mut views {
            view.advance();
        }
    }

    #[derive(Resource, Default)]
    struct Observed(Vec<i32>);

    fn observe(views: Query<ViewReadOnly>, mut observed: ResMut<Observed>) {
        observed.0.clear();
        for view in &views {
            observed.0.push(view.observed());
        }
        observed.0.sort_unstable();
    }

    struct OwnerPlugin;

    impl Plugin for OwnerPlugin {
        fn build(&self, app: &mut App) {
            app.init_resource::<Observed>()
                .add_systems(Update, (advance, observe).chain());
        }
    }

    #[test]
    fn real_bevy_query_data_item_mutation_and_readonly_projection_agree() {
        let mut app = App::new();
        app.add_plugins(OwnerPlugin);
        let parent = app.world_mut().spawn_empty().id();
        let first = app
            .world_mut()
            .spawn((Counter(10), Offset(3), ChildOf(parent), Name::new("first")))
            .id();
        let second = app.world_mut().spawn(Counter(20)).id();
        app.update();
        app.update();
        assert_eq!(app.world().resource::<Observed>().0, vec![16, 22]);
        let mut query = app.world_mut().query::<ViewReadOnly>();
        let view = query.get(app.world(), first).unwrap();
        assert_eq!(view.parent.unwrap().parent(), parent);
        assert_eq!(view.name.unwrap().as_str(), "first");
        assert_eq!(app.world().get::<Counter>(first).unwrap().0, 16);
        assert_eq!(app.world().get::<Counter>(second).unwrap().0, 22);
        assert_eq!(app.world().get::<Offset>(first).unwrap().0, 3);
    }
}
