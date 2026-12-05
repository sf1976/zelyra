//! Native, server-rendered calendar views (month, week, day, list and print)
//! for compiler-checked `calendar` bindings. Views are tenant-, session-,
//! permission- and audit-gated, need no JavaScript, and show only payload-free
//! occupancy metadata (never customer data).

use std::collections::HashSet;

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Utc};
use zelyra_ast::{CalendarDef, Program, TableDef};
use zelyra_database::{execute_read_only_query, is_postgres_url, QueryValue};
use zelyra_web::{ApiRoute, AuthRoute, Response};

use super::file_retention_admin::{no_store, record_audit, unavailable};
use super::mail_overview::escape_html;

pub(super) const CALENDAR_VIEW_PATH: &str = "/__zelyra/calendar/view";
const MAX_VIEW_EVENTS: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ViewKind {
    Month,
    Week,
    Day,
    List,
}

impl ViewKind {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "month" => Some(Self::Month),
            "week" => Some(Self::Week),
            "day" => Some(Self::Day),
            "list" => Some(Self::List),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Month => "month",
            Self::Week => "week",
            Self::Day => "day",
            Self::List => "list",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ViewEvent {
    pub id: i64,
    pub resource: String,
    pub starts: NaiveDateTime,
    pub ends: NaiveDateTime,
    pub state: String,
    pub occupying: bool,
}

fn monday_of(date: NaiveDate) -> NaiveDate {
    date - Duration::days(i64::from(date.weekday().num_days_from_monday()))
}

/// Half-open UTC window `[from, to)` the view needs for an anchor date.
pub(super) fn view_window(kind: ViewKind, anchor: NaiveDate) -> (NaiveDate, NaiveDate) {
    match kind {
        ViewKind::Month => {
            let first = anchor.with_day(1).unwrap_or(anchor);
            let start = monday_of(first);
            (start, start + Duration::days(42))
        }
        ViewKind::Week => {
            let start = monday_of(anchor);
            (start, start + Duration::days(7))
        }
        ViewKind::Day => (anchor, anchor + Duration::days(1)),
        ViewKind::List => (anchor, anchor + Duration::days(31)),
    }
}

fn step(kind: ViewKind, anchor: NaiveDate, forward: bool) -> NaiveDate {
    let sign = if forward { 1 } else { -1 };
    match kind {
        ViewKind::Month => {
            let first = anchor.with_day(1).unwrap_or(anchor);
            let (y, m) = (first.year(), first.month() as i32 + sign);
            let (y, m) = if m == 0 {
                (y - 1, 12)
            } else if m == 13 {
                (y + 1, 1)
            } else {
                (y, m)
            };
            NaiveDate::from_ymd_opt(y, m as u32, 1).unwrap_or(anchor)
        }
        ViewKind::Week => anchor + Duration::days(7 * i64::from(sign)),
        ViewKind::Day => anchor + Duration::days(i64::from(sign)),
        ViewKind::List => anchor + Duration::days(31 * i64::from(sign)),
    }
}

fn event_line(event: &ViewEvent) -> String {
    let times = if event.starts.date() == event.ends.date() {
        format!(
            "{}–{}",
            event.starts.format("%H:%M"),
            event.ends.format("%H:%M")
        )
    } else {
        format!(
            "{}–{}",
            event.starts.format("%Y-%m-%d %H:%M"),
            event.ends.format("%Y-%m-%d %H:%M")
        )
    };
    format!(
        "{} · booking #{} · resource {} · {}",
        times,
        event.id,
        escape_html(&event.resource),
        escape_html(&event.state)
    )
}

fn events_on(events: &[ViewEvent], day: NaiveDate) -> Vec<&ViewEvent> {
    let from = day.and_hms_opt(0, 0, 0).unwrap();
    let to = from + Duration::days(1);
    events
        .iter()
        .filter(|e| e.starts < to && e.ends > from)
        .collect()
}

/// Render the complete HTML document. `query` carries the already-validated
/// parameter string (without leading `?`) used for navigation links.
pub(super) struct RenderContext<'a> {
    pub title: &'a str,
    pub kind: ViewKind,
    pub anchor: NaiveDate,
    pub tenant_id: i64,
    pub resource_filter: Option<i64>,
    pub calendar: &'a str,
    pub print: bool,
}

