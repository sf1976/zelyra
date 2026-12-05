use std::collections::HashSet;

use serde_json::json;
use zelyra_ast::Program;
use zelyra_database::{execute_queries, is_postgres_url};
use zelyra_web::{ApiRoute, AuthRoute, Response};

pub(super) const MAIL_DELIVERY_PATH: &str = "/__zelyra/mail/delivery";
pub(super) const MAIL_DELIVERY_UI_PATH: &str = "/__zelyra/mail/delivery/ui";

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
    let tenant_column = program.tables.iter().find_map(|table| {
        table
            .tenant_scope
            .as_ref()
            .map(|scope| scope.column.clone())
    })?;
    let database_url = database_url?;
    let audit_chain = auth.audit_chain;
    Some(
        ApiRoute::new_with_verified_context(
            "GET",
            MAIL_DELIVERY_PATH,
            Some(tenant_column),
            move |request, _path_params, verified_tenant_id, verified_session_user_id| {
                let Some(tenant_id) = verified_tenant_id.filter(|value| *value > 0) else {
                    return no_store(Response::json(
                        401,
                        r#"{"error":{"code":"Unauthorized","message":"verified tenant is required"}}"#,
                    ));
                };
                let Some(actor_user_id) = verified_session_user_id.filter(|value| *value > 0)
                else {
                    return no_store(Response::json(
                        401,
                        r#"{"error":{"code":"Unauthorized","message":"verified session user is required"}}"#,
                    ));
                };
                let (limit, offset) = match page_parameters(&request.target) {
                    Ok(parameters) => parameters,
                    Err(()) => {
                        return no_store(Response::json(
                            400,
                            r#"{"error":{"code":"InvalidPagination","message":"limit must be 1..100 and offset must be 0..1000000"}}"#,
                        ));
                    }
                };
                let page = match zelyra_database::outbox::inspect_mail_tenant_page(
                    &database_url,
                    tenant_id,
                    limit,
                    offset,
                ) {
                    Ok(page) => page,
                    Err(_) => {
                        eprintln!("zelyra mail overview: outbox inspection failed");
                        return no_store(Response::json(
                            503,
                            r#"{"error":{"code":"MailOverviewUnavailable","message":"mail delivery data is temporarily unavailable"}}"#,
                        ));
                    }
                };
                let details = format!("tenant_id={tenant_id};limit={limit};offset={offset}");
                let audit_queries = match zelyra_web::audit_insert_queries_for(
                    &audit_table,
                    audit_chain,
                    Some(actor_user_id),
                    "mail.delivery.view",
                    None,
                    &details,
                    is_postgres_url(&database_url),
                ) {
                    Ok(queries) => queries,
                    Err(_) => {
                        eprintln!("zelyra mail overview: audit query could not be prepared");
                        return no_store(Response::json(
                            503,
                            r#"{"error":{"code":"MailOverviewUnavailable","message":"mail delivery data is temporarily unavailable"}}"#,
                        ));
                    }
                };
                if execute_queries(&database_url, &audit_queries, true).is_err() {
                    eprintln!("zelyra mail overview: audit recording failed");
                    return no_store(Response::json(
                        503,
                        r#"{"error":{"code":"MailOverviewUnavailable","message":"mail delivery data is temporarily unavailable"}}"#,
                    ));
                }
                let events = page
                    .events
                    .into_iter()
                    .map(|event| {
                        json!({
                            "id": event.id,
                            "status": event.status,
                            "attempts": event.attempts,
                            "createdAt": event.created_at,
                            "availableAt": event.available_at,
                            "deliveredAt": event.delivered_at,
                            "providerStatus": event.provider_status,
                            "providerStatusAt": event.provider_status_at,
                            "exhaustedAt": event.exhausted_at,
                        })
                    })
                    .collect::<Vec<_>>();
                no_store(Response::json(
                    200,
                    json!({ "total": page.total, "offset": page.offset, "events": events })
                        .to_string(),
                ))
            },
        )
        .with_auth(true, vec!["mail.delivery.view".into()])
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

pub(super) fn retry_api_route(
    program: &Program,
    auth_route: Option<&AuthRoute>,
    database_url: Option<String>,
    capability_grants: Option<&HashSet<String>>,
) -> Option<ApiRoute> {
    let auth = auth_route?;
    let audit_table = auth.audit_table.clone()?;
    if capability_grants
        .is_some_and(|grants| !grants.contains("Database") && !grants.contains("Database(write)"))
    {
        return None;
    }
    let tenant_column = program.tables.iter().find_map(|table| {
        table
            .tenant_scope
            .as_ref()
            .map(|scope| scope.column.clone())
    })?;
    let database_url = database_url?;
    let audit_chain = auth.audit_chain;
    Some(
        ApiRoute::new_with_verified_context(
            "POST",
            "/__zelyra/mail/delivery/{event_id}/retry",
            Some(tenant_column),
            move |_request, path_params, verified_tenant_id, verified_session_user_id| {
                let Some(tenant_id) = verified_tenant_id.filter(|value| *value > 0) else {
                    return no_store(Response::json(
                        401,
                        r#"{"error":{"code":"Unauthorized","message":"verified tenant is required"}}"#,
                    ));
                };
                let Some(actor_user_id) = verified_session_user_id.filter(|value| *value > 0)
                else {
                    return no_store(Response::json(
                        401,
                        r#"{"error":{"code":"Unauthorized","message":"verified session user is required"}}"#,
                    ));
                };
                let Some(event_id) = path_params
                    .get("event_id")
                    .filter(|value| {
                        !value.is_empty()
                            && value.len() <= 128
                            && value.bytes().all(|byte| {
                                byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
                            })
                    })
                else {
                    return no_store(Response::json(
                        400,
                        r#"{"error":{"code":"InvalidEventId","message":"mail event ID is invalid"}}"#,
                    ));
                };
                let details = format!("tenant_id={tenant_id};event_id={event_id}");
                let audit_queries = match zelyra_web::audit_insert_queries_for(
                    &audit_table,
                    audit_chain,
                    Some(actor_user_id),
                    "mail.delivery.retry.requested",
                    None,
                    &details,
                    is_postgres_url(&database_url),
                ) {
                    Ok(queries) => queries,
                    Err(_) => {
                        eprintln!("zelyra mail retry: audit query could not be prepared");
                        return no_store(Response::json(
                            503,
                            r#"{"error":{"code":"MailRetryUnavailable","message":"mail retry is temporarily unavailable"}}"#,
                        ));
                    }
                };
                if execute_queries(&database_url, &audit_queries, true).is_err() {
                    eprintln!("zelyra mail retry: audit recording failed");
                    return no_store(Response::json(
                        503,
                        r#"{"error":{"code":"MailRetryUnavailable","message":"mail retry is temporarily unavailable"}}"#,
                    ));
                }
                match zelyra_database::outbox::requeue_exhausted_tenant_mail_event(
                    &database_url,
                    tenant_id,
                    event_id,
                ) {
                    Ok(true) => no_store(Response::json(
                        202,
                        r#"{"status":"queued"}"#,
                    )),
                    Ok(false) => no_store(Response::json(
                        404,
                        r#"{"error":{"code":"MailEventUnavailable","message":"mail event is unavailable for retry"}}"#,
                    )),
                    Err(_) => {
                        eprintln!("zelyra mail retry: outbox recovery failed");
                        no_store(Response::json(
                            503,
                            r#"{"error":{"code":"MailRetryUnavailable","message":"mail retry is temporarily unavailable"}}"#,
                        ))
                    }
                }
            },
        )
        .with_auth(true, vec!["mail.delivery.retry".into()])
        .with_session_user_id(true)
        .with_metadata(
            Some("v1".into()),
            false,
            Some(zelyra_ast::ApiRateLimit {
                requests: 10,
                window_seconds: 60,
            }),
        ),
    )
}

fn no_store(mut response: Response) -> Response {
    response
        .headers
        .push(("Cache-Control".into(), "no-store".into()));
    response
}

pub(super) fn page_parameters(target: &str) -> Result<(usize, usize), ()> {
    let Some((_, query)) = target.split_once('?') else {
        return Ok((50, 0));
    };
    let mut limit = None;
    let mut offset = None;
    let mut tenant_id_seen = false;
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let Some((key, value)) = pair.split_once('=') else {
            return Err(());
        };
        match key {
            "limit" if limit.is_none() => limit = Some(value.parse::<usize>().map_err(|_| ())?),
            "offset" if offset.is_none() => offset = Some(value.parse::<usize>().map_err(|_| ())?),
            "tenant_id" if !tenant_id_seen => {
                let parsed = value.parse::<i64>().map_err(|_| ())?;
                if parsed <= 0 {
                    return Err(());
                }
                tenant_id_seen = true;
            }
            _ => return Err(()),
        }
    }
    let limit = limit.unwrap_or(50);
    let offset = offset.unwrap_or(0);
    if !(1..=100).contains(&limit) || offset > 1_000_000 {
        return Err(());
    }
    Ok((limit, offset))
}

