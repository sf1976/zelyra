//! Named locks around committed application transactions.
use super::*;

struct AdvisoryTransactionGuard<'a> {
    connection: &'a mut ManagedMariaDbConnection,
    lock_name: &'a str,
    started: bool,
    finished: bool,
}

impl Drop for AdvisoryTransactionGuard<'_> {
    fn drop(&mut self) {
        if self.started && !self.finished {
            self.connection.discard = true;
            let _ = self.connection.connection.query_drop("ROLLBACK");
        }
        let released = self
            .connection
            .connection
            .exec_first::<i64, _, _>("SELECT RELEASE_LOCK(?)", (self.lock_name,));
        if !matches!(released, Ok(Some(1))) {
            self.connection.discard = true;
        }
    }
}

/// Run one MariaDB transaction under a connection-owned advisory lock.
/// Commit/rollback happens before unlocking, including on errors and unwind.
/// This works with a one-connection pool; no extra connection is acquired.
pub fn with_mariadb_advisory_transaction<T>(
    database_url: &str,
    lock_name: &str,
    wait_seconds: u32,
    operation: impl FnOnce(&mut MariaDbTransaction<'_>) -> Result<T, DatabaseError>,
) -> Result<T, DatabaseError> {
    if lock_name.is_empty() || lock_name.len() > 64 || lock_name.chars().any(char::is_control) {
        return Err(DatabaseError {
            message: "MariaDB advisory lock name must contain 1 to 64 non-control bytes".into(),
        });
    }
    remaining_query_budget()?;
    let settings = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let pool = mariadb_pool(database_url, settings, tls)?;
    let mut connection = acquire_mariadb_connection(&pool, settings)?;
    let remaining = remaining_query_budget()?;
    let wait_seconds = remaining.map_or(wait_seconds, |budget| {
        wait_seconds.min(budget.as_secs().min(u64::from(u32::MAX)) as u32)
    });
    let acquired: Option<i64> = match connection
        .connection
        .exec_first("SELECT GET_LOCK(?, ?)", (lock_name, wait_seconds))
    {
        Ok(value) => value,
        Err(error) => {
            connection.discard = true;
            return Err(mariadb_driver_error(error));
        }
    };
    if acquired != Some(1) {
        return Err(DatabaseError {
            message: "timed out waiting for the MariaDB advisory lock".into(),
        });
    }
    let mysql = connection.mysql;
    let mut guard = AdvisoryTransactionGuard {
        connection: &mut connection,
        lock_name,
        started: false,
        finished: false,
    };
    if let Err(error) = guard.connection.connection.query_drop("START TRANSACTION") {
        guard.connection.discard = true;
        return Err(mariadb_driver_error(error));
    }
    guard.started = true;
    let value = {
        let mut transaction = MariaDbTransaction {
            connection: &mut guard.connection.connection,
            mysql,
            settings,
        };
        operation(&mut transaction)?
    };
    remaining_query_budget()?;
    if QUERY_DEADLINE.with(Cell::get).is_some() {
        let reset_timeout = mysql_timeout_statement(mysql, f64::from(settings.query_seconds))?;
        guard
            .connection
            .connection
            .query_drop(reset_timeout)
            .map_err(mariadb_driver_error)?;
    }
    guard
        .connection
        .connection
        .query_drop("COMMIT")
        .map_err(mariadb_driver_error)?;
    guard.finished = true;
    Ok(value)
}

/// Produces a stable per-database lock name that coordinates connections
/// through DNS/IP aliases without embedding the database URL or credentials.
pub fn mariadb_advisory_lock_name(
    database_url: &str,
    scope: &str,
) -> Result<String, DatabaseError> {
    if scope.is_empty() || scope.chars().any(char::is_control) {
        return Err(DatabaseError {
            message:
                "MariaDB advisory lock scope must be non-empty and contain no control characters"
                    .into(),
        });
    }
    let connection = parse_mariadb_url(database_url)?;
    let database = connection.database.to_ascii_lowercase();
    let mut input = database.into_bytes();
    input.push(0);
    input.extend_from_slice(scope.as_bytes());
    let digest = Sha256::digest(input);
    let digest = format!("{digest:x}");
    Ok(format!("zelyra:app:{}", &digest[..52]))
}

#[cfg(test)]
mod tests;