pub(super) fn render_view(context: &RenderContext<'_>, events: &[ViewEvent]) -> String {
    let RenderContext {
        title,
        kind,
        anchor,
        tenant_id,
        resource_filter,
        calendar,
        print,
    } = *context;
    let link = |view: ViewKind, date: NaiveDate, print: bool| {
        let mut href = format!(
            "{CALENDAR_VIEW_PATH}?tenant_id={tenant_id}&amp;calendar={}&amp;view={}&amp;date={date}",
            escape_html(calendar),
            view.name()
        );
        if let Some(resource) = resource_filter {
            href.push_str(&format!("&amp;resource_id={resource}"));
        }
        if print {
            href.push_str("&amp;print=1");
        }
        href
    };
    let heading = match kind {
        ViewKind::Month => anchor.format("%B %Y").to_string(),
        ViewKind::Week => {
            let start = monday_of(anchor);
            format!("Week of {start}")
        }
        ViewKind::Day => anchor.format("%A, %Y-%m-%d").to_string(),
        ViewKind::List => format!("From {anchor}"),
    };
    let mut body = String::new();
    if !print {
        body.push_str("<nav aria-label=\"Calendar views\" class=\"nav\">");
        for (label, view) in [
            ("Month", ViewKind::Month),
            ("Week", ViewKind::Week),
            ("Day", ViewKind::Day),
            ("List", ViewKind::List),
        ] {
            let current = if view == kind {
                " aria-current=\"page\""
            } else {
                ""
            };
            body.push_str(&format!(
                "<a href=\"{}\"{current}>{label}</a> ",
                link(view, anchor, false)
            ));
        }
        body.push_str(&format!(
            "<a rel=\"prev\" href=\"{}\">Previous</a> <a rel=\"next\" href=\"{}\">Next</a> <a href=\"{}\">Print</a></nav>",
            link(kind, step(kind, anchor, false), false),
            link(kind, step(kind, anchor, true), false),
            link(kind, anchor, true)
        ));
    }
    body.push_str(&format!("<h1>{}</h1>", escape_html(&heading)));
    match kind {
        ViewKind::Month => {
            let (start, _) = view_window(kind, anchor);
            body.push_str("<table><caption>Month overview</caption><thead><tr>");
            for day in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
                body.push_str(&format!("<th scope=\"col\">{day}</th>"));
            }
            body.push_str("</tr></thead><tbody>");
            for week in 0..6 {
                body.push_str("<tr>");
                for weekday in 0..7 {
                    let day = start + Duration::days(week * 7 + weekday);
                    let on_day = events_on(events, day);
                    let muted = if day.month() == anchor.month() {
                        ""
                    } else {
                        " class=\"muted\""
                    };
                    body.push_str(&format!(
                        "<td{muted}><a href=\"{}\"><strong>{}</strong></a>",
                        link(ViewKind::Day, day, false),
                        day.day()
                    ));
                    let occupying = on_day.iter().filter(|event| event.occupying).count();
                    if occupying > 0 {
                        body.push_str(&format!("<div>{occupying} booking(s)</div>"));
                    }
                    body.push_str("</td>");
                }
                body.push_str("</tr>");
            }
            body.push_str("</tbody></table>");
        }
        ViewKind::Week => {
            let start = monday_of(anchor);
            body.push_str("<table><caption>Week overview</caption><tbody>");
            for offset in 0..7 {
                let day = start + Duration::days(offset);
                body.push_str(&format!(
                    "<tr><th scope=\"row\">{}</th><td>",
                    day.format("%a %Y-%m-%d")
                ));
                for event in events_on(events, day) {
                    body.push_str(&format!("<div>{}</div>", event_line(event)));
                }
                body.push_str("</td></tr>");
            }
            body.push_str("</tbody></table>");
        }
        ViewKind::Day => {
            body.push_str("<table><caption>Day schedule</caption><tbody>");
            let on_day = events_on(events, anchor);
            if on_day.is_empty() {
                body.push_str("<tr><td>No bookings.</td></tr>");
            }
            for event in on_day {
                body.push_str(&format!("<tr><td>{}</td></tr>", event_line(event)));
            }
            body.push_str("</tbody></table>");
        }
        ViewKind::List => {
            body.push_str("<ol>");
            if events.is_empty() {
                body.push_str("<li>No bookings in this period.</li>");
            }
            for event in events {
                body.push_str(&format!(
                    "<li><time datetime=\"{}\">{}</time> {}</li>",
                    event.starts.format("%Y-%m-%dT%H:%M:%SZ"),
                    event.starts.format("%Y-%m-%d"),
                    event_line(event)
                ));
            }
            body.push_str("</ol>");
        }
    }
    body.push_str("<p class=\"note\">Times are UTC. Customer data is not shown.</p>");
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{}</title><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><style>body{{font-family:sans-serif;margin:1.5rem;color:#111}}table{{border-collapse:collapse;width:100%}}th,td{{border:1px solid #d4d4d8;padding:.4rem .6rem;vertical-align:top;text-align:left}}td.muted{{color:#71717a;background:#fafafa}}.nav a{{margin-right:.75rem}}a{{color:#1d4ed8}}.note{{color:#52525b;font-size:.85rem}}@media print{{.nav{{display:none}}a{{color:#000;text-decoration:none}}body{{margin:0}}}}</style></head><body>{body}</body></html>",
        escape_html(title)
    )
}

