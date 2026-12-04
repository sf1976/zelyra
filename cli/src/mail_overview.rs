use std::collections::HashSet;

use serde_json::json;
use zelyra_ast::Program;
use zelyra_database::{execute_queries, is_postgres_url};
use zelyra_web::{ApiRoute, AuthRoute, Response};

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
            "/__zelyra/mail/delivery",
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
