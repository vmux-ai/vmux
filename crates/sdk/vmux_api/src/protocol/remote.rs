use super::{
    AgentCommandResult, AgentQueryResult, AgentRequest, AgentRequestId, CommandLifecycleKind,
    CopyModeKey, JsonValue, ProcessInfo, SharedEvent, SharedMessage,
};
use crate::{ProcessId, TermCursor, TermLine, TermSelectionRange};

#[vmux_api::contract(Copy, Default, Eq)]
pub enum ManagedMcpTransport {
    #[default]
    Stdio,
    Http,
    Sse,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum ManagedMcpDisclosure {
    #[default]
    Compact,
    Passthrough,
}

#[vmux_api::contract(Default, Eq)]
pub struct ManagedMcpServer {
    pub name: String,
    pub transport: ManagedMcpTransport,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<String>,
    pub url: Option<String>,
    pub headers: Vec<(String, String)>,
    pub oauth: bool,
    pub disclosure: ManagedMcpDisclosure,
}

#[vmux_api::contract(Eq)]
pub struct AcpSpawnWithMcp {
    pub sid: String,
    pub agent_id: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: String,
    pub anchor: ProcessId,
    pub mcp_command: Option<String>,
    pub mcp_args: Vec<String>,
    pub managed_mcp_servers: Vec<ManagedMcpServer>,
    pub resume_acp_session_id: Option<String>,
}

#[derive(Debug, Clone, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub enum ClientMessage {
    CreateProcess {
        process_id: ProcessId,
        command: String,
        args: Vec<String>,
        cwd: String,
        env: Vec<(String, String)>,
        cols: u16,
        rows: u16,
        persistent: bool,
        history_limit: Option<u32>,
    },
    AttachProcess {
        process_id: ProcessId,
    },
    DetachProcess {
        process_id: ProcessId,
    },
    ProcessInput {
        process_id: ProcessId,
        data: Vec<u8>,
    },
    MouseWheel {
        process_id: ProcessId,
        up: bool,
        col: u16,
        row: u16,
        modifiers: u8,
    },
    ScrollWindow {
        process_id: ProcessId,
        top_row: u32,
        follow: bool,
    },
    ResizeProcess {
        process_id: ProcessId,
        cols: u16,
        rows: u16,
    },
    ListProcesses,
    KillProcess {
        process_id: ProcessId,
    },
    RequestSnapshot {
        process_id: ProcessId,
    },
    SetSelection {
        process_id: ProcessId,
        range: Option<TermSelectionRange>,
    },
    ExtendSelectionTo {
        process_id: ProcessId,
        col: u16,
        row: u16,
    },
    SelectWordAt {
        process_id: ProcessId,
        col: u16,
        row: u16,
    },
    SelectLineAt {
        process_id: ProcessId,
        row: u16,
    },
    GetSelectionText {
        process_id: ProcessId,
    },
    EnterCopyMode {
        process_id: ProcessId,
    },
    ExitCopyMode {
        process_id: ProcessId,
    },
    CopyModeKey {
        process_id: ProcessId,
        key: CopyModeKey,
    },
    SubscribeAgentCommands,
    AgentRequest {
        request_id: AgentRequestId,
        anchor: Option<ProcessId>,
        request: AgentRequest,
    },
    Shutdown,
    AgentQuery {
        request_id: AgentRequestId,
        query: AgentRequest,
    },
    AgentQueryResult(AgentQueryResult),
    AgentCommandResponse {
        request_id: AgentRequestId,
        result: AgentCommandResult,
    },
    DetachAgentSession {
        sid: String,
    },
    AcpSetSessionConfig {
        sid: String,
        request_id: u64,
        config_id: Option<String>,
        value: String,
    },
    CloseAgentSession {
        sid: String,
    },
    AgentToolResult {
        request_id: AgentRequestId,
        content: String,
        is_error: bool,
    },
    SpawnAcpAgent {
        sid: String,
        agent_id: String,
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        cwd: String,
        anchor: ProcessId,
        mcp_command: Option<String>,
        mcp_args: Vec<String>,
        resume_acp_session_id: Option<String>,
    },
    Status,
    RebindAcpWorkspace {
        sid: String,
        cwd: String,
    },
    Shared(SharedMessage),
    ListAcpSessions {
        request_id: u64,
        agent_id: String,
        agent_name: String,
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        cwd: String,
    },
    CancelAcpSessionCatalog {
        request_id: u64,
    },
    ChangeProcessDirectory {
        process_id: ProcessId,
        cwd: String,
        path: String,
    },
    ListProcessDirectories {
        process_id: ProcessId,
        cwd: String,
        path: String,
    },
    RebindAcpWorkspaceWithReply {
        request_id: AgentRequestId,
        sid: String,
        cwd: String,
    },
    SpawnAcpAgentWithMcp(Box<AcpSpawnWithMcp>),
    ControlHello(Box<crate::control::ControlHello>),
    CredentialOffer(Box<crate::control::CredentialOffer>),
    CredentialWithdraw(Box<crate::control::CredentialWithdraw>),
    SubscribeRemoteObservations,
    InspectRequest {
        correlation_id: u64,
        payload_json: String,
    },
    AuthenticateAcpAgent {
        sid: String,
        method_id: String,
    },
    SubscribeProcessOutput {
        process_id: ProcessId,
        enabled: bool,
    },
}

