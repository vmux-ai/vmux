use std::io::{Read, Seek, SeekFrom};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use rusqlite::types::ValueRef;

pub(crate) struct RawHttpOutput {
    pub(crate) raw: String,
    pub(crate) elapsed_ms: u64,
}

pub(crate) struct SqlExplorerOutput {
    pub(crate) columns: Vec<String>,
    pub(crate) rows: Vec<Vec<String>>,
    pub(crate) elapsed_ms: u64,
}

pub(crate) struct ExplorerDriver;

impl ExplorerDriver {
    const MAX_ROWS: usize = 500;
    const MAX_OUTPUT_BYTES: u64 = 8 * 1024 * 1024;
    const PROCESS_TIMEOUT: Duration = Duration::from_secs(20);

    fn run_bounded(
        mut command: Command,
        label: &str,
    ) -> Result<(Vec<u8>, Vec<u8>, bool, String), String> {
        let mut stdout_file =
            tempfile::tempfile().map_err(|error| format!("failed to create temp file: {error}"))?;
        let mut stderr_file =
            tempfile::tempfile().map_err(|error| format!("failed to create temp file: {error}"))?;
        let stdout_stdio = stdout_file
            .try_clone()
            .map_err(|error| format!("failed to clone stdout file: {error}"))?;
        let stderr_stdio = stderr_file
            .try_clone()
            .map_err(|error| format!("failed to clone stderr file: {error}"))?;
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout_stdio))
            .stderr(Stdio::from(stderr_stdio))
            .spawn()
            .map_err(|error| format!("failed to launch {label}: {error}"))?;
        let deadline = Instant::now() + Self::PROCESS_TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None)
                    if Instant::now() >= deadline
                        || stdout_file
                            .metadata()
                            .is_ok_and(|meta| meta.len() > Self::MAX_OUTPUT_BYTES)
                        || stderr_file
                            .metadata()
                            .is_ok_and(|meta| meta.len() > Self::MAX_OUTPUT_BYTES) =>
                {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("{label} wait failed: {error}"));
                }
            }
        };
        if stdout_file
            .metadata()
            .is_ok_and(|meta| meta.len() > Self::MAX_OUTPUT_BYTES)
            || stderr_file
                .metadata()
                .is_ok_and(|meta| meta.len() > Self::MAX_OUTPUT_BYTES)
        {
            return Err(format!(
                "{label} output exceeded {} bytes",
                Self::MAX_OUTPUT_BYTES
            ));
        }
        let Some(status) = status else {
            return Err(format!(
                "{label} timed out after {}s",
                Self::PROCESS_TIMEOUT.as_secs()
            ));
        };
        let _ = stdout_file.seek(SeekFrom::Start(0));
        let _ = stderr_file.seek(SeekFrom::Start(0));
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let _ = stdout_file
            .take(Self::MAX_OUTPUT_BYTES + 1)
            .read_to_end(&mut stdout);
        let _ = stderr_file
            .take(Self::MAX_OUTPUT_BYTES + 1)
            .read_to_end(&mut stderr);
        if stdout.len() as u64 > Self::MAX_OUTPUT_BYTES
            || stderr.len() as u64 > Self::MAX_OUTPUT_BYTES
        {
            return Err(format!(
                "{label} output exceeded {} bytes",
                Self::MAX_OUTPUT_BYTES
            ));
        }
        Ok((stdout, stderr, status.success(), status.to_string()))
    }

    pub(crate) fn send_http(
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
        let started = Instant::now();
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
        let elapsed_ms = started.elapsed().as_millis() as u64;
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

    pub(crate) fn run_sql(connection: &str, query: &str) -> Result<SqlExplorerOutput, String> {
        let query = query.trim();
        if query.is_empty() {
            return Err("Enter a SQL query to run".to_string());
        }
        let target = connection.trim();
        let started = Instant::now();
        if target.starts_with("postgres://") || target.starts_with("postgresql://") {
            if query
                .lines()
                .any(|line| line.trim_start().starts_with('\\'))
            {
                return Err(
                    "psql backslash meta-commands are not allowed in SQL Explorer".to_string(),
                );
            }
            let mut command = Command::new("psql");
            command.args(["-X", target, "--csv", "-v", "ON_ERROR_STOP=1", "-c", query]);
            let (stdout, stderr, ok, _) = Self::run_bounded(command, "psql")?;
            let elapsed_ms = started.elapsed().as_millis() as u64;
            if !ok {
                return Err(String::from_utf8_lossy(&stderr).trim().to_string());
            }
            let text = String::from_utf8_lossy(&stdout);
            let mut parsed = CsvParser(&text).rows(Self::MAX_ROWS + 1);
            let columns = if parsed.is_empty() {
                Vec::new()
            } else {
                parsed.remove(0)
            };
            return Ok(SqlExplorerOutput {
                columns,
                rows: parsed,
                elapsed_ms,
            });
        }
        let conn = if target.is_empty() || target == ":memory:" {
            Connection::open_in_memory()
        } else {
            Connection::open(target)
        }
        .map_err(|error| format!("failed to open SQLite database: {error}"))?;
        let mut statement = conn
            .prepare(query)
            .map_err(|error| format!("SQL prepare error: {error}"))?;
        let columns: Vec<String> = statement
            .column_names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if columns.is_empty() {
            let changed = statement
                .execute([])
                .map_err(|error| format!("SQL execute error: {error}"))?;
            return Ok(SqlExplorerOutput {
                columns: vec!["rows_affected".to_string()],
                rows: vec![vec![changed.to_string()]],
                elapsed_ms: started.elapsed().as_millis() as u64,
            });
        }
        let col_count = columns.len();
        let mut cursor = statement
            .query([])
            .map_err(|error| format!("SQL query error: {error}"))?;
        let mut rows = Vec::new();
        while let Some(row) = cursor
            .next()
            .map_err(|error| format!("SQL row error: {error}"))?
        {
            if rows.len() >= Self::MAX_ROWS {
                break;
            }
            let mut values = Vec::with_capacity(col_count);
            for index in 0..col_count {
                let text = match row.get_ref_unwrap(index) {
                    ValueRef::Null => "NULL".to_string(),
                    ValueRef::Integer(value) => value.to_string(),
                    ValueRef::Real(value) => value.to_string(),
                    ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                    ValueRef::Blob(bytes) => format!("<{} bytes>", bytes.len()),
                };
                values.push(text);
            }
            rows.push(values);
        }
        Ok(SqlExplorerOutput {
            columns,
            rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }
}

struct CsvParser<'a>(&'a str);

impl CsvParser<'_> {
    fn rows(&self, limit: usize) -> Vec<Vec<String>> {
        let mut rows = Vec::new();
        let mut row = Vec::new();
        let mut field = String::new();
        let mut in_quotes = false;
        let mut chars = self.0.chars().peekable();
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
