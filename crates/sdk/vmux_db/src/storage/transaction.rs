use rusqlite::{TransactionBehavior, params_from_iter};

use crate::model::{DbError, DbOutcome, Statement};
use crate::storage::{SqlValue, SqliteConnection, SqliteTarget};

pub(crate) struct SqliteTransaction {
    pub(crate) target: SqliteTarget,
    pub(crate) statements: Vec<Statement>,
}

impl TryFrom<SqliteTransaction> for DbOutcome {
    type Error = DbError;

    fn try_from(request: SqliteTransaction) -> Result<Self, Self::Error> {
        for statement in &request.statements {
            if statement.sql.trim().is_empty() {
                return Err(DbError::InvalidQuery(
                    "SQL statement must not be empty".to_string(),
                ));
            }
        }
        let (mut conn, wal_enabled) = SqliteConnection(request.target).open()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        let mut total_rows_affected = 0usize;
        for statement in &request.statements {
            let bound: Vec<SqlValue> = statement.params.iter().map(SqlValue::from).collect();
            let rows = tx
                .execute(
                    &statement.sql,
                    params_from_iter(bound.iter().map(|value| &value.0)),
                )
                .map_err(|error| DbError::Sqlite(error.to_string()))?;
            total_rows_affected += rows;
        }
        tx.commit()
            .map_err(|error| DbError::Sqlite(error.to_string()))?;
        Ok(DbOutcome::Transaction {
            total_rows_affected,
            wal_enabled,
        })
    }
}
