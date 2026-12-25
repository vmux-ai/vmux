use super::*;
use std::collections::BTreeSet;

#[test]
fn wave12_adapter_helpers_impl_propagation_and_ui_transport_projections_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn ui_state() {}",
    );
    inventory.source(
        "crates/sdk/vmux_api/src/lib.rs",
        "pub use vmux_macro::ui_state; pub mod page;",
    );
    inventory.source(
        "crates/sdk/vmux_api/src/page.rs",
        "#[derive(bevy_ecs::prelude::Message)] pub struct UiStateEmit;",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use std::sync::mpsc::Receiver; use vmux_api::page::UiStateEmit; struct HelperRow { label: String } impl HelperRow { fn text(&self) -> &str { &self.label } } struct DeadHelper { label: String } struct IoPort { rx: Receiver<HelperRow> } impl IoPort { fn recv(&self) -> Option<HelperRow> { self.rx.try_recv().ok() } } #[vmux_api::ui_state] struct PanelUiState { title: String } #[derive(Component)] struct PanelProjection(PanelUiState); impl PanelProjection { fn title(&self) -> &str { &self.0.title } } #[derive(Component)] struct State(u32); fn project(states: Query<&State>, mut panels: Query<&mut PanelProjection>) { let _ = (states, panels.iter_mut().next(), std::mem::size_of::<IoPort>()); } fn emit(panels: Query<&PanelProjection>, mut writer: MessageWriter<UiStateEmit>) { let _ = (panels, writer.write(UiStateEmit)); } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, (project, emit)); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||struct:IoPort",
        "crates/feature/demo/src/lib.rs||impl:IoPort",
        "crates/feature/demo/src/lib.rs||struct:HelperRow",
        "crates/feature/demo/src/lib.rs||impl:HelperRow",
        "crates/feature/demo/src/lib.rs||struct:PanelProjection",
        "crates/feature/demo/src/lib.rs||impl:PanelProjection",
        "crates/feature/demo/src/lib.rs||fn:project",
        "crates/feature/demo/src/lib.rs||fn:emit",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 12 helper/projection: {key}"
        );
    }
    assert!(
        !inventory.canonical(
            &inventory.entries["crates/feature/demo/src/lib.rs||struct:DeadHelper"],
            &policy,
            &mut BTreeSet::new()
        ),
        "expected unreferenced helper to stay rejected"
    );
}

#[test]
fn wave13_io_calls_included_scripts_contract_traits_and_test_macro_fixtures_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn ui_state() {}",
    );
    inventory.source(
        "crates/sdk/vmux_api/src/lib.rs",
        "pub use vmux_macro::ui_state;",
    );
    inventory.script("crates/feature/demo/src/guest.sh", "#!/bin/sh\necho hi\n");
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; #[vmux_api::ui_state] struct DemoUi { label: String } impl Default for DemoUi { fn default() -> Self { Self { label: String::new() } } } struct Reader { root: std::path::PathBuf } impl Reader { fn read(&self) -> String { let _ = include_str!(\"guest.sh\"); std::fs::read_to_string(&self.root).unwrap_or_default() } } struct Wrapper { reader: Reader } impl Wrapper { fn load(&self) -> String { self.reader.read() } } struct PlainStore { items: Vec<String> } #[derive(Component)] struct State(u32); fn tick(states: Query<&State>) { let _ = (states, std::mem::size_of::<Wrapper>(), std::mem::size_of::<PlainStore>()); } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, tick); } } #[cfg(test)] mod tests { struct AssertFixture; impl AssertFixture { fn ok() -> bool { true } } #[test] fn checks() { assert!(AssertFixture::ok()); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||impl:Default for DemoUi",
        "crates/feature/demo/src/lib.rs||struct:Reader",
        "crates/feature/demo/src/lib.rs||impl:Reader",
        "crates/feature/demo/src/lib.rs||struct:Wrapper",
        "crates/feature/demo/src/lib.rs||impl:Wrapper",
        "crates/feature/demo/src/guest.sh||script",
        "crates/feature/demo/src/lib.rs|tests|struct:AssertFixture",
        "crates/feature/demo/src/lib.rs|tests|impl:AssertFixture",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 13 entry: {key}"
        );
    }
    assert!(
        !inventory.canonical(
            &inventory.entries["crates/feature/demo/src/lib.rs||struct:PlainStore"],
            &policy,
            &mut BTreeSet::new()
        ),
        "expected plain store without IO calls to stay rejected"
    );
}

