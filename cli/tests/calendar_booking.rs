//! Calendar compiler integration and real-backend reservation acceptance.
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use blake2::{Blake2s256, Digest};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Arc, Barrier},
    thread,
};
use zelyra_database::QueryValue;
use zelyra_runtime::{execute_api_function_with_capabilities_and_policies, RuntimeError, Value};

struct FixedCalendarClock(i64);

impl zelyra_runtime::HostServices for FixedCalendarClock {
    fn unix_time_millis(&self) -> Result<i64, String> {
        Ok(self.0)
    }

    fn environment_variable(&self, _name: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn fill_random(&self, output: &mut [u8]) -> Result<(), String> {
        output.fill(0);
        Ok(())
    }
}

struct ExpiringClock {
    calls: std::sync::atomic::AtomicUsize,
    now: i64,
}

impl zelyra_runtime::HostServices for ExpiringClock {
    fn unix_time_millis(&self) -> Result<i64, String> {
        let call = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(self.now + if call == 0 { 0 } else { HOUR })
    }
    fn environment_variable(&self, _name: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn fill_random(&self, output: &mut [u8]) -> Result<(), String> {
        zelyra_runtime::HostServices::fill_random(&zelyra_runtime::SystemHostServices, output)
    }
    fn validate_database_storage(
        &self,
        url: &str,
        schema: &zelyra_database::Schema,
    ) -> Result<(), String> {
        zelyra_runtime::HostServices::validate_database_storage(
            &zelyra_runtime::SystemHostServices,
            url,
            schema,
        )
    }
    fn execute_database_query(
        &self,
        url: &str,
        query: &zelyra_database::Query,
    ) -> Result<zelyra_database::QueryResult, String> {
        zelyra_runtime::HostServices::execute_database_query(
            &zelyra_runtime::SystemHostServices,
            url,
            query,
        )
    }
    fn execute_database_batch(
        &self,
        url: &str,
        queries: &[zelyra_database::Query],
        transaction: bool,
    ) -> Result<Vec<zelyra_database::QueryResult>, String> {
        zelyra_runtime::HostServices::execute_database_batch(
            &zelyra_runtime::SystemHostServices,
            url,
            queries,
            transaction,
        )
    }
    fn run_database_transaction(
        &self,
        url: &str,
        operation: &mut zelyra_runtime::DatabaseTransactionOperation<'_>,
    ) -> Result<(), String> {
        zelyra_runtime::HostServices::run_database_transaction(
            &zelyra_runtime::SystemHostServices,
            url,
            operation,
        )
    }
}

fn binary() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_zelyra"))
}
fn run(arguments: &[&str]) -> Output {
    Command::new(binary()).args(arguments).output().unwrap()
}
fn post_json(address: std::net::SocketAddr, path: &str, payload: serde_json::Value) -> String {
    use std::io::{Read, Write};
    let body = payload.to_string();
    let mut stream =
        std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(5)).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    write!(stream, "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}
fn temporary_directory(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("zelyra-calendar-{}-{name}", std::process::id()))
}

fn run_public_calendar_browser(
    address: std::net::SocketAddr,
    action: &str,
    body: serde_json::Value,
) -> Option<serde_json::Value> {
    if std::env::var("ZELYRA_CALENDAR_PUBLIC_BROWSER_E2E").as_deref() != Ok("1") {
        return None;
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../editor/tests/calendar-public-api-browser-e2e.mjs");
    let mut child = Command::new("node")
        .arg(script)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start Chromium public calendar acceptance");
    serde_json::to_writer(
        child.stdin.as_mut().expect("browser test stdin"),
        &serde_json::json!({
            "base_url": format!("http://{address}"),
            "action": action,
            "body": body,
        }),
    )
    .expect("write browser acceptance input");
    child.stdin.take();
    let output = child
        .wait_with_output()
        .expect("wait for Chromium public calendar acceptance");
    assert!(
        output.status.success(),
        "public calendar browser acceptance failed (action {action}): {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(
        serde_json::from_slice(&output.stdout)
            .expect("browser acceptance emits only a result summary"),
    )
}

fn run_calendar_admin_browser(
    address: std::net::SocketAddr,
    session: &str,
    denied_session: &str,
    mode: &str,
) -> Option<serde_json::Value> {
    if std::env::var("ZELYRA_CALENDAR_ADMIN_BROWSER_E2E").as_deref() != Ok("1") {
        return None;
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../editor/tests/calendar-schedule-admin-browser-e2e.mjs");
    let mut child = Command::new("node")
        .arg(script)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start Chromium calendar admin acceptance");
    serde_json::to_writer(
        child.stdin.as_mut().expect("calendar admin test stdin"),
        &serde_json::json!({
            "base_url": format!("http://{address}"),
            "session": session,
            "denied_session": denied_session,
            "mode": mode,
        }),
    )
    .expect("write calendar admin acceptance input");
    child.stdin.take();
    let output = child
        .wait_with_output()
        .expect("wait for Chromium calendar admin acceptance");
    assert!(
        output.status.success(),
        "calendar admin browser acceptance failed ({mode}): {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(
        serde_json::from_slice(&output.stdout).expect("calendar admin emits only a result summary"),
    )
}

fn run_public_calendar_ui_browser(
    address: std::net::SocketAddr,
    action: &str,
    token: &str,
    starts_at: i64,
    ends_at: i64,
) -> Option<serde_json::Value> {
    if std::env::var("ZELYRA_CALENDAR_PUBLIC_BROWSER_E2E").as_deref() != Ok("1") {
        return None;
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../editor/tests/calendar-public-ui-browser-e2e.mjs");
    let mut child = Command::new("node")
        .arg(script)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start Chromium public calendar UI acceptance");
    serde_json::to_writer(
        child.stdin.as_mut().expect("calendar UI test stdin"),
        &serde_json::json!({
            "base_url": format!("http://{address}"),
            "action": action,
            "token": token,
            "starts_at": starts_at,
            "ends_at": ends_at,
        }),
    )
    .expect("write calendar UI acceptance input");
    child.stdin.take();
    let output = child
        .wait_with_output()
        .expect("wait for Chromium public calendar UI acceptance");
    assert!(
        output.status.success(),
        "public calendar UI acceptance failed (action {action}): {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(
        serde_json::from_slice(&output.stdout)
            .expect("calendar UI acceptance emits only a result summary"),
    )
}

#[test]
fn native_calendar_builtins_reach_the_cli_and_pure_backends() {
    let example = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/native_calendar_booking.zyl"
    );
    let check_directory = temporary_directory("calendar-check");
    fs::create_dir_all(&check_directory).unwrap();
    let checked_source = check_directory.join("main.zyl");
    fs::copy(example, &checked_source).unwrap();
    fs::write(
        check_directory.join("zelyra.toml"),
        "[capabilities]\ndatabase = true\nemail = true\nclock = true\nrandom = true\n",
    )
    .unwrap();
    let checked = run(&["check", checked_source.to_str().unwrap()]);
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    fs::remove_dir_all(check_directory).unwrap();
    let directory = temporary_directory("calendar-cli-backends");
    fs::create_dir_all(&directory).unwrap();
    let entry = directory.join("main.zyl");
    fs::write(&entry, r#"
        fn day() -> Date {
            return date("2024-01-01")
        }
        fn clock(text: String) -> Time {
            return time(text)
        }
        fn stamp(text: String) -> Result<Timestamp, String> {
            return resolve_local_datetime_result(day(), clock(text), "UTC", "reject")
        }
        fn verify(start: Timestamp, end: Timestamp) {
            zero = duration_ms(0)
            assert_eq(timestamp_difference_result(end, start), Ok(duration_ms(3600000)))
            assert_eq(timestamp_add_result(start, duration_ms(3600000)), Ok(end))
            busy: List<Tuple<Timestamp, Timestamp>> = []
            weighted: List<Tuple<Timestamp, Timestamp, Int>> = [(start, end, 2)]
            rules: List<Tuple<Int, Time, Time>> = [(1, clock("00:00:00"), clock("01:00:00"))]
            exceptions: List<Tuple<Date, List<Tuple<Time, Time>>>> = []
            events: List<Tuple<String, Timestamp, Timestamp, String, String>> = [("one@example.test", start, end, "Appointment", "Details")]
            print(is_ok(resolve_local_datetime_result(day(), clock("00:00:00"), "UTC", "reject")))
            print(is_ok(calendar_free_windows_result(start, end, busy, zero, zero)))
            print(is_ok(calendar_capacity_available_result(start, end, busy, 1, 1)))
            print(is_ok(calendar_weighted_capacity_available_result(start, end, weighted, 3, 1)))
            print(is_ok(calendar_weekly_windows_result(start, end, "UTC", rules, exceptions, "reject")))
            print(is_ok(calendar_icalendar_result(events, start)))
        }
        fn main() {
            match stamp("00:00:00") {
                Ok(start) => {
                    match stamp("01:00:00") {
                        Ok(end) => { verify(start, end) }
                        Err(reason) => { print(reason) }
                    }
                }
                Err(reason) => { print(reason) }
            }
        }
    "#).unwrap();
    for backend in ["ast", "mir", "bytecode"] {
        let result = run(&["run", entry.to_str().unwrap(), "--backend", backend]);
        assert!(
            result.status.success(),
            "{backend}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&result.stdout),
            "true\ntrue\ntrue\ntrue\ntrue\ntrue\n",
            "{backend}"
        );
    }
    for (constructor, ty, invalid) in [("date", "Date", "2024-02-30"), ("time", "Time", "24:00:00")]
    {
        fs::write(&entry, format!("fn make(value: String) -> {ty} {{ return {constructor}(value) }}\nfn main() {{ print(make(\"{invalid}\")) }}\n")).unwrap();
        for backend in ["ast", "mir", "bytecode"] {
            let result = run(&["run", entry.to_str().unwrap(), "--backend", backend]);
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert!(!result.status.success(), "{constructor} on {backend}");
            assert!(
                stderr.contains("E-RUNTIME-001") && stderr.contains("received invalid value"),
                "{backend}: {stderr}"
            );
        }
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn native_booking_calendar_events_use_stable_opaque_uids_and_utc_intervals() {
    let source = include_str!("../../examples/native_calendar_booking.zyl");
    let program = zelyra_parser::parse(&zelyra_lexer::lex(source).unwrap()).unwrap();
    zelyra_runtime::check(&program).expect("booking example type checks");
    let grants = HashSet::from([String::from("Clock")]);
    let start = 1_767_261_600_000;
    let end = start + 60 * 60 * 1_000;

    let invite = |tenant: i64, booking: i64, starts_at: i64, ends_at: i64, sequence: i64| {
        zelyra_runtime::execute_function_with_host_services_and_capabilities_and_policies(
            &program,
            "booking_calendar_event",
            vec![
                Value::Int(tenant),
                Value::Int(booking),
                Value::Timestamp(starts_at),
                Value::Timestamp(ends_at),
                Value::String("calendar@example.test".into()),
                Value::String("customer@example.test".into()),
                Value::Int(sequence),
                Value::String("Your room booking is confirmed.".into()),
            ],
            None,
            Some(&grants),
            None,
            Arc::new(FixedCalendarClock(start)),
        )
        .unwrap()
    };
    let calendar_text = |result| {
        let Value::Result(Ok(value)) = result else {
            panic!("expected a generated calendar request, got {result:?}");
        };
        let Value::String(calendar) = *value else {
            panic!("calendar request result must contain a String");
        };
        calendar
    };

    let confirmation = calendar_text(invite(7, 11, start, end, 0));
    assert!(confirmation
        .split("\r\n")
        .filter(|line| !line.is_empty())
        .all(|line| line.len() <= 75));
    let unfolded_confirmation = confirmation.replace("\r\n ", "");
    assert!(unfolded_confirmation.contains("METHOD:REQUEST\r\n"));
    assert!(unfolded_confirmation.contains("DTSTAMP:20260101T100000Z\r\n"));
    assert!(unfolded_confirmation.contains("DTSTART:20260101T100000Z\r\n"));
    assert!(unfolded_confirmation.contains("DTEND:20260101T110000Z\r\n"));
    assert!(unfolded_confirmation.contains("SUMMARY:Room booking\r\n"));
    assert!(unfolded_confirmation.contains("DESCRIPTION:Your room booking is confirmed.\r\n"));
    assert!(unfolded_confirmation.contains("ORGANIZER:mailto:calendar@example.test\r\n"));
    assert!(unfolded_confirmation.contains("ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:customer@example.test\r\n"));
    assert!(unfolded_confirmation.contains("SEQUENCE:0\r\n"));

    let uid = |calendar: &str| {
        let unfolded = calendar.replace("\r\n ", "");
        unfolded
            .lines()
            .find_map(|line| line.strip_prefix("UID:"))
            .expect("calendar request has a UID")
            .to_owned()
    };
    let confirmation_uid = uid(&confirmation);
    assert!(confirmation_uid.starts_with("booking-"));
    assert!(confirmation_uid.ends_with("@siedelmann.com"));
    assert_eq!(
        confirmation_uid.len(),
        "booking-".len() + 64 + "@siedelmann.com".len()
    );

    let reschedule = calendar_text(invite(
        7,
        11,
        start + 2 * 60 * 60 * 1_000,
        end + 2 * 60 * 60 * 1_000,
        1,
    ));
    let unfolded_reschedule = reschedule.replace("\r\n ", "");
    assert!(unfolded_reschedule.contains("METHOD:REQUEST\r\n"));
    assert!(unfolded_reschedule.contains("DTSTART:20260101T120000Z\r\n"));
    assert!(unfolded_reschedule.contains("DTEND:20260101T130000Z\r\n"));
    assert!(unfolded_reschedule.contains("SEQUENCE:1\r\n"));
    assert_eq!(uid(&reschedule), confirmation_uid);
    assert_ne!(
        uid(&calendar_text(invite(8, 11, start, end, 0))),
        confirmation_uid
    );

    let cancellation =
        zelyra_runtime::execute_function_with_host_services_and_capabilities_and_policies(
            &program,
            "booking_calendar_cancellation",
            vec![
                Value::Int(7),
                Value::Int(11),
                Value::Timestamp(start),
                Value::Timestamp(end),
                Value::String("calendar@example.test".into()),
                Value::String("customer@example.test".into()),
                Value::Int(2),
                Value::String("Your room booking has been cancelled.".into()),
            ],
            None,
            Some(&grants),
            None,
            Arc::new(FixedCalendarClock(start)),
        )
        .unwrap();
    let cancellation = calendar_text(cancellation);
    assert!(cancellation.contains("METHOD:CANCEL\r\n"));
    assert!(cancellation.contains("STATUS:CANCELLED\r\n"));
    assert!(cancellation.contains("SEQUENCE:2\r\n"));
    assert_eq!(uid(&cancellation), confirmation_uid);

    let invalid = invite(7, 11, end, start, 0);
    assert!(matches!(
        invalid,
        Value::Result(Err(message))
            if matches!(*message, Value::String(ref message) if message == "The booking interval must be non-empty")
    ));
}

struct CalendarFixture {
    url: String,
    program: Arc<zelyra_ast::Program>,
    postgres: bool,
}

impl CalendarFixture {
    fn open() -> Self {
        Self::open_configured(false)
    }

    fn open_with_admin_auth() -> Self {
        Self::open_configured(true)
    }

    fn open_configured(with_admin_auth: bool) -> Self {
        let url = std::env::var("ZELYRA_TEST_DATABASE_URL")
            .expect("set disposable calendar database URL");
        let parsed = url::Url::parse(&url).unwrap();
        assert_eq!(
            parsed.path(),
            "/zelyra_calendar197_test",
            "refuse a non-test database"
        );
        assert!(matches!(
            parsed.scheme(),
            "mariadb" | "mysql" | "postgres" | "postgresql"
        ));
        let postgres = zelyra_database::is_postgres_url(&url);
        let source = include_str!("../../examples/native_calendar_booking.zyl");
        let mut source = if postgres {
            source.replace("engine: mariadb", "engine: postgres")
        } else {
            source.to_owned()
        };
        if with_admin_auth {
            source.push_str(CALENDAR_ADMIN_AUTH_SOURCE);
        }
        let source = source
            + r#"
            fn batch_tenants(first: TenantId, second: TenantId) uses Database(write: [booking_rooms]) {
                transaction {
                    sql { INSERT INTO booking_rooms (id, tenant_id, capacity, enabled) VALUES (20, :first, 1, true) }
                    sql { INSERT INTO booking_rooms (id, tenant_id, capacity, enabled) VALUES (21, :second, 1, true) }
                }
            }
        "#;
        let program = zelyra_parser::parse(&zelyra_lexer::lex(&source).unwrap()).unwrap();
        zelyra_runtime::check(&program).unwrap();
        zelyra_runtime::check_capabilities(&program).unwrap();
        let fixture = Self {
            url,
            program: Arc::new(program),
            postgres,
        };
        fixture.cleanup();
        zelyra_database::outbox::ensure_outbox(&fixture.url).unwrap();
        fixture.apply("DELETE FROM _zelyra_outbox");
        fixture.apply(
            &zelyra_database::build_schema(&fixture.program)
                .unwrap()
                .create_sql(),
        );
        fixture.apply("INSERT INTO booking_rooms (id, tenant_id, capacity, enabled) VALUES (11, 7, 1, true), (12, 7, 1, true), (13, 7, 1, true), (14, 7, 2, true), (15, 7, 1, true), (16, 7, 1, true), (18, 7, 1, true), (23, 7, 3, true), (24, 7, 3, true), (25, 7, 1, true), (26, 7, 2, true), (27, 7, 1, true), (28, 7, 1, true), (99, 9, 1, true)");
        for (room, tenant) in [
            (11, 7),
            (12, 7),
            (13, 7),
            (14, 7),
            (15, 7),
            (16, 7),
            (18, 7),
            (23, 7),
            (24, 7),
            (25, 7),
            (26, 7),
            (99, 9),
        ] {
            fixture.query("INSERT INTO booking_windows (tenant_id, room_id, starts_at, ends_at, enabled) VALUES (:tenant, :room, :start, :end, true)", vec![
                ("tenant".into(), QueryValue::Int(tenant)), ("room".into(), QueryValue::Int(room)),
                ("start".into(), QueryValue::Timestamp(START)), ("end".into(), QueryValue::Timestamp(START + 4 * HOUR)),
            ]);
        }
        fixture.apply("UPDATE booking_rooms SET time_zone = 'Europe/Berlin', dst_policy = 'next_valid' WHERE id = 28 AND tenant_id = 7");
        fixture.apply("INSERT INTO booking_weekly_rules (tenant_id, room_id, weekday, starts_at, ends_at, enabled) VALUES (7, 27, 1, '09:00:00', '12:00:00', true), (7, 27, 2, '09:00:00', '12:00:00', true), (7, 28, 7, '02:30:00', '04:00:00', true)");
        fixture.apply("INSERT INTO booking_date_exceptions (tenant_id, room_id, on_date, exception_key, closed) VALUES (7, 27, '2024-01-01', '0000000000000000000000000000000000000000000000000000000000000000', true), (7, 27, '2024-01-02', '1111111111111111111111111111111111111111111111111111111111111111', false)");
        let open_exception_id = fixture.query(
            "SELECT id FROM booking_date_exceptions WHERE tenant_id = 7 AND room_id = 27 AND on_date = '2024-01-02'",
            vec![],
        ).rows[0][0].parse::<i64>().unwrap();
        fixture.query(
            "INSERT INTO booking_date_exception_windows (tenant_id, exception_id, starts_at, ends_at) VALUES (:tenant, :exception, '10:30:00', '11:30:00')",
            vec![("tenant".into(), QueryValue::Int(7)), ("exception".into(), QueryValue::Int(open_exception_id))],
        );
        fixture.query(
            "INSERT INTO booking_date_exception_windows (tenant_id, exception_id, starts_at, ends_at) VALUES (:tenant, :exception, '13:00:00', '14:00:00')",
            vec![("tenant".into(), QueryValue::Int(7)), ("exception".into(), QueryValue::Int(open_exception_id))],
        );
        fixture
    }

    fn apply(&self, sql: &str) {
        if self.postgres {
            zelyra_database::apply_postgres(&self.url, sql).unwrap();
        } else {
            zelyra_database::apply_mariadb(&self.url, sql).unwrap();
        }
    }
    fn query(&self, sql: &str, params: Vec<(String, QueryValue)>) -> zelyra_database::QueryResult {
        zelyra_database::execute_query(&self.url, sql, params).unwrap()
    }
    fn cleanup(&self) {
        self.apply("DROP TABLE IF EXISTS calendar_admin_memberships; DROP TABLE IF EXISTS calendar_admin_permissions; DROP TABLE IF EXISTS calendar_admin_sessions; DROP TABLE IF EXISTS calendar_admin_users; DROP TABLE IF EXISTS booking_schedule_audit; DROP TABLE IF EXISTS booking_date_exception_windows; DROP TABLE IF EXISTS booking_date_exceptions; DROP TABLE IF EXISTS booking_weekly_rules; DROP TABLE IF EXISTS booking_token_admin_audit; DROP TABLE IF EXISTS booking_feed_token_admin_audit; DROP TABLE IF EXISTS booking_cancel_token_admin_audit; DROP TABLE IF EXISTS booking_reschedule_token_admin_audit; DROP TABLE IF EXISTS booking_token_audit; DROP TABLE IF EXISTS booking_tokens; DROP TABLE IF EXISTS booking_cancel_token_audit; DROP TABLE IF EXISTS booking_cancel_tokens; DROP TABLE IF EXISTS booking_reschedule_token_audit; DROP TABLE IF EXISTS booking_reschedule_tokens; DROP TABLE IF EXISTS booking_feed_token_audit; DROP TABLE IF EXISTS booking_feed_tokens; DROP TABLE IF EXISTS booking_events; DROP TABLE IF EXISTS booking_windows; DROP TABLE IF EXISTS booking_rooms;");
    }
    fn count(&self, room: i64) -> i64 {
        self.query(
            "SELECT COUNT(*) FROM booking_events WHERE room_id = :room",
            vec![("room".into(), QueryValue::Int(room))],
        )
        .rows[0][0]
            .parse()
            .unwrap()
    }
    fn outbox_count(&self) -> i64 {
        self.query(
            "SELECT COUNT(*) FROM _zelyra_outbox WHERE event_type = 'zelyra.mail.send'",
            vec![],
        )
        .rows[0][0]
            .parse()
            .unwrap()
    }
    fn calendar_uid(&self, tenant_id: i64, booking_id: i64) -> String {
        let grants = HashSet::from([String::from("Clock")]);
        let result =
            zelyra_runtime::execute_function_with_host_services_and_capabilities_and_policies(
                &self.program,
                "booking_calendar_event",
                vec![
                    Value::Int(tenant_id),
                    Value::Int(booking_id),
                    Value::Timestamp(START),
                    Value::Timestamp(START + HOUR),
                    Value::String("calendar@example.test".into()),
                    Value::String("customer@example.test".into()),
                    Value::Int(0),
                    Value::String("test calendar event".into()),
                ],
                None,
                Some(&grants),
                None,
                Arc::new(FixedCalendarClock(START)),
            )
            .unwrap();
        let Value::Result(Ok(value)) = result else {
            panic!("expected a generated calendar event, got {result:?}");
        };
        let Value::String(calendar) = *value else {
            panic!("calendar event result must contain a String");
        };
        let unfolded = calendar.replace("\r\n ", "");
        unfolded
            .lines()
            .find_map(|line| line.strip_prefix("UID:"))
            .expect("calendar event has a UID")
            .to_owned()
    }

    fn mail_payload_for_calendar_event(
        &self,
        uid: &str,
        method: &str,
        sequence: i64,
    ) -> serde_json::Value {
        let rows = self
            .query(
                "SELECT payload FROM _zelyra_outbox WHERE event_type = 'zelyra.mail.send'",
                vec![],
            )
            .rows;
        let matching = rows
            .iter()
            .map(|row| serde_json::from_str::<serde_json::Value>(&row[0]).expect("outbox JSON"))
            .filter(|payload| {
                payload["attachments"][0]["content"]
                    .as_str()
                    .and_then(|content| BASE64.decode(content).ok())
                    .and_then(|calendar| String::from_utf8(calendar).ok())
                    .is_some_and(|calendar| {
                        let calendar = calendar.replace("\r\n ", "");
                        calendar.contains(&format!("METHOD:{method}\r\n"))
                            && calendar.contains(&format!("SEQUENCE:{sequence}\r\n"))
                            && calendar.contains(&format!("UID:{uid}\r\n"))
                    })
            })
            .collect::<Vec<_>>();
        assert_eq!(
            matching.len(),
            1,
            "expected one {method} calendar outbox payload for UID {uid:?} and sequence {sequence}"
        );
        matching
            .into_iter()
            .next()
            .expect("one matching calendar payload")
    }
    fn call(
        &self,
        name: &str,
        tenant: i64,
        room: i64,
        range: (i64, i64),
        key: &str,
        session: Option<i64>,
    ) -> Result<Value, RuntimeError> {
        let mut arguments = vec![
            Value::Int(tenant),
            Value::Int(room),
            Value::Timestamp(range.0),
            Value::Timestamp(range.1),
            Value::String(key.into()),
            Value::String("customer@example.test".into()),
        ];
        if name == "reserve_booking" {
            arguments.push(Value::Int(1));
        }
        execute_api_function_with_capabilities_and_policies(
            &self.program,
            name,
            arguments,
            Some(&self.url),
            None,
            None,
            session,
        )
    }
    fn call_units(
        &self,
        tenant: i64,
        room: i64,
        range: (i64, i64),
        key: &str,
        units: i64,
        session: Option<i64>,
    ) -> Result<Value, RuntimeError> {
        execute_api_function_with_capabilities_and_policies(
            &self.program,
            "reserve_booking",
            vec![
                Value::Int(tenant),
                Value::Int(room),
                Value::Timestamp(range.0),
                Value::Timestamp(range.1),
                Value::String(key.into()),
                Value::String("customer@example.test".into()),
                Value::Int(units),
            ],
            Some(&self.url),
            None,
            None,
            session,
        )
    }
    fn reserve(&self, room: i64, key: &str) -> Value {
        self.call(
            "reserve_booking",
            7,
            room,
            (START, START + HOUR),
            key,
            Some(7),
        )
        .unwrap()
    }
    fn reserve_units(&self, room: i64, key: &str, units: i64) -> Value {
        self.call_units(7, room, (START, START + HOUR), key, units, Some(7))
            .unwrap()
    }
    fn cancel(
        &self,
        tenant: i64,
        booking: i64,
        session: Option<i64>,
    ) -> Result<Value, RuntimeError> {
        execute_api_function_with_capabilities_and_policies(
            &self.program,
            "cancel_booking",
            vec![Value::Int(tenant), Value::Int(booking)],
            Some(&self.url),
            None,
            None,
            session,
        )
    }
    fn queue_reminders(
        &self,
        tenant: i64,
        range: (i64, i64),
        session: Option<i64>,
    ) -> Result<Value, RuntimeError> {
        execute_api_function_with_capabilities_and_policies(
            &self.program,
            "queue_booking_reminders",
            vec![
                Value::Int(tenant),
                Value::Timestamp(range.0),
                Value::Timestamp(range.1),
            ],
            Some(&self.url),
            None,
            None,
            session,
        )
    }
    fn reschedule(
        &self,
        tenant: i64,
        booking: i64,
        range: (i64, i64),
        session: Option<i64>,
    ) -> Result<Value, RuntimeError> {
        let current_room = self
            .query(
                "SELECT room_id FROM booking_events WHERE id = :id",
                vec![("id".into(), QueryValue::Int(booking))],
            )
            .rows[0][0]
            .parse::<i64>()
            .unwrap();
        self.reschedule_to(tenant, booking, current_room, range, session)
    }
    fn reschedule_to(
        &self,
        tenant: i64,
        booking: i64,
        target_room: i64,
        range: (i64, i64),
        session: Option<i64>,
    ) -> Result<Value, RuntimeError> {
        execute_api_function_with_capabilities_and_policies(
            &self.program,
            "reschedule_booking",
            vec![
                Value::Int(tenant),
                Value::Int(booking),
                Value::Int(target_room),
                Value::Timestamp(range.0),
                Value::Timestamp(range.1),
            ],
            Some(&self.url),
            None,
            None,
            session,
        )
    }
    fn race_reschedule_and_reserve(
        &self,
        booking: i64,
        range: (i64, i64),
    ) -> (Result<Value, RuntimeError>, Result<Value, RuntimeError>) {
        let gate = Arc::new(Barrier::new(3));
        thread::scope(|scope| {
            let reschedule_gate = Arc::clone(&gate);
            let reschedule = scope.spawn(move || {
                reschedule_gate.wait();
                self.reschedule(7, booking, range, Some(7))
            });
            let reserve_gate = Arc::clone(&gate);
            let reserve = scope.spawn(move || {
                reserve_gate.wait();
                self.call(
                    "reserve_booking",
                    7,
                    18,
                    range,
                    "concurrent-reschedule-reserve",
                    Some(7),
                )
            });
            gate.wait();
            (reschedule.join().unwrap(), reserve.join().unwrap())
        })
    }
    fn race_cross_resource_move_and_reserve(
        &self,
        booking: i64,
        target_room: i64,
        range: (i64, i64),
    ) -> (Result<Value, RuntimeError>, Result<Value, RuntimeError>) {
        let gate = Arc::new(Barrier::new(3));
        thread::scope(|scope| {
            let move_gate = Arc::clone(&gate);
            let moved = scope.spawn(move || {
                move_gate.wait();
                self.reschedule_to(7, booking, target_room, range, Some(7))
            });
            let reserve_gate = Arc::clone(&gate);
            let reserved = scope.spawn(move || {
                reserve_gate.wait();
                self.call(
                    "reserve_booking",
                    7,
                    target_room,
                    range,
                    "cross-resource-race",
                    Some(7),
                )
            });
            gate.wait();
            (moved.join().unwrap(), reserved.join().unwrap())
        })
    }
    fn race_reminder_workers(
        &self,
        range: (i64, i64),
    ) -> (Result<Value, RuntimeError>, Result<Value, RuntimeError>) {
        let gate = Arc::new(Barrier::new(3));
        thread::scope(|scope| {
            let first_gate = Arc::clone(&gate);
            let first = scope.spawn(move || {
                first_gate.wait();
                self.queue_reminders(7, range, Some(7))
            });
            let second_gate = Arc::clone(&gate);
            let second = scope.spawn(move || {
                second_gate.wait();
                self.queue_reminders(7, range, Some(7))
            });
            gate.wait();
            (first.join().unwrap(), second.join().unwrap())
        })
    }
    fn race(&self, room: i64, same_key: bool) -> Vec<Value> {
        let gate = Arc::new(Barrier::new(6));
        thread::scope(|scope| {
            let handles = (0..6)
                .map(|index| {
                    let gate = Arc::clone(&gate);
                    scope.spawn(move || {
                        gate.wait();
                        let key = if same_key {
                            "same-request".into()
                        } else {
                            format!("race-{room}-{index}")
                        };
                        self.reserve(room, &key)
                    })
                })
                .collect::<Vec<_>>();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect()
        })
    }
    fn race_weighted(&self, room: i64, units: i64) -> Vec<Value> {
        let gate = Arc::new(Barrier::new(4));
        thread::scope(|scope| {
            let handles = (0..3)
                .map(|index| {
                    let gate = Arc::clone(&gate);
                    scope.spawn(move || {
                        gate.wait();
                        self.reserve_units(room, &format!("weighted-race-{index}"), units)
                    })
                })
                .collect::<Vec<_>>();
            gate.wait();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect()
        })
    }
}

impl Drop for CalendarFixture {
    fn drop(&mut self) {
        if !thread::panicking() {
            self.cleanup();
        }
    }
}

const START: i64 = 1_704_067_200_000;
const HOUR: i64 = 3_600_000;

const CALENDAR_ADMIN_AUTH_SOURCE: &str = r#"
auth calendar_admin_users {
    table: calendar_admin_users
    sessions: calendar_admin_sessions
    permissions: calendar_admin_permissions
    memberships: calendar_admin_memberships
}

table calendar_admin_users {
    id: Id primary auto
    email: Email required unique
    password_hash: String(255) required
    active: Bool required default true
}

table calendar_admin_sessions {
    id: Id primary auto
    user: calendar_admin_users required
    token_hash: String(64) required unique
    expires_at: Timestamp required
}

table calendar_admin_permissions {
    id: Id primary auto
    user_id: Int required
    permission: String(100) required
}

table calendar_admin_memberships {
    id: Id primary auto
    user_id: Int required
    tenant_id: TenantId required
    active: Bool required
}

page "/calendar-admin-test" {
    html { <main>Calendar admin acceptance</main> }
}
"#;

fn utc_millis(date: &str, time: &str) -> i64 {
    chrono::NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y-%m-%d %H:%M:%S")
        .unwrap()
        .and_utc()
        .timestamp_millis()
}
fn booking_id(value: &Value) -> Option<i64> {
    match value {
        Value::Result(Ok(id)) => match **id {
            Value::Int(id) => Some(id),
            _ => None,
        },
        _ => None,
    }
}
fn result_int(value: &Value) -> Option<i64> {
    match value {
        Value::Result(Ok(result)) => match **result {
            Value::Int(count) => Some(count),
            _ => None,
        },
        _ => None,
    }
}
fn assert_denied(value: Value) {
    assert!(matches!(value, Value::Result(Err(_))), "{value:?}");
}

#[test]
#[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_calendar197_test"]
fn native_calendar_booking_serializes_capacity_retries_and_rollback() {
    let fixture = CalendarFixture::open();
    let add_rule =
        |tenant: i64, actor: i64, room: i64, weekday: i64, start: &str, end: &str, session| {
            execute_api_function_with_capabilities_and_policies(
                &fixture.program,
                "add_weekly_availability",
                vec![
                    Value::Int(tenant),
                    Value::Int(actor),
                    Value::Int(room),
                    Value::Int(weekday),
                    Value::Time(start.into()),
                    Value::Time(end.into()),
                ],
                Some(&fixture.url),
                None,
                None,
                session,
            )
        };
    assert_denied(add_rule(7, 7, 27, 8, "09:00:00", "10:00:00", Some(7)).unwrap());
    assert_denied(add_rule(7, 7, 27, 1, "10:00:00", "09:00:00", Some(7)).unwrap());
    assert_denied(add_rule(7, 7, 99, 1, "09:00:00", "10:00:00", Some(7)).unwrap());
    assert!(add_rule(7, 7, 27, 1, "09:00:00", "10:00:00", Some(9)).is_err());
    assert!(matches!(
        add_rule(7, 7, 27, 3, "14:00:00", "15:00:00", Some(7)).unwrap(),
        Value::Result(Ok(_))
    ));
    assert_eq!(fixture.query("SELECT COUNT(*) FROM booking_schedule_audit WHERE tenant_id = 7 AND actor_user_id = 7 AND room_id = 27 AND action = 'weekly_rule_added' AND weekday = 3", vec![]).rows[0][0], "1");
    let rule_booking = fixture
        .call(
            "reserve_booking",
            7,
            27,
            (
                utc_millis("2024-01-03", "14:00:00"),
                utc_millis("2024-01-03", "15:00:00"),
            ),
            "new-weekly-rule",
            Some(7),
        )
        .unwrap();
    assert!(booking_id(&rule_booking).is_some());
    let exception = |tenant: i64, actor: i64, room: i64, windows: Vec<Value>, session| {
        execute_api_function_with_capabilities_and_policies(
            &fixture.program,
            "set_date_exception",
            vec![
                Value::Int(tenant),
                Value::Int(actor),
                Value::Int(room),
                Value::Date("2024-01-10".into()),
                Value::Array(windows),
            ],
            Some(&fixture.url),
            None,
            None,
            session,
        )
    };
    let window = |start: &str, end: &str| {
        Value::Tuple(vec![Value::Time(start.into()), Value::Time(end.into())])
    };
    assert!(exception(7, 7, 27, vec![], Some(9)).is_err());
    assert_denied(exception(7, 7, 99, vec![], Some(7)).unwrap());
    assert!(matches!(
        exception(7, 7, 27, vec![], Some(7)).unwrap(),
        Value::Result(Ok(_))
    ));
    let jan10 = (
        utc_millis("2024-01-10", "14:00:00"),
        utc_millis("2024-01-10", "15:00:00"),
    );
    assert_denied(
        fixture
            .call("reserve_booking", 7, 27, jan10, "exception-closed", Some(7))
            .unwrap(),
    );
    assert_denied(exception(7, 7, 27, vec![window("15:00:00", "14:00:00")], Some(7)).unwrap());
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                27,
                jan10,
                "invalid-exception",
                Some(7),
            )
            .unwrap(),
    );
    assert!(matches!(
        exception(
            7,
            7,
            27,
            vec![
                window("14:00:00", "15:00:00"),
                window("16:00:00", "17:00:00")
            ],
            Some(7)
        )
        .unwrap(),
        Value::Result(Ok(_))
    ));
    let reopened = fixture
        .call(
            "reserve_booking",
            7,
            27,
            jan10,
            "exception-reopened",
            Some(7),
        )
        .unwrap();
    let reopened_id = booking_id(&reopened).unwrap();
    assert!(matches!(
        exception(7, 7, 27, vec![], Some(7)).unwrap(),
        Value::Result(Ok(_))
    ));
    let exception_count = fixture.query("SELECT COUNT(*) FROM booking_date_exceptions WHERE tenant_id = 7 AND room_id = 27 AND on_date = '2024-01-10'", vec![]);
    assert_eq!(exception_count.rows[0][0], "1");
    let remaining_windows = fixture.query("SELECT COUNT(*) FROM booking_date_exception_windows w JOIN booking_date_exceptions e ON w.tenant_id = e.tenant_id AND w.exception_id = e.id WHERE e.tenant_id = 7 AND e.room_id = 27 AND e.on_date = '2024-01-10'", vec![]);
    assert_eq!(remaining_windows.rows[0][0], "0");
    let clear = |tenant: i64, actor: i64, room: i64, session| {
        execute_api_function_with_capabilities_and_policies(
            &fixture.program,
            "clear_date_exception",
            vec![
                Value::Int(tenant),
                Value::Int(actor),
                Value::Int(room),
                Value::Date("2024-01-10".into()),
            ],
            Some(&fixture.url),
            None,
            None,
            session,
        )
    };
    assert!(clear(7, 7, 27, Some(9)).is_err());
    assert_denied(clear(7, 7, 99, Some(7)).unwrap());
    assert!(
        matches!(clear(7, 7, 27, Some(7)).unwrap(), Value::Result(Ok(result)) if matches!(*result, Value::Bool(true)))
    );
    assert!(
        matches!(clear(7, 7, 27, Some(7)).unwrap(), Value::Result(Ok(result)) if matches!(*result, Value::Bool(false)))
    );
    assert!(matches!(
        fixture.cancel(7, reopened_id, Some(7)).unwrap(),
        Value::Result(Ok(_))
    ));
    assert!(booking_id(
        &fixture
            .call(
                "reserve_booking",
                7,
                27,
                jan10,
                "weekly-after-clear",
                Some(7)
            )
            .unwrap()
    )
    .is_some());
    let rule_id = fixture.query("SELECT id FROM booking_weekly_rules WHERE tenant_id = 7 AND room_id = 27 AND weekday = 3", vec![]).rows[0][0].parse::<i64>().unwrap();
    let disable = |room| {
        execute_api_function_with_capabilities_and_policies(
            &fixture.program,
            "disable_weekly_availability",
            vec![
                Value::Int(7),
                Value::Int(7),
                Value::Int(room),
                Value::Int(rule_id),
            ],
            Some(&fixture.url),
            None,
            None,
            Some(7),
        )
        .unwrap()
    };
    assert!(
        matches!(disable(11), Value::Result(Ok(result)) if matches!(*result, Value::Bool(false)))
    );
    assert!(
        matches!(disable(27), Value::Result(Ok(result)) if matches!(*result, Value::Bool(true)))
    );
    assert!(
        matches!(disable(27), Value::Result(Ok(result)) if matches!(*result, Value::Bool(false)))
    );
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                27,
                (
                    utc_millis("2024-01-10", "14:00:00"),
                    utc_millis("2024-01-10", "15:00:00"),
                ),
                "disabled-weekly-rule",
                Some(7),
            )
            .unwrap(),
    );
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                27,
                (
                    utc_millis("2024-01-01", "10:00:00"),
                    utc_millis("2024-01-01", "11:00:00"),
                ),
                "weekly-closed-exception",
                Some(7),
            )
            .unwrap(),
    );
    let exception_booking = fixture
        .call(
            "reserve_booking",
            7,
            27,
            (
                utc_millis("2024-01-02", "10:45:00"),
                utc_millis("2024-01-02", "11:15:00"),
            ),
            "weekly-open-exception",
            Some(7),
        )
        .unwrap();
    assert!(booking_id(&exception_booking).is_some());
    assert!(booking_id(
        &fixture
            .call(
                "reserve_booking",
                7,
                27,
                (
                    utc_millis("2024-01-02", "13:15:00"),
                    utc_millis("2024-01-02", "13:45:00")
                ),
                "weekly-open-second-exception-window",
                Some(7),
            )
            .unwrap()
    )
    .is_some());
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                27,
                (
                    utc_millis("2024-01-02", "09:00:00"),
                    utc_millis("2024-01-02", "10:00:00"),
                ),
                "weekly-override-replaces-rule",
                Some(7),
            )
            .unwrap(),
    );
    assert!(booking_id(
        &fixture
            .call(
                "reserve_booking",
                7,
                27,
                (
                    utc_millis("2024-01-08", "10:00:00"),
                    utc_millis("2024-01-08", "11:00:00")
                ),
                "weekly-rule-repeat",
                Some(7),
            )
            .unwrap()
    )
    .is_some());
    assert!(booking_id(
        &fixture
            .call(
                "reserve_booking",
                7,
                28,
                (
                    utc_millis("2024-03-31", "01:15:00"),
                    utc_millis("2024-03-31", "01:45:00")
                ),
                "weekly-dst-next-valid",
                Some(7),
            )
            .unwrap()
    )
    .is_some());
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                28,
                (
                    utc_millis("2024-03-31", "00:45:00"),
                    utc_millis("2024-03-31", "01:00:00"),
                ),
                "weekly-dst-outside",
                Some(7),
            )
            .unwrap(),
    );
    let outbox_before_first = fixture.outbox_count();
    let confirmation_messages_before = fixture.query(
        "SELECT COUNT(*) FROM _zelyra_outbox WHERE payload LIKE '%Your room booking is confirmed.%' AND payload NOT LIKE '%<slot />%'",
        vec![],
    ).rows[0][0].parse::<i64>().unwrap();
    let first = fixture.reserve(11, "first");
    assert!(booking_id(&first).is_some(), "{first:?}");
    let first_booking_id = booking_id(&first).unwrap();
    let first_calendar_uid = fixture.calendar_uid(7, first_booking_id);
    assert_eq!(fixture.reserve(11, "first"), first);
    let changed_email = execute_api_function_with_capabilities_and_policies(
        &fixture.program,
        "reserve_booking",
        vec![
            Value::Int(7),
            Value::Int(11),
            Value::Timestamp(START),
            Value::Timestamp(START + HOUR),
            Value::String("first".into()),
            Value::String("other@example.test".into()),
            Value::Int(1),
        ],
        Some(&fixture.url),
        None,
        None,
        Some(7),
    )
    .unwrap();
    assert_denied(changed_email);
    assert_eq!(fixture.count(11), 1);
    assert_eq!(
        fixture.outbox_count(),
        outbox_before_first + 1,
        "idempotent retry must not duplicate mail"
    );
    let confirmation_mail =
        fixture.mail_payload_for_calendar_event(&first_calendar_uid, "REQUEST", 0);
    assert_eq!(
        confirmation_mail["attachments"][0]["filename"],
        "booking.ics"
    );
    assert_eq!(
        confirmation_mail["attachments"][0]["content_type"],
        "text/calendar; method=REQUEST; charset=utf-8"
    );
    assert!(confirmation_mail["attachments"][0]["content"]
        .as_str()
        .is_some_and(|content| !content.is_empty()));
    assert_eq!(
        fixture.query(
            "SELECT COUNT(*) FROM _zelyra_outbox WHERE payload LIKE '%Your room booking is confirmed.%' AND payload NOT LIKE '%<slot />%'",
            vec![],
        ).rows[0][0].parse::<i64>().unwrap(),
        confirmation_messages_before + 1,
        "confirmation mail and its iTIP attachment must be queued once"
    );
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                11,
                (START, START + HOUR / 2),
                "first",
                Some(7),
            )
            .unwrap(),
    );
    assert_denied(fixture.reserve(11, "full"));
    assert_eq!(fixture.count(11), 1);
    for session in [None, Some(9)] {
        assert!(fixture
            .call(
                "reserve_booking",
                7,
                11,
                (START, START + HOUR),
                "forged",
                session
            )
            .is_err());
    }
    assert!(fixture
        .call(
            "reserve_booking",
            7,
            99,
            (START, START + HOUR),
            "foreign-room",
            Some(7)
        )
        .is_err());
    assert_eq!(fixture.count(99), 0);
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                12,
                (START - HOUR, START),
                "outside",
                Some(7),
            )
            .unwrap(),
    );
    fixture.apply("UPDATE booking_rooms SET enabled = false WHERE id = 12");
    assert_denied(fixture.reserve(12, "disabled"));
    fixture.apply("UPDATE booking_rooms SET enabled = true WHERE id = 12");
    let outbox_before_outer_rollback = fixture.outbox_count();
    assert_denied(
        fixture
            .call(
                "reserve_then_rollback",
                7,
                12,
                (START, START + HOUR),
                "rollback",
                Some(7),
            )
            .unwrap(),
    );
    assert_eq!(fixture.count(12), 0);
    assert_eq!(
        fixture.outbox_count(),
        outbox_before_outer_rollback,
        "outer rollback must discard queued mail"
    );
    assert!(booking_id(&fixture.reserve(12, "rollback")).is_some());
    assert_eq!(fixture.count(12), 1);
    assert_eq!(fixture.outbox_count(), outbox_before_outer_rollback + 1);

    let last_slot = fixture.race(13, false);
    assert_eq!(
        last_slot
            .iter()
            .filter(|value| booking_id(value).is_some())
            .count(),
        1,
        "{last_slot:?}"
    );
    assert_eq!(fixture.count(13), 1);
    let capacity_two = fixture.race(14, false);
    assert_eq!(
        capacity_two
            .iter()
            .filter(|value| booking_id(value).is_some())
            .count(),
        2,
        "{capacity_two:?}"
    );
    assert_eq!(fixture.count(14), 2);
    let repeated = fixture.race(15, true);
    assert!(booking_id(&repeated[0]).is_some(), "{repeated:?}");
    assert!(
        repeated.iter().all(|value| value == &repeated[0]),
        "{repeated:?}"
    );
    assert_eq!(fixture.count(15), 1);
    assert!(booking_id(
        &fixture
            .call(
                "reserve_booking",
                7,
                13,
                (START + HOUR, START + 2 * HOUR),
                "adjacent",
                Some(7)
            )
            .unwrap()
    )
    .is_some());
    let outbox_before_cancel = fixture.outbox_count();
    let cancellation_messages_before = fixture.query(
        "SELECT COUNT(*) FROM _zelyra_outbox WHERE payload LIKE '%Your room booking has been cancelled.%' AND payload NOT LIKE '%<slot />%'",
        vec![],
    ).rows[0][0].parse::<i64>().unwrap();
    assert_eq!(
        fixture.cancel(7, first_booking_id, Some(7)).unwrap(),
        Value::Result(Ok(Box::new(Value::Bool(true))))
    );
    assert_eq!(fixture.outbox_count(), outbox_before_cancel + 1);
    let cancellation_mail =
        fixture.mail_payload_for_calendar_event(&first_calendar_uid, "CANCEL", 1);
    assert_eq!(
        cancellation_mail["attachments"][0]["filename"],
        "booking-cancelled.ics"
    );
    assert_eq!(
        cancellation_mail["attachments"][0]["content_type"],
        "text/calendar; method=CANCEL; charset=utf-8"
    );
    assert_eq!(
        fixture
            .query(
                "SELECT calendar_sequence FROM booking_events WHERE tenant_id = :tenant AND id = :booking",
                vec![
                    ("tenant".into(), QueryValue::Int(7)),
                    ("booking".into(), QueryValue::Int(first_booking_id)),
                ],
            )
            .rows[0][0]
            .parse::<i64>()
            .unwrap(),
        1,
        "cancellation advances the persisted iTIP sequence"
    );
    assert_eq!(
        fixture.query(
            "SELECT COUNT(*) FROM _zelyra_outbox WHERE payload LIKE '%Your room booking has been cancelled.%' AND payload NOT LIKE '%<slot />%'",
            vec![],
        ).rows[0][0].parse::<i64>().unwrap(),
        cancellation_messages_before + 1,
        "the cancellation notification must include one iTIP cancellation"
    );
    assert_eq!(
        fixture.cancel(7, first_booking_id, Some(7)).unwrap(),
        Value::Result(Ok(Box::new(Value::Bool(false))))
    );
    assert_eq!(
        fixture.outbox_count(),
        outbox_before_cancel + 1,
        "repeated cancellation must not duplicate mail"
    );
    assert!(fixture.cancel(9, first_booking_id, Some(7)).is_err());
    assert!(fixture.cancel(7, first_booking_id, None).is_err());
    assert_denied(
        fixture
            .reschedule(
                7,
                first_booking_id,
                (START + 2 * HOUR, START + 3 * HOUR),
                Some(7),
            )
            .unwrap(),
    );

    let movable = fixture.reserve(18, "reschedule-first");
    let movable_id = booking_id(&movable).unwrap();
    let movable_calendar_uid = fixture.calendar_uid(7, movable_id);
    let moved_range = (START + HOUR, START + 2 * HOUR);
    let outbox_before_reschedule = fixture.outbox_count();
    let reschedule_messages_before = fixture.query(
        "SELECT COUNT(*) FROM _zelyra_outbox WHERE payload LIKE '%Your room booking time or resource has changed.%' AND payload NOT LIKE '%<slot />%'",
        vec![],
    ).rows[0][0].parse::<i64>().unwrap();
    assert_eq!(
        fixture
            .reschedule(7, movable_id, moved_range, Some(7))
            .unwrap(),
        Value::Result(Ok(Box::new(Value::Bool(true))))
    );
    assert_eq!(fixture.outbox_count(), outbox_before_reschedule + 1);
    assert_eq!(
        fixture
            .query(
                "SELECT calendar_sequence FROM booking_events WHERE tenant_id = :tenant AND id = :booking",
                vec![
                    ("tenant".into(), QueryValue::Int(7)),
                    ("booking".into(), QueryValue::Int(movable_id)),
                ],
            )
            .rows[0][0]
            .parse::<i64>()
            .unwrap(),
        1,
        "rescheduling advances the persisted iTIP sequence"
    );
    let reschedule_mail =
        fixture.mail_payload_for_calendar_event(&movable_calendar_uid, "REQUEST", 1);
    assert_eq!(reschedule_mail["attachments"][0]["filename"], "booking.ics");
    assert_eq!(
        reschedule_mail["attachments"][0]["content_type"],
        "text/calendar; method=REQUEST; charset=utf-8"
    );
    assert!(reschedule_mail["attachments"][0]["content"]
        .as_str()
        .is_some_and(|content| !content.is_empty()));
    assert_eq!(
        fixture.query(
            "SELECT COUNT(*) FROM _zelyra_outbox WHERE payload LIKE '%Your room booking time or resource has changed.%' AND payload NOT LIKE '%<slot />%'",
            vec![],
        ).rows[0][0].parse::<i64>().unwrap(),
        reschedule_messages_before + 1,
        "the rescheduling notification must include one updated iTIP request"
    );
    assert_eq!(
        fixture
            .reschedule(7, movable_id, moved_range, Some(7))
            .unwrap(),
        Value::Result(Ok(Box::new(Value::Bool(false))))
    );
    assert_eq!(
        fixture.outbox_count(),
        outbox_before_reschedule + 1,
        "same-target retry must not duplicate the reschedule email"
    );
    assert!(fixture
        .reschedule(9, movable_id, (START + 2 * HOUR, START + 3 * HOUR), Some(7))
        .is_err());
    assert!(fixture
        .reschedule(7, movable_id, (START + 2 * HOUR, START + 3 * HOUR), None)
        .is_err());
    assert_denied(
        fixture
            .reschedule(7, movable_id, (START + 4 * HOUR, START + 5 * HOUR), Some(7))
            .unwrap(),
    );
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                18,
                moved_range,
                "reschedule-conflict",
                Some(7),
            )
            .unwrap(),
    );
    let rescheduled_row = fixture.query(
        "SELECT starts_at, ends_at FROM booking_events WHERE tenant_id = 7 AND id = :id",
        vec![("id".into(), QueryValue::Int(movable_id))],
    );
    let expected_moved_range = if fixture.postgres {
        ("2024-01-01T01:00:00.000Z", "2024-01-01T02:00:00.000Z")
    } else {
        ("2024-01-01 01:00:00", "2024-01-01 02:00:00")
    };
    assert_eq!(rescheduled_row.rows[0][0], expected_moved_range.0);
    assert_eq!(rescheduled_row.rows[0][1], expected_moved_range.1);
    let contested_range = (START + 2 * HOUR, START + 3 * HOUR);
    let (move_result, reserve_result) =
        fixture.race_reschedule_and_reserve(movable_id, contested_range);
    let moved = move_result.unwrap();
    let reserved = reserve_result.unwrap();
    let move_succeeded =
        matches!(&moved, Value::Result(Ok(result)) if **result == Value::Bool(true));
    let reserve_succeeded = booking_id(&reserved).is_some();
    assert_eq!(
        move_succeeded as u8 + reserve_succeeded as u8,
        1,
        "exactly one operation should claim the last slot: move={moved:?}, reserve={reserved:?}"
    );
    assert_eq!(
        fixture
            .query(
                "SELECT COUNT(*) FROM booking_events WHERE tenant_id = 7 AND room_id = 18 AND status = 'Confirmed' AND starts_at < :end AND ends_at > :start",
                vec![
                    ("start".into(), QueryValue::Timestamp(contested_range.0)),
                    ("end".into(), QueryValue::Timestamp(contested_range.1)),
                ],
            )
            .rows[0][0],
        "1",
        "concurrent reschedule and reservation must not exceed capacity"
    );
    let cross_resource = booking_id(&fixture.reserve(16, "cross-resource-first")).unwrap();
    let cross_range = (START + 2 * HOUR, START + 3 * HOUR);
    let outbox_before_cross_move = fixture.outbox_count();
    assert_eq!(
        fixture
            .reschedule_to(7, cross_resource, 12, cross_range, Some(7))
            .unwrap(),
        Value::Result(Ok(Box::new(Value::Bool(true))))
    );
    assert_eq!(fixture.outbox_count(), outbox_before_cross_move + 1);
    assert_eq!(
        fixture
            .reschedule_to(7, cross_resource, 12, cross_range, Some(7))
            .unwrap(),
        Value::Result(Ok(Box::new(Value::Bool(false))))
    );
    assert_eq!(fixture.outbox_count(), outbox_before_cross_move + 1);
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                12,
                cross_range,
                "moved-capacity",
                Some(7),
            )
            .unwrap(),
    );
    assert!(booking_id(
        &fixture
            .call(
                "reserve_booking",
                7,
                16,
                cross_range,
                "old-resource-freed",
                Some(7)
            )
            .unwrap()
    )
    .is_some());
    let moved_room = fixture.query(
        "SELECT room_id FROM booking_events WHERE tenant_id = 7 AND id = :id",
        vec![("id".into(), QueryValue::Int(cross_resource))],
    );
    assert_eq!(moved_room.rows[0][0], "12");
    assert!(fixture
        .reschedule_to(7, cross_resource, 99, cross_range, Some(7))
        .is_err());
    let racing_booking = fixture.reserve(26, "cross-resource-race-booking");
    let racing_move = booking_id(&racing_booking).unwrap_or_else(|| panic!("{racing_booking:?}"));
    let (move_result, reserve_result) =
        fixture.race_cross_resource_move_and_reserve(racing_move, 25, cross_range);
    let moved = move_result.unwrap();
    let reserved = reserve_result.unwrap();
    let move_succeeded =
        matches!(&moved, Value::Result(Ok(result)) if **result == Value::Bool(true));
    let reserve_succeeded = booking_id(&reserved).is_some();
    assert_eq!(
        move_succeeded as u8 + reserve_succeeded as u8,
        1,
        "exactly one cross-resource move or reservation should claim the last slot: move={moved:?}, reserve={reserved:?}"
    );
    assert_eq!(
        fixture
            .query(
                "SELECT COUNT(*) FROM booking_events WHERE tenant_id = 7 AND room_id = 25 AND status = 'Confirmed' AND starts_at < :end AND ends_at > :start",
                vec![
                    ("start".into(), QueryValue::Timestamp(cross_range.0)),
                    ("end".into(), QueryValue::Timestamp(cross_range.1)),
                ],
            )
            .rows[0][0],
        "1",
        "a cross-resource move and a reservation must not exceed target capacity"
    );
    assert!(booking_id(&fixture.reserve(11, "after-cancel")).is_some());
    assert_eq!(fixture.count(11), 2);
    let booked = fixture
        .query("SELECT COUNT(*) FROM booking_events", vec![])
        .rows[0][0]
        .parse::<i64>()
        .unwrap();
    assert_eq!(
        fixture.outbox_count(),
        booked + 4 + move_succeeded as i64,
        "both cancellations and successful reschedules each queue exactly one extra message"
    );
    let weighted_race = fixture.race_weighted(23, 2);
    assert_eq!(
        weighted_race
            .iter()
            .filter(|value| booking_id(value).is_some())
            .count(),
        1,
        "only one concurrent two-unit booking fits capacity three"
    );
    assert!(booking_id(&fixture.reserve_units(23, "weighted-last-unit", 1)).is_some());
    assert_denied(fixture.reserve_units(23, "weighted-over-capacity", 1));
    assert_eq!(
        fixture
            .query(
                "SELECT SUM(units) FROM booking_events WHERE room_id = 23 AND status = 'Confirmed'",
                vec![],
            )
            .rows[0][0],
        "3"
    );

    let weighted_full = fixture.reserve_units(24, "weighted-full", 2);
    let weighted_full_id = booking_id(&weighted_full).expect("weighted booking is stored");
    assert!(booking_id(&fixture.reserve_units(24, "weighted-one", 1)).is_some());
    let weighted_target = (START + HOUR, START + 2 * HOUR);
    assert!(booking_id(
        &fixture
            .call_units(
                7,
                24,
                weighted_target,
                "weighted-reschedule-blocker",
                2,
                Some(7),
            )
            .unwrap()
    )
    .is_some());
    assert_denied(
        fixture
            .reschedule(7, weighted_full_id, weighted_target, Some(7))
            .unwrap(),
    );
    assert_eq!(
        fixture
            .query(
                "SELECT units FROM booking_events WHERE tenant_id = 7 AND id = :id",
                vec![("id".into(), QueryValue::Int(weighted_full_id))],
            )
            .rows[0][0],
        "2",
        "a rejected weighted reschedule must preserve the booking weight"
    );
    assert_denied(fixture.reserve_units(24, "weighted-over-capacity", 1));
    assert_denied(fixture.reserve_units(24, "weighted-zero", 0));
    assert_denied(fixture.reserve_units(24, "weighted-over-request", 4));
    let weighted_retry = fixture
        .call_units(
            7,
            24,
            (START + 2 * HOUR, START + 3 * HOUR),
            "weighted-key-reuse",
            1,
            Some(7),
        )
        .unwrap();
    assert!(booking_id(&weighted_retry).is_some());
    assert_eq!(
        fixture
            .call_units(
                7,
                24,
                (START + 2 * HOUR, START + 3 * HOUR),
                "weighted-key-reuse",
                1,
                Some(7),
            )
            .unwrap(),
        weighted_retry,
        "same key and requested units returns the original booking"
    );
    assert_denied(
        fixture
            .call_units(
                7,
                24,
                (START + HOUR, START + 2 * HOUR),
                "weighted-key-reuse",
                2,
                Some(7),
            )
            .unwrap(),
    );
    assert_eq!(
        fixture
            .query(
                "SELECT units FROM booking_events WHERE tenant_id = 7 AND room_id = 24 ORDER BY id LIMIT 1",
                vec![],
            )
            .rows[0][0],
        "2"
    );
    let upper = fixture
        .call(
            "reserve_booking",
            7,
            14,
            (START + 2 * HOUR, START + 3 * HOUR),
            "CASE",
            Some(7),
        )
        .unwrap();
    let lower = fixture
        .call(
            "reserve_booking",
            7,
            14,
            (START + 2 * HOUR, START + 3 * HOUR),
            "case",
            Some(7),
        )
        .unwrap();
    assert!(booking_id(&upper).is_some() && booking_id(&lower).is_some());
    assert_ne!(
        upper, lower,
        "Opaque request keys retain their case-sensitive identity"
    );

    let batch = |second| {
        execute_api_function_with_capabilities_and_policies(
            &fixture.program,
            "batch_tenants",
            vec![Value::Int(7), Value::Int(second)],
            Some(&fixture.url),
            None,
            None,
            Some(7),
        )
    };
    assert!(
        batch(9).is_err(),
        "A batch cannot write for a different verified tenant"
    );
    assert_eq!(
        fixture
            .query(
                "SELECT COUNT(*) FROM booking_rooms WHERE id IN (20, 21)",
                vec![]
            )
            .rows[0][0],
        "0",
        "A rejected later statement must leave no earlier write"
    );
    batch(7).unwrap();
    assert_eq!(
        fixture
            .query(
                "SELECT COUNT(*) FROM booking_rooms WHERE id IN (20, 21) AND tenant_id = 7",
                vec![]
            )
            .rows[0][0],
        "2"
    );
    let directory = temporary_directory("calendar-live-cli");
    fs::create_dir_all(&directory).unwrap();
    let entry = directory.join("main.zyl");
    let source = include_str!("../../examples/native_calendar_booking.zyl");
    let source = if fixture.postgres {
        source.replace("engine: mariadb", "engine: postgres")
    } else {
        source.to_owned()
    };
    let source = source.replace("fn main() {}", r#"
        fn main() uses Email, Clock, Database(read: [booking_rooms, booking_windows, booking_weekly_rules, booking_date_exceptions, booking_date_exception_windows, booking_events]), Database(write: [booking_events, _zelyra_outbox]) {
            tenant = json_decode<TenantId>("7")
            room_id = json_decode<Id>("16")
            start = json_decode<Timestamp>("1704067200000")
            end = json_decode<Timestamp>("1704070800000")
            first = reserve_booking(tenant, room_id, start, end, "cli-request", "customer@example.test", 1)
            assert_ok(first)
            assert_eq(first, reserve_booking(tenant, room_id, start, end, "cli-request", "customer@example.test", 1))
            print("PASS native calendar CLI reservation")
        }
    "#);
    fs::write(&entry, source).unwrap();
    fs::write(
        directory.join("zelyra.toml"),
        "[capabilities]\ndatabase = true\nemail = true\nclock = true\nrandom = true\n",
    )
    .unwrap();
    let result = Command::new(binary())
        .args(["run", entry.to_str().unwrap()])
        .env("ZELYRA_DATABASE_MAIN_URL", &fixture.url)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("PASS native calendar CLI reservation")
    );
    assert_eq!(fixture.count(16), 2);
    let source = include_str!("../../examples/native_calendar_booking.zyl");
    let source = if fixture.postgres {
        source.replace("engine: mariadb", "engine: postgres")
    } else {
        source.to_owned()
    };
    fs::write(&entry, source).unwrap();
    let arguments = "[7,17]";
    let prepared = Command::new(binary())
        .args([
            "task",
            "run",
            entry.to_str().unwrap(),
            "prepare_demo",
            "--args",
            arguments,
        ])
        .env("ZELYRA_DATABASE_MAIN_URL", &fixture.url)
        .output()
        .unwrap();
    assert!(
        prepared.status.success(),
        "{}",
        String::from_utf8_lossy(&prepared.stderr)
    );
    let arguments =
        "[7,17,1704067200000,1704070800000,\"task-request\",\"customer@example.test\",1]";
    for _ in 0..2 {
        let reserved = Command::new(binary())
            .args([
                "task",
                "run",
                entry.to_str().unwrap(),
                "reserve",
                "--args",
                arguments,
            ])
            .env("ZELYRA_DATABASE_MAIN_URL", &fixture.url)
            .output()
            .unwrap();
        assert!(
            reserved.status.success(),
            "{}",
            String::from_utf8_lossy(&reserved.stderr)
        );
    }
    assert_eq!(fixture.count(17), 1);
    let task_booking_id = fixture
        .query(
            "SELECT id FROM booking_events WHERE tenant_id = 7 AND room_id = 17",
            vec![],
        )
        .rows[0][0]
        .parse::<i64>()
        .unwrap();
    let rescheduled = Command::new(binary())
        .args([
            "task",
            "run",
            entry.to_str().unwrap(),
            "reschedule",
            "--args",
            &format!("[7,{task_booking_id},17,1704070800000,1704074400000]"),
        ])
        .env("ZELYRA_DATABASE_MAIN_URL", &fixture.url)
        .output()
        .unwrap();
    assert!(
        rescheduled.status.success(),
        "{}",
        String::from_utf8_lossy(&rescheduled.stderr)
    );
    let canceled = Command::new(binary())
        .args([
            "task",
            "run",
            entry.to_str().unwrap(),
            "cancel",
            "--args",
            &format!("[7,{task_booking_id}]"),
        ])
        .env("ZELYRA_DATABASE_MAIN_URL", &fixture.url)
        .output()
        .unwrap();
    assert!(
        canceled.status.success(),
        "{}",
        String::from_utf8_lossy(&canceled.stderr)
    );
    assert_eq!(
        fixture
            .query(
                "SELECT status FROM booking_events WHERE tenant_id = 7 AND id = :id",
                vec![("id".into(), QueryValue::Int(task_booking_id))],
            )
            .rows[0][0],
        "Cancelled"
    );
    let reminder_range = (START - HOUR, START + 4 * HOUR);
    let custom_reminder = |subject: &str, message: &str| {
        execute_api_function_with_capabilities_and_policies(
            &fixture.program,
            "queue_booking_reminders_with_message",
            vec![
                Value::Int(7),
                Value::Timestamp(reminder_range.0),
                Value::Timestamp(reminder_range.1),
                Value::String(subject.into()),
                Value::String(message.into()),
            ],
            Some(&fixture.url),
            None,
            None,
            Some(7),
        )
        .unwrap()
    };
    assert_denied(custom_reminder("", "message"));
    assert!(fixture.queue_reminders(9, reminder_range, Some(7)).is_err());
    assert!(fixture.queue_reminders(7, reminder_range, None).is_err());
    assert_denied(
        fixture
            .queue_reminders(7, (START + HOUR, START), Some(7))
            .unwrap(),
    );
    let reminder_candidates = fixture
        .query(
            "SELECT COUNT(*) FROM booking_events WHERE tenant_id = 7 AND status = 'Confirmed' AND starts_at >= :from AND starts_at < :until",
            vec![
                ("from".into(), QueryValue::Timestamp(reminder_range.0)),
                ("until".into(), QueryValue::Timestamp(reminder_range.1)),
            ],
        )
        .rows[0][0]
        .parse::<i64>()
        .unwrap();
    let outbox_before_reminders = fixture.outbox_count();
    let (first_reminder_run, second_reminder_run) = fixture.race_reminder_workers(reminder_range);
    let first_reminder_run = first_reminder_run.unwrap();
    let second_reminder_run = second_reminder_run.unwrap();
    let queued =
        result_int(&first_reminder_run).unwrap() + result_int(&second_reminder_run).unwrap();
    assert!(
        queued > 0,
        "parallel workers must contend over actual reminders"
    );
    assert_eq!(queued, reminder_candidates);
    assert_eq!(fixture.outbox_count(), outbox_before_reminders + queued);
    fixture.query(
        "INSERT INTO booking_events (tenant_id, room_id, starts_at, ends_at, units, customer_email, organizer_email, status, request_key_hash, request_hash) VALUES (7, 11, :start, :end, 1, 'custom@example.test', 'calendar@example.test', 'Confirmed', :key, :hash)",
        vec![("start".into(), QueryValue::Timestamp(START)), ("end".into(), QueryValue::Timestamp(START + HOUR)), ("key".into(), QueryValue::String("c".repeat(64))), ("hash".into(), QueryValue::String("d".repeat(64)))],
    );
    assert_eq!(
        result_int(&custom_reminder("Custom subject", "Custom message")),
        Some(1)
    );
    let custom_payloads = fixture.query(
        "SELECT COUNT(*) FROM _zelyra_outbox WHERE payload LIKE '%Custom subject%' AND payload LIKE '%Custom message%'", vec![],
    ).rows[0][0].parse::<i64>().unwrap();
    assert_eq!(custom_payloads, 1);
    assert_eq!(
        result_int(&custom_reminder("Custom subject", "Custom message")),
        Some(0)
    );
    assert_eq!(
        result_int(&fixture.queue_reminders(7, reminder_range, Some(7)).unwrap()),
        Some(0),
        "reminder retries do not queue duplicates"
    );
    let reminder_cli = Command::new(binary())
        .args([
            "task",
            "run",
            entry.to_str().unwrap(),
            "remind",
            "--args",
            "[7,1704063600000,1704081600000]",
        ])
        .env("ZELYRA_DATABASE_MAIN_URL", &fixture.url)
        .output()
        .unwrap();
    assert!(
        reminder_cli.status.success(),
        "{}",
        String::from_utf8_lossy(&reminder_cli.stderr)
    );
    fs::remove_dir_all(directory).unwrap();
    // A retry never reactivates a cancelled original booking.
    assert_eq!(fixture.reserve(11, "first"), first);

    fixture.apply("INSERT INTO booking_date_exceptions (tenant_id, room_id, on_date, exception_key, closed) VALUES (7, 27, '2024-01-03', '2222222222222222222222222222222222222222222222222222222222222222', false), (7, 27, '2024-01-03', '3333333333333333333333333333333333333333333333333333333333333333', false)");
    let duplicate_exceptions = fixture.query(
        "SELECT id FROM booking_date_exceptions WHERE tenant_id = 7 AND room_id = 27 AND on_date = '2024-01-03' ORDER BY id",
        vec![],
    );
    for row in duplicate_exceptions.rows {
        fixture.query(
            "INSERT INTO booking_date_exception_windows (tenant_id, exception_id, starts_at, ends_at) VALUES (7, :exception_id, '10:00:00', '11:00:00')",
            vec![("exception_id".into(), QueryValue::Int(row[0].parse().unwrap()))],
        );
    }
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                27,
                (
                    utc_millis("2024-01-03", "10:15:00"),
                    utc_millis("2024-01-03", "10:45:00"),
                ),
                "duplicate-date-exceptions",
                Some(7),
            )
            .unwrap(),
    );

    let manual_windows = (0..1001)
        .map(|_| "(7, 18, '2024-01-01 10:00:00', '2024-01-01 11:00:00', true)")
        .collect::<Vec<_>>()
        .join(", ");
    fixture.apply(&format!(
        "INSERT INTO booking_windows (tenant_id, room_id, starts_at, ends_at, enabled) VALUES {manual_windows}"
    ));
    assert_denied(
        fixture
            .call(
                "reserve_booking",
                7,
                18,
                (START + 10 * HOUR, START + 11 * HOUR),
                "manual-window-limit",
                Some(7),
            )
            .unwrap(),
    );

    let issue = || match execute_api_function_with_capabilities_and_policies(
        &fixture.program,
        "issue_booking_token",
        vec![Value::Int(7), Value::Int(26)],
        Some(&fixture.url),
        None,
        None,
        Some(7),
    )
    .unwrap()
    {
        Value::Result(Ok(value)) => match *value {
            Value::String(value) => value,
            other => panic!("unexpected token: {other:?}"),
        },
        other => panic!("token issuance failed: {other:?}"),
    };
    let redeem = |token: &str, start: i64, tenant: i64, session: Option<i64>| {
        execute_api_function_with_capabilities_and_policies(
            &fixture.program,
            "reserve_with_booking_token",
            vec![
                Value::Int(tenant),
                Value::String(token.into()),
                Value::Timestamp(start),
                Value::Timestamp(start + HOUR),
                Value::String("token-request".into()),
                Value::String("token@example.test".into()),
                Value::Int(1),
            ],
            Some(&fixture.url),
            None,
            None,
            session,
        )
    };
    let token = issue();
    assert_eq!(token.len(), 72);
    let rows = fixture.query(
        "SELECT token_hash FROM booking_tokens WHERE tenant_id = 7",
        vec![],
    );
    assert_eq!(rows.rows.len(), 1);
    assert_ne!(rows.rows[0][0], token);
    assert!(redeem(&token, START + 3 * HOUR, 7, Some(9)).is_err());
    assert_denied(redeem(&token, START + 3 * HOUR, 9, Some(9)).unwrap());
    assert_denied(redeem(&token, START + 5 * HOUR, 7, Some(7)).unwrap());
    let before_expiry_booking = fixture.count(26);
    let before_expiry_outbox = fixture.outbox_count();
    let expired_during_booking =
        zelyra_runtime::execute_function_with_host_services_and_capabilities_and_policies(
            &fixture.program,
            "reserve_with_booking_token",
            vec![
                Value::Int(7),
                Value::String(token.clone()),
                Value::Timestamp(START + 3 * HOUR),
                Value::Timestamp(START + 4 * HOUR),
                Value::String("token-expiry-race".into()),
                Value::String("token@example.test".into()),
                Value::Int(1),
            ],
            Some(&fixture.url),
            None,
            None,
            Arc::new(ExpiringClock {
                calls: std::sync::atomic::AtomicUsize::new(0),
                now: chrono::Utc::now().timestamp_millis(),
            }),
        )
        .unwrap();
    assert_denied(expired_during_booking);
    assert_eq!(fixture.count(26), before_expiry_booking);
    assert_eq!(fixture.outbox_count(), before_expiry_outbox);
    assert_eq!(
        fixture
            .query(
                "SELECT COUNT(*) FROM booking_token_audit WHERE action = 'consumed'",
                vec![]
            )
            .rows[0][0],
        "0"
    );
    let gate = Arc::new(Barrier::new(3));
    let results = thread::scope(|scope| {
        let a = Arc::clone(&gate);
        let token_ref = &token;
        let redeem_ref = &redeem;
        let first = scope.spawn(move || {
            a.wait();
            redeem_ref(token_ref, START + 3 * HOUR, 7, Some(7))
        });
        let b = Arc::clone(&gate);
        let second = scope.spawn(move || {
            b.wait();
            redeem_ref(token_ref, START + 3 * HOUR, 7, Some(7))
        });
        gate.wait();
        [
            first.join().unwrap().unwrap(),
            second.join().unwrap().unwrap(),
        ]
    });
    assert_eq!(
        results
            .iter()
            .filter(|value| booking_id(value).is_some())
            .count(),
        1
    );
    assert_eq!(fixture.query("SELECT COUNT(*) FROM booking_token_audit WHERE action = 'consumed' AND tenant_id = 7 AND booking_id IS NOT NULL", vec![]).rows[0][0], "1");
    assert_eq!(
        results
            .iter()
            .filter(|value| matches!(value, Value::Result(Err(_))))
            .count(),
        1
    );

    let revoked = issue();
    let revoke = |value: &str| {
        execute_api_function_with_capabilities_and_policies(
            &fixture.program,
            "revoke_booking_token",
            vec![Value::Int(7), Value::String(value.into())],
            Some(&fixture.url),
            None,
            None,
            Some(7),
        )
        .unwrap()
    };
    assert!(
        matches!(revoke(&revoked), Value::Result(Ok(value)) if matches!(*value, Value::Bool(true)))
    );
    assert!(
        matches!(revoke(&revoked), Value::Result(Ok(value)) if matches!(*value, Value::Bool(false)))
    );
    assert_denied(redeem(&revoked, START + 3 * HOUR, 7, Some(7)).unwrap());

    let expired = issue();
    fixture.apply("UPDATE booking_tokens SET expires_at = '2020-01-01 00:00:00' WHERE tenant_id = 7 AND consumed = false AND revoked = false");
    assert_denied(redeem(&expired, START + 3 * HOUR, 7, Some(7)).unwrap());
}

