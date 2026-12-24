use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use uuid::Uuid;

use crate::sync::{Checkpoint, Origin, Pending};

pub(crate) struct SyncDb(pub(crate) Connection);

impl SyncDb {
    const SCHEMA_BIT: u32 = 2;

    pub(crate) fn ensure_schema(&mut self) -> Result<(), String> {
        self.0
            .busy_timeout(Duration::from_secs(2))
            .map_err(|error| error.to_string())?;
        self.0
            .execute_batch("pragma foreign_keys = on; pragma synchronous = normal;")
            .map_err(|error| error.to_string())?;
        let version: u32 = self
            .0
            .query_row("pragma user_version", [], |row| row.get(0))
            .map_err(|error| error.to_string())?;
        if version & Self::SCHEMA_BIT == 0 {
            self.0
                .execute_batch("pragma journal_mode = wal;")
                .map_err(|error| error.to_string())?;
            let transaction = self
                .0
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|error| error.to_string())?;
            let current: u32 = transaction
                .query_row("pragma user_version", [], |row| row.get(0))
                .map_err(|error| error.to_string())?;
            if current & Self::SCHEMA_BIT == 0 {
                Self::create_tables(&transaction)?;
                let next = current | Self::SCHEMA_BIT;
                transaction
                    .execute_batch(&format!("pragma user_version = {next};"))
                    .map_err(|error| error.to_string())?;
            }
            transaction.commit().map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub(crate) fn create_tables(connection: &Connection) -> Result<(), String> {
        connection
            .execute_batch(
                "create table if not exists profile_outbox (
                sequence integer primary key autoincrement,
                id text unique not null,
                profile_id text not null,
                server text not null,
                account_id text not null,
                value text not null
            );
            create index if not exists idx_profile_outbox_origin_seq
                on profile_outbox (server, account_id, sequence);
            create table if not exists profile_checkpoint (
                profile_id text not null, server text not null, account_id text not null,
                remote_revision integer not null, local_revision integer not null,
                deleted integer not null,
                primary key (profile_id, server, account_id)
            );",
            )
            .map_err(|error| error.to_string())
    }
}

pub(crate) struct SyncTx<'a>(pub(crate) &'a Transaction<'a>);

