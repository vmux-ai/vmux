#[vmux_api::contract(Copy, Default, Eq)]
pub enum RuntimeKind {
    #[default]
    Desktop,
    Service,
    Mobile,
    Cli,
    Mcp,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum ConnectionStatus {
    #[default]
    Connected,
    Disconnected,
    OfflineSnapshot,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum AdapterRole {
    #[default]
    Core,
    Feature,
    Adapter,
    Platform,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum InspectorView {
    #[default]
    Plugins,
    Ecs,
    Timeline,
    Snapshots,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum EcsSection {
    #[default]
    Entities,
    Resources,
    Schedules,
    Observers,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum AgentPromptKind {
    #[default]
    Explain,
    Diagnose,
    ModifyPlugin,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum InspectorEffectKind {
    #[default]
    None,
    Copied,
    OpenedSource,
    StartedAgent,
    CapturedSnapshot,
    MutatedComponent,
    RolledBackMutation,
    Error,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum MutationActor {
    #[default]
    Human,
    Agent,
}

#[vmux_api::contract(Default, Eq)]
pub struct MutationRecord {
    pub mutation_id: String,
    pub runtime_id: String,
    pub entity: u64,
    pub component_name: String,
    pub short_name: String,
    pub before_json: String,
    pub after_json: String,
    pub actor: MutationActor,
    pub snapshot_id: String,
    pub rolled_back: bool,
    pub applied_at_ms: i64,
}

#[vmux_api::contract(Default, Eq)]
pub struct InspectorEffect {
    pub revision: u64,
    pub kind: InspectorEffectKind,
    pub message: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct RuntimeTargetRow {
    pub id: String,
    pub kind: RuntimeKind,
    pub label: String,
    pub target_profile: String,
    pub sdk_revision: String,
    pub pid: u32,
    pub status: ConnectionStatus,
    pub read_only: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct CompositionProfileView {
    pub target: String,
    pub capabilities: Vec<String>,
    pub permissions: Vec<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct PluginDescriptorRow {
    pub id: String,
    pub name: String,
    pub type_name: String,
    pub crate_name: String,
    pub feature_flag: String,
    pub enabled: bool,
    pub adapter_role: AdapterRole,
    pub dependencies: Vec<String>,
    pub provides: Vec<String>,
    pub capabilities: Vec<String>,
    pub permissions: Vec<String>,
    pub targets: Vec<String>,
    pub pages: Vec<String>,
    pub commands: Vec<String>,
    pub tools: Vec<String>,
    pub source_file: String,
    pub source_line: u32,
}

#[vmux_api::contract(Default, Eq)]
pub struct PluginGraphSnapshot {
    pub runtime_id: String,
    pub profile: CompositionProfileView,
    pub plugins: Vec<PluginDescriptorRow>,
    pub installed_count: u32,
    pub declared_count: u32,
}

#[vmux_api::contract(Default, Eq)]
pub struct ComponentCountRow {
    pub id: u64,
    pub name: String,
    pub short_name: String,
    pub entity_count: u64,
    pub storage: String,
    pub reflected: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct EntitySummaryRow {
    pub entity: u64,
    pub name: String,
    pub component_count: u32,
    pub components: Vec<String>,
    pub parent: Option<u64>,
    pub child_count: u32,
}

#[vmux_api::contract(Default, Eq)]
pub struct ResourceSummaryRow {
    pub id: u64,
    pub name: String,
    pub short_name: String,
    pub reflected: bool,
    pub redacted: bool,
    pub size_bytes: u64,
}

#[vmux_api::contract(Default, Eq)]
pub struct ScheduleSummaryRow {
    pub label: String,
    pub system_count: u32,
    pub systems: Vec<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ObserverSummaryRow {
    pub entity: u64,
    pub name: String,
    pub watch_target: Option<u64>,
}

#[vmux_api::contract(Default, Eq)]
pub struct WorldSummary {
    pub entity_count: u64,
    pub archetype_count: u64,
    pub component_type_count: u64,
    pub resource_count: u64,
    pub schedule_count: u32,
    pub observer_count: u32,
    pub change_tick: u32,
    pub top_components: Vec<ComponentCountRow>,
}

#[vmux_api::contract(Default, Eq)]
pub struct WorldPage {
    pub summary: WorldSummary,
    pub entities: Vec<EntitySummaryRow>,
    pub total_matching: u64,
    pub offset: u32,
    pub limit: u32,
    pub resources: Vec<ResourceSummaryRow>,
    pub schedules: Vec<ScheduleSummaryRow>,
    pub observers: Vec<ObserverSummaryRow>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ComponentValueRow {
    pub id: u64,
    pub name: String,
    pub short_name: String,
    pub storage: String,
    pub size_bytes: u64,
    pub reflected: bool,
    pub redacted: bool,
    pub added_tick: u32,
    pub changed_tick: u32,
    pub value_json: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct RelationshipLink {
    pub relation: String,
    pub target: u64,
    pub target_name: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct EntityDetail {
    pub entity: u64,
    pub name: String,
    pub components: Vec<ComponentValueRow>,
    pub relationships: Vec<RelationshipLink>,
    pub source_file: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ResourceDetail {
    pub id: u64,
    pub name: String,
    pub short_name: String,
    pub reflected: bool,
    pub redacted: bool,
    pub size_bytes: u64,
    pub value_json: String,
    pub source_file: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct SnapshotSummary {
    pub id: String,
    pub label: String,
    pub created_at_ms: i64,
    pub entity_count: u64,
    pub resource_count: u64,
    pub byte_size: u64,
    pub pinned: bool,
    pub trace_sequence: u64,
}

#[vmux_api::contract(Default, Eq)]
pub struct ComponentDiffRow {
    pub name: String,
    pub before_json: Option<String>,
    pub after_json: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct EntityDiffRow {
    pub key: String,
    pub entity: u64,
    pub name: String,
    pub components: Vec<ComponentDiffRow>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ResourceDiffRow {
    pub name: String,
    pub before_json: Option<String>,
    pub after_json: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct SnapshotDiff {
    pub before_id: String,
    pub after_id: String,
    pub before_trace_seq: u64,
    pub after_trace_seq: u64,
    pub added_entities: Vec<EntitySummaryRow>,
    pub removed_entities: Vec<EntitySummaryRow>,
    pub modified_entities: Vec<EntityDiffRow>,
    pub modified_resources: Vec<ResourceDiffRow>,
    pub truncated: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct WorldInspectQuery {
    pub search: String,
    pub component_filter: Option<String>,
    pub plugin_owner: Option<String>,
    pub offset: u32,
    pub limit: u32,
}

impl From<&WorldInspectQuery> for usize {
    fn from(query: &WorldInspectQuery) -> Self {
        let requested = if query.limit == 0 { 100 } else { query.limit };
        requested.clamp(1, 250) as Self
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct SnapshotComponentEntry {
    pub name: String,
    pub value_json: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct SnapshotEntityEntry {
    pub key: String,
    pub entity: u64,
    pub name: String,
    pub components: Vec<SnapshotComponentEntry>,
    pub summary: EntitySummaryRow,
}

#[vmux_api::contract(Default, Eq)]
pub struct SnapshotResourceEntry {
    pub name: String,
    pub value_json: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct SnapshotData {
    pub id: String,
    pub trace_sequence: u64,
    pub entities: Vec<SnapshotEntityEntry>,
    pub resources: Vec<SnapshotResourceEntry>,
    pub byte_size: u64,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum TraceBoundary {
    #[default]
    EcsMessage,
    UiToHost,
    HostToUi,
    ProcessJob,
    ServiceIpc,
    InspectorMutation,
}

#[vmux_api::contract(Default, Eq)]
pub struct TraceEntry {
    pub sequence: u64,
    pub timestamp_ms: i64,
    pub boundary: TraceBoundary,
    pub type_name: String,
    pub short_name: String,
    pub summary: String,
    pub entity: Option<u64>,
    pub correlation_id: Option<u64>,
    pub producer: String,
    pub consumer: String,
    pub byte_size: u64,
    pub redacted: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct TraceQuery {
    pub boundary: Option<TraceBoundary>,
    pub search: String,
    pub entity: Option<u64>,
    pub from_seq: Option<u64>,
    pub to_seq: Option<u64>,
    pub limit: u32,
}

impl From<&TraceQuery> for usize {
    fn from(query: &TraceQuery) -> Self {
        let requested = if query.limit == 0 { 200 } else { query.limit };
        requested.clamp(1, 500) as Self
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct TracePage {
    pub recording: bool,
    pub total_recorded: u64,
    pub dropped_count: u64,
    pub ring_bytes: u64,
    pub entries: Vec<TraceEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PostMortemSnapshot {
    pub runtime: RuntimeTargetRow,
    pub graph: PluginGraphSnapshot,
    pub snapshot: SnapshotData,
    pub trace: TracePage,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InspectRemoteRequest {
    Runtimes,
    Graph,
    World(WorldInspectQuery),
    Entity(u64),
    Resource(String),
    Trace(TraceQuery),
    TraceControl {
        recording: Option<bool>,
        clear: bool,
    },
    SnapshotCapture(Option<String>),
    SnapshotsList,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InspectRemoteResponse {
    Runtimes(Vec<RuntimeTargetRow>),
    Graph(PluginGraphSnapshot),
    World(WorldPage),
    Entity(Option<EntityDetail>),
    Resource(Option<ResourceDetail>),
    Trace(TracePage),
    TraceControl { recording: bool },
    SnapshotCaptured(SnapshotSummary),
    SnapshotsList(Vec<SnapshotSummary>),
}