fn parse_query(target: &str) -> Option<Vec<(String, String)>> {
    let Some((_, query)) = target.split_once('?') else {
        return Some(Vec::new());
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=')?;
        if out.iter().any(|(k, _)| k == key) {
            return None;
        }
        out.push((key.to_owned(), value.to_owned()));
    }
    Some(out)
}

pub(super) struct ViewRequest {
    pub calendar: Option<String>,
    pub kind: ViewKind,
    pub date: NaiveDate,
    pub resource_id: Option<i64>,
    pub print: bool,
    pub ical: bool,
}

pub(super) fn parse_view_request(target: &str) -> Result<ViewRequest, ()> {
    let query = parse_query(target).ok_or(())?;
    let mut request = ViewRequest {
        calendar: None,
        kind: ViewKind::Month,
        date: Utc::now().date_naive(),
        resource_id: None,
        print: false,
        ical: false,
    };
    for (key, value) in query {
        match key.as_str() {
            "tenant_id" => {
                if value.parse::<i64>().map_err(|_| ())? <= 0 {
                    return Err(());
                }
            }
            "calendar" => {
                if value.is_empty()
                    || value.len() > 64
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    return Err(());
                }
                request.calendar = Some(value);
            }
            "view" => request.kind = ViewKind::parse(&value).ok_or(())?,
            "date" => {
                request.date = NaiveDate::parse_from_str(&value, "%Y-%m-%d").map_err(|_| ())?;
                if !(1970..=2200).contains(&request.date.year()) {
                    return Err(());
                }
            }
            "resource_id" => {
                let id = value.parse::<i64>().map_err(|_| ())?;
                if id <= 0 {
                    return Err(());
                }
                request.resource_id = Some(id);
            }
            "print" => {
                if value != "1" {
                    return Err(());
                }
                request.print = true;
            }
            "format" => {
                if value != "ical" {
                    return Err(());
                }
                request.ical = true;
            }
            _ => return Err(()),
        }
    }
    Ok(request)
}

struct Binding {
    table: String,
    calendar: String,
    tenant: String,
    id: String,
    resource: String,
    starts: String,
    ends: String,
    state: String,
    occupying_states: Vec<String>,
}

fn storage_name(table: &TableDef, field: &str) -> Option<String> {
    table
        .columns
        .iter()
        .find(|c| c.name == field)
        .map(|c| c.storage_name.clone().unwrap_or_else(|| c.name.clone()))
}

fn bindings(program: &Program) -> Vec<Binding> {
    let mut out = Vec::new();
    for table in &program.tables {
        let Some(scope) = table.tenant_scope.as_ref() else {
            continue;
        };
        let Some(id) = table
            .columns
            .iter()
            .find(|c| c.primary_key)
            .map(|c| c.storage_name.clone().unwrap_or_else(|| c.name.clone()))
        else {
            continue;
        };
        for calendar in &table.calendars {
            let CalendarDef {
                name,
                resource_field,
                starts_at_field,
                ends_at_field,
                state_field,
                ..
            } = calendar;
            let (Some(tenant), Some(resource), Some(starts), Some(ends), Some(state)) = (
                storage_name(table, &scope.column),
                storage_name(table, resource_field).map(|name| {
                    let explicit = table
                        .columns
                        .iter()
                        .find(|c| &c.name == resource_field)
                        .is_some_and(|c| c.storage_name.is_some());
                    if explicit {
                        name
                    } else {
                        // The checked calendar resource is always a relation (`<field>_id`).
                        format!("{name}_id")
                    }
                }),
                storage_name(table, starts_at_field),
                storage_name(table, ends_at_field),
                storage_name(table, state_field),
            ) else {
                continue;
            };
            out.push(Binding {
                table: table.name.clone(),
                calendar: name.clone(),
                tenant,
                id: id.clone(),
                resource,
                starts,
                ends,
                state,
                occupying_states: calendar
                    .occupying_states
                    .iter()
                    .map(|(state, _)| state.clone())
                    .collect(),
            });
        }
    }
    out
}