impl SyncTx<'_> {
    pub(crate) fn enqueue(&self, pending: &Pending) -> Result<(), String> {
        let value = serde_json::to_string(pending).map_err(|error| error.to_string())?;
        self.0
            .execute(
                "insert into profile_outbox (id, profile_id, server, account_id, value)
             values (?1, ?2, ?3, ?4, ?5) on conflict(id) do nothing",
                params![
                    pending.operation_id.to_string(),
                    pending.profile_id.to_string(),
                    pending.origin.server,
                    pending.origin.account.to_string(),
                    value
                ],
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub(crate) fn checkpoint(
        &self,
        origin: &Origin,
        profile: Uuid,
        remote: u64,
        local: u64,
        deleted: bool,
    ) -> Result<(), String> {
        self.0
            .execute(
                "insert into profile_checkpoint (profile_id,server,account_id,remote_revision,local_revision,deleted)
             values (?1,?2,?3,?4,?5,?6)
             on conflict(profile_id,server,account_id) do update set
             remote_revision=max(remote_revision,excluded.remote_revision),
             local_revision=max(local_revision,excluded.local_revision),
             deleted=case when excluded.remote_revision >= remote_revision then excluded.deleted else deleted end",
                params![
                    profile.to_string(),
                    origin.server,
                    origin.account.to_string(),
                    remote,
                    local,
                    deleted
                ],
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub(crate) fn state(
        &self,
        origin: &Origin,
        profile: Uuid,
    ) -> Result<Option<Checkpoint>, String> {
        self.0
            .query_row(
                "select remote_revision,local_revision,deleted from profile_checkpoint where profile_id=?1 and server=?2 and account_id=?3",
                params![profile.to_string(), origin.server, origin.account.to_string()],
                |row| {
                    Ok(Checkpoint {
                        profile_id: profile,
                        remote_revision: row.get(0)?,
                        local_revision: row.get(1)?,
                        deleted: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn entry(
        &self,
        origin: &Origin,
        operation: Uuid,
    ) -> Result<Option<Pending>, String> {
        let value: Option<String> = self
            .0
            .query_row(
                "select value from profile_outbox where id=?1 and server=?2 and account_id=?3",
                params![
                    operation.to_string(),
                    origin.server,
                    origin.account.to_string()
                ],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        match value {
            Some(value) => serde_json::from_str(&value)
                .map(Some)
                .map_err(|error| error.to_string()),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_ecs::record::Receipt;

    use super::*;
    use crate::sync_runtime::inventory::{Inventory, Load, run_load_for_test};
    use crate::sync_runtime::settlement::{
        Acknowledge, SaveConflict, run_acknowledge_for_test, run_save_conflict_for_test,
    };
    use crate::sync_runtime::transfer::{Seal, run_seal_for_test};
    use vmux_test::TestTempDir;

    struct Fixture {
        directory: TestTempDir,
        origin: Origin,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                directory: TestTempDir::new("vmux-account-store").unwrap(),
                origin: Origin {
                    server: "localhost:18788".into(),
                    account: Uuid::new_v4(),
                },
            }
        }

        fn open(&self) -> Connection {
            let mut db =
                SyncDb(Connection::open(self.directory.path().join("accounts.sqlite")).unwrap());
            db.ensure_schema().unwrap();
            db.0
        }

        fn enqueue(&self, profile: Uuid, revision: u64, name: &str) -> Uuid {
            let operation = Uuid::new_v4();
            let mut database = self.open();
            let transaction = database.transaction().unwrap();
            SyncTx(&transaction)
                .enqueue(&Pending {
                    operation_id: operation,
                    profile_id: profile,
                    origin: self.origin.clone(),
                    local_revision: revision,
                    name: Some(name.into()),
                    base_revision: None,
                    conflict: None,
                    conflicted: false,
                })
                .unwrap();
            transaction.commit().unwrap();
            operation
        }

        fn load(&self, after: u32, through: Option<u32>) -> crate::sync_runtime::inventory::Loaded {
            run_load_for_test(Load {
                data: self.directory.path().to_path_buf(),
                origin: self.origin.clone(),
                inventory: Inventory {
                    id: Uuid::new_v4(),
                    after,
                    through,
                },
            })
            .unwrap()
        }

        fn seal(&self, operation: Uuid, revision: u64) -> Result<Pending, String> {
            run_seal_for_test(Seal {
                data: self.directory.path().to_path_buf(),
                origin: self.origin.clone(),
                operation,
                revision,
            })
        }

        fn acknowledge(&self, receipt: Receipt) -> Checkpoint {
            run_acknowledge_for_test(Acknowledge {
                data: self.directory.path().to_path_buf(),
                origin: self.origin.clone(),
                receipt,
            })
            .unwrap()
        }
    }

    #[test]
    fn acknowledged_writes_advance_the_next_base_without_rewriting_a_lost_ack_replay() {
        let fixture = Fixture::new();
        let profile = Uuid::new_v4();
        let first = fixture.enqueue(profile, 3, "First");
        fixture.seal(first, 0).unwrap();
        let later = fixture.enqueue(profile, 4, "Later edit during send");
        let replay = fixture.seal(first, 99).unwrap();
        assert_eq!(replay.base_revision, Some(0));
        assert_eq!(replay.name.as_deref(), Some("First"));
        let receipt = Receipt {
            operation_id: first,
            entity_id: profile,
            revision: 1,
        };
        fixture.acknowledge(receipt);
        assert!(fixture.seal(later, 0).is_err());
        let sent = fixture.seal(later, 1).unwrap();
        let loaded = fixture.load(0, None);
        assert_eq!(loaded.pending.len(), 1);
        assert_eq!(loaded.pending[0].1.operation_id, later);
        assert_eq!(sent.name.as_deref(), Some("Later edit during send"));
        assert_eq!(loaded.checkpoints[0].local_revision, 3);
    }

    #[test]
    fn old_acknowledgements_cannot_resurrect_a_newer_durable_remote_tombstone() {
        let fixture = Fixture::new();
        let profile = Uuid::new_v4();
        let operation = fixture.enqueue(profile, 3, "Before deletion");
        fixture.seal(operation, 0).unwrap();
        let mut database = fixture.open();
        let transaction = database.transaction().unwrap();
        SyncTx(&transaction)
            .checkpoint(&fixture.origin, profile, 2, 4, true)
            .unwrap();
        transaction.commit().unwrap();
        fixture.acknowledge(Receipt {
            operation_id: operation,
            entity_id: profile,
            revision: 1,
        });
        let loaded = fixture.load(0, None);
        assert!(loaded.pending.is_empty());
        assert_eq!(loaded.checkpoints.len(), 1);
        assert!(loaded.checkpoints[0].deleted);
        assert_eq!(loaded.checkpoints[0].remote_revision, 2);
        assert_eq!(loaded.checkpoints[0].local_revision, 4);
    }

    #[test]
    fn bounded_inventory_reaches_later_profiles_and_keeps_its_captured_boundary() {
        let fixture = Fixture::new();
        let blocked = Uuid::new_v4();
        let mut expected = Vec::new();
        for revision in 1..=20 {
            expected.push(fixture.enqueue(blocked, revision, "Blocked profile"));
        }
        run_save_conflict_for_test(SaveConflict {
            data: fixture.directory.path().to_path_buf(),
            origin: fixture.origin.clone(),
            operation: expected[0],
            current: None,
        })
        .unwrap();
        for _ in 0..13 {
            expected.push(fixture.enqueue(Uuid::new_v4(), 1, "Unrelated profile"));
        }
        let first = fixture.load(0, None);
        assert!(first.pending[0].1.conflicted);
        assert!(first.pending.len() <= 16);
        let appended = fixture.enqueue(Uuid::new_v4(), 1, "Appended during inventory");
        let through = first.through;
        let mut next = first.next;
        let mut received: Vec<_> = first
            .pending
            .iter()
            .map(|(_, entry)| entry.operation_id)
            .collect();
        while let Some(after) = next {
            let page = fixture.load(after, Some(through));
            assert!(page.pending.len() <= 16);
            received.extend(page.pending.iter().map(|(_, entry)| entry.operation_id));
            next = page.next;
        }
        assert_eq!(received, expected);
        assert!(!received.contains(&appended));
        let later = fixture.load(through, None);
        assert_eq!(later.pending.len(), 1);
        assert_eq!(later.pending[0].1.operation_id, appended);
    }

    #[test]
    fn connection_enables_wal_normal_sync_and_outbox_origin_index() {
        let fixture = Fixture::new();
        let connection = fixture.open();
        let journal_mode: String = connection
            .query_row("pragma journal_mode", [], |row| row.get(0))
            .unwrap();
        let synchronous: i64 = connection
            .query_row("pragma synchronous", [], |row| row.get(0))
            .unwrap();
        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
        assert_eq!(synchronous, 1);

        let mut plan = connection
            .prepare(
                "explain query plan select sequence, value from profile_outbox where server=?1 and account_id=?2 and sequence>?3 and sequence<=?4 order by sequence limit 17",
            )
            .unwrap();
        let details: Vec<String> = plan
            .query_map(params!["s", "a", 0u32, 10u32], |row| {
                row.get::<_, String>(3)
            })
            .unwrap()
            .map(|row| row.unwrap())
            .collect();
        assert!(
            details
                .iter()
                .any(|detail| detail.contains("idx_profile_outbox_origin_seq")),
            "expected composite outbox index in query plan, got {details:?}"
        );
    }
}
