//! Transactional, idempotent event consumption for MariaDB and PostgreSQL.
//!
//! Inbox receipt and the caller's local mutation commit in one transaction.
//! This prevents duplicate local mutations, while external side effects still
//! require their own idempotency contract.

use crate::{
    execute_query, is_postgres_url, with_decision_transaction, DatabaseError, DecisionTransaction,
    Query, QueryValue,
};

const INBOX_TABLE: &str = "_zelyra_inbox";
const MAX_KEY_BYTES: usize = 128;

/// Outcome of processing a stable event key.
#[derive(Debug, PartialEq, Eq)]
pub enum InboxEventOutcome<T> {
    /// The handler ran and committed in the same transaction as the receipt.
    Processed(T),
    /// A committed receipt already existed, so the handler was skipped.
    Duplicate,
}

/// Create the private inbox receipt table. This is an explicit setup action.
pub fn ensure_inbox(database_url: &str) -> Result<(), DatabaseError> {
    let sql = if is_postgres_url(database_url) {
        format!(
            "CREATE TABLE IF NOT EXISTS \"{INBOX_TABLE}\" (\
                consumer_key VARCHAR({MAX_KEY_BYTES}) NOT NULL, \
                event_id VARCHAR({MAX_KEY_BYTES}) NOT NULL, \
                received_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT CURRENT_TIMESTAMP, \
                PRIMARY KEY (consumer_key, event_id)\
            )"
        )
    } else {
        format!(
            "CREATE TABLE IF NOT EXISTS `{INBOX_TABLE}` (\
                consumer_key VARCHAR({MAX_KEY_BYTES}) NOT NULL, \
                event_id VARCHAR({MAX_KEY_BYTES}) NOT NULL, \
                received_at TIMESTAMP(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3), \
                PRIMARY KEY (consumer_key, event_id)\
            ) ENGINE=InnoDB"
        )
    };
    execute_query(database_url, &sql, Vec::new()).map(|_| ())
}