#[test]
fn wave14_cef_plugins_props_signal_maps_schedule_labels_and_app_exts_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn ui_state() {} #[proc_macro_attribute] pub fn page() {}",
    );
    inventory.source(
        "crates/sdk/vmux_page/src/lib.rs",
        "pub use vmux_macro::page;",
    );
    inventory.source(
        "crates/sdk/vmux_api/src/lib.rs",
        "pub use vmux_macro::ui_state;",
    );
    inventory.source(
        "crates/sdk/vmux_ecs/src/lib.rs",
        "use bevy_app::App; use bevy_ecs::schedule::ScheduleLabel; use bevy_reflect::FromType; #[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)] pub struct BootStep; pub trait DemoAppExt { fn demo(&mut self) -> &mut Self; } impl DemoAppExt for App { fn demo(&mut self) -> &mut Self { self } } pub struct ReflectMarker; impl<T> FromType<T> for ReflectMarker {}",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin}; use dioxus::prelude::*; use std::collections::BTreeMap; use vmux_ecs::DemoAppExt; struct UseExtPlugin; impl Plugin for UseExtPlugin { fn build(&self, app: &mut App) { app.demo(); } } #[vmux_api::ui_state] struct State { n: u32 } #[derive(Clone, PartialEq, Props)] struct CardProps { title: String } #[derive(Clone, Copy)] struct Cursor { mounted: Signal<BTreeMap<usize, u32>> } #[vmux_page::page(component = DemoView, states = [State])] struct DemoPage; #[component] fn DemoView(props: CardProps) -> Element { let _ = (props.title, std::mem::size_of::<Cursor>()); rsx! { div {} } }",
    );
    inventory.source(
        "website/src/docs.rs",
        "pub struct Doc { pub slug: &'static str, pub title: &'static str } impl Doc { pub fn label(&self) -> &'static str { self.title } }",
    );
    inventory.source(
        "website/src/app.rs",
        "use dioxus::prelude::*; use crate::docs::Doc; #[server] pub async fn static_routes() -> Result<Vec<String>, ServerFnError> { let _ = std::mem::size_of::<Doc>(); Ok(Vec::new()) }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/sdk/vmux_ecs/src/lib.rs||struct:BootStep",
        "crates/sdk/vmux_ecs/src/lib.rs||trait:DemoAppExt",
        "crates/sdk/vmux_ecs/src/lib.rs||impl:DemoAppExt for App",
        "crates/sdk/vmux_ecs/src/lib.rs||struct:ReflectMarker",
        "crates/sdk/vmux_ecs/src/lib.rs||impl:FromType < T > for ReflectMarker",
        "crates/feature/demo/src/lib.rs||struct:CardProps",
        "crates/feature/demo/src/lib.rs||struct:Cursor",
        "website/src/app.rs||fn:static_routes",
        "website/src/docs.rs||struct:Doc",
        "website/src/docs.rs||impl:Doc",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 14 entry: {key}"
        );
    }
}

