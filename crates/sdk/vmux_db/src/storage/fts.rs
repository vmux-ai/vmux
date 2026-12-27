use rusqlite::params;
use rusqlite::types::ValueRef;

use crate::model::{DbError, DbFtsHit, DbOutcome};
use crate::storage::{SqliteConnection, SqliteTarget};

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

pub(crate) struct SqliteFts(pub(crate) SqliteTarget);

impl SqliteFts {
    pub(crate) fn search(
        &self,
        table: &str,
        query: &str,
        limit: usize,
    ) -> Result<DbOutcome, DbError> {
        if table.is_empty()
            || !table
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return Err(DbError::InvalidQuery(format!(
                "invalid FTS5 table identifier: {table}"
            )));
        }
        let (conn, wal_enabled) = SqliteConnection(self.0.clone()).open()?;
        if limit == 0 || query.trim().is_empty() {
            return Ok(DbOutcome::FtsSearched {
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
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut rows = stmt
            .query(params![query, limit_i64])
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
            hits.push(DbFtsHit {
                row_id,
                rank,
                fields,
            });
        }
        Ok(DbOutcome::FtsSearched { hits, wal_enabled })
    }
}