/// Process one event at most once per consumer, atomically with local writes.
///
/// The inbox table must already exist. Keys are bounded ASCII identifiers and
/// are bound as SQL parameters. Handler errors roll back both the receipt and
/// all mutations performed through `transaction`.
pub fn process_event_once<T>(
    database_url: &str,
    consumer_key: &str,
    event_id: &str,
    operation: impl FnOnce(&mut DecisionTransaction<'_>) -> Result<T, DatabaseError>,
) -> Result<InboxEventOutcome<T>, DatabaseError> {
    validate_key("consumer key", consumer_key, true)?;
    validate_key("event id", event_id, false)?;
    let postgres = is_postgres_url(database_url);
    let insert_sql = if postgres {
        format!(
            "INSERT INTO \"{INBOX_TABLE}\" (consumer_key, event_id) \
             VALUES (:consumer_key, :event_id) \
             ON CONFLICT (consumer_key, event_id) DO NOTHING"
        )
    } else {
        format!(
            "INSERT IGNORE INTO `{INBOX_TABLE}` (consumer_key, event_id) \
             VALUES (:consumer_key, :event_id)"
        )
    };

    with_decision_transaction(database_url, |transaction| {
        let inserted = transaction.execute_insert_affected_rows(&Query {
            sql: insert_sql,
            params: vec![
                (
                    "consumer_key".into(),
                    QueryValue::String(consumer_key.to_owned()),
                ),
                ("event_id".into(), QueryValue::String(event_id.to_owned())),
            ],
        })?;
        match inserted {
            0 => Ok(InboxEventOutcome::Duplicate),
            1 => operation(transaction).map(InboxEventOutcome::Processed),
            _ => Err(DatabaseError {
                message: "inbox receipt insert affected an unexpected number of rows".into(),
            }),
        }
    })
}

fn validate_key(label: &str, key: &str, allow_dot: bool) -> Result<(), DatabaseError> {
    let valid_character = |byte: u8| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_') || (allow_dot && byte == b'.')
    };
    if key.is_empty() || key.len() > MAX_KEY_BYTES || !key.bytes().all(valid_character) {
        return Err(DatabaseError {
            message: format!(
                "inbox {label} must contain 1 to {MAX_KEY_BYTES} permitted ASCII characters"
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Barrier};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn inbox_keys_are_bounded_and_rejected_before_database_access() {
        let invalid = process_event_once::<()>(
            "postgresql://invalid@127.0.0.1:1/no_database",
            "bad/consumer",
            "event-1",
            |_| panic!("invalid keys must fail before opening a connection"),
        )
        .unwrap_err();
        assert!(invalid.message.contains("consumer key"));

        let invalid = process_event_once::<()>(
            "postgresql://invalid@127.0.0.1:1/no_database",
            "orders.v1",
            "event with spaces",
            |_| panic!("invalid keys must fail before opening a connection"),
        )
        .unwrap_err();
        assert!(invalid.message.contains("event id"));
    }

    #[test]
    #[ignore = "requires ZELYRA_TEST_DATABASE_URL pointing to a disposable MariaDB or PostgreSQL database"]
    fn inbox_receipt_and_local_mutation_are_atomic_and_idempotent() {
        let database_url =
            env::var("ZELYRA_TEST_DATABASE_URL").expect("disposable database URL required");
        if let Ok(event_id) = env::var("ZELYRA_INBOX_CRASH_EVENT_ID") {
            let table = env::var("ZELYRA_INBOX_EFFECT_TABLE")
                .expect("crash child requires the temporary effect table");
            ensure_inbox(&database_url).unwrap();
            let _: Result<InboxEventOutcome<()>, DatabaseError> =
                process_event_once(&database_url, "orders.v1", &event_id, |transaction| {
                    transaction.execute(&Query {
                        sql: format!("INSERT INTO {table} (event_id) VALUES (:event_id)"),
                        params: vec![("event_id".into(), QueryValue::String(event_id.clone()))],
                    })?;
                    std::process::abort();
                });
            panic!("crash injection child unexpectedly returned");
        }
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let table = format!("zelyra_inbox_effect_{suffix}");
        execute_query(
            &database_url,
            &format!("CREATE TABLE {table} (event_id VARCHAR(128) PRIMARY KEY NOT NULL)"),
            Vec::new(),
        )
        .unwrap();
        struct Cleanup<'a> {
            database_url: &'a str,
            table: String,
        }
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = execute_query(
                    self.database_url,
                    &format!("DROP TABLE {}", self.table),
                    Vec::new(),
                );
            }
        }
        let _cleanup = Cleanup {
            database_url: &database_url,
            table: table.clone(),
        };
        ensure_inbox(&database_url).unwrap();

        let crash_event_id = format!("crash-{suffix}");
        let crash_status = Command::new(env::current_exe().expect("test executable path"))
            .args([
                "--exact",
                "inbox::tests::inbox_receipt_and_local_mutation_are_atomic_and_idempotent",
                "--ignored",
            ])
            .env("ZELYRA_INBOX_CRASH_EVENT_ID", &crash_event_id)
            .env("ZELYRA_INBOX_EFFECT_TABLE", &table)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("crash injection child should start");
        assert!(!crash_status.success(), "crash injection child must abort");
        let crash_retry =
            process_event_once(&database_url, "orders.v1", &crash_event_id, |transaction| {
                transaction.execute(&Query {
                    sql: format!("INSERT INTO {table} (event_id) VALUES (:event_id)"),
                    params: vec![(
                        "event_id".into(),
                        QueryValue::String(crash_event_id.clone()),
                    )],
                })?;
                Ok(())
            })
            .unwrap();
        assert_eq!(crash_retry, InboxEventOutcome::Processed(()));

        let rollback =
            process_event_once(&database_url, "orders.v1", "rolled-back", |transaction| {
                transaction.execute(&Query {
                    sql: format!("INSERT INTO {table} (event_id) VALUES (:event_id)"),
                    params: vec![("event_id".into(), QueryValue::String("rolled-back".into()))],
                })?;
                Err::<(), _>(DatabaseError {
                    message: "injected handler failure".into(),
                })
            });
        assert!(rollback.is_err());

        let processed = process_event_once(&database_url, "orders.v1", "event-1", |transaction| {
            transaction.execute(&Query {
                sql: format!("INSERT INTO {table} (event_id) VALUES (:event_id)"),
                params: vec![("event_id".into(), QueryValue::String("event-1".into()))],
            })?;
            Ok("applied")
        })
        .unwrap();
        assert_eq!(processed, InboxEventOutcome::Processed("applied"));

        let duplicate = process_event_once(&database_url, "orders.v1", "event-1", |_| {
            Err::<(), _>(DatabaseError {
                message: "duplicate handler must not run".into(),
            })
        })
        .unwrap();
        assert_eq!(duplicate, InboxEventOutcome::Duplicate);

        let retry = process_event_once(&database_url, "orders.v1", "rolled-back", |transaction| {
            transaction.execute(&Query {
                sql: format!("INSERT INTO {table} (event_id) VALUES (:event_id)"),
                params: vec![("event_id".into(), QueryValue::String("rolled-back".into()))],
            })?;
            Ok("retried")
        })
        .unwrap();
        assert_eq!(retry, InboxEventOutcome::Processed("retried"));

        let workers = 8;
        let barrier = Arc::new(Barrier::new(workers));
        let deliveries = (0..workers)
            .map(|_| {
                let database_url = database_url.clone();
                let table = table.clone();
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    process_event_once(
                        &database_url,
                        "orders.v1",
                        "parallel-event",
                        |transaction| {
                            transaction.execute(&Query {
                                sql: format!("INSERT INTO {table} (event_id) VALUES (:event_id)"),
                                params: vec![(
                                    "event_id".into(),
                                    QueryValue::String("parallel-event".into()),
                                )],
                            })?;
                            Ok(())
                        },
                    )
                })
            })
            .collect::<Vec<_>>();
        let outcomes = deliveries
            .into_iter()
            .map(|delivery| {
                delivery
                    .join()
                    .expect("inbox delivery thread should not panic")
            })
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            outcomes
                .iter()
                .filter(|outcome| matches!(outcome, InboxEventOutcome::Processed(())))
                .count(),
            1
        );
        assert_eq!(
            outcomes
                .iter()
                .filter(|outcome| matches!(outcome, InboxEventOutcome::Duplicate))
                .count(),
            workers - 1
        );

        let effects = execute_query(
            &database_url,
            &format!("SELECT event_id FROM {table} ORDER BY event_id"),
            Vec::new(),
        )
        .unwrap();
        assert_eq!(effects.rows.len(), 4);
    }
}
