use rusqlite::params_from_iter;
use rusqlite::types::{Value as SqliteValue, ValueRef};

use crate::model::{DbError, Outcome, Param, Row, Value};
use crate::storage::{OpenedConnection, SqliteConnection, SqliteTarget};

pub(crate) struct SqlValue(pub(crate) SqliteValue);

impl From<&Param> for SqlValue {
    fn from(param: &Param) -> Self {
        let value = match param {
            Param::Null => SqliteValue::Null,
            Param::Integer(v) => SqliteValue::Integer(*v),
            Param::Real(v) => SqliteValue::Real(*v),
            Param::Text(v) => SqliteValue::Text(v.clone()),
            Param::Blob(v) => SqliteValue::Blob(v.clone()),
        };
        Self(value)
    }
}

impl From<ValueRef<'_>> for Value {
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

pub(crate) struct SqliteExecute {
    pub(crate) target: SqliteTarget,
    pub(crate) sql: String,
    pub(crate) params: Vec<Param>,
}

impl TryFrom<SqliteExecute> for Outcome {
    type Error = DbError;

    fn try_from(request: SqliteExecute) -> Result<Self, Self::Error> {
        if request.sql.trim().is_empty() {
            return Err(DbError::InvalidQuery(
                "SQL statement must not be empty".to_string(),
            ));
        }
        let OpenedConnection { conn, wal_enabled } =
            OpenedConnection::try_from(SqliteConnection(request.target))?;
        let bound: Vec<SqlValue> = request.params.iter().map(SqlValue::from).collect();
        let rows_affected = conn
            .execute(
                &request.sql,
                params_from_iter(bound.iter().map(|value| &value.0)),
            )
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        Ok(Self::Executed {
            rows_affected,
            wal_enabled,
        })
    }
}

pub(crate) struct SqliteQuery {
    pub(crate) target: SqliteTarget,
    pub(crate) sql: String,
    pub(crate) params: Vec<Param>,
}

impl TryFrom<SqliteQuery> for Outcome {
    type Error = DbError;

    fn try_from(request: SqliteQuery) -> Result<Self, Self::Error> {
        if request.sql.trim().is_empty() {
            return Err(DbError::InvalidQuery(
                "SQL query must not be empty".to_string(),
            ));
        }
        let OpenedConnection { conn, wal_enabled } =
            OpenedConnection::try_from(SqliteConnection(request.target))?;
        let mut stmt = conn
            .prepare(&request.sql)
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        let columns: Vec<String> = stmt.column_names().map(str::to_string).collect();
        let col_count = columns.len();
        let bound: Vec<SqlValue> = request.params.iter().map(SqlValue::from).collect();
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
                values.push(Value::from(raw));
            }
            rows.push(Row {
                columns: columns.clone(),
                values,
            });
        }
        Ok(Self::Queried { rows, wal_enabled })
    }
}