#[test]
#[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_calendar197_test"]
fn public_booking_runs_through_cli_server_and_project_env() {
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        process::{Child, Stdio},
        time::Duration,
    };
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let fixture = CalendarFixture::open();
    let directory = temporary_directory("public-booking-http");
    fs::create_dir_all(&directory).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let entry = directory.join("main.zyl");
    let source = include_str!("../../examples/native_calendar_booking.zyl");
    fs::write(
        &entry,
        if fixture.postgres {
            source.replace("engine: mariadb", "engine: postgres")
        } else {
            source.to_owned()
        },
    )
    .unwrap();
    let config = directory.join("zelyra.toml");
    fs::write(&config, "[calendar]\npublic_booking = true\n[capabilities]\ndatabase = true\nemail = true\nclock = true\nrandom = true\n[features]\napi = false\n").unwrap();
    let env_path = directory.join(".env");
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&env_path)
            .unwrap();
        writeln!(file, "ZELYRA_DATABASE_MAIN_URL={}", fixture.url).unwrap();
    }
    #[cfg(not(unix))]
    fs::write(
        &env_path,
        format!("ZELYRA_DATABASE_MAIN_URL={}\n", fixture.url),
    )
    .unwrap();
    let disabled = Command::new(binary())
        .args(["serve", entry.to_str().unwrap(), "127.0.0.1:0"])
        .env_remove("ZELYRA_DATABASE_MAIN_URL")
        .env_remove("DATABASE_URL")
        .env_remove("ZELYRA_FEATURE_API")
        .output()
        .unwrap();
    assert!(!disabled.status.success());
    assert!(String::from_utf8_lossy(&disabled.stderr)
        .contains("public calendar booking requires the API and web features"));
    let disabled_check = Command::new(binary())
        .args(["check", entry.to_str().unwrap()])
        .env_remove("ZELYRA_FEATURE_API")
        .output()
        .unwrap();
    assert!(!disabled_check.status.success());
    assert!(String::from_utf8_lossy(&disabled_check.stderr)
        .contains("public calendar booking requires the API and web features"));
    fs::write(&config, "[calendar]\npublic_booking = true\npublic_cancellation = true\npublic_rescheduling = true\npublic_feed = true\n[capabilities]\ndatabase = true\nemail = true\nclock = true\nrandom = true\n").unwrap();
    let issued = Command::new(binary())
        .args([
            "task",
            "run",
            entry.to_str().unwrap(),
            "issue_token",
            "--args",
            "[7,11]",
        ])
        .env_remove("ZELYRA_DATABASE_MAIN_URL")
        .env_remove("DATABASE_URL")
        .env_remove("ZELYRA_FEATURE_API")
        .output()
        .unwrap();
    assert!(
        issued.status.success(),
        "{}",
        String::from_utf8_lossy(&issued.stderr)
    );
    let issued_token = String::from_utf8_lossy(&issued.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
        .find(|(id, value)| *id > 0 && value.len() == 72)
        .expect("issue_token must return a token");
    let (token_id, token) = issued_token;
    let listed = Command::new(binary())
        .args([
            "task",
            "run",
            entry.to_str().unwrap(),
            "list_tokens",
            "--args",
            "[7]",
        ])
        .env_remove("ZELYRA_DATABASE_MAIN_URL")
        .env_remove("DATABASE_URL")
        .env_remove("ZELYRA_FEATURE_API")
        .output()
        .unwrap();
    assert!(listed.status.success());
    let listed_stdout = String::from_utf8_lossy(&listed.stdout);
    assert!(listed_stdout.contains(&token_id.to_string()));
    assert!(!listed_stdout.contains(&token));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let child = Command::new(binary())
        .args(["serve", entry.to_str().unwrap(), &address.to_string()])
        .env_remove("ZELYRA_DATABASE_MAIN_URL")
        .env_remove("DATABASE_URL")
        .env_remove("ZELYRA_FEATURE_API")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut server = Server(child);
    let mut stream = None;
    for _ in 0..200 {
        if let Ok(connection) = TcpStream::connect_timeout(&address, Duration::from_millis(100)) {
            stream = Some(connection);
            break;
        }
        assert!(
            server.0.try_wait().unwrap().is_none(),
            "calendar server exited before listening"
        );
        thread::sleep(Duration::from_millis(50));
    }
    let mut stream = stream.expect("calendar server did not start");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut slots_stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    slots_stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let slots_body = serde_json::json!({"token":token,"local_date":"2024-01-01","duration_minutes":60,"units":1}).to_string();
    write!(slots_stream, "POST /__zelyra/calendar/slots HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", slots_body.len(), slots_body).unwrap();
    let mut slots_response = String::new();
    slots_stream.read_to_string(&mut slots_response).unwrap();
    assert!(
        slots_response.starts_with("HTTP/1.1 200 "),
        "slot lookup did not return 200: {slots_response}"
    );
    assert!(slots_response
        .to_ascii_lowercase()
        .contains("cache-control: no-store"));
    assert!(!slots_response.contains(&token));
    let slots_payload =
        serde_json::from_str::<serde_json::Value>(slots_response.split("\r\n\r\n").nth(1).unwrap())
            .unwrap();
    assert_eq!(slots_payload["time_zone"], "UTC");
    assert!(slots_payload["slots"]
        .as_array()
        .unwrap()
        .iter()
        .any(|slot| { slot["starts_at"] == START && slot["ends_at"] == START + HOUR }));
    let body = serde_json::json!({"token":token,"starts_at":START,"ends_at":START+HOUR,"request_key":"public-http","customer_email":"public@example.test","units":1}).to_string();
    write!(stream, "POST /__zelyra/calendar/book HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(
        response.starts_with("HTTP/1.1 201 "),
        "public booking did not return 201: {response}"
    );
    assert!(response
        .to_ascii_lowercase()
        .contains("cache-control: no-store"));
    assert!(!response.contains(&token));
    let response_body = response.split("\r\n\r\n").nth(1).unwrap();
    let booking_id = serde_json::from_str::<serde_json::Value>(response_body).unwrap()
        ["booking_id"]
        .as_i64()
        .unwrap();
    let mut consumed_slots_stream =
        TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    consumed_slots_stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let body = serde_json::json!({"token":token,"local_date":"2024-01-01","duration_minutes":60,"units":1}).to_string();
    write!(consumed_slots_stream, "POST /__zelyra/calendar/slots HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
    let mut consumed_slots_response = String::new();
    consumed_slots_stream
        .read_to_string(&mut consumed_slots_response)
        .unwrap();
    assert!(
        consumed_slots_response.starts_with("HTTP/1.1 404 "),
        "consumed booking token must not browse slots: {consumed_slots_response}"
    );
    let issue_slot_token = |room_id: i64| {
        let output = Command::new(binary())
            .args([
                "task",
                "run",
                entry.to_str().unwrap(),
                "issue_token",
                "--args",
                &format!("[7,{room_id}]"),
            ])
            .env_remove("ZELYRA_DATABASE_MAIN_URL")
            .env_remove("DATABASE_URL")
            .env_remove("ZELYRA_FEATURE_API")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
            .find(|(id, value)| *id > 0 && value.len() == 72)
            .expect("issue_token must return a token")
            .1
    };
    let berlin_token = issue_slot_token(28);
    let berlin_slots_response = post_json(
        address,
        "/__zelyra/calendar/slots",
        serde_json::json!({"token":berlin_token,"local_date":"2024-01-07","duration_minutes":60,"units":1}),
    );
    assert!(
        berlin_slots_response.starts_with("HTTP/1.1 200 "),
        "Berlin slot query failed: {berlin_slots_response}"
    );
    let berlin_slots = serde_json::from_str::<serde_json::Value>(
        berlin_slots_response.split("\r\n\r\n").nth(1).unwrap(),
    )
    .unwrap();
    assert_eq!(berlin_slots["time_zone"], "Europe/Berlin");
    assert!(berlin_slots["slots"]
        .as_array()
        .unwrap()
        .iter()
        .any(|slot| {
            slot["starts_at"] == utc_millis("2024-01-07", "01:30:00")
                && slot["ends_at"] == utc_millis("2024-01-07", "02:30:00")
        }));

    let exception_token = issue_slot_token(27);
    let exception_slots_response = post_json(
        address,
        "/__zelyra/calendar/slots",
        serde_json::json!({"token":exception_token,"local_date":"2024-01-02","duration_minutes":60,"units":1}),
    );
    assert!(
        exception_slots_response.starts_with("HTTP/1.1 200 "),
        "date-exception slot query failed: {exception_slots_response}"
    );
    let exception_slots = serde_json::from_str::<serde_json::Value>(
        exception_slots_response.split("\r\n\r\n").nth(1).unwrap(),
    )
    .unwrap();
    assert_eq!(exception_slots["slots"].as_array().unwrap().len(), 2);
    assert!(exception_slots["slots"]
        .as_array()
        .unwrap()
        .iter()
        .any(|slot| {
            slot["starts_at"] == utc_millis("2024-01-02", "10:30:00")
                && slot["ends_at"] == utc_millis("2024-01-02", "11:30:00")
        }));
    assert!(exception_slots["slots"]
        .as_array()
        .unwrap()
        .iter()
        .any(|slot| {
            slot["starts_at"] == utc_millis("2024-01-02", "13:00:00")
                && slot["ends_at"] == utc_millis("2024-01-02", "14:00:00")
        }));
    let issued_reschedule = Command::new(binary())
        .args([
            "task",
            "run",
            entry.to_str().unwrap(),
            "issue_reschedule_token",
            "--args",
            &format!("[7,{booking_id}]"),
        ])
        .env_remove("ZELYRA_DATABASE_MAIN_URL")
        .env_remove("DATABASE_URL")
        .env_remove("ZELYRA_FEATURE_API")
        .output()
        .unwrap();
    assert!(
        issued_reschedule.status.success(),
        "{}",
        String::from_utf8_lossy(&issued_reschedule.stderr)
    );
    let (_, reschedule_token) = String::from_utf8_lossy(&issued_reschedule.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
        .find(|(_, value)| value.len() == 72)
        .unwrap();
    let mut reschedule_stream =
        TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    reschedule_stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let body =
        serde_json::json!({"token":reschedule_token,"starts_at":START+HOUR,"ends_at":START+2*HOUR})
            .to_string();
    write!(reschedule_stream, "POST /__zelyra/calendar/reschedule HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
    let mut reschedule_response = String::new();
    reschedule_stream
        .read_to_string(&mut reschedule_response)
        .unwrap();
    assert!(
        reschedule_response.starts_with("HTTP/1.1 200 "),
        "{reschedule_response}"
    );
    assert!(!reschedule_response.contains(&reschedule_token));
    assert!(reschedule_response
        .to_ascii_lowercase()
        .contains("cache-control: no-store"));
    let issued_feed = Command::new(binary())
        .args([
            "task",
            "run",
            entry.to_str().unwrap(),
            "issue_feed_token",
            "--args",
            "[7,11]",
        ])
        .env_remove("ZELYRA_DATABASE_MAIN_URL")
        .env_remove("DATABASE_URL")
        .env_remove("ZELYRA_FEATURE_API")
        .output()
        .unwrap();
    assert!(
        issued_feed.status.success(),
        "{}",
        String::from_utf8_lossy(&issued_feed.stderr)
    );
    let (_, feed_token) = String::from_utf8_lossy(&issued_feed.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
        .find(|(_, value)| value.len() == 72)
        .unwrap();
    let mut feed_stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    feed_stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let body = serde_json::json!({"token":feed_token,"starts_at":START,"ends_at":START+4*HOUR})
        .to_string();
    write!(feed_stream, "POST /__zelyra/calendar/feed HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
    let mut feed_response = String::new();
    feed_stream.read_to_string(&mut feed_response).unwrap();
    assert!(
        feed_response.starts_with("HTTP/1.1 200 "),
        "{feed_response}"
    );
    assert!(feed_response
        .to_ascii_lowercase()
        .contains("content-type: text/calendar"));
    assert!(feed_response.contains("BEGIN:VEVENT"));
    assert!(!feed_response.contains(&feed_token) && !feed_response.contains("public@example.test"));
    assert!(feed_response
        .to_ascii_lowercase()
        .contains("cache-control: no-store"));
    let issued_cancel = Command::new(binary())
        .args([
            "task",
            "run",
            entry.to_str().unwrap(),
            "issue_cancel_token",
            "--args",
            &format!("[7,{booking_id}]"),
        ])
        .env_remove("ZELYRA_DATABASE_MAIN_URL")
        .env_remove("DATABASE_URL")
        .env_remove("ZELYRA_FEATURE_API")
        .output()
        .unwrap();
    assert!(
        issued_cancel.status.success(),
        "{}",
        String::from_utf8_lossy(&issued_cancel.stderr)
    );
    let (_, cancel_token) = String::from_utf8_lossy(&issued_cancel.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
        .find(|(_, value)| value.len() == 72)
        .unwrap();
    let mut cancel_stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    cancel_stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let body = serde_json::json!({"token":cancel_token}).to_string();
    write!(cancel_stream, "POST /__zelyra/calendar/cancel HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
    let mut cancel_response = String::new();
    cancel_stream.read_to_string(&mut cancel_response).unwrap();
    assert!(
        cancel_response.starts_with("HTTP/1.1 200 "),
        "{cancel_response}"
    );
    assert!(!cancel_response.contains(&cancel_token));
    assert!(cancel_response
        .to_ascii_lowercase()
        .contains("cache-control: no-store"));
    let another = Command::new(binary())
        .args([
            "task",
            "run",
            entry.to_str().unwrap(),
            "issue_token",
            "--args",
            "[7,11]",
        ])
        .env_remove("ZELYRA_DATABASE_MAIN_URL")
        .env_remove("DATABASE_URL")
        .env_remove("ZELYRA_FEATURE_API")
        .output()
        .unwrap();
    assert!(another.status.success());
    let (other_id, other_token) = String::from_utf8_lossy(&another.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
        .find(|(id, value)| *id > 0 && value.len() == 72)
        .unwrap();
    for (tenant, expected) in [(9, "false"), (7, "true"), (7, "false")] {
        let args = format!("[{tenant},{other_id}]");
        let revoked = Command::new(binary())
            .args([
                "task",
                "run",
                entry.to_str().unwrap(),
                "revoke_token",
                "--args",
                &args,
            ])
            .env_remove("ZELYRA_DATABASE_MAIN_URL")
            .env_remove("DATABASE_URL")
            .env_remove("ZELYRA_FEATURE_API")
            .output()
            .unwrap();
        assert!(revoked.status.success());
        assert!(String::from_utf8_lossy(&revoked.stdout)
            .lines()
            .any(|line| line.trim() == expected));
        assert!(!String::from_utf8_lossy(&revoked.stdout).contains(&other_token));
    }
    let mut revoked_stream = TcpStream::connect_timeout(&address, Duration::from_secs(2)).unwrap();
    revoked_stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let revoked_body = serde_json::json!({"token":other_token,"starts_at":START,"ends_at":START+HOUR,"request_key":"revoked-http","customer_email":"public@example.test","units":1}).to_string();
    write!(revoked_stream, "POST /__zelyra/calendar/book HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", revoked_body.len(), revoked_body).unwrap();
    let mut revoked_response = String::new();
    revoked_stream
        .read_to_string(&mut revoked_response)
        .unwrap();
    assert!(revoked_response.starts_with("HTTP/1.1 404 "));

    if std::env::var("ZELYRA_CALENDAR_PUBLIC_BROWSER_E2E").as_deref() == Ok("1") {
        let issue_token = |task: &str, args: &str| {
            let output = Command::new(binary())
                .args(["task", "run", entry.to_str().unwrap(), task, "--args", args])
                .env_remove("ZELYRA_DATABASE_MAIN_URL")
                .env_remove("DATABASE_URL")
                .env_remove("ZELYRA_FEATURE_API")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "issue {task} for browser acceptance: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
                .find(|(id, value)| *id > 0 && value.len() == 72)
                .unwrap_or_else(|| panic!("issue {task} did not return a bearer token"))
        };

        let (_, browser_booking_token) = issue_token("issue_token", "[7,11]");
        let browser_booking = run_public_calendar_browser(
            address,
            "book",
            serde_json::json!({
                "token": browser_booking_token,
                "starts_at": START,
                "ends_at": START + HOUR,
                "request_key": "public-browser-acceptance",
                "customer_email": "browser-private@example.test",
                "units": 1,
            }),
        )
        .expect("public calendar browser acceptance is enabled");
        let browser_booking_id = browser_booking["booking_id"]
            .as_i64()
            .filter(|id| *id > 0)
            .expect("browser-created booking has an ID");
        let (_, browser_reschedule_token) = issue_token(
            "issue_reschedule_token",
            &format!("[7,{browser_booking_id}]"),
        );
        let (_, browser_feed_token) = issue_token("issue_feed_token", "[7,11]");
        let (_, browser_cancel_token) =
            issue_token("issue_cancel_token", &format!("[7,{browser_booking_id}]"));

        let rescheduled = run_public_calendar_browser(
            address,
            "reschedule",
            serde_json::json!({
                "token": browser_reschedule_token,
                "starts_at": START + HOUR,
                "ends_at": START + 2 * HOUR,
            }),
        )
        .unwrap();
        assert_eq!(rescheduled["rescheduled"], true);

        let feed = run_public_calendar_browser(
            address,
            "feed",
            serde_json::json!({
                "token": browser_feed_token,
                "starts_at": START,
                "ends_at": START + 4 * HOUR,
            }),
        )
        .unwrap();
        assert_eq!(feed["event_count"].as_u64(), Some(1));

        let cancelled = run_public_calendar_browser(
            address,
            "cancel",
            serde_json::json!({ "token": browser_cancel_token }),
        )
        .unwrap();
        assert_eq!(cancelled["cancelled"], true);

        let (_, ui_booking_token) = issue_token("issue_token", "[7,11]");
        let ui_booking = run_public_calendar_ui_browser(
            address,
            "booking",
            &ui_booking_token,
            START + 2 * HOUR,
            START + 3 * HOUR,
        )
        .expect("public calendar UI booking acceptance is enabled");
        let ui_booking_id = ui_booking["booking_id"]
            .as_i64()
            .filter(|id| *id > 0)
            .expect("UI-created booking has an ID");
        let (_, ui_reschedule_token) =
            issue_token("issue_reschedule_token", &format!("[7,{ui_booking_id}]"));
        let ui_rescheduled = run_public_calendar_ui_browser(
            address,
            "rescheduling",
            &ui_reschedule_token,
            START + 3 * HOUR,
            START + 4 * HOUR,
        )
        .unwrap();
        assert_eq!(ui_rescheduled["rescheduled"], true);
        let (_, ui_cancel_token) =
            issue_token("issue_cancel_token", &format!("[7,{ui_booking_id}]"));
        let ui_cancelled =
            run_public_calendar_ui_browser(address, "cancellation", &ui_cancel_token, 0, 0)
                .unwrap();
        assert_eq!(ui_cancelled["cancelled"], true);
    }
    drop(server);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
#[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_calendar197_test"]
fn calendar_schedule_admin_is_authenticated_audited_and_transactional() {
    use std::{
        io::Read,
        net::{TcpListener, TcpStream},
        process::{Child, Stdio},
        time::Duration,
    };
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    assert_eq!(
        std::env::var("ZELYRA_CALENDAR_ADMIN_BROWSER_E2E").as_deref(),
        Ok("1"),
        "enable the Chromium calendar admin E2E for acceptance"
    );
    let fixture = CalendarFixture::open_with_admin_auth();
    let admin_booking_id = booking_id(&fixture.reserve(11, "admin-token-management"))
        .expect("seed a confirmed tenant booking for cancellation and rescheduling tokens");
    let allowed_session = "calendar-admin-allowed-session";
    let denied_session = "calendar-admin-denied-session";
    let seed_identity = |user_id: i64, session: &str, grant: bool| {
        fixture.query(
            "INSERT INTO calendar_admin_users (id, email, password_hash, active) VALUES (:id, :email, 'test-only', true)",
            vec![
                ("id".into(), QueryValue::Int(user_id)),
                ("email".into(), QueryValue::String(format!("admin-{user_id}@example.test"))),
            ],
        );
        let token_hash = format!("{:x}", Blake2s256::digest(session.as_bytes()));
        let expires_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
            + 30 * 24 * 60 * 60 * 1000;
        fixture.query(
            "INSERT INTO calendar_admin_sessions (id, user_id, token_hash, expires_at) VALUES (:id, :user_id, :token_hash, :expires_at)",
            vec![
                ("id".into(), QueryValue::Int(user_id)),
                ("user_id".into(), QueryValue::Int(user_id)),
                ("token_hash".into(), QueryValue::String(token_hash)),
                ("expires_at".into(), QueryValue::Timestamp(expires_at)),
            ],
        );
        fixture.query(
            "INSERT INTO calendar_admin_memberships (id, user_id, tenant_id, active) VALUES (:id, :user_id, 7, true)",
            vec![
                ("id".into(), QueryValue::Int(user_id)),
                ("user_id".into(), QueryValue::Int(user_id)),
            ],
        );
        if grant {
            fixture.query(
                "INSERT INTO calendar_admin_permissions (id, user_id, permission) VALUES (:id, :user_id, 'calendar.manage')",
                vec![
                    ("id".into(), QueryValue::Int(user_id)),
                    ("user_id".into(), QueryValue::Int(user_id)),
                ],
            );
        }
    };
    seed_identity(501, allowed_session, true);
    seed_identity(502, denied_session, false);

    let directory = temporary_directory("calendar-schedule-admin");
    fs::create_dir_all(&directory).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let entry = directory.join("main.zyl");
    let mut source = include_str!("../../examples/native_calendar_booking.zyl").to_owned();
    if fixture.postgres {
        source = source.replace("engine: mariadb", "engine: postgres");
    }
    source.push_str(CALENDAR_ADMIN_AUTH_SOURCE);
    fs::write(&entry, source).unwrap();
    fs::write(
        directory.join("zelyra.toml"),
        "[capabilities]\ndatabase = true\nemail = true\nclock = true\nrandom = true\n",
    )
    .unwrap();
    let env_path = directory.join(".env");
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&env_path)
            .unwrap();
        writeln!(file, "ZELYRA_DATABASE_MAIN_URL={}", fixture.url).unwrap();
    }
    #[cfg(not(unix))]
    fs::write(
        &env_path,
        format!("ZELYRA_DATABASE_MAIN_URL={}\n", fixture.url),
    )
    .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let child = Command::new(binary())
        .args(["serve", entry.to_str().unwrap(), &address.to_string()])
        .env_remove("ZELYRA_DATABASE_MAIN_URL")
        .env_remove("DATABASE_URL")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut server = Server(child);
    let mut ready = false;
    for _ in 0..200 {
        if TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
            ready = true;
            break;
        }
        if server.0.try_wait().unwrap().is_some() {
            let mut stderr = String::new();
            if let Some(mut log) = server.0.stderr.take() {
                let _ = log.read_to_string(&mut stderr);
            }
            panic!("calendar admin server exited before listening: {}", stderr);
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "calendar admin server did not start");

    let accepted =
        run_calendar_admin_browser(address, allowed_session, denied_session, "acceptance")
            .expect("calendar admin Chromium browser test is enabled");
    assert_eq!(accepted["status"], "accepted");
    assert_eq!(
        fixture.query(
            "SELECT COUNT(*) FROM booking_schedule_audit WHERE tenant_id = 7 AND actor_user_id = 501",
            vec![],
        )
        .rows[0][0],
        "4",
        "each successful schedule mutation must be audited with the verified actor"
    );
    let token_admin =
        run_calendar_admin_browser(address, allowed_session, denied_session, "tokens")
            .expect("calendar token admin Chromium browser test is enabled");
    assert_eq!(token_admin["status"], "accepted");
    for item in token_admin["issued"].as_array().unwrap() {
        let kind = item["kind"].as_str().unwrap();
        let token_id = item["id"].as_i64().unwrap();
        let audit_table = match kind {
            "booking" => "booking_token_admin_audit",
            "cancellation" => "booking_cancel_token_admin_audit",
            "rescheduling" => "booking_reschedule_token_admin_audit",
            "feed" => "booking_feed_token_admin_audit",
            _ => panic!("unexpected managed token kind: {kind}"),
        };
        let count = fixture
            .query(
                &format!("SELECT COUNT(*) FROM {audit_table} WHERE tenant_id = 7 AND actor_user_id = 501 AND token_id = :token_id AND action IN ('issued', 'revoked')"),
                vec![("token_id".into(), QueryValue::Int(token_id))],
            )
            .rows[0][0]
            .clone();
        assert_eq!(
            count, "2",
            "{kind} issue and revoke must record the verified actor"
        );
    }
    let denied = run_calendar_admin_browser(address, allowed_session, denied_session, "denied")
        .expect("calendar admin Chromium browser test is enabled");
    assert_eq!(denied["status"], 403);
    assert_eq!(denied["token_status"], 403);

    fixture.apply("UPDATE booking_token_admin_audit SET action = 'x'");
    if fixture.postgres {
        fixture.apply("ALTER TABLE booking_token_admin_audit ALTER COLUMN action TYPE VARCHAR(1)");
    } else {
        fixture.apply("ALTER TABLE booking_token_admin_audit MODIFY action VARCHAR(1) NOT NULL");
    }
    let token_count_before = fixture
        .query(
            "SELECT COUNT(*) FROM booking_tokens WHERE tenant_id = 7 AND room_id = 11",
            vec![],
        )
        .rows[0][0]
        .clone();
    let token_audit_count_before = fixture
        .query(
            "SELECT COUNT(*) FROM booking_token_audit WHERE tenant_id = 7 AND room_id = 11",
            vec![],
        )
        .rows[0][0]
        .clone();
    let token_admin_failure = run_calendar_admin_browser(
        address,
        allowed_session,
        denied_session,
        "token_audit_failure",
    )
    .expect("calendar token audit failure browser test is enabled");
    assert_eq!(token_admin_failure["status"], 503);
    assert_eq!(
        fixture
            .query(
                "SELECT COUNT(*) FROM booking_tokens WHERE tenant_id = 7 AND room_id = 11",
                vec![],
            )
            .rows[0][0],
        token_count_before,
        "token issuance must roll back when actor audit fails"
    );
    assert_eq!(
        fixture
            .query(
                "SELECT COUNT(*) FROM booking_token_audit WHERE tenant_id = 7 AND room_id = 11",
                vec![],
            )
            .rows[0][0],
        token_audit_count_before,
        "token audit must roll back with failed actor audit"
    );

    fixture.apply("UPDATE booking_cancel_token_admin_audit SET action = 'x'");
    if fixture.postgres {
        fixture.apply(
            "ALTER TABLE booking_cancel_token_admin_audit ALTER COLUMN action TYPE VARCHAR(1)",
        );
    } else {
        fixture.apply(
            "ALTER TABLE booking_cancel_token_admin_audit MODIFY action VARCHAR(1) NOT NULL",
        );
    }
    let cancel_token_count_before = fixture
        .query(
            "SELECT COUNT(*) FROM booking_cancel_tokens WHERE tenant_id = 7 AND booking_id = :booking_id",
            vec![("booking_id".into(), QueryValue::Int(admin_booking_id))],
        )
        .rows[0][0]
        .clone();
    let cancel_audit_count_before = fixture
        .query(
            "SELECT COUNT(*) FROM booking_cancel_token_audit WHERE tenant_id = 7 AND booking_id = :booking_id",
            vec![("booking_id".into(), QueryValue::Int(admin_booking_id))],
        )
        .rows[0][0]
        .clone();
    let cancel_token_failure = run_calendar_admin_browser(
        address,
        allowed_session,
        denied_session,
        "cancel_token_audit_failure",
    )
    .expect("calendar cancellation-token audit failure browser test is enabled");
    assert_eq!(cancel_token_failure["status"], 503);
    assert_eq!(
        fixture
            .query(
                "SELECT COUNT(*) FROM booking_cancel_tokens WHERE tenant_id = 7 AND booking_id = :booking_id",
                vec![("booking_id".into(), QueryValue::Int(admin_booking_id))],
            )
            .rows[0][0],
        cancel_token_count_before,
        "cancellation-token issue must roll back if verified-operator audit fails"
    );
    assert_eq!(
        fixture
            .query(
                "SELECT COUNT(*) FROM booking_cancel_token_audit WHERE tenant_id = 7 AND booking_id = :booking_id",
                vec![("booking_id".into(), QueryValue::Int(admin_booking_id))],
            )
            .rows[0][0],
        cancel_audit_count_before,
        "cancellation-token audit must roll back with failed actor audit"
    );

    fixture.apply("UPDATE booking_schedule_audit SET action = 'x'");
    if fixture.postgres {
        fixture.apply("ALTER TABLE booking_schedule_audit ALTER COLUMN action TYPE VARCHAR(1)");
    } else {
        fixture.apply("ALTER TABLE booking_schedule_audit MODIFY action VARCHAR(1) NOT NULL");
    }
    let failed =
        run_calendar_admin_browser(address, allowed_session, denied_session, "audit_failure")
            .expect("calendar admin Chromium browser test is enabled");
    assert_eq!(failed["status"], 503);
    assert_eq!(
        fixture.query(
            "SELECT COUNT(*) FROM booking_weekly_rules WHERE tenant_id = 7 AND room_id = 11 AND weekday = 4 AND starts_at = '09:00:00' AND ends_at = '10:00:00'",
            vec![],
        )
        .rows[0][0],
        "0",
        "the schedule mutation must roll back when its audit insert fails"
    );
    fs::remove_dir_all(directory).unwrap();
}

#[test]
#[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_calendar197_test"]
fn cancel_tokens_are_tenant_bound_single_use_and_transactional() {
    let fixture = CalendarFixture::open();
    let invoke = |function: &str, tenant: i64, arg: Value, session: Option<i64>| {
        execute_api_function_with_capabilities_and_policies(
            &fixture.program,
            function,
            vec![Value::Int(tenant), arg],
            Some(&fixture.url),
            None,
            None,
            session,
        )
    };
    let booking = booking_id(&fixture.reserve(11, "cancel-token-booking")).unwrap();
    let directory = temporary_directory("cancel-token-cli");
    fs::create_dir_all(&directory).unwrap();
    let entry = directory.join("main.zyl");
    let source = include_str!("../../examples/native_calendar_booking.zyl");
    fs::write(
        &entry,
        if fixture.postgres {
            source.replace("engine: mariadb", "engine: postgres")
        } else {
            source.to_owned()
        },
    )
    .unwrap();
    fs::write(
        directory.join("zelyra.toml"),
        "[capabilities]\ndatabase = true\nemail = true\nclock = true\nrandom = true\n",
    )
    .unwrap();
    let command = |name: &str, args: &str| {
        Command::new(binary())
            .args(["task", "run", entry.to_str().unwrap(), name, "--args", args])
            .env("ZELYRA_DATABASE_MAIN_URL", &fixture.url)
            .output()
            .unwrap()
    };
    let issue_result = command("issue_cancel_token", &format!("[7,{booking}]"));
    assert!(
        issue_result.status.success(),
        "{}",
        String::from_utf8_lossy(&issue_result.stderr)
    );
    let (id, secret) = String::from_utf8_lossy(&issue_result.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
        .find(|(id, secret)| *id > 0 && secret.len() == 72)
        .unwrap();
    let listed = command("list_cancel_tokens", "[7]");
    assert!(listed.status.success());
    let text = String::from_utf8_lossy(&listed.stdout);
    assert!(text.contains(&id.to_string()));
    assert!(!text.contains(&secret));
    for (tenant, expected) in [(9, "false"), (7, "true"), (7, "false")] {
        let output = command("revoke_cancel_token", &format!("[{tenant},{id}]"));
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains(expected));
    }
    assert_denied(invoke("cancel_with_token", 7, Value::String(secret), Some(7)).unwrap());
    fs::remove_dir_all(directory).unwrap();
    let issue = || match invoke("issue_cancel_token", 7, Value::Int(booking), Some(7)).unwrap() {
        Value::Result(Ok(value)) => match *value {
            Value::String(token) => token,
            other => panic!("unexpected token: {other:?}"),
        },
        other => panic!("issuance failed: {other:?}"),
    };
    assert!(invoke("issue_cancel_token", 7, Value::Int(booking), Some(9)).is_err());
    assert_denied(invoke("issue_cancel_token", 9, Value::Int(booking), Some(9)).unwrap());
    let revoked = issue();
    let revoke = |token: &str| {
        invoke(
            "revoke_cancel_token",
            7,
            Value::String(token.into()),
            Some(7),
        )
        .unwrap()
    };
    assert!(
        matches!(revoke(&revoked), Value::Result(Ok(value)) if matches!(*value, Value::Bool(true)))
    );
    assert!(
        matches!(revoke(&revoked), Value::Result(Ok(value)) if matches!(*value, Value::Bool(false)))
    );
    assert_denied(invoke("cancel_with_token", 7, Value::String(revoked), Some(7)).unwrap());
    let expired = issue();
    fixture.apply(
        "UPDATE booking_cancel_tokens SET expires_at = '2000-01-01 00:00:00' WHERE revoked = false",
    );
    assert_denied(invoke("cancel_with_token", 7, Value::String(expired), Some(7)).unwrap());
    let token = issue();
    assert!(invoke(
        "cancel_with_token",
        7,
        Value::String(token.clone()),
        Some(9)
    )
    .is_err());
    assert_denied(
        invoke(
            "cancel_with_token",
            9,
            Value::String(token.clone()),
            Some(9),
        )
        .unwrap(),
    );
    let hashes = fixture.query("SELECT token_hash FROM booking_cancel_tokens", vec![]);
    assert!(hashes.rows.iter().all(|row| row[0] != token));
    let before_mail = fixture.outbox_count();
    let barrier = Arc::new(Barrier::new(3));
    let results = thread::scope(|scope| {
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let barrier = barrier.clone();
                let token = token.clone();
                let program = fixture.program.clone();
                let url = fixture.url.clone();
                scope.spawn(move || {
                    barrier.wait();
                    execute_api_function_with_capabilities_and_policies(
                        &program,
                        "cancel_with_token",
                        vec![Value::Int(7), Value::String(token)],
                        Some(&url),
                        None,
                        None,
                        Some(7),
                    )
                    .unwrap()
                })
            })
            .collect();
        barrier.wait();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        results
            .iter()
            .filter(|value| matches!(value, Value::Result(Ok(_))))
            .count(),
        1
    );
    assert_eq!(fixture.outbox_count(), before_mail + 1);
    assert_eq!(fixture.query("SELECT COUNT(*) FROM booking_cancel_token_audit WHERE action = 'consumed' AND tenant_id = 7", vec![]).rows[0][0], "1");
    assert_eq!(
        fixture
            .query(
                "SELECT status FROM booking_events WHERE id = :id AND tenant_id = 7",
                vec![("id".into(), QueryValue::Int(booking))]
            )
            .rows[0][0],
        "Cancelled"
    );
    let other_booking = booking_id(&fixture.reserve(12, "cancel-audit-failure")).unwrap();
    let other_token =
        match invoke("issue_cancel_token", 7, Value::Int(other_booking), Some(7)).unwrap() {
            Value::Result(Ok(value)) => match *value {
                Value::String(token) => token,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
    fixture.apply("DELETE FROM booking_cancel_token_audit WHERE action = 'consumed'; ALTER TABLE booking_cancel_token_audit ADD CONSTRAINT reject_cancel_consumption CHECK (action <> 'consumed');");
    let outbox_before_failure = fixture.outbox_count();
    let failure = invoke("cancel_with_token", 7, Value::String(other_token), Some(7));
    assert!(!matches!(failure, Ok(Value::Result(Ok(_)))));
    assert_eq!(fixture.outbox_count(), outbox_before_failure);
    assert_eq!(
        fixture
            .query(
                "SELECT status FROM booking_events WHERE tenant_id = 7 AND id = :id",
                vec![("id".into(), QueryValue::Int(other_booking))]
            )
            .rows[0][0],
        "Confirmed"
    );
    let consumed = &fixture
        .query(
            "SELECT consumed FROM booking_cancel_tokens WHERE tenant_id = 7 AND booking_id = :id",
            vec![("id".into(), QueryValue::Int(other_booking))],
        )
        .rows[0][0];
    assert!(matches!(consumed.as_str(), "0" | "false" | "f"));
}

#[test]
#[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_calendar197_test"]
fn reschedule_tokens_are_tenant_bound_single_use_and_transactional() {
    let fixture = CalendarFixture::open();
    let booking = booking_id(&fixture.reserve(11, "reschedule-token-booking")).unwrap();
    let issue = || match execute_api_function_with_capabilities_and_policies(
        &fixture.program,
        "issue_reschedule_token",
        vec![Value::Int(7), Value::Int(booking)],
        Some(&fixture.url),
        None,
        None,
        Some(7),
    )
    .unwrap()
    {
        Value::Result(Ok(value)) => match *value {
            Value::String(token) => token,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let redeem = |token: &str, room: i64, tenant: i64, session: Option<i64>| {
        execute_api_function_with_capabilities_and_policies(
            &fixture.program,
            "reschedule_with_token",
            vec![
                Value::Int(tenant),
                Value::String(token.into()),
                Value::Int(room),
                Value::Timestamp(START + HOUR),
                Value::Timestamp(START + 2 * HOUR),
            ],
            Some(&fixture.url),
            None,
            None,
            session,
        )
    };
    let directory = temporary_directory("reschedule-token-cli");
    fs::create_dir_all(&directory).unwrap();
    let entry = directory.join("main.zyl");
    let source = include_str!("../../examples/native_calendar_booking.zyl");
    fs::write(
        &entry,
        if fixture.postgres {
            source.replace("engine: mariadb", "engine: postgres")
        } else {
            source.to_owned()
        },
    )
    .unwrap();
    fs::write(
        directory.join("zelyra.toml"),
        "[capabilities]\ndatabase = true\nemail = true\nclock = true\nrandom = true\n",
    )
    .unwrap();
    let command = |name: &str, args: &str| {
        Command::new(binary())
            .args(["task", "run", entry.to_str().unwrap(), name, "--args", args])
            .env("ZELYRA_DATABASE_MAIN_URL", &fixture.url)
            .output()
            .unwrap()
    };
    let issue_result = command("issue_reschedule_token", &format!("[7,{booking}]"));
    assert!(
        issue_result.status.success(),
        "{}",
        String::from_utf8_lossy(&issue_result.stderr)
    );
    let (id, secret) = String::from_utf8_lossy(&issue_result.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
        .find(|(id, secret)| *id > 0 && secret.len() == 72)
        .unwrap();
    let listed = command("list_reschedule_tokens", "[7]");
    assert!(listed.status.success());
    let text = String::from_utf8_lossy(&listed.stdout);
    assert!(text.contains(&id.to_string()));
    assert!(!text.contains(&secret));
    for (tenant, expected) in [(9, "false"), (7, "true"), (7, "false")] {
        let output = command("revoke_reschedule_token", &format!("[{tenant},{id}]"));
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains(expected));
    }
    assert_denied(redeem(&secret, 12, 7, Some(7)).unwrap());
    fs::remove_dir_all(directory).unwrap();
    let revoked = issue();
    let revoke = execute_api_function_with_capabilities_and_policies(
        &fixture.program,
        "revoke_reschedule_token",
        vec![Value::Int(7), Value::String(revoked.clone())],
        Some(&fixture.url),
        None,
        None,
        Some(7),
    )
    .unwrap();
    assert!(matches!(revoke, Value::Result(Ok(value)) if matches!(*value, Value::Bool(true))));
    assert_denied(redeem(&revoked, 12, 7, Some(7)).unwrap());
    let expired = issue();
    fixture.apply("UPDATE booking_reschedule_tokens SET expires_at = '2000-01-01 00:00:00' WHERE revoked = false");
    assert_denied(redeem(&expired, 12, 7, Some(7)).unwrap());
    let stale = issue();
    fixture.query(
        "UPDATE booking_events SET room_id = 12 WHERE tenant_id = 7 AND id = :id",
        vec![("id".into(), QueryValue::Int(booking))],
    );
    assert_denied(redeem(&stale, 11, 7, Some(7)).unwrap());
    fixture.query(
        "UPDATE booking_events SET room_id = 11 WHERE tenant_id = 7 AND id = :id",
        vec![("id".into(), QueryValue::Int(booking))],
    );
    let token = issue();
    assert!(redeem(&token, 12, 7, Some(9)).is_err());
    assert_denied(redeem(&token, 12, 9, Some(9)).unwrap());
    assert!(matches!(
        redeem(&token, 99, 7, Some(7)),
        Ok(Value::Result(Err(_)))
    ));
    let hashes = fixture.query("SELECT token_hash FROM booking_reschedule_tokens", vec![]);
    assert!(hashes.rows.iter().all(|row| row[0] != token));
    let before_mail = fixture.outbox_count();
    let barrier = Arc::new(Barrier::new(3));
    let results = thread::scope(|scope| {
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let barrier = barrier.clone();
                let token = token.clone();
                let program = fixture.program.clone();
                let url = fixture.url.clone();
                scope.spawn(move || {
                    barrier.wait();
                    execute_api_function_with_capabilities_and_policies(
                        &program,
                        "reschedule_with_token",
                        vec![
                            Value::Int(7),
                            Value::String(token),
                            Value::Int(11),
                            Value::Timestamp(START + HOUR),
                            Value::Timestamp(START + 2 * HOUR),
                        ],
                        Some(&url),
                        None,
                        None,
                        Some(7),
                    )
                })
            })
            .collect();
        barrier.wait();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        results
            .iter()
            .filter(|v| matches!(v, Ok(Value::Result(Ok(_)))))
            .count(),
        1,
        "{results:?}"
    );
    assert_eq!(fixture.outbox_count(), before_mail + 1);
    assert_eq!(
        fixture
            .query(
                "SELECT room_id FROM booking_events WHERE tenant_id = 7 AND id = :id",
                vec![("id".into(), QueryValue::Int(booking))]
            )
            .rows[0][0],
        "11"
    );
    assert_eq!(fixture.query("SELECT COUNT(*) FROM booking_reschedule_token_audit WHERE action = 'consumed' AND tenant_id = 7", vec![]).rows[0][0], "1");
    let second = booking_id(&fixture.reserve(13, "reschedule-audit-failure")).unwrap();
    let second_token = match execute_api_function_with_capabilities_and_policies(
        &fixture.program,
        "issue_reschedule_token",
        vec![Value::Int(7), Value::Int(second)],
        Some(&fixture.url),
        None,
        None,
        Some(7),
    )
    .unwrap()
    {
        Value::Result(Ok(value)) => match *value {
            Value::String(token) => token,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    fixture.apply("DELETE FROM booking_reschedule_token_audit WHERE action = 'consumed'; ALTER TABLE booking_reschedule_token_audit ADD CONSTRAINT reject_reschedule_consumption CHECK (action <> 'consumed');");
    let before_failure = fixture.outbox_count();
    let failure = redeem(&second_token, 13, 7, Some(7));
    assert!(!matches!(failure, Ok(Value::Result(Ok(_)))));
    assert_eq!(fixture.outbox_count(), before_failure);
    assert_eq!(
        fixture
            .query(
                "SELECT room_id FROM booking_events WHERE tenant_id = 7 AND id = :id",
                vec![("id".into(), QueryValue::Int(second))]
            )
            .rows[0][0],
        "13"
    );
    let state = fixture.query(
        "SELECT consumed FROM booking_reschedule_tokens WHERE tenant_id = 7 AND booking_id = :id",
        vec![("id".into(), QueryValue::Int(second))],
    );
    assert!(matches!(state.rows[0][0].as_str(), "0" | "false" | "f"));
}

#[test]
#[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_calendar197_test"]
fn feed_token_operator_commands_are_tenant_bound_and_audited() {
    let fixture = CalendarFixture::open();
    let directory = temporary_directory("feed-token-cli");
    fs::create_dir_all(&directory).unwrap();
    let entry = directory.join("main.zyl");
    let source = include_str!("../../examples/native_calendar_booking.zyl");
    fs::write(
        &entry,
        if fixture.postgres {
            source.replace("engine: mariadb", "engine: postgres")
        } else {
            source.to_owned()
        },
    )
    .unwrap();
    fs::write(
        directory.join("zelyra.toml"),
        "[capabilities]\ndatabase = true\nemail = true\nclock = true\nrandom = true\n",
    )
    .unwrap();
    let command = |name: &str, args: &str| {
        Command::new(binary())
            .args(["task", "run", entry.to_str().unwrap(), name, "--args", args])
            .env("ZELYRA_DATABASE_MAIN_URL", &fixture.url)
            .output()
            .unwrap()
    };
    let issue = command("issue_feed_token", "[7,11]");
    assert!(
        issue.status.success(),
        "{}",
        String::from_utf8_lossy(&issue.stderr)
    );
    let (id, secret) = String::from_utf8_lossy(&issue.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
        .find(|(id, secret)| *id > 0 && secret.len() == 72)
        .unwrap();
    let listed = command("list_feed_tokens", "[7]");
    assert!(listed.status.success());
    let text = String::from_utf8_lossy(&listed.stdout);
    assert!(text.contains(&id.to_string()));
    assert!(!text.contains(&secret));
    let rows = fixture.query(
        "SELECT token_hash FROM booking_feed_tokens WHERE tenant_id = 7 AND id = :id",
        vec![("id".into(), QueryValue::Int(id))],
    );
    assert_ne!(rows.rows[0][0], secret);
    for (tenant, expected) in [(9, "false"), (7, "true"), (7, "false")] {
        let output = command("revoke_feed_token", &format!("[{tenant},{id}]"));
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains(expected));
    }
    assert_eq!(
        fixture
            .query(
                "SELECT COUNT(*) FROM booking_feed_token_audit WHERE tenant_id = 7",
                vec![]
            )
            .rows[0][0],
        "2"
    );
    assert!(!command("issue_feed_token", "[7,99]").status.success());
    let next = command("issue_feed_token", "[7,11]");
    assert!(next.status.success());
    let (other_id, _) = String::from_utf8_lossy(&next.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
        .find(|(_, value)| value.len() == 72)
        .unwrap();
    fixture.apply("DELETE FROM booking_feed_token_audit WHERE action = 'revoked'; ALTER TABLE booking_feed_token_audit ADD CONSTRAINT reject_feed_revoke CHECK (action <> 'revoked');");
    assert!(!command("revoke_feed_token", &format!("[7,{other_id}]"))
        .status
        .success());
    let state = fixture.query(
        "SELECT revoked FROM booking_feed_tokens WHERE tenant_id = 7 AND id = :id",
        vec![("id".into(), QueryValue::Int(other_id))],
    );
    assert!(matches!(state.rows[0][0].as_str(), "0" | "false" | "f"));

    let subscription = command("issue_feed_subscription_token", "[7,11]");
    assert!(
        subscription.status.success(),
        "{}",
        String::from_utf8_lossy(&subscription.stderr)
    );
    let (subscription_id, subscription_secret) = String::from_utf8_lossy(&subscription.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<(i64, String)>(line).ok())
        .find(|(id, secret)| *id > 0 && secret.len() == 72)
        .unwrap();
    assert!(!command("issue_feed_subscription_token", "[7,99]")
        .status
        .success());
    let lifetime_sql = if fixture.postgres {
        "SELECT EXTRACT(EPOCH FROM (expires_at - CURRENT_TIMESTAMP))::bigint FROM booking_feed_tokens WHERE tenant_id = 7 AND id = :id"
    } else {
        "SELECT TIMESTAMPDIFF(SECOND, CURRENT_TIMESTAMP, expires_at) FROM booking_feed_tokens WHERE tenant_id = 7 AND id = :id"
    };
    let lifetime_seconds = fixture
        .query(
            lifetime_sql,
            vec![("id".into(), QueryValue::Int(subscription_id))],
        )
        .rows[0][0]
        .parse::<i64>()
        .unwrap();
    assert!((29 * 86_400..=30 * 86_400).contains(&lifetime_seconds));
    let listed = command("list_feed_tokens", "[7]");
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(listed.contains(&subscription_id.to_string()));
    assert!(!listed.contains(&subscription_secret));
    fs::remove_dir_all(directory).unwrap();
}
