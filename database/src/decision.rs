//! A scoped decision-making transaction with backend-neutral query results.
use super::*;

trait Executor: Send {
    fn allows_generated_audit_init(&self) -> bool {
        false
    }
    fn execute(&mut self, query: &Query) -> Result<QueryResult, DatabaseError>;
    fn execute_insert_affected_rows(&mut self, query: &Query) -> Result<u64, DatabaseError>;
    fn execute_write_affected_rows(&mut self, query: &Query) -> Result<u64, DatabaseError>;
}

/// One borrowed connection. This handle cannot escape the transaction closure.
pub struct DecisionTransaction<'a> {
    executor: &'a mut dyn Executor,
    failed: Option<DatabaseError>,
}
impl DecisionTransaction<'_> {
    pub fn execute(&mut self, query: &Query) -> Result<QueryResult, DatabaseError> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        let result = remaining_query_budget().and_then(|_| {
            let command = sql::analyze_table_access(&query.sql, &[]).0;
            let audit_init = self.executor.allows_generated_audit_init()
                && query.sql.trim().eq_ignore_ascii_case("SET @zelyra_prev_hash = '';");
            if command.is_none() && !audit_init {
                return Err(DatabaseError { message: "decision transactions accept only validated SELECT/INSERT/UPDATE/DELETE statements; transaction control and implicit-commit DDL are not allowed".into() });
            }
            self.executor.execute(query)
        });
        if let Err(error) = &result {
            self.failed = Some(error.clone());
        }
        result
    }

    /// Execute a validated INSERT and return its affected row count. This is
    /// useful for atomic idempotency keys where zero means a duplicate and one
    /// means this transaction claimed the key.
    pub fn execute_insert_affected_rows(&mut self, query: &Query) -> Result<u64, DatabaseError> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        let result = remaining_query_budget().and_then(|_| {
            let command = sql::analyze_table_access(&query.sql, &[]).0;
            if command != Some("INSERT") {
                return Err(DatabaseError {
                    message: "insert row counts require one validated INSERT statement".into(),
                });
            }
            self.executor.execute_insert_affected_rows(query)
        });
        if let Err(error) = &result {
            self.failed = Some(error.clone());
        }
        result
    }

    /// Execute one validated INSERT, UPDATE, or DELETE and return its affected
    /// row count inside the current transaction.
    pub fn execute_write_affected_rows(&mut self, query: &Query) -> Result<u64, DatabaseError> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        let result = remaining_query_budget().and_then(|_| {
            let command = sql::analyze_table_access(&query.sql, &[]).0;
            if !matches!(command, Some("INSERT" | "UPDATE" | "DELETE")) {
                return Err(DatabaseError {
                    message:
                        "write row counts require one validated INSERT, UPDATE, or DELETE statement"
                            .into(),
                });
            }
            self.executor.execute_write_affected_rows(query)
        });
        if let Err(error) = &result {
            self.failed = Some(error.clone());
        }
        result
    }
}
impl Executor for MariaDbTransaction<'_> {
    fn allows_generated_audit_init(&self) -> bool {
        true
    }
    fn execute(&mut self, query: &Query) -> Result<QueryResult, DatabaseError> {
        MariaDbTransaction::execute(self, query)
    }

    fn execute_insert_affected_rows(&mut self, query: &Query) -> Result<u64, DatabaseError> {
        self.execute_insert_affected_rows(query)
    }

    fn execute_write_affected_rows(&mut self, query: &Query) -> Result<u64, DatabaseError> {
        self.execute_write_affected_rows(query)
    }
}

