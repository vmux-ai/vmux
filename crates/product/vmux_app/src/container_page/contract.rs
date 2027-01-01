use vmux_container::{
    Entry, HttpHistoryRow, HttpRequestTab, HttpResponseTab, HttpSnapshot, LogFilter, Port,
    Snapshot, SqlHistoryRow, SqlSnapshot, SqlTableSchema,
};

#[vmux_api::ui_state(Default)]
pub struct ContainerUiState {
    pub supported: bool,
    pub running: bool,
    pub ready: bool,
    pub busy: bool,
    pub phase: String,
    pub data_directory: String,
    pub shared_directory: String,
    pub cpus: u8,
    pub memory_mib: u32,
    pub socket: String,
    pub error: String,
    pub logs: String,
    pub inventory_ready: bool,
    pub inventory_error: String,
    pub engine_revision: u64,
    pub inventory_revision: u64,
    pub containers: Vec<ContainerEntry>,
    pub log_id: String,
    pub container_logs: String,
    pub container_log_error: String,
    pub container_logs_ready: bool,
    pub configuration_revision: u64,
    pub starting: bool,
    pub stopping: bool,
    pub control_revision: u64,
    pub control_error: String,
}

#[vmux_api::ui_event]
pub struct ContainerStartRequest;

#[vmux_api::ui_event]
pub struct ContainerSettingsRequest {
    pub shared_directory: String,
    pub cpus: u8,
    pub memory_mib: u32,
}

#[vmux_api::ui_event]
pub struct ContainerStopRequest;

#[vmux_api::ui_event]
pub struct ContainerLogsRequest;

#[vmux_api::ui_event]
pub struct ContainerInspectRequest {
    pub id: String,
    pub logs: bool,
}

#[vmux_api::ui_event_variants(Eq, shared(ids: Vec<String>))]
#[derive(Copy)]
pub enum ContainerChangeOperation {
    Start,
    Stop,
    Restart,
    Remove,
}