#[derive(Debug, Clone, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub enum ServiceMessage {
    ProcessCreated {
        process_id: ProcessId,
        pid: u32,
    },
    ProcessCreateFailed {
        process_id: ProcessId,
        reason: String,
    },
    ProcessOutput {
        process_id: ProcessId,
        data: Vec<u8>,
    },
    ViewportPatch {
        process_id: ProcessId,
        changed_lines: Vec<(u32, TermLine)>,
        cursor: TermCursor,
        cols: u16,
        rows: u16,
        selection: Option<TermSelectionRange>,
        copy_mode: bool,
        full: bool,
        first_row: u32,
        total_rows: u32,
        alt: bool,
        mouse: bool,
        evicted_total: u64,
    },
    ProcessExited {
        process_id: ProcessId,
        exit_code: Option<i32>,
    },
    ProcessTitle {
        process_id: ProcessId,
        title: String,
    },
    CommandLifecycle {
        process_id: ProcessId,
        kind: CommandLifecycleKind,
    },
    ProcessList {
        processes: Vec<ProcessInfo>,
    },
    Snapshot {
        process_id: ProcessId,
        lines: Vec<TermLine>,
        cursor: TermCursor,
        cols: u16,
        rows: u16,
    },
    Error {
        message: String,
    },
    SelectionText {
        process_id: ProcessId,
        text: String,
    },
    TerminalMode {
        process_id: ProcessId,
        mouse_capture: bool,
        copy_mode: bool,
        alt_screen: bool,
        focus_reporting: bool,
    },
    AgentRequest {
        request_id: AgentRequestId,
        anchor: Option<ProcessId>,
        request: AgentRequest,
    },
    AgentQuery {
        request_id: AgentRequestId,
        query: AgentRequest,
    },
    AgentQueryResult(AgentQueryResult),
    AgentCommandResult {
        request_id: AgentRequestId,
        result: AgentCommandResult,
    },
    Bell {
        process_id: ProcessId,
    },
    ClipboardWrite {
        process_id: ProcessId,
        text: String,
    },
    AgentToolCall {
        request_id: AgentRequestId,
        sid: String,
        name: String,
        args: JsonValue,
    },
    AcpTerminalCreated {
        sid: String,
        terminal_id: String,
        process_id: ProcessId,
        command: String,
        args: Vec<String>,
        cwd: Option<String>,
    },
    AcpProposedDiff {
        sid: String,
        call_id: String,
        path: String,
        old_text: Option<String>,
        new_text: String,
    },
    StatusResponse {
        uptime_secs: u64,
        process_count: u32,
    },
    AcpSessionCreated {
        sid: String,
        acp_session_id: String,
    },
    AcpSessionTitleUpdated {
        sid: String,
        title: String,
    },
    AcpSessionPlanUpdated {
        sid: String,
        generation: u64,
        provider: String,
        conversation_id: String,
        entries: Vec<crate::session::PlanEntryUpdate>,
    },
    Shared(SharedEvent),
    AcpSessionConfigState {
        sid: String,
        configs: Vec<AcpSessionConfig>,
    },
    AcpSessionConfigSelectionResult {
        sid: String,
        request_id: u64,
        config_id: Option<String>,
        value: String,
        succeeded: bool,
    },
    AcpSessionCatalog {
        request_id: u64,
        agent_id: String,
        agent_name: String,
        supported: bool,
        sessions: Vec<AcpProviderSession>,
        error: Option<String>,
    },
    ProcessDirectory {
        process_id: ProcessId,
        cwd: String,
        ready: bool,
    },
    ProcessDirectories {
        process_id: ProcessId,
        cwd: String,
        path: String,
        directories: Vec<String>,
        error: Option<String>,
    },
    AcpWorkspaceRebindResult {
        request_id: AgentRequestId,
        sid: String,
        cwd: String,
        error: Option<String>,
    },
    ControlReady(crate::control::ControlReady),
    CredentialReply(crate::control::CredentialReply),
    RemoteObserved(crate::remote::Observation),
    InspectResponse {
        correlation_id: u64,
        payload_json: Option<String>,
        error: Option<String>,
    },
}

#[vmux_api::contract(Eq)]
pub struct AcpProviderSession {
    pub id: String,
    pub cwd: String,
    pub title: String,
    pub updated_at: String,
}

#[vmux_api::contract(Eq)]
pub struct AcpSessionConfig {
    pub config_id: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub category: Option<String>,
    pub current_value: String,
    pub values: Vec<AcpSessionConfigValue>,
}

#[vmux_api::contract(Eq)]
pub struct AcpSessionConfigValue {
    pub value: String,
    pub name: String,
    pub description: Option<String>,
    pub group: Option<String>,
}

#[vmux_api::contract(Eq)]
pub struct AcpModelOption {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

#[vmux_api::contract(Eq)]
pub struct AcpModeOption {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}
