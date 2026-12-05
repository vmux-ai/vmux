#![deny(warnings)]

use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use syn::{Item, Type};

#[path = "policy/body_shape.rs"]
mod body_shape;
#[path = "policy/boundary.rs"]
mod boundary;
#[path = "../src/compiler_inputs.rs"]
mod compiler_inputs;
#[path = "policy/declarations.rs"]
mod declarations;
#[path = "policy/ecs_access.rs"]
mod ecs_access;
#[path = "policy/fixture_support.rs"]
mod fixture_support;
#[path = "policy/inventory_adapters.rs"]
mod inventory_adapters;
#[path = "policy/inventory_bindings.rs"]
mod inventory_bindings;
#[path = "policy/inventory_bootstrap.rs"]
mod inventory_bootstrap;
#[path = "policy/inventory_bundles_queries.rs"]
mod inventory_bundles_queries;
#[path = "policy/inventory_contracts.rs"]
mod inventory_contracts;
#[path = "policy/inventory_core.rs"]
mod inventory_core;
#[path = "policy/inventory_events.rs"]
mod inventory_events;
#[path = "policy/inventory_guards_ffi.rs"]
mod inventory_guards_ffi;
#[path = "policy/inventory_handles.rs"]
mod inventory_handles;
#[path = "policy/inventory_jobs_enums.rs"]
mod inventory_jobs_enums;
#[path = "policy/inventory_native_io.rs"]
mod inventory_native_io;
#[path = "policy/inventory_owned_fixtures.rs"]
mod inventory_owned_fixtures;
#[path = "policy/inventory_plugins.rs"]
mod inventory_plugins;
#[path = "policy/inventory_references.rs"]
mod inventory_references;
#[path = "policy/inventory_renderer_helpers.rs"]
mod inventory_renderer_helpers;
#[path = "policy/inventory_renderers.rs"]
mod inventory_renderers;
#[path = "policy/inventory_resolution.rs"]
mod inventory_resolution;
#[path = "policy/inventory_usage.rs"]
mod inventory_usage;
#[path = "policy/inventory_values_errors.rs"]
mod inventory_values_errors;
#[path = "policy/policy_loader.rs"]
mod policy_loader;
#[path = "policy/references.rs"]
mod references;
#[path = "policy/references_visit.rs"]
mod references_visit;
#[path = "policy/shape_policy.rs"]
mod shape_policy;
#[path = "policy/syntax_bindings.rs"]
mod syntax_bindings;
#[path = "policy/tests_automatic_waves.rs"]
mod tests_automatic_waves;
#[path = "policy/tests_boundaries_ownership.rs"]
mod tests_boundaries_ownership;
#[path = "policy/tests_compiler_inputs_boundaries.rs"]
mod tests_compiler_inputs_boundaries;
#[path = "policy/tests_composition_jobs.rs"]
mod tests_composition_jobs;
#[path = "policy/tests_events_bundles.rs"]
mod tests_events_bundles;
#[path = "policy/tests_events_queries.rs"]
mod tests_events_queries;
#[path = "policy/tests_fixtures_compiler_inputs.rs"]
mod tests_fixtures_compiler_inputs;
#[path = "policy/tests_fragments_bootstrap.rs"]
mod tests_fragments_bootstrap;
#[path = "policy/tests_jobs_manifests.rs"]
mod tests_jobs_manifests;
#[path = "policy/tests_pages_shape_debt.rs"]
mod tests_pages_shape_debt;
#[path = "policy/tests_query_data.rs"]
mod tests_query_data;
#[path = "policy/tests_shape_automatic.rs"]
mod tests_shape_automatic;
#[path = "policy/tests_waves_tail.rs"]
mod tests_waves_tail;
#[path = "policy/usage.rs"]
mod usage;

const FROZEN_REVISION: &str = "a59db6addc6195f4673b5aacd2d604a96b50272c";

const UPSTREAM_SETS: &[(&str, &str)] = &[
    ("bevy_cef", "cf3bf141760a42d3"),
    ("bevy_cef_core", "d551cf781692e304"),
    ("bevy_window", "cc0c3170ee3db084"),
    ("bevy_world_serialization", "c106988fe826b720"),
    ("cargo-packager", "7f182f909cfa41e1"),
    ("bevy_cef_debug_render_process", "315c42c431210bdc"),
];

struct CompilerInputFixture(tempfile::TempDir);

struct Workspace(PathBuf);

struct Repository(tempfile::TempDir);

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Policy {
    revision: String,
    legacy: Vec<Legacy>,
    boundaries: Vec<Boundary>,
    values: Vec<ValueOwner>,
    upstream: Vec<Upstream>,
    #[serde(default)]
    shape: ShapePolicy,
}