#[test]
fn wave15_plugin_globs_is_unique_hook_state_and_shadowing_guards_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn page() {} #[proc_macro_attribute] pub fn ui_state() {}",
    );
    inventory.source(
        "crates/sdk/vmux_page/src/lib.rs",
        "pub use vmux_macro::page;",
    );
    inventory.source(
        "crates/sdk/vmux_api/src/lib.rs",
        "pub use vmux_macro::ui_state;",
    );
    inventory.source(
        "crates/sdk/vmux_flex/src/lib.rs",
        "use bevy_app::{App, Plugin}; pub struct Node; pub mod prelude { pub use crate::Node; }",
    );
    inventory.source(
        "crates/sdk/vmux_ecs/src/lib.rs",
        "use bevy_app::App; pub mod ext_a { use bevy_app::App; pub trait DemoAppExt { fn add_a(&mut self) -> &mut Self; } impl DemoAppExt for App { fn add_a(&mut self) -> &mut Self { self } } } pub mod ext_b { use bevy_app::App; pub trait DemoAppExt { fn add_b(&mut self) -> &mut Self; } impl DemoAppExt for App { fn add_b(&mut self) -> &mut Self { self } } }",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy::prelude::*; use vmux_ecs::ext_a::DemoAppExt; use vmux_flex::prelude::*; #[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)] enum StageSchedule { Run } #[derive(Message)] struct Ping; struct ContractPlugin; impl Plugin for ContractPlugin { fn build(&self, app: &mut App) { app.add_message::<Ping>(); } fn is_unique(&self) -> bool { false } } struct MainGroup; impl PluginGroup for MainGroup { fn build(self) -> bevy_app::PluginGroupBuilder { bevy_app::PluginGroupBuilder::start::<Self>() } } #[derive(Component)] struct Flag(u32); fn tick(flags: Query<&Flag>) { let _ = flags; } struct GlobPlugin; impl Plugin for GlobPlugin { fn build(&self, app: &mut App) { assert!(app.is_plugin_added::<ContractPlugin>(), \"requires ContractPlugin\"); app.add_schedule(Schedule::new(StageSchedule::Run)).add_systems(Update, tick); } } struct ExtUserPlugin; impl Plugin for ExtUserPlugin { fn build(&self, app: &mut App) { app.add_a(); } }",
    );
    inventory.source(
        "crates/feature/demo_ui/src/lib.rs",
        "use std::cell::RefCell; use std::collections::HashMap; use std::rc::Rc; use dioxus::prelude::*; #[vmux_api::ui_state] struct DemoUi { n: u32 } struct HookCache { map: HashMap<String, u32> } struct ViewState { cache: Rc<RefCell<HookCache>> } impl ViewState { fn new() -> Self { Self { cache: Rc::new(RefCell::new(HookCache { map: HashMap::new() })) } } } mod sub { use dioxus::prelude::*; #[component] pub fn Leaf() -> Element { rsx! { div {} } } } pub use sub::Leaf; #[vmux_page::page(component = DemoView, states = [DemoUi])] struct DemoPage; #[component] fn DemoView() -> Element { let _ = ViewState::new(); rsx! { Leaf {} } } mod shadow_server { use other_framework::server; use dioxus::prelude::*; #[server] pub async fn fake_rpc() {} } mod shadow_props { use other_framework::Props; use dioxus::prelude::*; #[derive(Props)] pub struct FakeProps { title: String } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||enum:StageSchedule",
        "crates/feature/demo/src/lib.rs||struct:ContractPlugin",
        "crates/feature/demo/src/lib.rs||impl:Plugin for ContractPlugin",
        "crates/feature/demo/src/lib.rs||struct:MainGroup",
        "crates/feature/demo/src/lib.rs||impl:PluginGroup for MainGroup",
        "crates/feature/demo/src/lib.rs||struct:GlobPlugin",
        "crates/feature/demo/src/lib.rs||impl:Plugin for GlobPlugin",
        "crates/feature/demo_ui/src/lib.rs||struct:ViewState",
        "crates/feature/demo_ui/src/lib.rs||struct:HookCache",
        "crates/feature/demo_ui/src/lib.rs|sub|fn:Leaf",
        "crates/sdk/vmux_ecs/src/lib.rs|ext_a|trait:DemoAppExt",
        "crates/sdk/vmux_ecs/src/lib.rs|ext_a|impl:DemoAppExt for App",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 15 entry: {key}"
        );
    }
    assert!(inventory.automatic_enum_purpose(
        &inventory.entries["crates/feature/demo/src/lib.rs||enum:StageSchedule"],
        &policy,
    ));
    for key in [
        "crates/sdk/vmux_ecs/src/lib.rs|ext_b|trait:DemoAppExt",
        "crates/sdk/vmux_ecs/src/lib.rs|ext_b|impl:DemoAppExt for App",
        "crates/feature/demo_ui/src/lib.rs|shadow_server|fn:fake_rpc",
        "crates/feature/demo_ui/src/lib.rs|shadow_props|struct:FakeProps",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected shadowed/unused Wave 15 entry: {key}"
        );
    }
}

