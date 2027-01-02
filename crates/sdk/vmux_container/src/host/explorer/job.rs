use std::mem;
use std::process::Command;
use std::time::{Duration, Instant};

use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::Component;
use bevy_ecs::world::DeferredWorld;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use vmux_ecs::JobWake;
use vmux_ecs::time::Clock;
use vmux_job::process::{BoundedProcess, ProcessError};

use crate::explorer::SqlTableSchema;
use crate::platform::RuntimeCommandConfigured;

const MAX_ROWS: usize = 500;
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
const PROCESS_TIMEOUT: Duration = Duration::from_secs(20);
const SQLITE_TABLES_SQL: &str = "SELECT name FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY name LIMIT 32";

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

pub(in crate::host) struct RawHttpOutput {
    pub(in crate::host) raw: String,
    pub(in crate::host) elapsed_ms: u64,
}

pub(in crate::host) struct SqlExplorerOutput {
    pub(in crate::host) columns: Vec<String>,
    pub(in crate::host) rows: Vec<Vec<String>>,
    pub(in crate::host) elapsed_ms: u64,
    pub(in crate::host) tables: Vec<SqlTableSchema>,
}

struct BoundedCommand {
    command: Command,
    label: &'static str,
}

struct BoundedCommandOutput {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    ok: bool,
    status: String,
}

impl TryFrom<BoundedCommand> for BoundedCommandOutput {
    type Error = String;

    fn try_from(value: BoundedCommand) -> Result<Self, Self::Error> {
        let label = value.label;
        let output = BoundedProcess::try_from((value.command, PROCESS_TIMEOUT, MAX_OUTPUT_BYTES))
            .map(|process| process.0)
            .map_err(|error| match error {
                ProcessError::Spawn(err) => format!("failed to launch {label}: {err}"),
                ProcessError::Io(err) => format!("{label} wait failed: {err}"),
                ProcessError::TimedOut => {
                    format!("{label} timed out after {}s", PROCESS_TIMEOUT.as_secs())
                }
                ProcessError::OutputLimitExceeded(limit) => {
                    format!("{label} output exceeded {limit} bytes")
                }
                other => format!("{label} failed: {other}"),
            })?;
        Ok(Self {
            stdout: output.stdout,
            stderr: output.stderr,
            ok: output.status.success(),
            status: output.status.to_string(),
        })
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::host) struct PendingHttpExplorer {
    pub(in crate::host) method: String,
    pub(in crate::host) url: String,
    pub(in crate::host) headers_text: String,
    pub(in crate::host) body: String,
}

#[derive(Component)]
pub(in crate::host) struct HttpExplorerOutcome(pub(in crate::host) Result<RawHttpOutput, String>);

impl From<PendingHttpExplorer> for HttpExplorerOutcome {
    fn from(request: PendingHttpExplorer) -> Self {
        Self(RawHttpOutput::try_from(request))
    }
}

impl TryFrom<PendingHttpExplorer> for RawHttpOutput {
    type Error = String;