const FROZEN_SHAPE_REVISION: &str = "963f3f40e33c78f61bc55ead5e9a6a9f01b65081";

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct ShapePolicy {
    revision: String,
    debt: Vec<ShapeDebt>,
    enums: Vec<EnumPurpose>,
    bodies: Vec<BodyException>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ShapeDebt {
    key: String,
    fingerprint: String,
    issue: String,
    finding: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct EnumPurpose {
    key: String,
    fingerprint: String,
    role: EnumRole,
    owner: String,
    reason: String,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
enum EnumRole {
    Phase,
    Scalar,
    Projection,
    UiEncoder,
    Boundary,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BodyException {
    key: String,
    fingerprint: String,
    boundary: String,
    reason: String,
}

#[derive(Clone)]
struct EnumShape {
    variants: usize,
    payloads: usize,
    signal: bool,
    component: bool,
    fixed_format: bool,
}

#[derive(Clone)]
struct BodyShape {
    key: String,
    name: String,
    fingerprint: String,
    lines: usize,
    production: bool,
    composition: bool,
    is_unique_bool: bool,
    has_message_registration: bool,
    bootstrap_defaults: Option<BTreeSet<String>>,
    bootstrap_factories: Option<BTreeSet<String>>,
    bootstrap_app: Option<String>,
    identity_constructor: Option<(String, usize)>,
    returns_self: bool,
    default_markers: Option<Vec<String>>,
}

#[derive(Default)]
struct Footprint {
    defaults: BTreeSet<String>,
    factories: BTreeSet<String>,
    unsupported: bool,
    lines: BTreeSet<usize>,
    test_spans: Vec<((usize, usize), (usize, usize))>,
    closure: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Legacy {
    key: String,
    fingerprint: String,
    issue: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Upstream {
    package: String,
    version: String,
    archive_sha256: String,
    entries: BTreeMap<String, String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Boundary {
    key: String,
    #[serde(default)]
    owner: Option<String>,
    fingerprint: String,
    interface: String,
    input: String,
    output: String,
    lifetime: String,
    bounds: String,
    teardown: String,
    architecture: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ValueOwner {
    key: String,
    owner: String,
    lifetime: String,
}

#[derive(Clone, Copy)]
enum Kind {
    Struct,
    Enum,
    Alias,
    Trait,
    Impl,
    Function,
    Static,
    Const,
    Macro,
    Script,
}

#[derive(Clone)]
struct Declaration {
    registrations: BTreeSet<Registration>,
    generic_traits: BTreeMap<String, BTreeSet<String>>,
    syntax: Option<Item>,
    bundle_options: Option<bool>,
    bundle_derive: Option<String>,
    key: String,
    path: String,
    namespace: String,
    name: String,
    kind: Kind,
    fingerprint: String,
    enum_shape: Option<EnumShape>,
    bodies: Vec<BodyShape>,
    ecs: bool,
    syntax_ecs: bool,
    parameter: bool,
    plugin: bool,
    plugin_path: Option<String>,
    parameter_path: Option<String>,
    plugin_children: BTreeSet<String>,
    plugin_arguments: BTreeSet<(String, Vec<String>)>,
    system_arguments: BTreeSet<(String, String, Vec<String>)>,
    registered_systems: BTreeSet<(String, String)>,
    field_types: Vec<Type>,
    associated_types: BTreeMap<String, Type>,
    implemented_type: Option<Type>,
    implemented_trait: Option<String>,
    relation_target: Option<String>,
    relation_source: Option<String>,
    component_hooks: BTreeSet<String>,
    declared_hooks: BTreeSet<String>,
    component_path: Option<String>,
    derive_paths: BTreeSet<String>,
    required_components: BTreeSet<String>,
    contract: bool,
    contract_paths: BTreeSet<String>,
    component_attributes: BTreeSet<String>,
    projection: bool,
    test: bool,
    production: bool,
    private: bool,
    has_fields: bool,
    unit_mutex: bool,
    owner: Option<String>,
    reference_paths: BTreeSet<String>,
    included_sources: BTreeSet<String>,
    page_inputs: BTreeSet<(String, String)>,
    page_components: BTreeSet<(String, String)>,
    page_input_errors: BTreeSet<String>,
    story_components: BTreeSet<String>,
    launch_components: BTreeSet<String>,
    routable_components: BTreeSet<String>,
    inventory_inputs: BTreeSet<(String, String)>,
    native_class: Option<(String, Type)>,
    dom_mounts: BTreeSet<(String, String)>,
    rendered: BTreeSet<String>,
    renderer: bool,
    fields: BTreeSet<String>,
    field_paths: BTreeSet<String>,
    generic_bindings: BTreeSet<String>,
    generic_parameters: Vec<String>,
    plugin_parameters: Vec<String>,
    component_bindings: BTreeMap<String, String>,
    local: bool,
    dynamic: bool,
    opaque: bool,
    query_options: Option<bool>,
    query_derive: Option<String>,
    generated_query: Option<(String, bool, bool)>,
}

type Instantiation = (String, Vec<(String, String)>);

#[derive(Default)]
struct Instantiations {
    owners: BTreeMap<String, BTreeSet<Instantiation>>,
    children: BTreeMap<Instantiation, BTreeSet<Instantiation>>,
    systems: BTreeMap<Instantiation, BTreeMap<String, BTreeSet<String>>>,
}

#[derive(Default)]
struct Inventory {
    interface_fields: BTreeMap<String, Vec<(bool, Vec<Type>)>>,
    event_used_keys: BTreeSet<String>,
    fixture_event_used_keys: BTreeSet<String>,
    event_instantiations: Vec<(String, bool, BTreeMap<String, syn::GenericArgument>)>,
    bundle_used_keys: BTreeSet<String>,
    fixture_bundle_used_keys: BTreeSet<String>,
    sources: BTreeMap<String, String>,
    parsed: BTreeMap<String, (String, Rc<syn::File>)>,
    resolved_namespaces: BTreeMap<String, BTreeSet<String>>,
    entries: BTreeMap<String, Declaration>,
    usage: BTreeMap<String, Usage>,
    names: BTreeMap<String, Vec<String>>,
    symbols: BTreeMap<String, Vec<String>>,
    imports: BTreeMap<String, Imports>,
    module_namespaces: BTreeMap<String, BTreeSet<String>>,
    used_keys: BTreeSet<String>,
    fixture_used_keys: BTreeSet<String>,
    roots: BTreeSet<String>,
    functions: BTreeMap<String, Vec<String>>,
    registered_keys: BTreeSet<String>,
    fixture_registered_keys: BTreeSet<String>,
    instantiated_systems: BTreeMap<String, BTreeSet<String>>,
    generic_usage: Instantiations,
    lookup_ready: bool,
    local_bindings: RefCell<BTreeMap<(String, String), bool>>,
    lookup_depth: Cell<usize>,
    root_bindings: RefCell<BTreeMap<(String, String), Option<String>>>,
    root_namespaces: RefCell<BTreeMap<(String, String), Option<String>>>,
    root_modules: RefCell<BTreeMap<(String, String), Option<String>>>,
    exported_binding_cache: RefCell<BTreeMap<(String, String), bool>>,
    root_declarations: RefCell<BTreeMap<(String, String), DeclarationLookup>>,
    owner_reference_cache: RefCell<BTreeMap<(String, String), bool>>,
    boundary_reference_cache: RefCell<BTreeMap<(String, String), bool>>,
    framework_handle_cache: RefCell<BTreeMap<(String, String), Option<String>>>,
    function_reference_cache: RefCell<BTreeMap<(String, String), Option<String>>>,
    states_by_function: RefCell<Option<BTreeMap<String, Vec<[String; 3]>>>>,
    constructors_by_owner: RefCell<Option<BTreeMap<String, BTreeSet<String>>>>,
    shadowed_roots: RefCell<Option<BTreeSet<String>>>,
    automatic_boundary_keys: RefCell<Option<Vec<String>>>,
    renderer_graph: RefCell<Option<(BTreeSet<String>, BTreeSet<String>)>>,
    job_adapters: RefCell<Option<BTreeSet<String>>>,
    compiler_helpers: RefCell<Option<BTreeSet<String>>>,
    ecs_commands: RefCell<Option<BTreeSet<String>>>,
    serde_dtos: RefCell<Option<BTreeSet<String>>>,
    error_types: RefCell<Option<BTreeSet<String>>>,
    stateless_adapters: RefCell<Option<BTreeSet<String>>>,
    value_handles: RefCell<Option<BTreeSet<String>>>,
    drop_guards: RefCell<Option<BTreeSet<String>>>,
    cef_ffi: RefCell<Option<BTreeSet<String>>>,
    parser_visitors: RefCell<Option<BTreeSet<String>>>,
    static_traits: RefCell<Option<BTreeSet<String>>>,
    native_io_adapters: RefCell<Option<BTreeSet<String>>>,
    adapter_helpers: RefCell<Option<BTreeSet<String>>>,
    ui_transport_projections: RefCell<Option<BTreeSet<String>>>,
    enum_owner_candidates: RefCell<Option<BTreeMap<String, Vec<String>>>>,
    owned_values: RefCell<Option<BTreeSet<String>>>,
    test_fixtures: RefCell<Option<BTreeSet<String>>>,
    implementation_index: RefCell<Option<BTreeMap<String, Vec<String>>>>,
    generated_ready: bool,
    generated_collisions: BTreeSet<String>,
    query_used_keys: BTreeSet<String>,
    fixture_query_used_keys: BTreeSet<String>,
}

struct DeclarationLookup {
    declaration: Option<String>,
    visited: BTreeSet<String>,
}

struct Declarations<'a> {
    path: &'a str,
    scope: Vec<String>,
    inventory: &'a mut Inventory,
    production: bool,
}

struct Namespace(String);

struct JobOutputs<'a> {
    inventory: &'a Inventory,
    namespace: &'a str,
    jobs: BTreeSet<(String, String)>,
    visited: BTreeSet<String>,
    inside: bool,
    direct: bool,
}

struct Bindings<'a> {
    inventory: &'a Inventory,
    namespace: &'a str,
    values: &'a BTreeMap<String, syn::GenericArgument>,
}

#[derive(Default)]
struct Imports {
    aliases: BTreeMap<String, String>,
    pub_aliases: BTreeMap<String, String>,
    ambiguous: BTreeSet<String>,
    globs: BTreeSet<String>,
    pub_globs: BTreeSet<String>,
    modules: BTreeSet<String>,
    module_sources: BTreeMap<String, Vec<String>>,
    opaque_modules: BTreeSet<String>,
}

#[derive(Default)]
struct References<'a> {
    registrations: BTreeSet<Registration>,
    scoped_registration: bool,
    registration_production: bool,
    registration_observer: bool,
    query_owners: BTreeSet<String>,
    invalid_query: bool,
    parameter_inventory: Option<&'a Inventory>,
    parameter_namespace: &'a str,
    parameter_inside: bool,
    parameter_read: bool,
    parameter_unbound: BTreeSet<String>,
    indexed: BTreeSet<String>,
    retained: BTreeSet<String>,
    outputs: BTreeSet<String>,
    visiting: BTreeSet<String>,
    inside: bool,
    payload: bool,
    valid: bool,
    include_tests: bool,
    plugins: BTreeSet<String>,
    plugin_arguments: BTreeSet<(String, Vec<String>)>,
    system_arguments: BTreeSet<(String, String, Vec<String>)>,
    registered_systems: BTreeSet<(String, String)>,
    inside_build: bool,
    build_app: Option<(String, String)>,
    names: BTreeSet<String>,
    local: bool,
    dynamic: bool,
    opaque: bool,
    paths: BTreeSet<String>,
    rendered: BTreeSet<String>,
    included_sources: BTreeSet<String>,
    page_inputs: BTreeSet<(String, String)>,
    page_components: BTreeSet<(String, String)>,
    page_input_errors: BTreeSet<String>,
    story_components: BTreeSet<String>,
    launch_components: BTreeSet<String>,
    routable_components: BTreeSet<String>,
    inventory_inputs: BTreeSet<(String, String)>,
    dom_mounts: BTreeSet<(String, String)>,
}

#[derive(Clone, PartialEq, Eq)]
enum PluginConfigure {
    Method,
    Function(String),
}

#[derive(Default)]
struct Usage {
    types: BTreeSet<String>,
    systems: BTreeSet<String>,
    active: bool,
    testing: bool,
    plugin: bool,
    owner: Option<String>,
    owners: BTreeMap<(String, String), BTreeSet<String>>,
    registration: bool,
    configure_owner: Option<(String, String)>,
    configure_systems: BTreeMap<(String, String), BTreeSet<String>>,
    configure_references: BTreeMap<(String, String), BTreeSet<(String, String)>>,
    plugin_attr_references: BTreeMap<(String, String), BTreeSet<(String, String)>>,
    states: BTreeSet<(String, String, String, String)>,
    function: Option<String>,
    namespace: String,
    references: BTreeSet<(String, String)>,
}

struct EcsAccess<'a> {
    inventory: &'a Inventory,
    entry: &'a Declaration,
    production: bool,
    variables: BTreeMap<String, Type>,
    bundles: Vec<(Type, bool, bool)>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Registration {
    app: String,
    callback: String,
    arguments: Vec<String>,
    production: bool,
    observer: bool,
}

struct Configuration<'a>(&'a syn::Expr);