#[test]
fn wave16_async_lock_copy_impl_reflect_values_app_ext_helpers_and_component_jobs_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_ecs/src/jobs.rs",
        "use std::marker::PhantomData; use bevy_app::{App, Plugin}; pub trait Job { type Output; fn run(self) -> Self::Output; } pub struct JobPlugin<J: Job>(PhantomData<fn() -> J>); impl<J: Job> Default for JobPlugin<J> { fn default() -> Self { Self(PhantomData) } } impl<J: Job> Plugin for JobPlugin<J> { fn build(&self, app: &mut App) { let _ = app; } }",
    );
    inventory.source(
        "crates/sdk/vmux_ecs/src/lib.rs",
        "use bevy_app::{App, Update}; use bevy_ecs::prelude::*; pub trait RouteAppExt { fn add_route<T: Message>(&mut self) -> &mut Self; } fn route_one<T: Message>(mut reader: MessageReader<T>) { let _ = reader.read().count(); } #[derive(Resource, Default)] struct RouteRegistry; impl RouteAppExt for App { fn add_route<T: Message>(&mut self) -> &mut Self { self.init_resource::<RouteRegistry>().add_systems(Update, route_one::<T>) } }",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use std::rc::Rc; use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use bevy_reflect::Reflect; use vmux_ecs::RouteAppExt; use vmux_ecs::jobs::{Job, JobPlugin}; struct SemGuard { sem: async_lock::Semaphore } impl SemGuard { fn acquire(&self) -> usize { let _ = &self.sem; 1 } } #[derive(Clone, Reflect)] struct StoredStep { label: String } #[derive(Component)] struct Holder { step: StoredStep } #[derive(Component, Clone)] struct CompJob { n: u32 } impl Job for CompJob { type Output = u32; fn run(self) -> u32 { self.n } } struct ManualCopy<T>(std::marker::PhantomData<T>); impl<T> Clone for ManualCopy<T> { fn clone(&self) -> Self { *self } } impl<T> Copy for ManualCopy<T> {} struct SpanPart { start: usize } struct BorrowedText<'a> { raw: &'a str, parts: Vec<SpanPart> } type DynCb = Rc<dyn Fn()>; trait Port { fn on_event(&self, cb: DynCb); } struct IoBridge { rx: std::sync::mpsc::Receiver<u32> } impl Port for IoBridge { fn on_event(&self, cb: DynCb) { let _ = (&self.rx, cb); } } #[derive(Message)] struct Ping; fn tick(holders: Query<&Holder>, jobs: Query<&CompJob>) { let _ = (holders, jobs, std::mem::size_of::<SemGuard>(), std::mem::size_of::<ManualCopy<u32>>(), std::mem::size_of::<BorrowedText<'_>>(), std::mem::size_of::<IoBridge>()); } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_route::<Ping>().add_plugins(JobPlugin::<CompJob>::default()).add_systems(Update, tick); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/sdk/vmux_ecs/src/lib.rs||fn:route_one",
        "crates/sdk/vmux_ecs/src/lib.rs||struct:RouteRegistry",
        "crates/feature/demo/src/lib.rs||struct:SemGuard",
        "crates/feature/demo/src/lib.rs||struct:StoredStep",
        "crates/feature/demo/src/lib.rs||struct:CompJob",
        "crates/feature/demo/src/lib.rs||impl:Job for CompJob",
        "crates/feature/demo/src/lib.rs||struct:ManualCopy",
        "crates/feature/demo/src/lib.rs||impl:Copy for ManualCopy < T >",
        "crates/feature/demo/src/lib.rs||struct:BorrowedText",
        "crates/feature/demo/src/lib.rs||struct:SpanPart",
        "crates/feature/demo/src/lib.rs||alias:DynCb",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 16 entry: {key}"
        );
    }
}

