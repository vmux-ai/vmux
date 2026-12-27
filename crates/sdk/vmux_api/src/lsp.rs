#[vmux_api::contract(Copy, Eq)]
pub enum DiagSeverity {
    Error,
    Warning,
    Info,
    Hint,
}

#[vmux_api::contract(Eq)]
pub struct FileDiagnostic {
    pub line: u32,
    pub start_col: u32,
    pub end_col: u32,
    pub severity: DiagSeverity,
    pub message: String,
    pub source: Option<String>,
}

#[vmux_api::contract(Copy, Eq)]
pub enum InstallPhase {
    Resolving,
    Downloading,
    Extracting,
    Linking,
    Done,
    Failed,
}

#[vmux_api::contract(Eq)]
pub struct LspInstallProgress {
    pub name: String,
    pub phase: InstallPhase,
    pub pct: Option<u8>,
    pub message: String,
}
