use rusqlite::params;
use rusqlite::types::ValueRef;

use crate::model::{DbError, FtsHit, Outcome};
use crate::storage::{OpenedConnection, SqliteConnection, SqliteTarget};

struct FtsFieldText(String);

impl From<ValueRef<'_>> for FtsFieldText {
    fn from(value: ValueRef<'_>) -> Self {
        let text = match value {
            ValueRef::Null => String::new(),
            ValueRef::Integer(v) => v.to_string(),
            ValueRef::Real(v) => v.to_string(),
            ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            ValueRef::Blob(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        };
        Self(text)
    }
}

pub(crate) struct SqliteFts {
    pub(crate) target: SqliteTarget,
    pub(crate) table: String,
    pub(crate) query: String,
    pub(crate) limit: usize,
}

impl TryFrom<SqliteFts> for Outcome {
    type Error = DbError;

    fn try_from(request: SqliteFts) -> Result<Self, Self::Error> {
        let table = &request.table;
        if table.is_empty()
            || !table
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return Err(DbError::InvalidQuery(format!(
                "invalid FTS5 table identifier: {table}"
            )));
        }
        let OpenedConnection { conn, wal_enabled } =
            OpenedConnection::try_from(SqliteConnection(request.target))?;
        if request.limit == 0 || request.query.trim().is_empty() {
            return Ok(Self::FtsSearched {
                hits: Vec::new(),
                wal_enabled,
            });
        }
        let sql = format!(
            "SELECT rowid, bm25(\"{table}\"), * FROM \"{table}\" WHERE \"{table}\" MATCH ?1 ORDER BY bm25(\"{table}\") LIMIT ?2"
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        let col_count = stmt.column_count();
        let limit_i64 = i64::try_from(request.limit).unwrap_or(i64::MAX);
        let mut rows = stmt
            .query(params![&request.query, limit_i64])
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        let mut hits = Vec::new();
        while let Some(row) = rows
            .next()
            .map_err(|error| DbError::Sqlite(error.to_string()))?
        {
            let row_id: i64 = row
                .get(0)
                .map_err(|error| DbError::Sqlite(error.to_string()))?;
            let rank: f64 = row
                .get(1)
                .map_err(|error| DbError::Sqlite(error.to_string()))?;
            let mut fields = Vec::with_capacity(col_count.saturating_sub(2));
            for idx in 2..col_count {
                let raw = row
                    .get_ref(idx)
                    .map_err(|error| DbError::Sqlite(error.to_string()))?;
                fields.push(FtsFieldText::from(raw).0);
            }
            hits.push(FtsHit {
                row_id,
                rank,
                fields,
            });
        }
        Ok(Self::FtsSearched { hits, wal_enabled })
    }
}