#[test]
fn tuple_job_plugin_proves_every_listed_job_adapter() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_job/src/lib.rs",
        "use std::marker::PhantomData; use bevy_app::{App, Plugin}; pub trait Job { type Output; fn run(self) -> Self::Output; } pub trait JobList: 'static { fn register(app: &mut App); } pub struct JobPlugin<J: JobList>(PhantomData<fn() -> J>); impl<J: JobList> Default for JobPlugin<J> { fn default() -> Self { Self(PhantomData) } } impl<J: JobList> Plugin for JobPlugin<J> { fn build(&self, app: &mut App) { let _ = app; } }",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin}; use vmux_job::{Job, JobPlugin}; struct FirstJob; impl Job for FirstJob { type Output = u32; fn run(self) -> u32 { 1 } } struct SecondJob; impl Job for SecondJob { type Output = u32; fn run(self) -> u32 { 2 } } struct UnregisteredJob; impl Job for UnregisteredJob { type Output = u32; fn run(self) -> u32 { 3 } } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_plugins(JobPlugin::<(FirstJob, SecondJob)>::default()); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||struct:FirstJob",
        "crates/feature/demo/src/lib.rs||impl:Job for FirstJob",
        "crates/feature/demo/src/lib.rs||struct:SecondJob",
        "crates/feature/demo/src/lib.rs||impl:Job for SecondJob",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved tuple job entry: {key}"
        );
    }
    assert!(
        !inventory.canonical(
            &inventory.entries["crates/feature/demo/src/lib.rs||struct:UnregisteredJob"],
            &policy,
            &mut BTreeSet::new(),
        ),
        "unregistered job must remain rejected"
    );
}

#[test]
fn vmux_ecs_attribute_macros_prove_canonical_declarations_and_reject_shadowed_macros() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/sdk/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn system_set() {} #[proc_macro_attribute] pub fn phantom_default() {} #[proc_macro_attribute] pub fn plugin() {} #[proc_macro_attribute] pub fn component() {}",
    );
    inventory.source(
        "crates/sdk/vmux_ecs/src/lib.rs",
        "pub use vmux_macro::{component, phantom_default, plugin, system_set};",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        r#"
        use std::any::TypeId;
        use std::marker::PhantomData;
        use bevy_app::{App, Plugin, Update};
        use bevy_ecs::prelude::*;

        #[vmux_ecs::system_set]
        pub enum DemoSet { Run }

        #[vmux_ecs::system_set(typed)]
        pub struct TypedSet(TypeId);

        #[vmux_ecs::component(reflect = "demo", default, copy)]
        pub struct Flag;

        #[derive(Message)]
        pub struct DemoEvent;

        #[derive(Resource, Default)]
        pub struct DemoClock;

        #[vmux_ecs::phantom_default]
        pub struct GenericChildPlugin<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

        impl<T: Send + Sync + 'static> Plugin for GenericChildPlugin<T> {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, run_generic::<T>.in_set(TypedSet::of::<T>()));
            }
        }

        fn run_generic<T: Send + Sync + 'static>() {}

        #[vmux_ecs::plugin(types(Flag))]
        pub struct PureTypesPlugin;

        #[vmux_ecs::plugin(
            requires(PureTypesPlugin, GenericChildPlugin<Flag>),
            messages(DemoEvent),
            resources(DemoClock),
            configure,
        )]
        pub struct DemoPlugin;

        impl DemoPlugin {
            fn configure(&self, app: &mut App) {
                app.add_systems(Update, (run_demo, ApplyDeferred).chain().in_set(DemoSet::Run));
            }
        }

        fn run_demo(_flags: Query<&Flag>) {}

        mod fake {
            pub fn component() {}
            pub fn plugin() {}
        }

        #[fake::component]
        pub struct FakeComp;

        #[derive(Component)]
        pub struct SneakComp;

        pub struct Dead;

        impl Dead {
            fn configure(&self, app: &mut App) {
                app.add_systems(Update, sneak);
            }
        }

        fn sneak(_s: Query<&SneakComp>) {}

        #[fake::plugin(configure)]
        pub struct FakePlugin;

        impl FakePlugin {
            fn configure(&self, app: &mut App) {
                app.add_systems(Update, fake_sys);
            }
        }

        fn fake_sys(_s: Query<&SneakComp>) {}
        "#,
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||enum:DemoSet",
        "crates/feature/demo/src/lib.rs||struct:TypedSet",
        "crates/feature/demo/src/lib.rs||struct:Flag",
        "crates/feature/demo/src/lib.rs||struct:DemoEvent",
        "crates/feature/demo/src/lib.rs||struct:DemoClock",
        "crates/feature/demo/src/lib.rs||struct:GenericChildPlugin",
        "crates/feature/demo/src/lib.rs||struct:PureTypesPlugin",
        "crates/feature/demo/src/lib.rs||struct:DemoPlugin",
        "crates/feature/demo/src/lib.rs||impl:DemoPlugin",
        "crates/feature/demo/src/lib.rs||fn:run_demo",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected canonical declaration: {key}"
        );
    }
    for rejected in [
        "crates/feature/demo/src/lib.rs||struct:FakeComp",
        "crates/feature/demo/src/lib.rs||struct:Dead",
        "crates/feature/demo/src/lib.rs||impl:Dead",
        "crates/feature/demo/src/lib.rs||fn:sneak",
        "crates/feature/demo/src/lib.rs||struct:SneakComp",
        "crates/feature/demo/src/lib.rs||struct:FakePlugin",
        "crates/feature/demo/src/lib.rs||impl:FakePlugin",
        "crates/feature/demo/src/lib.rs||fn:fake_sys",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[rejected], &policy, &mut BTreeSet::new()),
            "unannotated or shadowed macro declaration must remain rejected: {rejected}"
        );
    }
}