    fn try_from(request: PendingHttpExplorer) -> Result<Self, Self::Error> {
        let method = request.method.trim().to_ascii_uppercase();
        if !matches!(
            method.as_str(),
            "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
        ) {
            return Err(format!("Unsupported HTTP method: {method}"));
        }
        let url = request.url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("URL must start with http:// or https://".to_string());
        }
        let started = Instant::from(&Clock::default());
        let mut command = crate::storage::LocalCommand::from("curl").0;
        let _ = RuntimeCommandConfigured::from(&mut command);
        command.args(["-sS", "-i", "-g", "--max-time", "15", "-X", &method]);
        for line in request.headers_text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some((name, _)) = trimmed.split_once(':') else {
                continue;
            };
            let name = name.trim();
            let valid_name = !name.is_empty()
                && !trimmed.starts_with('@')
                && name.bytes().all(|b| {
                    b.is_ascii_alphanumeric()
                        || matches!(
                            b,
                            b'!' | b'#'
                                | b'$'
                                | b'%'
                                | b'&'
                                | b'\''
                                | b'*'
                                | b'+'
                                | b'-'
                                | b'.'
                                | b'^'
                                | b'_'
                                | b'`'
                                | b'|'
                                | b'~'
                        )
                });
            if !valid_name {
                return Err(format!("Invalid HTTP header line: {trimmed}"));
            }
            command.args(["-H", trimmed]);
        }
        if !request.body.is_empty() && !matches!(method.as_str(), "GET" | "HEAD") {
            command.args(["--data-raw", &request.body]);
        }
        command.arg("--").arg(url);
        let output = BoundedCommandOutput::try_from(BoundedCommand {
            command,
            label: "curl",
        })?;
        let elapsed_ms = Instant::from(&Clock::default())
            .saturating_duration_since(started)
            .as_millis() as u64;
        if !output.ok {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                format!("curl exited with {}", output.status)
            } else {
                stderr
            });
        }
        Ok(RawHttpOutput {
            raw: String::from_utf8_lossy(&output.stdout).into_owned(),
            elapsed_ms,
        })
    }
}

struct CsvRows(Vec<Vec<String>>);

impl From<(&str, usize)> for CsvRows {
    fn from((text, limit): (&str, usize)) -> Self {
        let mut rows = Vec::new();
        let mut row = Vec::new();
        let mut field = String::new();
        let mut in_quotes = false;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if in_quotes {
                if ch == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                } else {
                    field.push(ch);
                }
                continue;
            }
            match ch {
                '"' if field.is_empty() => in_quotes = true,
                ',' => row.push(mem::take(&mut field)),
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(mem::take(&mut field));
                    rows.push(mem::take(&mut row));
                    if rows.len() >= limit {
                        return Self(rows);
                    }
                }
                '\n' => {
                    row.push(mem::take(&mut field));
                    rows.push(mem::take(&mut row));
                    if rows.len() >= limit {
                        return Self(rows);
                    }
                }
                other => field.push(other),
            }
        }
        if !field.is_empty() || !row.is_empty() {
            row.push(field);
            rows.push(row);
        }
        Self(rows)
    }
}

struct SqliteTables(Vec<SqlTableSchema>);

impl From<&Connection> for SqliteTables {
    fn from(conn: &Connection) -> Self {
        let mut tables = Vec::new();
        if let Ok(mut list) = conn.prepare(SQLITE_TABLES_SQL)
            && let Ok(names) = list.query_map([], |row| row.get::<_, String>(0))
        {
            for name in names.flatten() {
                let pragma = format!("PRAGMA table_info(\"{}\")", name.replace('"', "\"\""));
                let cols = conn
                    .prepare(&pragma)
                    .ok()
                    .and_then(|mut info| {
                        info.query_map([], |r| r.get::<_, String>(1))
                            .ok()
                            .map(|rows| rows.flatten().collect())
                    })
                    .unwrap_or_default();
                tables.push(SqlTableSchema {
                    name,
                    columns: cols,
                });
            }
        }
        Self(tables)
    }
}

struct PsqlQuery {
    target: String,
    query: String,
    started: Instant,
}

impl TryFrom<PsqlQuery> for SqlExplorerOutput {
    type Error = String;

