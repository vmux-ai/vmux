use std::process::Command;
use std::time::{Duration, Instant};

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use vmux_ecs::time::Clock;
use vmux_job::process::{BoundedProcess, ProcessError};

use crate::explorer::SqlTableSchema;

pub(crate) struct RawHttpOutput {
    pub(crate) raw: String,
    pub(crate) elapsed_ms: u64,
}

pub(crate) struct SqlExplorerOutput {
    pub(crate) columns: Vec<String>,
    pub(crate) rows: Vec<Vec<String>>,
    pub(crate) elapsed_ms: u64,
    pub(crate) tables: Vec<SqlTableSchema>,
}

pub(crate) trait ExplorerPlatform {
    const MAX_ROWS: usize = 500;
    const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
    const PROCESS_TIMEOUT: Duration = Duration::from_secs(20);
    const SQLITE_TABLES_SQL: &'static str = "SELECT name FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY name LIMIT 32";

    fn run_bounded(
        command: Command,
        label: &str,
    ) -> Result<(Vec<u8>, Vec<u8>, bool, String), String> {
        let output =
            BoundedProcess::run_output(command, Self::PROCESS_TIMEOUT, Self::MAX_OUTPUT_BYTES)
                .map_err(|error| match error {
                    ProcessError::Spawn(err) => format!("failed to launch {label}: {err}"),
                    ProcessError::Io(err) => format!("{label} wait failed: {err}"),
                    ProcessError::TimedOut => {
                        format!(
                            "{label} timed out after {}s",
                            Self::PROCESS_TIMEOUT.as_secs()
                        )
                    }
                    ProcessError::OutputLimitExceeded(limit) => {
                        format!("{label} output exceeded {limit} bytes")
                    }
                    other => format!("{label} failed: {other}"),
                })?;
        Ok((
            output.stdout,
            output.stderr,
            output.status.success(),
            output.status.to_string(),
        ))
    }

    fn send_http(
        method: &str,
        url: &str,
        headers_text: &str,
        body: &str,
    ) -> Result<RawHttpOutput, String> {
        let method = method.trim().to_ascii_uppercase();
        if !matches!(
            method.as_str(),
            "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
        ) {
            return Err(format!("Unsupported HTTP method: {method}"));
        }
        let url = url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("URL must start with http:// or https://".to_string());
        }
        let started = Clock::real().now();
        let mut command = Command::new("curl");
        command.args(["-sS", "-i", "-g", "--max-time", "15", "-X", &method]);
        for line in headers_text.lines() {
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
        if !body.is_empty() && !matches!(method.as_str(), "GET" | "HEAD") {
            command.args(["--data-raw", body]);
        }
        command.arg("--").arg(url);
        let (stdout, stderr, ok, status_str) = Self::run_bounded(command, "curl")?;
        let elapsed_ms = Clock::real()
            .now()
            .saturating_duration_since(started)
            .as_millis() as u64;
        if !ok {
            let stderr = String::from_utf8_lossy(&stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                format!("curl exited with {status_str}")
            } else {
                stderr
            });
        }
        Ok(RawHttpOutput {
            raw: String::from_utf8_lossy(&stdout).into_owned(),
            elapsed_ms,
        })
    }

    fn run_sql(connection: &str, query: &str) -> Result<SqlExplorerOutput, String> {
        Self::run_sql_with_mode(connection, query, false)
    }

    fn run_sql_readonly(conn: &str, query: &str) -> Result<SqlExplorerOutput, String> {
        Self::run_sql_with_mode(conn, query, true)
    }

    fn run_psql(target: &str, query: &str, started: Instant) -> Result<SqlExplorerOutput, String> {
        if query.lines().any(|l| l.trim_start().starts_with('\\')) {
            return Err("psql backslash meta-commands are not allowed in SQL Explorer".into());
        }
        let mut command = Command::new("psql");
        command.args(["-X", target, "--csv", "-v", "ON_ERROR_STOP=1", "-c", query]);
        let (stdout, stderr, ok, _) = Self::run_bounded(command, "psql")?;
        let elapsed_ms = Clock::real()
            .now()
            .saturating_duration_since(started)
            .as_millis() as u64;
        if !ok {
            return Err(String::from_utf8_lossy(&stderr).trim().to_string());
        }
        let text = String::from_utf8_lossy(&stdout);
        let mut parsed = Self::parse_csv_rows(&text, Self::MAX_ROWS + 1);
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

    fn sqlite_tables(conn: &Connection) -> Vec<SqlTableSchema> {
        let mut tables = Vec::new();
        if let Ok(mut list) = conn.prepare(Self::SQLITE_TABLES_SQL)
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
        tables
    }

    fn run_sql_with_mode(conn: &str, query: &str, ro: bool) -> Result<SqlExplorerOutput, String> {
        let query = query.trim();
        if query.is_empty() {
            return Err("Enter a SQL query to run".to_string());
        }
        let target = conn.trim();
        let started = Clock::real().now();
        if target.starts_with("postgres://") || target.starts_with("postgresql://") {
            if ro {
                return Err("auto-run is disabled for remote Postgres URLs".to_string());
            }
            return Self::run_psql(target, query, started);
        }
        let ro_flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = match (target.is_empty() || target == ":memory:", ro) {
            (true, _) => Connection::open_in_memory(),
            (false, true) => Connection::open_with_flags(target, ro_flags),
            (false, false) => Connection::open(target),
        }
        .map_err(|error| format!("failed to open SQLite database: {error}"))?;
        let (columns, rows) = {
            let mut statement = conn
                .prepare(query)
                .map_err(|e| format!("SQL prepare error: {e}"))?;
            let columns: Vec<String> = statement
                .column_names()
                .into_iter()
                .map(str::to_owned)
                .collect();
            if columns.is_empty() {
                let changed = statement
                    .execute([])
                    .map_err(|e| format!("SQL execute error: {e}"))?;
                return Ok(SqlExplorerOutput {
                    columns: vec!["rows_affected".to_string()],
                    rows: vec![vec![changed.to_string()]],
                    elapsed_ms: Clock::real()
                        .now()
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
            while rows.len() < Self::MAX_ROWS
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
        let tables = Self::sqlite_tables(&conn);
        Ok(SqlExplorerOutput {
            columns,
            rows,
            elapsed_ms: Clock::real()
                .now()
                .saturating_duration_since(started)
                .as_millis() as u64,
            tables,
        })
    }

    fn parse_csv_rows(text: &str, limit: usize) -> Vec<Vec<String>> {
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
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                    if rows.len() >= limit {
                        return rows;
                    }
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                    if rows.len() >= limit {
                        return rows;
                    }
                }
                other => field.push(other),
            }
        }
        if !field.is_empty() || !row.is_empty() {
            row.push(field);
            rows.push(row);
        }
        rows
    }
}