/// Run conditional reads/writes on one connection; Ok commits, Err rolls back.
/// An expired request deadline prevents commit. No statement is retried.
pub fn with_decision_transaction<T>(
    database_url: &str,
    operation: impl FnOnce(&mut DecisionTransaction<'_>) -> Result<T, DatabaseError>,
) -> Result<T, DatabaseError> {
    remaining_query_budget()?;
    if !is_postgres_url(database_url) {
        return with_mariadb_transaction(database_url, |transaction| {
            let value = run_operation(transaction, operation)?;
            remaining_query_budget()?;
            Ok(value)
        });
    }
    with_postgres_decision_transaction(database_url, false, operation)
}

/// Serialize a trusted application mutation in one database scope. The lock
/// covers commit/rollback and needs no lock table or additional connection.
/// PostgreSQL uses READ COMMITTED so reads after a contended lock see commits
/// from the previous holder even if the server default is REPEATABLE READ.
pub fn with_advisory_decision_transaction<T>(
    database_url: &str,
    scope: &str,
    operation: impl FnOnce(&mut DecisionTransaction<'_>) -> Result<T, DatabaseError>,
) -> Result<T, DatabaseError> {
    if scope.is_empty() || scope.len() > 4096 || scope.chars().any(char::is_control) {
        return Err(DatabaseError {
            message: "advisory transaction scope must contain 1 to 4096 non-control bytes".into(),
        });
    }
    remaining_query_budget()?;
    if !is_postgres_url(database_url) {
        let name = mariadb_advisory_lock_name(database_url, scope)?;
        let wait_seconds = MariaDbTimeouts::from_env()?.query_seconds;
        return with_mariadb_advisory_transaction(
            database_url,
            &name,
            wait_seconds,
            |transaction| run_operation(transaction, operation),
        );
    }
    let digest = Sha256::digest(scope.as_bytes());
    let mut key = [0; 8];
    key.copy_from_slice(&digest[..8]);
    let key = i64::from_be_bytes(key);
    with_postgres_decision_transaction(database_url, true, |transaction| {
        transaction.execute(&Query {
            sql: "SELECT 1 AS locked FROM pg_advisory_xact_lock(:zelyra_lock_key)".into(),
            params: vec![("zelyra_lock_key".into(), QueryValue::Int(key))],
        })?;
        operation(transaction)
    })
}

fn with_postgres_decision_transaction<T>(
    database_url: &str,
    read_committed: bool,
    operation: impl FnOnce(&mut DecisionTransaction<'_>) -> Result<T, DatabaseError>,
) -> Result<T, DatabaseError> {
    let settings = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let pool = postgres_pool(database_url, settings, tls)?;
    let wait = postgres_pool_wait_timeout(settings)?;
    match &pool {
        PostgresPool::Plain(pool) => {
            let mut client = pool.get_timeout(wait).map_err(postgres_pool_error)?;
            on_postgres_client(&mut client, settings, read_committed, operation)
        }
        PostgresPool::Tls(pool) => {
            let mut client = pool.get_timeout(wait).map_err(postgres_pool_error)?;
            on_postgres_client(&mut client, settings, read_committed, operation)
        }
    }
}

/// Run conditional reads/writes on one connection and ALWAYS roll back.
/// Used by `zelyra test` to isolate `uses Database` tests without persisting mutations.
pub fn with_rollback_transaction<T>(
    database_url: &str,
    operation: impl FnOnce(&mut DecisionTransaction<'_>) -> Result<T, DatabaseError>,
) -> Result<T, DatabaseError> {
    const ROLLBACK_SENTINEL: &str = "__zelyra_test_rollback_sandbox__";
    remaining_query_budget()?;
    if !is_postgres_url(database_url) {
        let mut captured: Option<T> = None;
        let outcome = with_mariadb_transaction(database_url, |transaction| {
            let value = run_operation(transaction, operation)?;
            captured = Some(value);
            Err::<(), DatabaseError>(DatabaseError {
                message: ROLLBACK_SENTINEL.into(),
            })
        });
        return match outcome {
            Err(error) if error.message == ROLLBACK_SENTINEL => Ok(captured
                .expect("rollback sentinel is only returned after capturing operation result")),
            Err(error) => Err(error),
            Ok(()) => unreachable!("rollback transaction must never commit"),
        };
    }
    let settings = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let pool = postgres_pool(database_url, settings, tls)?;
    let wait = postgres_pool_wait_timeout(settings)?;
    match &pool {
        PostgresPool::Plain(pool) => {
            let mut client = pool.get_timeout(wait).map_err(postgres_pool_error)?;
            on_postgres_client_rollback(&mut client, settings, operation)
        }
        PostgresPool::Tls(pool) => {
            let mut client = pool.get_timeout(wait).map_err(postgres_pool_error)?;
            on_postgres_client_rollback(&mut client, settings, operation)
        }
    }
}

fn run_operation<T>(
    executor: &mut dyn Executor,
    operation: impl FnOnce(&mut DecisionTransaction<'_>) -> Result<T, DatabaseError>,
) -> Result<T, DatabaseError> {
    let mut transaction = DecisionTransaction {
        executor,
        failed: None,
    };
    let result = operation(&mut transaction);
    match transaction.failed {
        Some(error) => Err(error),
        None => result,
    }
}

struct PostgresDecision<'a> {
    transaction: postgres::Transaction<'a>,
    settings: MariaDbTimeouts,
}
impl PostgresDecision<'_> {
    fn set_timeout(&mut self) -> Result<(), DatabaseError> {
        let millis = postgres_statement_timeout_millis(self.settings)?;
        self.transaction
            .batch_execute(&format!("SET LOCAL statement_timeout = {millis}"))
            .map_err(postgres_driver_error)
    }
}
impl Executor for PostgresDecision<'_> {
    fn execute(&mut self, query: &Query) -> Result<QueryResult, DatabaseError> {
        self.set_timeout()?;
        let (sql, params) = prepare_postgres_query(query)?;
        execute_prepared_postgres_query(&mut self.transaction, &sql, &params, None, None)
            .map(|(result, _)| result)
    }

    fn execute_insert_affected_rows(&mut self, query: &Query) -> Result<u64, DatabaseError> {
        self.set_timeout()?;
        let (sql, params) = prepare_postgres_query(query)?;
        let params = params
            .iter()
            .map(|parameter| parameter.as_ref() as &(dyn PostgresToSql + Sync))
            .collect::<Vec<_>>();
        self.transaction
            .execute(&sql, &params)
            .map_err(postgres_driver_error)
    }

    fn execute_write_affected_rows(&mut self, query: &Query) -> Result<u64, DatabaseError> {
        self.set_timeout()?;
        let (sql, params) = prepare_postgres_query(query)?;
        let params = params
            .iter()
            .map(|parameter| parameter.as_ref() as &(dyn PostgresToSql + Sync))
            .collect::<Vec<_>>();
        self.transaction
            .execute(&sql, &params)
            .map_err(postgres_driver_error)
    }
}
fn on_postgres_client<T>(
    client: &mut PostgresClient,
    settings: MariaDbTimeouts,
    read_committed: bool,
    operation: impl FnOnce(&mut DecisionTransaction<'_>) -> Result<T, DatabaseError>,
) -> Result<T, DatabaseError> {
    remaining_query_budget()?;
    let mut executor = PostgresDecision {
        transaction: if read_committed {
            client
                .build_transaction()
                .isolation_level(postgres::IsolationLevel::ReadCommitted)
                .start()
        } else {
            client.transaction()
        }
        .map_err(postgres_driver_error)?,
        settings,
    };
    let value = run_operation(&mut executor, operation)?;
    executor.set_timeout()?;
    executor
        .transaction
        .commit()
        .map_err(postgres_driver_error)?;
    Ok(value)
    // postgres::Transaction rolls back on every uncommitted Drop, including unwind.
}

fn on_postgres_client_rollback<T>(
    client: &mut PostgresClient,
    settings: MariaDbTimeouts,
    operation: impl FnOnce(&mut DecisionTransaction<'_>) -> Result<T, DatabaseError>,
) -> Result<T, DatabaseError> {
    remaining_query_budget()?;
    let mut executor = PostgresDecision {
        transaction: client.transaction().map_err(postgres_driver_error)?,
        settings,
    };
    let value = run_operation(&mut executor, operation)?;
    executor
        .transaction
        .rollback()
        .map_err(postgres_driver_error)?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    struct InsertCounter {
        calls: usize,
        affected_rows: u64,
    }

    impl Executor for InsertCounter {
        fn execute(&mut self, _query: &Query) -> Result<QueryResult, DatabaseError> {
            Ok(QueryResult::default())
        }

        fn execute_insert_affected_rows(&mut self, _query: &Query) -> Result<u64, DatabaseError> {
            self.calls += 1;
            Ok(self.affected_rows)
        }

        fn execute_write_affected_rows(&mut self, _query: &Query) -> Result<u64, DatabaseError> {
            self.calls += 1;
            Ok(self.affected_rows)
        }
    }

    #[test]
    fn affected_row_api_accepts_only_insert_and_poisons_after_rejection() {
        let mut executor = InsertCounter {
            calls: 0,
            affected_rows: 1,
        };
        {
            let mut transaction = DecisionTransaction {
                executor: &mut executor,
                failed: None,
            };
            let update = transaction
                .execute_insert_affected_rows(&Query {
                    sql: "UPDATE customers SET name = :name".into(),
                    params: vec![("name".into(), QueryValue::String("changed".into()))],
                })
                .unwrap_err();
            assert!(update.message.contains("validated INSERT"));

            let insert = transaction
                .execute_insert_affected_rows(&Query {
                    sql: "INSERT INTO customers (name) VALUES (:name)".into(),
                    params: vec![("name".into(), QueryValue::String("new".into()))],
                })
                .unwrap_err();
            assert_eq!(insert, update);
        }
        assert_eq!(executor.calls, 0);
    }

    #[test]
    fn write_affected_row_api_accepts_delete_and_rejects_select() {
        let mut executor = InsertCounter {
            calls: 0,
            affected_rows: 3,
        };
        let mut transaction = DecisionTransaction {
            executor: &mut executor,
            failed: None,
        };
        let deleted = transaction
            .execute_write_affected_rows(&Query {
                sql: "DELETE FROM delivery_events WHERE received_at < :before".into(),
                params: vec![("before".into(), QueryValue::Timestamp(1_800_000_000_000))],
            })
            .unwrap();
        assert_eq!(deleted, 3);
        drop(transaction);
        assert_eq!(executor.calls, 1);

        let mut executor = InsertCounter {
            calls: 0,
            affected_rows: 0,
        };
        let mut transaction = DecisionTransaction {
            executor: &mut executor,
            failed: None,
        };
        let select = transaction
            .execute_write_affected_rows(&Query {
                sql: "SELECT fingerprint FROM delivery_events".into(),
                params: Vec::new(),
            })
            .unwrap_err();
        assert!(select.message.contains("INSERT, UPDATE, or DELETE"));
        drop(transaction);
        assert_eq!(executor.calls, 0);
    }

    #[test]
    fn expired_decision_deadline_rejects_before_connection_access() {
        let _deadline = set_query_deadline(Instant::now() - Duration::from_millis(1));
        let result =
            with_decision_transaction::<()>("postgres://invalid@127.0.0.1:1/no_database", |_| {
                panic!("must not run")
            });
        assert!(result.unwrap_err().message.contains("deadline"));

        let rollback_result =
            with_rollback_transaction::<()>("postgres://invalid@127.0.0.1:1/no_database", |_| {
                panic!("must not run")
            });
        assert!(rollback_result.unwrap_err().message.contains("deadline"));
    }

    #[test]
    #[ignore = "requires DATABASE_URL identifying a disposable test database"]
    fn decision_transactions_commit_rollback_unwind_and_deadline_on_native_backend() {
        let url = env::var("DATABASE_URL").expect("disposable DATABASE_URL required");
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let table = format!("zelyra_decision_{suffix}");
        execute_query(
            &url,
            &format!("CREATE TABLE {table} (id BIGINT PRIMARY KEY, value BIGINT NOT NULL)"),
            Vec::new(),
        )
        .unwrap();
        struct Cleanup<'a> {
            url: &'a str,
            table: String,
        }
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = execute_query(self.url, &format!("DROP TABLE {}", self.table), Vec::new());
            }
        }
        let _cleanup = Cleanup {
            url: &url,
            table: table.clone(),
        };
        execute_query(
            &url,
            &format!("INSERT INTO {table} (id,value) VALUES (1,0)"),
            Vec::new(),
        )
        .unwrap();
        let update = |value| Query {
            sql: format!("UPDATE {table} SET value=:value WHERE id=1"),
            params: vec![("value".into(), QueryValue::Int(value))],
        };
        let read = || {
            execute_query(
                &url,
                &format!("SELECT value FROM {table} WHERE id=1"),
                Vec::new(),
            )
            .unwrap()
            .rows[0][0]
                .clone()
        };
        with_decision_transaction(&url, |transaction| {
            let selected = transaction.execute(&Query {
                sql: format!("SELECT value FROM {table} WHERE id=1 FOR UPDATE"),
                params: Vec::new(),
            })?;
            assert_eq!(selected.rows, [vec!["0".to_owned()]]);
            assert_eq!(selected.nulls, [vec![false]]);
            transaction.execute(&update(1))?;
            let selected = transaction.execute(&Query {
                sql: format!("SELECT value FROM {table} WHERE id=1"),
                params: Vec::new(),
            })?;
            assert_eq!(
                selected.rows,
                [vec!["1".to_owned()]],
                "read must see the same transaction's write"
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(read(), "1");
        let denied = with_decision_transaction::<()>(&url, |transaction| {
            transaction.execute(&update(2))?;
            Err(DatabaseError {
                message: "decision denied".into(),
            })
        });
        assert_eq!(denied.unwrap_err().message, "decision denied");
        assert_eq!(read(), "1");
        let sql_failure = with_decision_transaction::<()>(&url, |transaction| {
            transaction.execute(&update(3))?;
            transaction.execute(&Query {
                sql: format!("INSERT INTO {table} (id,value) VALUES (1,99)"),
                params: Vec::new(),
            })?;
            Ok(())
        });
        assert!(sql_failure.is_err());
        assert_eq!(read(), "1");
        assert!(catch_unwind(AssertUnwindSafe(|| {
            let _ = with_decision_transaction::<()>(&url, |transaction| {
                transaction.execute(&update(4))?;
                panic!("controlled transaction unwind");
            });
        }))
        .is_err());
        assert_eq!(
            read(),
            "1",
            "unwind must not leak a transaction into the pool"
        );
        let expired = {
            let _deadline = set_query_deadline(Instant::now() + Duration::from_millis(250));
            with_decision_transaction(&url, |transaction| {
                transaction.execute(&update(5))?;
                std::thread::sleep(Duration::from_millis(300));
                Ok(())
            })
        };
        assert!(expired.unwrap_err().message.contains("deadline"));
        assert_eq!(read(), "1");
        let expired_statement = {
            let _deadline = set_query_deadline(Instant::now() + Duration::from_millis(250));
            with_decision_transaction(&url, |transaction| {
                transaction.execute(&update(6))?;
                std::thread::sleep(Duration::from_millis(300));
                transaction.execute(&update(7))
            })
        };
        assert!(expired_statement.unwrap_err().message.contains("deadline"));
        assert_eq!(read(), "1");
        let swallowed = with_decision_transaction(&url, |transaction| {
            transaction.execute(&update(9))?;
            let _ignored = transaction.execute(&Query {
                sql: format!("INSERT INTO {table} (id,value) VALUES (1,99)"),
                params: Vec::new(),
            });
            Ok(())
        });
        assert!(
            swallowed.is_err(),
            "a swallowed SQL error must poison the decision transaction"
        );
        assert_eq!(read(), "1");
        for control in [
            "COMMIT".to_owned(),
            "ROLLBACK".to_owned(),
            format!("ALTER TABLE {table} ADD COLUMN escaped BIGINT"),
            "SET autocommit=1".to_owned(),
        ] {
            let escaped = with_decision_transaction(&url, |transaction| {
                transaction.execute(&update(10))?;
                let _ignored = transaction.execute(&Query {
                    sql: control.clone(),
                    params: Vec::new(),
                });
                Ok(())
            });
            assert!(
                escaped.is_err(),
                "transaction control/DDL must not escape the closure"
            );
            assert_eq!(read(), "1");
        }
        if is_postgres_url(&url) {
            let started = Instant::now();
            let slow = {
                let _deadline = set_query_deadline(Instant::now() + Duration::from_millis(250));
                with_decision_transaction(&url, |transaction| {
                    transaction.execute(&update(11))?;
                    transaction.execute(&Query {
                        sql: "SELECT pg_sleep(2)".into(),
                        params: Vec::new(),
                    })
                })
            };
            assert!(slow.is_err());
            assert!(
                started.elapsed() < Duration::from_secs(1),
                "PG statement timeout must cancel the long query"
            );
            assert_eq!(read(), "1");
        }
        with_decision_transaction(&url, |transaction| {
            transaction.execute(&update(8))?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            read(),
            "8",
            "pool must remain reusable after rollback/unwind/deadline"
        );
        println!("native decisions: commit, same-connection visibility, denied decision, SQL error, unwind, pre-statement/pre-commit deadline and reuse passed");
    }
}