#[test]
fn bevy_state_types_and_transition_schedules_are_recognized_as_canonical() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        r#"
        use bevy::prelude::*;
        use bevy::state::app::StatesPlugin;

        #[derive(States, Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum AppPhase {
            #[default]
            Boot,
            Ready,
        }

        #[derive(SubStates, Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[source(AppPhase = AppPhase::Ready)]
        pub enum OverlayMode {
            #[default]
            Hidden,
            Open,
        }

        #[derive(States, Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
        enum UnusedState {
            #[default]
            Idle,
        }

        #[derive(Component)]
        struct OverlayPanel;

        pub struct DemoStatePlugin;

        impl Plugin for DemoStatePlugin {
            fn build(&self, app: &mut App) {
                app.init_state::<AppPhase>()
                    .add_sub_state::<OverlayMode>()
                    .add_systems(OnEnter(AppPhase::Ready), enter_ready)
                    .add_systems(OnExit(OverlayMode::Open), exit_overlay)
                    .add_systems(Update, tick_ready.run_if(in_state(AppPhase::Ready)));
            }

            fn finish(&self, app: &mut App) {
                assert!(
                    app.is_plugin_added::<StatesPlugin>(),
                    "DemoStatePlugin requires StatesPlugin"
                );
            }
        }

        fn enter_ready(mut commands: Commands) {
            commands.spawn((OverlayPanel, DespawnOnExit(AppPhase::Ready)));
        }

        fn exit_overlay() {}

        fn tick_ready(
            phase: Res<State<AppPhase>>,
            mut next: ResMut<NextState<OverlayMode>>,
        ) {
            if *phase.get() == AppPhase::Ready {
                next.set(OverlayMode::Open);
            }
        }
        "#,
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||enum:AppPhase",
        "crates/feature/demo/src/lib.rs||enum:OverlayMode",
        "crates/feature/demo/src/lib.rs||struct:OverlayPanel",
        "crates/feature/demo/src/lib.rs||struct:DemoStatePlugin",
        "crates/feature/demo/src/lib.rs||fn:enter_ready",
        "crates/feature/demo/src/lib.rs||fn:exit_overlay",
        "crates/feature/demo/src/lib.rs||fn:tick_ready",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected canonical bevy_state declaration: {key}"
        );
        if key.contains("|enum:") {
            assert!(
                inventory.automatic_enum_purpose(&inventory.entries[key], &policy),
                "expected automatic enum purpose for {key}"
            );
        }
    }
    assert!(
        !inventory.canonical(
            &inventory.entries["crates/feature/demo/src/lib.rs||enum:UnusedState"],
            &policy,
            &mut BTreeSet::new()
        ),
        "unused States enum must remain rejected"
    );
}
