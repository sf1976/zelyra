use super::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[test]
#[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_auth_cli197_test"]
fn advisory_decisions_release_locks_and_rollback_on_failure_unwind_and_deadline() {
    let url =
        std::env::var("ZELYRA_TEST_DATABASE_URL").expect("set the disposable test database URL");
    let parsed = url::Url::parse(&url).unwrap();
    assert_eq!(
        parsed.path(),
        "/zelyra_auth_cli197_test",
        "refuse a non-test database"
    );
    assert!(matches!(
        parsed.scheme(),
        "mariadb" | "mysql" | "postgres" | "postgresql"
    ));
    let postgres = is_postgres_url(&url);
    let apply = |sql: &str| {
        if postgres {
            apply_postgres(&url, sql).unwrap()
        } else {
            apply_mariadb(&url, sql).unwrap()
        }
    };
    apply("DROP TABLE IF EXISTS zelyra_advisory197; CREATE TABLE zelyra_advisory197 (id BIGINT PRIMARY KEY);");
    let insert = |transaction: &mut DecisionTransaction<'_>, id: i64| {
        transaction
            .execute(&Query {
                sql: "INSERT INTO zelyra_advisory197 (id) VALUES (:id)".into(),
                params: vec![("id".into(), QueryValue::Int(id))],
            })
            .map(|_| ())
    };
    let scope = "test:auth197:advisory";
    let default_isolation = if postgres {
        Some(
            execute_query(
                &url,
                "SELECT current_setting('default_transaction_isolation')",
                vec![],
            )
            .unwrap()
            .rows[0][0]
                .clone(),
        )
    } else {
        None
    };
    with_advisory_decision_transaction(&url, scope, |transaction| {
        if postgres {
            let isolation = transaction.execute(&Query {
                sql: "SELECT current_setting('transaction_isolation')".into(),
                params: vec![],
            })?;
            assert_eq!(isolation.rows[0][0], "read committed");
        }
        insert(transaction, 1)
    })
    .unwrap();
    let failure = with_advisory_decision_transaction(&url, scope, |transaction| {
        insert(transaction, 2)?;
        Err::<(), _>(DatabaseError {
            message: "injected rollback".into(),
        })
    })
    .unwrap_err();
    assert_eq!(failure.message, "injected rollback");
    let unwind = catch_unwind(AssertUnwindSafe(|| {
        with_advisory_decision_transaction::<()>(&url, scope, |transaction| {
            insert(transaction, 3)?;
            panic!("injected advisory transaction panic");
        })
    }));
    assert!(unwind.is_err());
    // Ignoring a statement error must not turn a poisoned transaction into a commit.
    let ignored = with_advisory_decision_transaction(&url, scope, |transaction| {
        insert(transaction, 4)?;
        let _ = transaction.execute(&Query {
            sql: "INSERT INTO zelyra_advisory197 (missing_column) VALUES (9)".into(),
            params: vec![],
        });
        Ok(())
    });
    assert!(ignored.is_err());
    let mut expired = None;
    let deadline = with_advisory_decision_transaction(&url, scope, |transaction| {
        insert(transaction, 5)?;
        expired = Some(set_query_deadline(
            Instant::now() - Duration::from_millis(1),
        ));
        Ok(())
    });
    drop(expired);
    assert!(deadline.is_err());
    // Reacquisition plus committed state checks catch leaked locks and connections.
    with_advisory_decision_transaction(&url, scope, |transaction| insert(transaction, 6)).unwrap();
    if let Some(default_isolation) = default_isolation {
        with_decision_transaction(&url, |transaction| {
            let isolation = transaction.execute(&Query {
                sql: "SELECT current_setting('transaction_isolation')".into(),
                params: vec![],
            })?;
            assert_eq!(isolation.rows[0][0], default_isolation);
            Ok(())
        })
        .unwrap();
    }
    let rows = execute_query(
        &url,
        "SELECT id FROM zelyra_advisory197 ORDER BY id",
        vec![],
    )
    .unwrap()
    .rows;
    assert_eq!(rows, [vec!["1".to_owned()], vec!["6".to_owned()]]);
    if !postgres {
        let name = mariadb_advisory_lock_name(&url, scope).unwrap();
        let status = execute_query(
            &url,
            "SELECT IS_FREE_LOCK(:name)",
            vec![("name".into(), QueryValue::String(name))],
        )
        .unwrap();
        assert_eq!(status.rows[0][0], "1");
    }
    let mut invoked = false;
    for scope in ["".to_owned(), "bad\nname".to_owned(), "x".repeat(4097)] {
        assert!(with_advisory_decision_transaction(&url, &scope, |_| {
            invoked = true;
            Ok(())
        })
        .is_err());
    }
    assert!(!invoked);
    apply("DROP TABLE zelyra_advisory197;");
}
