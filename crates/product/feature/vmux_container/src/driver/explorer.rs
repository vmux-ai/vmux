use std::process::Command;
use std::time::Instant;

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
        command.args(["-sS", "-i", "--max-time", "15", "-X", &method]);
        for line in headers_text.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && trimmed.contains(':') {
                command.args(["-H", trimmed]);
            }
        }
        if !body.is_empty() && !matches!(method.as_str(), "GET" | "HEAD") {
            command.args(["--data-raw", body]);
        }
        command.arg("--").arg(url);
        let output = command
            .output()
            .map_err(|error| format!("failed to execute curl: {error}"))?;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        if !output.status.success() {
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

    pub(crate) fn run_sql(connection: &str, query: &str) -> Result<SqlExplorerOutput, String> {
        let query = query.trim();
        if query.is_empty() {
            return Err("Enter a SQL query to run".to_string());
        }
        let target = connection.trim();
        let started = Instant::now();
        if target.starts_with("postgres://") || target.starts_with("postgresql://") {
            let output = Command::new("psql")
                .args([target, "--csv", "-v", "ON_ERROR_STOP=1", "-c", query])
                .output()
                .map_err(|error| format!("failed to launch psql: {error}"))?;
            let elapsed_ms = started.elapsed().as_millis() as u64;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
            }
            let text = String::from_utf8_lossy(&output.stdout);
            let mut lines = text.lines();
            let columns = lines
                .next()
                .map(|header| header.split(',').map(str::to_owned).collect())
                .unwrap_or_default();
            let rows = lines
                .take(Self::MAX_ROWS)
                .map(|line| line.split(',').map(str::to_owned).collect())
                .collect();
            return Ok(SqlExplorerOutput {
                columns,
                rows,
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