fn load_events(
    database_url: &str,
    binding: &Binding,
    tenant_id: i64,
    resource: Option<i64>,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<ViewEvent>, ()> {
    let postgres = is_postgres_url(database_url);
    let q = |name: &str| {
        if postgres {
            format!("\"{}\"", name.replace('"', "\"\""))
        } else {
            format!("`{}`", name.replace('`', "``"))
        }
    };
    let fmt = |column: &str| {
        if postgres {
            format!(
                "TO_CHAR({} AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS')",
                q(column)
            )
        } else {
            format!("DATE_FORMAT({}, '%Y-%m-%d %H:%i:%s')", q(column))
        }
    };
    let mut sql = format!(
        "SELECT CAST({} AS CHAR), CAST({} AS CHAR), {}, {}, CAST({} AS CHAR) FROM {} WHERE {} = :tenant_id AND {} < :to_ts AND {} > :from_ts",
        q(&binding.id),
        q(&binding.resource),
        fmt(&binding.starts),
        fmt(&binding.ends),
        q(&binding.state),
        q(&binding.table),
        q(&binding.tenant),
        q(&binding.starts),
        q(&binding.ends),
    );
    if postgres {
        sql = sql.replace("AS CHAR", "AS TEXT");
    }
    let mut params = vec![
        ("tenant_id".to_owned(), QueryValue::Int(tenant_id)),
        (
            "to_ts".to_owned(),
            QueryValue::Timestamp(
                to.and_hms_opt(0, 0, 0)
                    .ok_or(())?
                    .and_utc()
                    .timestamp_millis(),
            ),
        ),
        (
            "from_ts".to_owned(),
            QueryValue::Timestamp(
                from.and_hms_opt(0, 0, 0)
                    .ok_or(())?
                    .and_utc()
                    .timestamp_millis(),
            ),
        ),
    ];
    if let Some(resource) = resource {
        sql.push_str(&format!(" AND {} = :resource_id", q(&binding.resource)));
        params.push(("resource_id".to_owned(), QueryValue::Int(resource)));
    }
    sql.push_str(&format!(
        " ORDER BY {} ASC, {} ASC LIMIT {}",
        q(&binding.starts),
        q(&binding.id),
        MAX_VIEW_EVENTS + 1
    ));
    let result = execute_read_only_query(database_url, &sql, params).map_err(|_| ())?;
    if result.rows.len() > MAX_VIEW_EVENTS {
        return Err(());
    }
    let parse =
        |value: &str| NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S").map_err(|_| ());
    result
        .rows
        .iter()
        .map(|row| {
            if row.len() != 5 {
                return Err(());
            }
            Ok(ViewEvent {
                id: row[0].parse::<i64>().map_err(|_| ())?,
                resource: row[1].clone(),
                starts: parse(&row[2])?,
                ends: parse(&row[3])?,
                state: row[4].clone(),
                occupying: binding.occupying_states.contains(&row[4]),
            })
        })
        .collect()
}

pub(super) fn api_route(
    program: &Program,
    auth_route: Option<&AuthRoute>,
    database_url: Option<String>,
    capability_grants: Option<&HashSet<String>>,
) -> Option<ApiRoute> {
    let auth = auth_route?;
    let audit_table = auth.audit_table.clone()?;
    if capability_grants
        .is_some_and(|grants| !grants.contains("Database") && !grants.contains("Database(read)"))
    {
        return None;
    }
    let all = bindings(program);
    if all.is_empty() {
        return None;
    }
    let tenant_column = program
        .tables
        .iter()
        .find_map(|t| t.tenant_scope.as_ref().map(|s| s.column.clone()))?;
    let database_url = database_url?;
    let audit_chain = auth.audit_chain;
    Some(
        ApiRoute::new_with_verified_context(
            "GET",
            CALENDAR_VIEW_PATH,
            Some(tenant_column),
            move |request, _params, tenant_id, actor| {
                let (Some(tenant_id), Some(actor)) = (
                    tenant_id.filter(|v| *v > 0),
                    actor.filter(|v| *v > 0),
                ) else {
                    return no_store(Response::html(401, "<h1>Unauthorized</h1>"));
                };
                let Ok(view) = parse_view_request(&request.target) else {
                    return no_store(Response::html(400, "<h1>Invalid calendar view request</h1>"));
                };
                let binding = match &view.calendar {
                    Some(name) => all.iter().find(|b| &b.calendar == name),
                    None if all.len() == 1 => all.first(),
                    None => None,
                };
                let Some(binding) = binding else {
                    return no_store(Response::html(
                        400,
                        "<h1>Select a configured calendar with <code>calendar=</code></h1>",
                    ));
                };
                let (from, to) = view_window(view.kind, view.date);
                let Ok(events) =
                    load_events(&database_url, binding, tenant_id, view.resource_id, from, to)
                else {
                    return no_store(unavailable_html());
                };
                let details = format!(
                    "tenant_id={tenant_id};calendar={};view={};date={}",
                    binding.calendar,
                    view.kind.name(),
                    view.date
                );
                if !record_audit(
                    &database_url,
                    &audit_table,
                    audit_chain,
                    actor,
                    if view.ical { "calendar.feed.exported" } else { "calendar.view.viewed" },
                    &details,
                ) {
                    return no_store(unavailable_html());
                }
                if view.ical {
                    let entries = events.iter().filter(|event| event.occupying).map(|event| {
                        zelyra_runtime::Value::Tuple(vec![
                            zelyra_runtime::Value::String(format!("{}-{}-{}@zelyra", tenant_id, binding.calendar, event.id)),
                            zelyra_runtime::Value::Timestamp(event.starts.and_utc().timestamp_millis()),
                            zelyra_runtime::Value::Timestamp(event.ends.and_utc().timestamp_millis()),
                            zelyra_runtime::Value::String(format!("Booking #{}", event.id)),
                            zelyra_runtime::Value::String(format!("Resource {}", event.resource)),
                        ])
                    }).collect();
                    let result = zelyra_runtime::execute_pure_builtin("calendar_icalendar_result", vec![
                        zelyra_runtime::Value::Array(entries), zelyra_runtime::Value::Timestamp(Utc::now().timestamp_millis()),
                    ], zelyra_ast::Span::default());
                    let Ok(zelyra_runtime::Value::Result(Ok(feed))) = result else { return no_store(unavailable_html()); };
                    let zelyra_runtime::Value::String(feed) = *feed else { return no_store(unavailable_html()); };
                    let mut response = Response::html(200, feed);
                    response.content_type = "text/calendar; charset=utf-8".into();
                    response.headers.push(("X-Content-Type-Options".into(), "nosniff".into()));
                    return no_store(response);
                }
                let title = format!("Calendar {}", binding.calendar);
                let html = render_view(
                    &RenderContext {
                        title: &title,
                        kind: view.kind,
                        anchor: view.date,
                        tenant_id,
                        resource_filter: view.resource_id,
                        calendar: &binding.calendar,
                        print: view.print,
                    },
                    &events,
                );
                let mut response = Response::html(200, html);
                response.headers.push((
                    "Content-Security-Policy".into(),
                    "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'".into(),
                ));
                response
                    .headers
                    .push(("X-Content-Type-Options".into(), "nosniff".into()));
                response
                    .headers
                    .push(("X-Frame-Options".into(), "DENY".into()));
                no_store(response)
            },
        )
        .with_top_level_navigation()
        .with_auth(true, vec!["calendar.view".into()])
        .with_session_user_id(true)
        .with_metadata(
            Some("v1".into()),
            false,
            Some(zelyra_ast::ApiRateLimit {
                requests: 60,
                window_seconds: 60,
            }),
        ),
    )
}

fn unavailable_html() -> Response {
    let _ = unavailable;
    Response::html(
        503,
        "<h1>Calendar unavailable</h1><p>Calendar data or audit logging is temporarily unavailable.</p>",
    )
}

#[cfg(test)]
mod unit {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }
    fn event(id: i64, start: &str, end: &str) -> ViewEvent {
        let p = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap();
        ViewEvent {
            id,
            resource: "7".into(),
            starts: p(start),
            ends: p(end),
            state: "Confirmed".into(),
            occupying: true,
        }
    }

    #[test]
    fn windows_start_on_monday_and_cover_expected_spans() {
        // 2026-03-29 is a Sunday; the DST change week must still be 7 calendar days (UTC).
        assert_eq!(
            view_window(ViewKind::Week, d("2026-03-29")),
            (d("2026-03-23"), d("2026-03-30"))
        );
        assert_eq!(
            view_window(ViewKind::Month, d("2026-02-10")).0,
            d("2026-01-26")
        );
        assert_eq!(
            view_window(ViewKind::Day, d("2026-12-04")),
            (d("2026-12-04"), d("2026-12-05"))
        );
        assert_eq!(
            step(ViewKind::Month, d("2026-01-15"), false),
            d("2025-12-01")
        );
        assert_eq!(
            step(ViewKind::Month, d("2026-12-15"), true),
            d("2027-01-01")
        );
    }

    #[test]
    fn views_escape_content_and_hide_navigation_in_print_mode() {
        let events = vec![event(1, "2026-12-04 09:00:00", "2026-12-04 10:00:00")];
        let day = render_view(
            &RenderContext {
                title: "T<x>",
                kind: ViewKind::Day,
                anchor: d("2026-12-04"),
                tenant_id: 11,
                resource_filter: None,
                calendar: "Room",
                print: false,
            },
            &events,
        );
        assert!(day.contains("T&lt;x&gt;"));
        assert!(day.contains("09:00–10:00 · booking #1"));
        assert!(day.contains("aria-label=\"Calendar views\""));
        let printed = render_view(
            &RenderContext {
                title: "T",
                kind: ViewKind::Week,
                anchor: d("2026-12-04"),
                tenant_id: 11,
                resource_filter: None,
                calendar: "Room",
                print: true,
            },
            &events,
        );
        assert!(!printed.contains("aria-label=\"Calendar views\""));
        assert!(printed.contains("@media print"));
        let month = render_view(
            &RenderContext {
                title: "T",
                kind: ViewKind::Month,
                anchor: d("2026-12-04"),
                tenant_id: 11,
                resource_filter: Some(7),
                calendar: "Room",
                print: false,
            },
            &events,
        );
        assert!(month.contains("1 booking(s)"));
        assert!(month.contains("resource_id=7"));
        let list = render_view(
            &RenderContext {
                title: "T",
                kind: ViewKind::List,
                anchor: d("2026-12-01"),
                tenant_id: 11,
                resource_filter: None,
                calendar: "Room",
                print: false,
            },
            &events,
        );
        assert!(list.contains("<ol>") && list.contains("datetime=\"2026-12-04T09:00:00Z\""));
    }

    #[test]
    fn midnight_spanning_events_appear_on_both_days() {
        let events = vec![event(2, "2026-12-04 23:00:00", "2026-12-05 01:00:00")];
        assert_eq!(events_on(&events, d("2026-12-04")).len(), 1);
        assert_eq!(events_on(&events, d("2026-12-05")).len(), 1);
        assert_eq!(events_on(&events, d("2026-12-06")).len(), 0);
        assert!(event_line(&events[0]).contains("2026-12-04 23:00–2026-12-05 01:00"));
    }

    #[test]
    fn month_count_excludes_non_occupying_events() {
        let mut cancelled = event(2, "2026-12-04 11:00:00", "2026-12-04 12:00:00");
        cancelled.state = "Cancelled".into();
        cancelled.occupying = false;
        let html = render_view(
            &RenderContext {
                title: "T",
                kind: ViewKind::Month,
                anchor: d("2026-12-04"),
                tenant_id: 11,
                resource_filter: None,
                calendar: "Room",
                print: false,
            },
            &[
                event(1, "2026-12-04 09:00:00", "2026-12-04 10:00:00"),
                cancelled,
            ],
        );
        assert!(html.contains("1 booking(s)"));
        assert!(!html.contains("2 booking(s)"));
    }

    #[test]
    fn request_parameters_are_strict() {
        assert!(parse_view_request("/x?tenant_id=1&view=week&date=2026-12-04&print=1").is_ok());
        for bad in [
            "/x?view=year",
            "/x?date=2026-13-01",
            "/x?date=1900-01-01",
            "/x?resource_id=0",
            "/x?calendar=a-b",
            "/x?view=day&view=week",
            "/x?unknown=1",
            "/x?print=0",
            "/x?tenant_id=0",
        ] {
            assert!(parse_view_request(bad).is_err(), "{bad}");
        }
    }
}