#[vmux_api::contract(Default, Eq)]
pub struct ContainerEntry {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub project: String,
    pub service: String,
    pub ports: Vec<ContainerPort>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ContainerPort {
    pub host: u16,
    pub guest: u16,
    pub protocol: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct HttpExplorerUiState {
    pub initialized: bool,
    pub method: String,
    pub url: String,
    pub headers_text: String,
    pub request_body: String,
    pub request_tab: HttpRequestTab,
    pub response_tab: HttpResponseTab,
    pub loading: bool,
    pub status_code: Option<u16>,
    pub response_headers: String,
    pub response_body: String,
    pub response_bytes: u64,
    pub elapsed_ms: u64,
    pub error: String,
    pub history: Vec<HttpHistoryRow>,
}

#[vmux_api::ui_event(Copy, Default, Eq)]
pub struct HttpExplorerTabRequest {
    pub request_tab: Option<HttpRequestTab>,
    pub response_tab: Option<HttpResponseTab>,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct HttpExplorerDraftRequest {
    pub method: String,
    pub url: String,
    pub headers_text: String,
    pub body: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct HttpExplorerSendRequest {
    pub method: String,
    pub url: String,
    pub headers_text: String,
    pub body: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct SqlExplorerUiState {
    pub initialized: bool,
    pub connection: String,
    pub query: String,
    pub loading: bool,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub row_count: u32,
    pub elapsed_ms: u64,
    pub error: String,
    pub history: Vec<SqlHistoryRow>,
    pub tables: Vec<SqlTableSchema>,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SqlExplorerDraftRequest {
    pub connection: String,
    pub query: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SqlExplorerRunRequest {
    pub connection: String,
    pub query: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct ContainerLogFilterUiState {
    pub pattern: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct ContainerLogFilterRequest {
    pub pattern: String,
}

impl From<&Port> for ContainerPort {
    fn from(port: &Port) -> Self {
        Self {
            host: port.host,
            guest: port.guest,
            protocol: port.protocol.clone(),
        }
    }
}

impl From<&ContainerPort> for Port {
    fn from(port: &ContainerPort) -> Self {
        Self {
            host: port.host,
            guest: port.guest,
            protocol: port.protocol.clone(),
        }
    }
}

impl From<&Entry> for ContainerEntry {
    fn from(entry: &Entry) -> Self {
        Self {
            id: entry.id.clone(),
            name: entry.name.clone(),
            image: entry.image.clone(),
            state: entry.state.clone(),
            status: entry.status.clone(),
            project: entry.project.clone(),
            service: entry.service.clone(),
            ports: entry.ports.iter().map(ContainerPort::from).collect(),
        }
    }
}

impl From<&ContainerEntry> for Entry {
    fn from(entry: &ContainerEntry) -> Self {
        Self {
            id: entry.id.clone(),
            name: entry.name.clone(),
            image: entry.image.clone(),
            state: entry.state.clone(),
            status: entry.status.clone(),
            project: entry.project.clone(),
            service: entry.service.clone(),
            ports: entry.ports.iter().map(Port::from).collect(),
        }
    }
}

impl From<&Snapshot> for ContainerUiState {
    fn from(snapshot: &Snapshot) -> Self {
        Self {
            supported: snapshot.supported,
            running: snapshot.running,
            ready: snapshot.ready,
            busy: snapshot.busy,
            phase: snapshot.phase.clone(),
            data_directory: snapshot.data_directory.clone(),
            shared_directory: snapshot.shared_directory.clone(),
            cpus: snapshot.cpus,
            memory_mib: snapshot.memory_mib,
            socket: snapshot.socket.clone(),
            error: snapshot.error.clone(),
            logs: snapshot.logs.clone(),
            inventory_ready: snapshot.inventory_ready,
            inventory_error: snapshot.inventory_error.clone(),
            engine_revision: snapshot.engine_revision,
            inventory_revision: snapshot.inventory_revision,
            containers: snapshot
                .containers
                .iter()
                .map(ContainerEntry::from)
                .collect(),
            log_id: snapshot.log_id.clone(),
            container_logs: snapshot.container_logs.clone(),
            container_log_error: snapshot.container_log_error.clone(),
            container_logs_ready: snapshot.container_logs_ready,
            configuration_revision: snapshot.configuration_revision,
            starting: snapshot.starting,
            stopping: snapshot.stopping,
            control_revision: snapshot.control_revision,
            control_error: snapshot.control_error.clone(),
        }
    }
}

impl From<&ContainerUiState> for Snapshot {
    fn from(state: &ContainerUiState) -> Self {
        Self {
            supported: state.supported,
            running: state.running,
            ready: state.ready,
            busy: state.busy,
            phase: state.phase.clone(),
            data_directory: state.data_directory.clone(),
            shared_directory: state.shared_directory.clone(),
            cpus: state.cpus,
            memory_mib: state.memory_mib,
            socket: state.socket.clone(),
            error: state.error.clone(),
            logs: state.logs.clone(),
            inventory_ready: state.inventory_ready,
            inventory_error: state.inventory_error.clone(),
            engine_revision: state.engine_revision,
            inventory_revision: state.inventory_revision,
            containers: state.containers.iter().map(Entry::from).collect(),
            log_id: state.log_id.clone(),
            container_logs: state.container_logs.clone(),
            container_log_error: state.container_log_error.clone(),
            container_logs_ready: state.container_logs_ready,
            configuration_revision: state.configuration_revision,
            starting: state.starting,
            stopping: state.stopping,
            control_revision: state.control_revision,
            control_error: state.control_error.clone(),
        }
    }
}

impl From<&LogFilter> for ContainerLogFilterUiState {
    fn from(filter: &LogFilter) -> Self {
        Self {
            pattern: filter.pattern.clone(),
        }
    }
}

impl From<&HttpSnapshot> for HttpExplorerUiState {
    fn from(snapshot: &HttpSnapshot) -> Self {
        Self {
            initialized: snapshot.initialized,
            method: snapshot.method.clone(),
            url: snapshot.url.clone(),
            headers_text: snapshot.headers_text.clone(),
            request_body: snapshot.request_body.clone(),
            request_tab: snapshot.request_tab,
            response_tab: snapshot.response_tab,
            loading: snapshot.loading,
            status_code: snapshot.status_code,
            response_headers: snapshot.response_headers.clone(),
            response_body: snapshot.response_body.clone(),
            response_bytes: snapshot.response_bytes,
            elapsed_ms: snapshot.elapsed_ms,
            error: snapshot.error.clone(),
            history: snapshot.history.clone(),
        }
    }
}

impl From<&HttpExplorerUiState> for HttpSnapshot {
    fn from(state: &HttpExplorerUiState) -> Self {
        Self {
            initialized: state.initialized,
            method: state.method.clone(),
            url: state.url.clone(),
            headers_text: state.headers_text.clone(),
            request_body: state.request_body.clone(),
            request_tab: state.request_tab,
            response_tab: state.response_tab,
            loading: state.loading,
            status_code: state.status_code,
            response_headers: state.response_headers.clone(),
            response_body: state.response_body.clone(),
            response_bytes: state.response_bytes,
            elapsed_ms: state.elapsed_ms,
            error: state.error.clone(),
            history: state.history.clone(),
        }
    }
}

impl From<&SqlSnapshot> for SqlExplorerUiState {
    fn from(snapshot: &SqlSnapshot) -> Self {
        Self {
            initialized: snapshot.initialized,
            connection: snapshot.connection.clone(),
            query: snapshot.query.clone(),
            loading: snapshot.loading,
            columns: snapshot.columns.clone(),
            rows: snapshot.rows.clone(),
            row_count: snapshot.row_count,
            elapsed_ms: snapshot.elapsed_ms,
            error: snapshot.error.clone(),
            history: snapshot.history.clone(),
            tables: snapshot.tables.clone(),
        }
    }
}

impl From<&SqlExplorerUiState> for SqlSnapshot {
    fn from(state: &SqlExplorerUiState) -> Self {
        Self {
            initialized: state.initialized,
            connection: state.connection.clone(),
            query: state.query.clone(),
            loading: state.loading,
            columns: state.columns.clone(),
            rows: state.rows.clone(),
            row_count: state.row_count,
            elapsed_ms: state.elapsed_ms,
            error: state.error.clone(),
            history: state.history.clone(),
            tables: state.tables.clone(),
        }
    }
}