pub(super) fn ui_route(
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
    let tenant_column = program.tables.iter().find_map(|table| {
        table
            .tenant_scope
            .as_ref()
            .map(|scope| scope.column.clone())
    })?;
    let database_url = database_url?;
    let audit_chain = auth.audit_chain;
    Some(
        ApiRoute::new_with_verified_context(
            "GET",
            MAIL_DELIVERY_UI_PATH,
            Some(tenant_column),
            move |request, _path_params, verified_tenant_id, verified_session_user_id| {
                let Some(tenant_id) = verified_tenant_id.filter(|value| *value > 0) else {
                    return no_store(Response::html(
                        401,
                        "<h1>Unauthorized</h1><p>Verified tenant is required.</p>",
                    ));
                };
                let Some(actor_user_id) = verified_session_user_id.filter(|value| *value > 0)
                else {
                    return no_store(Response::html(
                        401,
                        "<h1>Unauthorized</h1><p>Verified session user is required.</p>",
                    ));
                };
                let Ok((limit, offset)) = page_parameters(&request.target) else {
                    return no_store(Response::html(
                        400,
                        "<h1>Invalid Pagination</h1><p>limit must be 1..100 and offset 0..1000000.</p>",
                    ));
                };
                let Ok(page) = zelyra_database::outbox::inspect_mail_tenant_page(
                    &database_url,
                    tenant_id,
                    limit,
                    offset,
                ) else {
                    return no_store(Response::html(
                        503,
                        "<h1>Mail Overview Unavailable</h1><p>Mail delivery data is temporarily unavailable.</p>",
                    ));
                };
                let details = format!("tenant_id={tenant_id};limit={limit};offset={offset}");
                let Ok(audit_queries) = zelyra_web::audit_insert_queries_for(
                    &audit_table,
                    audit_chain,
                    Some(actor_user_id),
                    "mail.delivery.ui.viewed",
                    None,
                    &details,
                    is_postgres_url(&database_url),
                ) else {
                    return no_store(Response::html(
                        503,
                        "<h1>Mail Overview Unavailable</h1><p>Mail audit logging is temporarily unavailable.</p>",
                    ));
                };
                if execute_queries(&database_url, &audit_queries, true).is_err() {
                    return no_store(Response::html(
                        503,
                        "<h1>Mail Overview Unavailable</h1><p>Mail audit logging failed.</p>",
                    ));
                }

                let mut delivered_count = 0_usize;
                let mut exhausted_count = 0_usize;
                let mut pending_count = 0_usize;
                let mut rows_html = String::new();
                for event in &page.events {
                    if event.delivered_at.is_some() {
                        delivered_count += 1;
                    } else if event.exhausted_at.is_some() && event.cancelled_at.is_none() {
                        exhausted_count += 1;
                    } else if event.cancelled_at.is_none() {
                        pending_count += 1;
                    }
                    let id_escaped = escape_html(&event.id);
                    let status_escaped = escape_html(&event.status);
                    let provider_status = escape_html(event.provider_status.as_deref().unwrap_or("-"));
                    let created_at = escape_html(&event.created_at);
                    let updated_at = escape_html(
                        event
                            .delivered_at
                            .as_deref()
                            .or(event.exhausted_at.as_deref())
                            .or(event.cancelled_at.as_deref())
                            .unwrap_or(&event.available_at),
                    );
                    let error_text = escape_html(event.last_error.as_deref().unwrap_or(""));
                    let action_cell = if event.exhausted_at.is_some()
                        && event.delivered_at.is_none()
                        && event.cancelled_at.is_none()
                    {
                        format!(
                            "<form method=\"post\" action=\"/__zelyra/mail/delivery/{id_escaped}/retry?tenant_id={tenant_id}\"><button type=\"submit\">Retry</button></form>"
                        )
                    } else {
                        "-".to_owned()
                    };
                    rows_html.push_str(&format!(
                        "<tr><td><code>{id_escaped}</code></td><td>{status_escaped}</td><td>{}</td><td>{provider_status}</td><td>{created_at}</td><td>{updated_at}</td><td>{error_text}</td><td>{action_cell}</td></tr>",
                        event.attempts
                    ));
                }
                if rows_html.is_empty() {
                    rows_html.push_str("<tr><td colspan=\"8\">No mail delivery events recorded for this tenant.</td></tr>");
                }
                let html = format!(
                    "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Zelyra Mail Delivery Overview</title><style>body{{font-family:sans-serif;margin:2rem;color:#111}}table{{border-collapse:collapse;width:100%}}th,td{{border:1px solid #d4d4d8;padding:.5rem .75rem;text-align:left}}th{{background:#f4f4f5}}.stats{{display:flex;gap:1.5rem;margin-bottom:1rem}}</style></head><body><h1>Mail Delivery Overview (Tenant {tenant_id})</h1><div class=\"stats\"><span>Total: {}</span><span>Delivered (page): {delivered_count}</span><span>Pending (page): {pending_count}</span><span>Exhausted (page): {exhausted_count}</span></div><p>Payload bodies, attachment bytes, and provider secrets are omitted.</p><table><thead><tr><th>Event ID</th><th>Status</th><th>Attempts</th><th>Provider</th><th>Created (UTC)</th><th>Updated (UTC)</th><th>Last Error</th><th>Action</th></tr></thead><tbody>{rows_html}</tbody></table></body></html>",
                    page.total
                );
                let mut response = Response::html(200, html);
                response.headers.push((
                    "Content-Security-Policy".into(),
                    "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'".into(),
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
        .with_auth(true, vec!["mail.delivery.view".into()])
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

pub(super) fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}
