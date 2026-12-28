use rusqlite::params_from_iter;
use rusqlite::types::{Value, ValueRef};

use crate::model::{DbError, DbOutcome, DbParam, DbRow, DbValue};
use crate::storage::{SqliteConnection, SqliteTarget};

pub(crate) struct SqlValue(pub(crate) Value);

impl From<&DbParam> for SqlValue {
    fn from(param: &DbParam) -> Self {
        let value = match param {
            DbParam::Null => Value::Null,
            DbParam::Integer(v) => Value::Integer(*v),
            DbParam::Real(v) => Value::Real(*v),
            DbParam::Text(v) => Value::Text(v.clone()),
            DbParam::Blob(v) => Value::Blob(v.clone()),
        };
        Self(value)
    }
}

impl From<ValueRef<'_>> for DbValue {
    fn from(value: ValueRef<'_>) -> Self {
        match value {
            ValueRef::Null => Self::Null,
            ValueRef::Integer(v) => Self::Integer(v),
            ValueRef::Real(v) => Self::Real(v),
            ValueRef::Text(bytes) => Self::Text(String::from_utf8_lossy(bytes).into_owned()),
            ValueRef::Blob(bytes) => Self::Blob(bytes.to_vec()),
        }
    }
}

pub(crate) struct SqliteExecutor(pub(crate) SqliteTarget);

impl SqliteExecutor {
    pub(crate) fn execute(&self, sql: &str, params: &[DbParam]) -> Result<DbOutcome, DbError> {
        if sql.trim().is_empty() {
            return Err(DbError::InvalidQuery(
                "SQL statement must not be empty".to_string(),
            ));
        }
        let (conn, wal_enabled) = SqliteConnection(self.0.clone()).open()?;
        let bound: Vec<SqlValue> = params.iter().map(SqlValue::from).collect();
        let rows_affected = conn
            .execute(sql, params_from_iter(bound.iter().map(|value| &value.0)))
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        Ok(DbOutcome::Executed {
            rows_affected,
            wal_enabled,
        })
    }

    pub(crate) fn query(&self, sql: &str, params: &[DbParam]) -> Result<DbOutcome, DbError> {
        if sql.trim().is_empty() {
            return Err(DbError::InvalidQuery(
                "SQL query must not be empty".to_string(),
            ));
        }
        let (conn, wal_enabled) = SqliteConnection(self.0.clone()).open()?;
        let mut stmt = conn
            .prepare(sql)
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        let columns: Vec<String> = stmt.column_names().map(str::to_string).collect();
        let col_count = columns.len();
        let bound: Vec<SqlValue> = params.iter().map(SqlValue::from).collect();
        let mut rows_iter = stmt
            .query(params_from_iter(bound.iter().map(|value| &value.0)))
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        let mut rows = Vec::new();
        while let Some(row) = rows_iter
            .next()
            .map_err(|error| DbError::Sqlite(error.to_string()))?
        {
            let mut values = Vec::with_capacity(col_count);
            for idx in 0..col_count {
                let raw = row
                    .get_ref(idx)
                    .map_err(|error| DbError::Sqlite(error.to_string()))?;
                values.push(DbValue::from(raw));
            }
            rows.push(DbRow {
                columns: columns.clone(),
                values,
            });
        }
        Ok(DbOutcome::Queried { rows, wal_enabled })
    }
}