    fn try_from(request: PsqlQuery) -> Result<Self, Self::Error> {
        if request
            .query
            .lines()
            .any(|line| line.trim_start().starts_with('\\'))
        {
            return Err("psql backslash meta-commands are not allowed in SQL Explorer".into());
        }
        let mut command = crate::storage::LocalCommand::from("psql").0;
        let _ = RuntimeCommandConfigured::from(&mut command);
        command.args([
            "-X",
            &request.target,
            "--csv",
            "-v",
            "ON_ERROR_STOP=1",
            "-c",
            &request.query,
        ]);
        let output = BoundedCommandOutput::try_from(BoundedCommand {
            command,
            label: "psql",
        })?;
        let elapsed_ms = Instant::from(&Clock::default())
            .saturating_duration_since(request.started)
            .as_millis() as u64;
        if !output.ok {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut parsed = CsvRows::from((text.as_ref(), MAX_ROWS + 1)).0;
        let columns = if parsed.is_empty() {
            Vec::new()
        } else {
            parsed.remove(0)
        };
        Ok(SqlExplorerOutput {
            columns,
            rows: parsed,
            elapsed_ms,
            tables: Vec::new(),
        })
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(in crate::host) struct PendingSqlExplorer {
    pub(in crate::host) connection: String,
    pub(in crate::host) query: String,
    pub(in crate::host) readonly: bool,
}

#[derive(Component)]
pub(in crate::host) struct SqlExplorerOutcome(
    pub(in crate::host) Result<SqlExplorerOutput, String>,
);

impl From<PendingSqlExplorer> for SqlExplorerOutcome {
    fn from(request: PendingSqlExplorer) -> Self {
        Self(SqlExplorerOutput::try_from(request))
    }
}

impl TryFrom<PendingSqlExplorer> for SqlExplorerOutput {
    type Error = String;

    fn try_from(request: PendingSqlExplorer) -> Result<Self, Self::Error> {
        let query = request.query.trim();
        if query.is_empty() {
            return Err("Enter a SQL query to run".to_string());
        }
        let target = request.connection.trim();
        let started = Instant::from(&Clock::default());
        if target.starts_with("postgres://") || target.starts_with("postgresql://") {
            if request.readonly {
                return Err("auto-run is disabled for remote Postgres URLs".to_string());
            }
            return Self::try_from(PsqlQuery {
                target: target.to_string(),
                query: query.to_string(),
                started,
            });
        }
        let ro_flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = match (target.is_empty() || target == ":memory:", request.readonly) {
            (true, _) => Connection::open_in_memory(),
            (false, true) => Connection::open_with_flags(target, ro_flags),
            (false, false) => Connection::open(target),
        }
        .map_err(|error| format!("failed to open SQLite database: {error}"))?;
        let (columns, rows) = {
            let mut statement = conn
                .prepare(query)
                .map_err(|e| format!("SQL prepare error: {e}"))?;
            let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
            if columns.is_empty() {
                let changed = statement
                    .execute([])
                    .map_err(|e| format!("SQL execute error: {e}"))?;
                return Ok(SqlExplorerOutput {
                    columns: vec!["rows_affected".to_string()],
                    rows: vec![vec![changed.to_string()]],
                    elapsed_ms: Instant::from(&Clock::default())
                        .saturating_duration_since(started)
                        .as_millis() as u64,
                    tables: Vec::new(),
                });
            }
            let col_count = columns.len();
            let mut cursor = statement
                .query([])
                .map_err(|e| format!("SQL query error: {e}"))?;
            let mut rows = Vec::new();
            while rows.len() < MAX_ROWS
                && let Some(row) = cursor.next().map_err(|e| format!("SQL row error: {e}"))?
            {
                let mut values = Vec::with_capacity(col_count);
                for index in 0..col_count {
                    values.push(match row.get_ref_unwrap(index) {
                        ValueRef::Null => "NULL".to_string(),
                        ValueRef::Integer(value) => value.to_string(),
                        ValueRef::Real(value) => value.to_string(),
                        ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                        ValueRef::Blob(bytes) => format!("<{} bytes>", bytes.len()),
                    });
                }
                rows.push(values);
            }
            (columns, rows)
        };
        let tables = SqliteTables::from(&conn).0;
        Ok(SqlExplorerOutput {
            columns,
            rows,
            elapsed_ms: Instant::from(&Clock::default())
                .saturating_duration_since(started)
                .as_millis() as u64,
            tables,
        })
    }
}
