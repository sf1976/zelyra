//! Explicitly enabled public entry point for the native booking example.
//! The request never supplies a tenant: only a globally unique token hash may
//! establish tenant context, and the checked handler consumes it transactionally.

use super::file_retention_admin::no_store;
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::Arc};
use zelyra_ast::{Program, Type};
use zelyra_database::{
    is_postgres_url, with_advisory_decision_transaction, DatabaseError, Query, QueryValue,
};
use zelyra_runtime::{
    execute_api_function_captured_with_transactional_query, RuntimePolicy, Value,
    VerifiedApiTransactionContext,
};
use zelyra_web::{ApiRoute, Response};

pub(super) const PATH: &str = "/__zelyra/calendar/book";
pub(super) const SLOTS_PATH: &str = "/__zelyra/calendar/slots";
pub(super) const CANCEL_PATH: &str = "/__zelyra/calendar/cancel";
pub(super) const RESCHEDULE_PATH: &str = "/__zelyra/calendar/reschedule";
pub(super) const FEED_PATH: &str = "/__zelyra/calendar/feed";
pub(super) const PUBLIC_UI_PATH: &str = "/__zelyra/calendar/public";
pub(super) const PUBLIC_UI_SCRIPT_PATH: &str = "/__zelyra/calendar/public.js";
const MAX_BODY_BYTES: usize = 4096;

const PUBLIC_UI_SCRIPT: &str = r#"(() => {
  const statusNodes = document.querySelectorAll("[data-calendar-result]");
  const fragment = new URLSearchParams(location.hash.slice(1));
  const entries = [...fragment.entries()];
  const tokenKinds = new Set(["booking", "cancellation", "rescheduling"]);
  let tokenKind = null;
  let token = null;
  if (entries.length === 1 && tokenKinds.has(entries[0][0]) && /^[A-Za-z0-9-]{72}$/.test(entries[0][1])) {
    [tokenKind, token] = entries[0];
  }
  if (location.hash) history.replaceState(null, "", location.pathname + location.search);

  function show(node, message) {
    node.textContent = message;
  }

  function el(tag, text) {
    const node = document.createElement(tag);
    node.textContent = text;
    return node;
  }

  function utcMillis(value) {
    const match = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.(\d{1,3}))?Z$/.exec(value);
    if (!match) {
      throw new Error("Enter a complete UTC date and time ending in Z.");
    }
    const [, yearText, monthText, dayText, hourText, minuteText, secondText, fraction = ""] = match;
    const year = Number(yearText);
    const month = Number(monthText);
    const day = Number(dayText);
    const hour = Number(hourText);
    const minute = Number(minuteText);
    const second = Number(secondText);
    const millisecond = Number(fraction.padEnd(3, "0"));
    const date = new Date(0);
    date.setUTCFullYear(year, month - 1, day);
    date.setUTCHours(hour, minute, second, millisecond);
    if (date.getUTCFullYear() !== year || date.getUTCMonth() !== month - 1 ||
        date.getUTCDate() !== day || date.getUTCHours() !== hour ||
        date.getUTCMinutes() !== minute || date.getUTCSeconds() !== second ||
        date.getUTCMilliseconds() !== millisecond) {
      throw new Error("Enter a valid UTC date and time.");
    }
    const millis = date.getTime();
    if (!Number.isSafeInteger(millis)) throw new Error("Enter a valid UTC date and time.");
    return millis;
  }

  function requestKey() {
    const bytes = crypto.getRandomValues(new Uint8Array(16));
    return [...bytes].map((byte) => byte.toString(16).padStart(2, "0")).join("");
  }

  for (const form of document.querySelectorAll("form[data-calendar-action]")) {
    const result = form.parentElement.querySelector("[data-calendar-result]");
    if (form.dataset.calendarAction === "booking") {
      const slotsButton = form.querySelector("[data-find-slots]");
      const slotsSelect = form.querySelector('[name="slot"]');
      const slotsStatus = form.querySelector("[data-calendar-slots-status]");
      const resetSlots = () => {
        slotsSelect.disabled = true;
        slotsSelect.replaceChildren(el("option", "Choose an available time"));
        slotsSelect.options[0].value = "";
        show(slotsStatus, "Search again after changing the date, duration, or capacity units.");
      };
      for (const field of form.querySelectorAll('[name="local_date"], [name="duration_minutes"], [name="units"]')) {
        field.addEventListener("input", resetSlots);
        field.addEventListener("change", resetSlots);
      }
      slotsButton.addEventListener("click", async () => {
        if (!token || tokenKind !== "booking") {
          show(result, "Open the private booking link to find available times.");
          return;
        }
        const values = new FormData(form);
        const localDate = String(values.get("local_date"));
        const durationMinutes = Number(values.get("duration_minutes"));
        const units = Number(values.get("units"));
        if (!localDate || !Number.isInteger(durationMinutes) || durationMinutes < 1 ||
            !Number.isSafeInteger(units) || units < 1) {
          show(slotsStatus, "Choose a date, duration, and positive capacity units first.");
          return;
        }
        slotsButton.disabled = true;
        show(slotsStatus, "Checking availability…");
        slotsSelect.replaceChildren(el("option", "Choose an available time"));
        slotsSelect.options[0].value = "";
        try {
          const response = await fetch("/__zelyra/calendar/slots", {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ token, local_date: localDate, duration_minutes: durationMinutes, units }),
            cache: "no-store",
            credentials: "omit",
            redirect: "error",
          });
          if (!response.ok) throw new Error(`Availability could not be loaded (HTTP ${response.status}).`);
          const data = await response.json();
          if (typeof data.time_zone !== "string" || !Array.isArray(data.slots) || data.slots.length > 256) {
            throw new Error("Availability could not be loaded.");
          }
          const format = new Intl.DateTimeFormat(undefined, {
            timeZone: data.time_zone, month: "short", day: "numeric", hour: "numeric",
            minute: "2-digit", timeZoneName: "short",
          });
          for (const slot of data.slots) {
            if (!Number.isSafeInteger(slot.starts_at) || !Number.isSafeInteger(slot.ends_at) || slot.ends_at <= slot.starts_at) {
              throw new Error("Availability could not be loaded.");
            }
            const option = el("option", `${format.format(new Date(slot.starts_at))} – ${format.format(new Date(slot.ends_at))}`);
            option.value = `${slot.starts_at},${slot.ends_at}`;
            slotsSelect.append(option);
          }
          slotsSelect.disabled = data.slots.length === 0;
          show(slotsStatus, data.slots.length
            ? `Times shown in ${data.time_zone}.${data.more_available ? " More times are available; narrow the search if needed." : ""}`
            : "No available times match this date and duration.");
        } catch (error) {
          slotsSelect.disabled = true;
          show(slotsStatus, error instanceof Error ? error.message : "Availability could not be loaded.");
        } finally {
          slotsButton.disabled = false;
        }
      });
    }
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const action = form.dataset.calendarAction;
      if (!token || tokenKind !== action) {
        show(result, "Open the private link for this action to continue.");
        return;
      }
      const button = form.querySelector("button[type=submit]");
      button.disabled = true;
      show(result, "Submitting securely…");
      try {
        const values = new FormData(form);
        let endpoint;
        let payload;
        if (action === "booking") {
          endpoint = "book";
          const match = /^(\d+),(\d+)$/.exec(String(values.get("slot")));
          if (!match) throw new Error("Choose an available time first.");
          const startsAt = Number(match[1]);
          const endsAt = Number(match[2]);
          if (!Number.isSafeInteger(startsAt) || !Number.isSafeInteger(endsAt) || endsAt <= startsAt) {
            throw new Error("Choose a valid available time.");
          }
          payload = {
            token,
            starts_at: startsAt,
            ends_at: endsAt,
            request_key: requestKey(),
            customer_email: String(values.get("customer_email")),
            units: Number(values.get("units")),
          };
        } else if (action === "cancellation") {
          endpoint = "cancel";
          payload = { token };
        } else {
          endpoint = "reschedule";
          payload = {
            token,
            starts_at: utcMillis(String(values.get("starts_at"))),
            ends_at: utcMillis(String(values.get("ends_at"))),
          };
        }
        const response = await fetch(`/__zelyra/calendar/${endpoint}`, {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify(payload),
          cache: "no-store",
          credentials: "omit",
          redirect: "error",
        });
        if (!response.ok) {
          show(result, `This action could not be completed (HTTP ${response.status}). Contact the calendar operator if the issue continues.`);
          return;
        }
        const responseBody = await response.json();
        if (action === "booking") {
          if (!Number.isSafeInteger(responseBody.booking_id) || responseBody.booking_id <= 0) {
            throw new Error("The request could not be completed.");
          }
          show(result, "Booking confirmed.");
        } else if (action === "cancellation") {
          if (responseBody.cancelled !== true) throw new Error("The request could not be completed.");
          show(result, "Booking cancelled.");
        } else {
          if (responseBody.rescheduled !== true) throw new Error("The request could not be completed.");
          show(result, "Booking time updated.");
        }
        token = null;
        form.reset();
      } catch (error) {
        show(result, error instanceof Error ? error.message : "The action could not be completed.");
      } finally {
        button.disabled = false;
      }
    });
  }

  if (!token) {
    for (const node of statusNodes) show(node, "Open the private action link provided by the calendar operator.");
  }
})();"#;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BookingRequest {
    token: String,
    starts_at: i64,
    ends_at: i64,
    request_key: String,
    customer_email: String,
    units: i64,
}

pub(super) fn project_enabled(path: &str) -> Result<bool, String> {
    config_enabled(path, "public_booking")
}

pub(super) fn cancellation_enabled(path: &str) -> Result<bool, String> {
    config_enabled(path, "public_cancellation")
}

pub(super) fn rescheduling_enabled(path: &str) -> Result<bool, String> {
    config_enabled(path, "public_rescheduling")
}

pub(super) fn feed_enabled(path: &str) -> Result<bool, String> {
    config_enabled(path, "public_feed")
}

fn config_enabled(path: &str, name: &str) -> Result<bool, String> {
    let Some(config) = super::project_config_path(path)? else {
        return Ok(false);
    };
    let source = std::fs::read_to_string(config)
        .map_err(|_| "cannot read project configuration".to_owned())?;
    let value: toml::Value =
        toml::from_str(&source).map_err(|_| "invalid project configuration".to_owned())?;
    let Some(calendar) = value.get("calendar") else {
        return Ok(false);
    };
    let table = calendar
        .as_table()
        .ok_or("calendar configuration must be a table")?;
    match table.get(name) {
        None => Ok(false),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| format!("calendar.{name} must be a boolean")),
    }
}

/// A public action page keeps the bearer token in the URL fragment. Browsers
/// do not send fragments in HTTP requests or referrers; the page script moves
/// the value into a same-origin JSON request body only after an explicit form
/// submission.
pub(super) fn public_ui_route(
    booking_enabled: bool,
    cancellation_enabled: bool,
    rescheduling_enabled: bool,
) -> ApiRoute {
    ApiRoute::new("GET", PUBLIC_UI_PATH, move |request, _| {
        if request.target != PUBLIC_UI_PATH || !request.body.is_empty() {
            return no_store(Response::html(404, "<h1>Page not found</h1>"));
        }
        let body = public_ui_html(
            booking_enabled,
            cancellation_enabled,
            rescheduling_enabled,
        );
        let mut response = Response::html(200, body);
        response.headers.extend([
            (
                "Content-Security-Policy".into(),
                "default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'".into(),
            ),
            ("Referrer-Policy".into(), "no-referrer".into()),
            ("X-Content-Type-Options".into(), "nosniff".into()),
            ("X-Frame-Options".into(), "DENY".into()),
        ]);
        no_store(response)
    })
    .with_top_level_navigation()
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 60,
            window_seconds: 60,
        }),
    )
}

pub(super) fn public_ui_script_route() -> ApiRoute {
    ApiRoute::new("GET", PUBLIC_UI_SCRIPT_PATH, |request, _| {
        if request.target != PUBLIC_UI_SCRIPT_PATH || !request.body.is_empty() {
            return no_store(Response::empty(404));
        }
        let mut response = Response::javascript(200, PUBLIC_UI_SCRIPT);
        response.headers.extend([
            (
                "Content-Security-Policy".into(),
                "default-src 'none'".into(),
            ),
            ("Referrer-Policy".into(), "no-referrer".into()),
            ("X-Content-Type-Options".into(), "nosniff".into()),
        ]);
        no_store(response)
    })
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 120,
            window_seconds: 60,
        }),
    )
}

fn public_ui_html(booking: bool, cancellation: bool, rescheduling: bool) -> String {
    let mut actions = String::new();
    if booking {
        actions.push_str(
            r#"<section aria-labelledby="booking-heading">
<h2 id="booking-heading">Book an appointment</h2>
<p>Choose a local date and duration to browse available times. Suggestions use this resource's time zone and current capacity; the calendar checks again when you book.</p>
<form data-calendar-action="booking">
<label>Date <input name="local_date" type="date" min="1970-01-01" max="2200-12-31" required></label>
<label>Duration <select name="duration_minutes"><option value="15">15 minutes</option><option value="30">30 minutes</option><option value="45">45 minutes</option><option value="60" selected>1 hour</option><option value="90">1 hour 30 minutes</option><option value="120">2 hours</option></select></label>
<label>Capacity units <input name="units" type="number" min="1" step="1" value="1" required></label>
<button type="button" data-find-slots>Find available times</button>
<label>Available times <select name="slot" required disabled><option value="">Choose an available time</option></select></label>
<p data-calendar-slots-status aria-live="polite"></p>
<label>Email <input name="customer_email" type="email" maxlength="320" autocomplete="email" required></label>
<button type="submit">Request booking</button>
</form><p data-calendar-result aria-live="polite"></p>
</section>"#,
        );
    }
    if cancellation {
        actions.push_str(
            r#"<section aria-labelledby="cancellation-heading">
<h2 id="cancellation-heading">Cancel an appointment</h2>
<form data-calendar-action="cancellation"><button type="submit">Confirm cancellation</button></form>
<p data-calendar-result aria-live="polite"></p>
</section>"#,
        );
    }
    if rescheduling {
        actions.push_str(
            r#"<section aria-labelledby="rescheduling-heading">
<h2 id="rescheduling-heading">Change appointment time</h2>
<p>Enter the new start and end as UTC timestamps ending in Z. The calendar checks availability before applying the change.</p>
<form data-calendar-action="rescheduling">
<label>New start (UTC) <input name="starts_at" required autocomplete="off" placeholder="2026-12-10T09:00:00Z" pattern="[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(\.[0-9]{1,3})?Z"></label>
<label>New end (UTC) <input name="ends_at" required autocomplete="off" placeholder="2026-12-10T10:00:00Z" pattern="[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(\.[0-9]{1,3})?Z"></label>
<button type="submit">Request time change</button>
</form><p data-calendar-result aria-live="polite"></p>
</section>"#,
        );
    }
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Calendar request</title><script src=\"{PUBLIC_UI_SCRIPT_PATH}\" defer></script></head><body><main><h1>Calendar request</h1><p>Your private action link authorizes one operation. Booking suggestions use the resource's local time zone; time changes use UTC. No customer information is loaded into this page.</p><noscript><p>JavaScript must be enabled to submit this request.</p></noscript>{actions}</main></body></html>"
    )
}

pub(super) fn compatible_program(program: &Program) -> bool {
    if !program
        .types
        .iter()
        .any(|alias| alias.name == "TenantId" && alias.target == Type::Named("Id".into()))
    {
        return false;
    }
    let Some(table) = program
        .tables
        .iter()
        .find(|table| table.name == "booking_tokens")
    else {
        return false;
    };
    let Some(audit) = program
        .tables
        .iter()
        .find(|table| table.name == "booking_token_audit")
    else {
        return false;
    };
    let physical = |column: &zelyra_ast::ColumnDef| {
        column
            .storage_name
            .as_deref()
            .is_none_or(|name| name == column.name)
    };
    let has_column = |table: &zelyra_ast::TableDef, name: &str, ty: Type| {
        table.columns.iter().any(|column| {
            column.name == name && column.required && column.ty == ty && physical(column)
        })
    };
    if !audit.tenant_scope.as_ref().is_some_and(|scope| {
        scope.column == "tenant_id" && scope.tenant_type == Type::Named("TenantId".into())
    }) || !has_column(audit, "tenant_id", Type::Named("TenantId".into()))
        || !has_column(audit, "token_hash", Type::String)
        || !has_column(audit, "room_id", Type::Named("Id".into()))
        || !has_column(audit, "action", Type::String)
        || !audit.columns.iter().any(|column| {
            column.name == "booking_id"
                && column.ty == Type::Option(Box::new(Type::Named("Id".into())))
                && physical(column)
        })
    {
        return false;
    }
    if !table.tenant_scope.as_ref().is_some_and(|scope| {
        scope.column == "tenant_id" && scope.tenant_type == Type::Named("TenantId".into())
    }) {
        return false;
    }
    let column = |name: &str| table.columns.iter().find(|column| column.name == name);
    if !has_column(table, "tenant_id", Type::Named("TenantId".into()))
        || !column("token_hash").is_some_and(|column| {
            column.required
                && column.ty == Type::String
                && column.length == Some(64)
                && column.unique
                && physical(column)
        })
        || !has_column(table, "expires_at", Type::Timestamp)
        || !["consumed", "revoked"]
            .iter()
            .all(|name| has_column(table, name, Type::Bool))
        || !column("room").is_some_and(|column| {
            column.required
                && column.ty == Type::Named("booking_rooms".into())
                && column
                    .storage_name
                    .as_deref()
                    .is_none_or(|name| name == "room_id")
        })
    {
        return false;
    }
    let Some(events) = program
        .tables
        .iter()
        .find(|table| table.name == "booking_events")
    else {
        return false;
    };
    if !events.tenant_scope.as_ref().is_some_and(|scope| {
        scope.column == "tenant_id" && scope.tenant_type == Type::Named("TenantId".into())
    }) || !has_column(events, "tenant_id", Type::Named("TenantId".into()))
        || !events.columns.iter().any(|column| {
            column.name == "id"
                && column.primary_key
                && column.ty == Type::Named("Id".into())
                && physical(column)
        })
        || !events.columns.iter().any(|column| {
            column.name == "room"
                && column.required
                && column.ty == Type::Named("booking_rooms".into())
                && column
                    .storage_name
                    .as_deref()
                    .is_none_or(|name| name == "room_id")
        })
        || !has_column(events, "starts_at", Type::Timestamp)
        || !has_column(events, "ends_at", Type::Timestamp)
        || !has_column(events, "units", Type::Int)
        || !has_column(events, "customer_email", Type::String)
        || !has_column(events, "request_key_hash", Type::String)
        || !has_column(events, "status", Type::String)
    {
        return false;
    }
    let Some(handler) = program
        .functions
        .iter()
        .find(|function| function.name == "reserve_with_booking_token")
    else {
        return false;
    };
    let expected = [
        Type::Named("TenantId".into()),
        Type::String,
        Type::Timestamp,
        Type::Timestamp,
        Type::String,
        Type::String,
        Type::Int,
    ];
    let slot_query = program
        .functions
        .iter()
        .find(|function| function.name == "public_booking_slots");
    let slot_args = [
        Type::Named("TenantId".into()),
        Type::Named("Id".into()),
        Type::Date,
        Type::Int,
        Type::Int,
    ];
    handler.type_params.is_empty()
        && handler
            .params
            .iter()
            .map(|param| &param.ty)
            .eq(expected.iter())
        && handler.return_type
            == Some(Type::Result(
                Box::new(Type::Named("Id".into())),
                Box::new(Type::String),
            ))
        && slot_query.is_some_and(|function| {
            function.type_params.is_empty()
                && function
                    .params
                    .iter()
                    .map(|param| &param.ty)
                    .eq(slot_args.iter())
                && function.return_type
                    == Some(Type::Result(
                        Box::new(Type::Array(Box::new(Type::Tuple(vec![
                            Type::Timestamp,
                            Type::Timestamp,
                        ])))),
                        Box::new(Type::String),
                    ))
        })
}

pub(super) fn compatible_cancellation(program: &Program) -> bool {
    if !compatible_program(program) {
        return false;
    }
    let scoped = |name: &str| {
        program
            .tables
            .iter()
            .find(|table| table.name == name)
            .filter(|table| {
                table.tenant_scope.as_ref().is_some_and(|scope| {
                    scope.column == "tenant_id"
                        && scope.tenant_type == Type::Named("TenantId".into())
                })
            })
    };
    let Some(tokens) = scoped("booking_cancel_tokens") else {
        return false;
    };
    let Some(audit) = scoped("booking_cancel_token_audit") else {
        return false;
    };
    let has = |table: &zelyra_ast::TableDef, name: &str, ty: Type| {
        table.columns.iter().any(|c| {
            c.name == name
                && c.required
                && c.ty == ty
                && c.storage_name.as_deref().is_none_or(|n| n == name)
        })
    };
    if !has(tokens, "tenant_id", Type::Named("TenantId".into()))
        || !has(tokens, "expires_at", Type::Timestamp)
        || !has(tokens, "consumed", Type::Bool)
        || !has(tokens, "revoked", Type::Bool)
        || !tokens.columns.iter().any(|c| {
            c.name == "token_hash"
                && c.required
                && c.unique
                && c.length == Some(64)
                && c.ty == Type::String
                && c.storage_name.as_deref().is_none_or(|n| n == "token_hash")
        })
        || !tokens.columns.iter().any(|c| {
            c.name == "booking"
                && c.required
                && c.ty == Type::Named("booking_events".into())
                && c.storage_name.as_deref().is_none_or(|n| n == "booking_id")
        })
        || !has(audit, "tenant_id", Type::Named("TenantId".into()))
        || !has(audit, "booking_id", Type::Named("Id".into()))
        || !has(audit, "token_hash", Type::String)
        || !has(audit, "action", Type::String)
    {
        return false;
    }
    program
        .functions
        .iter()
        .find(|f| f.name == "cancel_with_token")
        .is_some_and(|f| {
            f.type_params.is_empty()
                && f.params
                    .iter()
                    .map(|p| &p.ty)
                    .eq([&Type::Named("TenantId".into()), &Type::String])
                && f.return_type == Some(Type::Result(Box::new(Type::Bool), Box::new(Type::String)))
        })
}

pub(super) fn compatible_feed(program: &Program) -> bool {
    if !compatible_program(program) {
        return false;
    }
    let scoped = |name: &str| {
        program
            .tables
            .iter()
            .find(|table| table.name == name)
            .filter(|table| {
                table.tenant_scope.as_ref().is_some_and(|scope| {
                    scope.column == "tenant_id"
                        && scope.tenant_type == Type::Named("TenantId".into())
                })
            })
    };
    let Some(tokens) = scoped("booking_feed_tokens") else {
        return false;
    };
    let Some(audit) = scoped("booking_feed_token_audit") else {
        return false;
    };
    let has = |table: &zelyra_ast::TableDef, name: &str, ty: Type| {
        table.columns.iter().any(|c| {
            c.name == name
                && c.required
                && c.ty == ty
                && c.storage_name.as_deref().is_none_or(|n| n == name)
        })
    };
    !(!has(tokens, "tenant_id", Type::Named("TenantId".into()))
        || !has(tokens, "expires_at", Type::Timestamp)
        || !has(tokens, "revoked", Type::Bool)
        || !tokens.columns.iter().any(|c| {
            c.name == "token_hash"
                && c.required
                && c.unique
                && c.length == Some(64)
                && c.ty == Type::String
                && c.storage_name.as_deref().is_none_or(|n| n == "token_hash")
        })
        || !tokens.columns.iter().any(|c| {
            c.name == "room"
                && c.required
                && c.ty == Type::Named("booking_rooms".into())
                && c.storage_name.as_deref().is_none_or(|n| n == "room_id")
        })
        || !has(audit, "tenant_id", Type::Named("TenantId".into()))
        || !has(audit, "room_id", Type::Named("Id".into()))
        || !has(audit, "token_hash", Type::String)
        || !has(audit, "action", Type::String))
}

pub(super) fn compatible_rescheduling(program: &Program) -> bool {
    if !compatible_program(program) {
        return false;
    }
    let scoped = |name: &str| {
        program
            .tables
            .iter()
            .find(|table| table.name == name)
            .filter(|table| {
                table.tenant_scope.as_ref().is_some_and(|scope| {
                    scope.column == "tenant_id"
                        && scope.tenant_type == Type::Named("TenantId".into())
                })
            })
    };
    let Some(tokens) = scoped("booking_reschedule_tokens") else {
        return false;
    };
    let Some(audit) = scoped("booking_reschedule_token_audit") else {
        return false;
    };
    let has = |table: &zelyra_ast::TableDef, name: &str, ty: Type| {
        table.columns.iter().any(|c| {
            c.name == name
                && c.required
                && c.ty == ty
                && c.storage_name.as_deref().is_none_or(|n| n == name)
        })
    };
    if !has(tokens, "tenant_id", Type::Named("TenantId".into()))
        || !has(tokens, "room_id", Type::Named("Id".into()))
        || !has(tokens, "expires_at", Type::Timestamp)
        || !has(tokens, "consumed", Type::Bool)
        || !has(tokens, "revoked", Type::Bool)
        || !tokens.columns.iter().any(|c| {
            c.name == "token_hash"
                && c.required
                && c.unique
                && c.length == Some(64)
                && c.ty == Type::String
                && c.storage_name.as_deref().is_none_or(|n| n == "token_hash")
        })
        || !tokens.columns.iter().any(|c| {
            c.name == "booking"
                && c.required
                && c.ty == Type::Named("booking_events".into())
                && c.storage_name.as_deref().is_none_or(|n| n == "booking_id")
        })
        || !has(audit, "tenant_id", Type::Named("TenantId".into()))
        || !has(audit, "booking_id", Type::Named("Id".into()))
        || !has(audit, "token_hash", Type::String)
        || !has(audit, "action", Type::String)
    {
        return false;
    }
    program
        .functions
        .iter()
        .find(|f| f.name == "reschedule_with_token")
        .is_some_and(|f| {
            f.type_params.is_empty()
                && f.params.iter().map(|p| &p.ty).eq([
                    &Type::Named("TenantId".into()),
                    &Type::String,
                    &Type::Named("Id".into()),
                    &Type::Timestamp,
                    &Type::Timestamp,
                ])
                && f.return_type == Some(Type::Result(Box::new(Type::Bool), Box::new(Type::String)))
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CancellationRequest {
    token: String,
}

pub(super) fn cancellation_route(
    program: &Program,
    database_url: Option<String>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> Result<ApiRoute, String> {
    if !compatible_cancellation(program) {
        return Err(
            "public cancellation requires the native cancellation token table and handler contract"
                .into(),
        );
    }
    let database_url = database_url.ok_or("public cancellation requires a configured database")?;
    if grants.is_some_and(|g| {
        !g.contains("Database") && (!g.contains("Database(read)") || !g.contains("Database(write)"))
    }) {
        return Err("public cancellation requires database read and write capabilities".into());
    }
    let program = Arc::new(program.clone());
    let grants = grants.cloned();
    let policy = policy.cloned();
    Ok(ApiRoute::new("POST", CANCEL_PATH, move |request, _| {
        if request.body.len() > MAX_BODY_BYTES { return response(413, "RequestTooLarge"); }
        if !request.headers.get("content-type").is_some_and(|v| v.split(';').next().is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))) { return response(415, "UnsupportedMediaType"); }
        let Ok(input) = serde_json::from_str::<CancellationRequest>(&request.body) else { return response(400, "InvalidRequest"); };
        if input.token.len() != 72 || !input.token.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') { return response(400, "InvalidRequest"); }
        let digest = format!("{:x}", Sha256::digest(input.token.as_bytes()));
        let now = if is_postgres_url(&database_url) { "clock_timestamp()" } else { "UTC_TIMESTAMP(6)" };
        let error = |message: &str| DatabaseError { message: message.into() };
        let result = with_advisory_decision_transaction(&database_url, &format!("calendar-cancel:{digest}"), |transaction| {
            let rows = transaction.execute(&Query { sql: format!("SELECT tenant_id FROM booking_cancel_tokens WHERE token_hash = :hash AND consumed = false AND revoked = false AND expires_at > {now} LIMIT 2 FOR UPDATE"), params: vec![("hash".into(), QueryValue::String(digest.clone()))] })?;
            let [row] = rows.rows.as_slice() else { return Err(error("invalid-token")); };
            let tenant_id = row.first().and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0).ok_or_else(|| error("invalid-token"))?;
            let outcome = {
                let mut query = |query: &Query| transaction.execute(query).map_err(|e| e.to_string());
                execute_api_function_captured_with_transactional_query(&program, "cancel_with_token", vec![Value::Int(tenant_id), Value::String(input.token)], VerifiedApiTransactionContext { database_url: &database_url, grants: grants.as_ref(), policy: policy.as_ref(), tenant_id }, &mut query)
            };
            match outcome.value { Some(Value::Result(Ok(value))) if matches!(*value, Value::Bool(true)) => {}, Some(Value::Result(Err(_))) => return Err(error("cancel-denied")), _ => return Err(error("handler-failed")) }
            let checked = transaction.execute(&Query { sql: format!("SELECT COUNT(*) FROM booking_cancel_tokens t JOIN booking_cancel_token_audit a ON a.tenant_id = t.tenant_id AND a.token_hash = t.token_hash AND a.booking_id = t.booking_id JOIN booking_events e ON e.tenant_id = t.tenant_id AND e.id = t.booking_id WHERE t.tenant_id = :tenant AND t.token_hash = :hash AND t.consumed = true AND t.revoked = false AND t.expires_at > {now} AND a.action = 'consumed' AND e.status = 'Cancelled'"), params: vec![("tenant".into(), QueryValue::Int(tenant_id)), ("hash".into(), QueryValue::String(digest.clone()))] })?;
            if checked.rows.first().and_then(|r| r.first()).map(String::as_str) != Some("1") { return Err(error("postcondition-failed")); }
            Ok(())
        });
        match result { Ok(()) => { let mut r = Response::json(200, "{\"cancelled\":true}"); r.headers.push(("Referrer-Policy".into(), "no-referrer".into())); r.headers.push(("X-Content-Type-Options".into(), "nosniff".into())); no_store(r) }, Err(e) if e.message == "invalid-token" => response(404, "CancellationUnavailable"), Err(e) if e.message == "cancel-denied" => response(409, "CancellationUnavailable"), Err(_) => response(503, "CancellationUnavailable") }
    }).with_metadata(Some("v1".into()), false, Some(zelyra_ast::ApiRateLimit { requests: 30, window_seconds: 60 })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReschedulingRequest {
    token: String,
    starts_at: i64,
    ends_at: i64,
}

pub(super) fn rescheduling_route(
    program: &Program,
    database_url: Option<String>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> Result<ApiRoute, String> {
    if !compatible_rescheduling(program) {
        return Err(
            "public rescheduling requires the native rescheduling token table and handler contract"
                .into(),
        );
    }
    let database_url = database_url.ok_or("public rescheduling requires a configured database")?;
    if grants.is_some_and(|g| {
        !g.contains("Database") && (!g.contains("Database(read)") || !g.contains("Database(write)"))
    }) {
        return Err("public rescheduling requires database read and write capabilities".into());
    }
    let program = Arc::new(program.clone());
    let grants = grants.cloned();
    let policy = policy.cloned();
    Ok(ApiRoute::new("POST", RESCHEDULE_PATH, move |request, _| {
        if request.body.len() > MAX_BODY_BYTES { return response(413, "RequestTooLarge"); }
        if !request.headers.get("content-type").is_some_and(|v| v.split(';').next().is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))) { return response(415, "UnsupportedMediaType"); }
        let Ok(input) = serde_json::from_str::<ReschedulingRequest>(&request.body) else { return response(400, "InvalidRequest"); };
        if input.token.len() != 72 || !input.token.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') { return response(400, "InvalidRequest"); }
        let valid_interval = zelyra_ast::temporal::timestamp_bounds_millis().is_some_and(|(min, max)| input.starts_at >= min && input.ends_at <= max && input.ends_at > input.starts_at);
        if !valid_interval { return response(400, "InvalidRequest"); }
        let digest = format!("{:x}", Sha256::digest(input.token.as_bytes()));
        let now = if is_postgres_url(&database_url) { "clock_timestamp()" } else { "UTC_TIMESTAMP(6)" };
        let error = |message: &str| DatabaseError { message: message.into() };
        let result = with_advisory_decision_transaction(&database_url, &format!("calendar-reschedule:{digest}"), |transaction| {
            let rows = transaction.execute(&Query { sql: format!("SELECT tenant_id, room_id FROM booking_reschedule_tokens WHERE token_hash = :hash AND consumed = false AND revoked = false AND expires_at > {now} LIMIT 2 FOR UPDATE"), params: vec![("hash".into(), QueryValue::String(digest.clone()))] })?;
            let [row] = rows.rows.as_slice() else { return Err(error("invalid-token")); };
            let tenant_id = row.first().and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0).ok_or_else(|| error("invalid-token"))?;
            let room_id = row.get(1).and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0).ok_or_else(|| error("invalid-token"))?;
            let outcome = {
                let mut query = |query: &Query| transaction.execute(query).map_err(|e| e.to_string());
                execute_api_function_captured_with_transactional_query(&program, "reschedule_with_token", vec![Value::Int(tenant_id), Value::String(input.token), Value::Int(room_id), Value::Timestamp(input.starts_at), Value::Timestamp(input.ends_at)], VerifiedApiTransactionContext { database_url: &database_url, grants: grants.as_ref(), policy: policy.as_ref(), tenant_id }, &mut query)
            };
            match outcome.value { Some(Value::Result(Ok(value))) if matches!(*value, Value::Bool(true)) => {}, Some(Value::Result(Err(_))) => return Err(error("reschedule-denied")), _ => return Err(error("handler-failed")) }
            let checked = transaction.execute(&Query { sql: format!("SELECT COUNT(*) FROM booking_reschedule_tokens t JOIN booking_reschedule_token_audit a ON a.tenant_id = t.tenant_id AND a.token_hash = t.token_hash AND a.booking_id = t.booking_id JOIN booking_events e ON e.tenant_id = t.tenant_id AND e.id = t.booking_id WHERE t.tenant_id = :tenant AND t.token_hash = :hash AND t.consumed = true AND t.revoked = false AND t.expires_at > {now} AND a.action = 'consumed' AND e.status = 'Confirmed' AND e.room_id = t.room_id AND e.starts_at = :starts AND e.ends_at = :ends"), params: vec![("tenant".into(), QueryValue::Int(tenant_id)), ("hash".into(), QueryValue::String(digest.clone())), ("starts".into(), QueryValue::Timestamp(input.starts_at)), ("ends".into(), QueryValue::Timestamp(input.ends_at))] })?;
            if checked.rows.first().and_then(|r| r.first()).map(String::as_str) != Some("1") { return Err(error("postcondition-failed")); }
            Ok(())
        });
        match result { Ok(()) => { let mut r = Response::json(200, "{\"rescheduled\":true}"); r.headers.push(("Referrer-Policy".into(), "no-referrer".into())); r.headers.push(("X-Content-Type-Options".into(), "nosniff".into())); no_store(r) }, Err(e) if e.message == "invalid-token" => response(404, "RescheduleUnavailable"), Err(e) if e.message == "reschedule-denied" => response(409, "RescheduleUnavailable"), Err(_) => response(503, "RescheduleUnavailable") }
    }).with_metadata(Some("v1".into()), false, Some(zelyra_ast::ApiRateLimit { requests: 30, window_seconds: 60 })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FeedRequest {
    token: String,
    starts_at: i64,
    ends_at: i64,
}

pub(super) fn feed_route(
    program: &Program,
    database_url: Option<String>,
    grants: Option<&HashSet<String>>,
) -> Result<ApiRoute, String> {
    if !compatible_feed(program) {
        return Err("public feed requires the native feed token and booking contract".into());
    }
    let database_url = database_url.ok_or("public feed requires a configured database")?;
    if grants.is_some_and(|g| {
        !g.contains("Database") && (!g.contains("Database(read)") || !g.contains("Database(write)"))
    }) {
        return Err("public feed requires database read and write capabilities".into());
    }
    let postgres = is_postgres_url(&database_url);
    Ok(ApiRoute::new("POST", FEED_PATH, move |request, _| {
        if request.body.len() > MAX_BODY_BYTES {
            return response(413, "RequestTooLarge");
        }
        if !request.headers.get("content-type").is_some_and(|v| {
            v.split(';')
                .next()
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
        }) {
            return response(415, "UnsupportedMediaType");
        }
        let Ok(input) = serde_json::from_str::<FeedRequest>(&request.body) else {
            return response(400, "InvalidRequest");
        };
        if !valid_feed_input(&input) {
            return response(400, "InvalidRequest");
        }
        feed_response(&database_url, postgres, &input)
    })
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 30,
            window_seconds: 60,
        }),
    ))
}

/// A GET subscription URL is required by calendar clients. The reusable token
/// is a bearer secret, so the response never caches or refers to another URL;
/// callers should treat the subscription URL like a password and revoke it
/// when it is no longer needed.
pub(super) fn feed_subscription_route(
    program: &Program,
    database_url: Option<String>,
    grants: Option<&HashSet<String>>,
) -> Result<ApiRoute, String> {
    if !compatible_feed(program) {
        return Err("public feed requires the native feed token and booking contract".into());
    }
    let database_url = database_url.ok_or("public feed requires a configured database")?;
    if grants.is_some_and(|g| {
        !g.contains("Database") && (!g.contains("Database(read)") || !g.contains("Database(write)"))
    }) {
        return Err("public feed requires database read and write capabilities".into());
    }
    let postgres = is_postgres_url(&database_url);
    Ok(ApiRoute::new("GET", FEED_PATH, move |request, _| {
        if !request.body.is_empty() {
            return response(400, "InvalidRequest");
        }
        let Some(input) = parse_feed_subscription_target(&request.target) else {
            return response(400, "InvalidRequest");
        };
        if !valid_feed_input(&input) {
            return response(400, "InvalidRequest");
        }
        feed_response(&database_url, postgres, &input)
    })
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 30,
            window_seconds: 60,
        }),
    )
    .with_top_level_navigation())
}

fn parse_feed_subscription_target(target: &str) -> Option<FeedRequest> {
    if target.len() > MAX_BODY_BYTES {
        return None;
    }
    let (path, query) = target.split_once('?')?;
    if path != FEED_PATH || query.contains('#') {
        return None;
    }
    let mut token = None;
    let mut starts_at = None;
    let mut ends_at = None;
    let mut seen = HashSet::new();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        let key = key.into_owned();
        if !seen.insert(key.clone()) {
            return None;
        }
        match key.as_str() {
            "token" => token = Some(value.into_owned()),
            "starts_at" => starts_at = value.parse::<i64>().ok(),
            "ends_at" => ends_at = value.parse::<i64>().ok(),
            _ => return None,
        }
    }
    Some(FeedRequest {
        token: token?,
        starts_at: starts_at?,
        ends_at: ends_at?,
    })
}

fn valid_feed_input(input: &FeedRequest) -> bool {
    let valid_interval =
        zelyra_ast::temporal::timestamp_bounds_millis().is_some_and(|(min, max)| {
            input.starts_at >= min
                && input.ends_at <= max
                && input
                    .ends_at
                    .checked_sub(input.starts_at)
                    .is_some_and(|d| d > 0 && d <= 366 * 86_400_000)
        });
    valid_interval
        && input.token.len() == 72
        && input
            .token
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
}

fn feed_response(database_url: &str, postgres: bool, input: &FeedRequest) -> Response {
    let digest = format!("{:x}", Sha256::digest(input.token.as_bytes()));
    let now = if postgres {
        "clock_timestamp()"
    } else {
        "UTC_TIMESTAMP(6)"
    };
    let error = |message: &str| DatabaseError {
        message: message.into(),
    };
    let result = with_advisory_decision_transaction(
        database_url,
        &format!("calendar-feed:{digest}"),
        |transaction| {
            let rows = transaction.execute(&Query { sql: format!("SELECT tenant_id, room_id FROM booking_feed_tokens WHERE token_hash = :hash AND revoked = false AND expires_at > {now} LIMIT 2 FOR UPDATE"), params: vec![("hash".into(), QueryValue::String(digest.clone()))] })?;
            let [row] = rows.rows.as_slice() else {
                return Err(error("invalid-token"));
            };
            let tenant_id = row
                .first()
                .and_then(|v| v.parse::<i64>().ok())
                .filter(|v| *v > 0)
                .ok_or_else(|| error("invalid-token"))?;
            let room_id = row
                .get(1)
                .and_then(|v| v.parse::<i64>().ok())
                .filter(|v| *v > 0)
                .ok_or_else(|| error("invalid-token"))?;
            let times = if postgres {
                "TO_CHAR(starts_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS'), TO_CHAR(ends_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS')"
            } else {
                "DATE_FORMAT(starts_at, '%Y-%m-%d %H:%i:%s'), DATE_FORMAT(ends_at, '%Y-%m-%d %H:%i:%s')"
            };
            let events = transaction.execute(&Query { sql: format!("SELECT id, {times} FROM booking_events WHERE tenant_id = :tenant AND room_id = :room AND status = 'Confirmed' AND starts_at < :ends AND ends_at > :starts ORDER BY starts_at, id LIMIT 1001"), params: vec![("tenant".into(), QueryValue::Int(tenant_id)), ("room".into(), QueryValue::Int(room_id)), ("starts".into(), QueryValue::Timestamp(input.starts_at)), ("ends".into(), QueryValue::Timestamp(input.ends_at))] })?;
            if events.rows.len() > 1000 {
                return Err(error("too-many-events"));
            }
            let mut entries = Vec::with_capacity(events.rows.len());
            for row in events.rows {
                if row.len() != 3 {
                    return Err(error("invalid-event"));
                }
                let id = row[0]
                    .parse::<i64>()
                    .ok()
                    .filter(|v| *v > 0)
                    .ok_or_else(|| error("invalid-event"))?;
                let uid = format!(
                    "{:x}",
                    Sha256::digest(
                        format!("calendar-feed:{digest}:{tenant_id}:{room_id}:{id}").as_bytes()
                    )
                );
                let parse = |s: &str| {
                    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
                        .ok()
                        .map(|d| d.and_utc().timestamp_millis())
                        .ok_or_else(|| error("invalid-event"))
                };
                entries.push(Value::Tuple(vec![
                    Value::String(format!("booking-{uid}@zelyra")),
                    Value::Timestamp(parse(&row[1])?),
                    Value::Timestamp(parse(&row[2])?),
                    Value::String("Busy".into()),
                    Value::String(String::new()),
                ]));
            }
            let feed = zelyra_runtime::execute_pure_builtin(
                "calendar_icalendar_result",
                vec![
                    Value::Array(entries),
                    Value::Timestamp(chrono::Utc::now().timestamp_millis()),
                ],
                zelyra_ast::Span::default(),
            )
            .map_err(|_| error("render-failed"))?;
            let Value::Result(Ok(feed)) = feed else {
                return Err(error("render-failed"));
            };
            let Value::String(feed) = *feed else {
                return Err(error("render-failed"));
            };
            transaction.execute(&Query { sql: "INSERT INTO booking_feed_token_audit (tenant_id, token_hash, room_id, action) VALUES (:tenant, :hash, :room, 'accessed')".into(), params: vec![("tenant".into(), QueryValue::Int(tenant_id)), ("hash".into(), QueryValue::String(digest.clone())), ("room".into(), QueryValue::Int(room_id))] })?;
            let checked = transaction.execute(&Query { sql: format!("SELECT COUNT(*) FROM booking_feed_tokens WHERE tenant_id = :tenant AND room_id = :room AND token_hash = :hash AND revoked = false AND expires_at > {now}"), params: vec![("tenant".into(), QueryValue::Int(tenant_id)), ("room".into(), QueryValue::Int(room_id)), ("hash".into(), QueryValue::String(digest.clone()))] })?;
            if checked
                .rows
                .first()
                .and_then(|r| r.first())
                .map(String::as_str)
                != Some("1")
            {
                return Err(error("invalid-token"));
            }
            Ok(feed)
        },
    );
    match result {
        Ok(feed) => {
            let mut r = Response::html(200, feed);
            r.content_type = "text/calendar; charset=utf-8".into();
            r.headers
                .push(("Referrer-Policy".into(), "no-referrer".into()));
            r.headers
                .push(("X-Content-Type-Options".into(), "nosniff".into()));
            no_store(r)
        }
        Err(e) if e.message == "invalid-token" => response(404, "FeedUnavailable"),
        Err(_) => response(503, "FeedUnavailable"),
    }
}

fn response(status: u16, code: &str) -> Response {
    let mut result = Response::json(
        status,
        serde_json::json!({"error": {"code": code}}).to_string(),
    );
    result
        .headers
        .push(("Referrer-Policy".into(), "no-referrer".into()));
    result
        .headers
        .push(("X-Content-Type-Options".into(), "nosniff".into()));
    no_store(result)
}

/// Explicit opt-in; enabling it for anything other than the checked booking
/// contract fails closed rather than exposing a partially configured route.
pub(super) fn api_route(
    program: &Program,
    database_url: Option<String>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> Result<ApiRoute, String> {
    if !compatible_program(program) {
        return Err(
            "public booking requires the native booking token table and handler contract".into(),
        );
    }
    let database_url = database_url.ok_or("public booking requires a configured database")?;
    if grants.is_some_and(|grants| {
        !grants.contains("Database")
            && (!grants.contains("Database(read)") || !grants.contains("Database(write)"))
    }) {
        return Err("public booking requires database read and write capabilities".into());
    }
    let program = Arc::new(program.clone());
    let grants = grants.cloned();
    let policy = policy.cloned();
    Ok(ApiRoute::new("POST", PATH, move |request, _| {
        if request.body.len() > MAX_BODY_BYTES {
            return response(413, "RequestTooLarge");
        }
        let json = request.headers.get("content-type").is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
        });
        if !json {
            return response(415, "UnsupportedMediaType");
        }
        let Ok(input) = serde_json::from_str::<BookingRequest>(&request.body) else {
            return response(400, "InvalidRequest");
        };
        let valid_token = input.token.len() == 72
            && input
                .token
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
        let valid_interval =
            zelyra_ast::temporal::timestamp_bounds_millis().is_some_and(|(min, max)| {
                input.starts_at >= min && input.ends_at <= max && input.ends_at > input.starts_at
            });
        if !valid_token
            || !valid_interval
            || input.request_key.is_empty()
            || input.request_key.len() > 512
            || input.customer_email.len() > 320
            || input.customer_email.chars().any(char::is_control)
            || zelyra_mail::parse_mailbox_parts(&input.customer_email).is_err()
            || input.units <= 0
        {
            return response(400, "InvalidRequest");
        }
        let digest = format!("{:x}", Sha256::digest(input.token.as_bytes()));
        let request_hash = format!("{:x}", Sha256::digest(input.request_key.as_bytes()));
        let utc_now = if is_postgres_url(&database_url) { "clock_timestamp()" } else { "UTC_TIMESTAMP(6)" };
        let error = |message: &str| DatabaseError { message: message.into() };
        let result = with_advisory_decision_transaction(&database_url, &format!("calendar-public:{digest}"), |transaction| {
            let rows = transaction.execute(&Query {
                sql: format!("SELECT tenant_id FROM booking_tokens WHERE token_hash = :hash AND consumed = false AND revoked = false AND expires_at > {utc_now} LIMIT 2 FOR UPDATE"),
                params: vec![("hash".into(), QueryValue::String(digest.clone()))],
            })?;
            let [row] = rows.rows.as_slice() else { return Err(error("invalid-token")) };
            let tenant_id = row.first().and_then(|value| value.parse::<i64>().ok()).filter(|value| *value > 0).ok_or_else(|| error("invalid-token"))?;
            let outcome = {
                let mut query = |query: &Query| transaction.execute(query).map_err(|error| error.to_string());
                execute_api_function_captured_with_transactional_query(&program, "reserve_with_booking_token",
                    vec![Value::Int(tenant_id), Value::String(input.token), Value::Timestamp(input.starts_at),
                         Value::Timestamp(input.ends_at), Value::String(input.request_key), Value::String(input.customer_email.clone()), Value::Int(input.units)],
                    VerifiedApiTransactionContext { database_url: &database_url, grants: grants.as_ref(), policy: policy.as_ref(), tenant_id }, &mut query)
            };
            let booking_id = match outcome.value {
                Some(Value::Result(Ok(id))) => match *id { Value::Int(id) if id > 0 => id, _ => return Err(error("invalid-handler-result")) },
                Some(Value::Result(Err(_))) => return Err(error("booking-denied")),
                _ => return Err(error("handler-failed")),
            };
            // The token, reservation and audit must all have been written on
            // this connection before commit. A failed postcondition rolls back.
            let checked = transaction.execute(&Query {
                sql: format!("SELECT COUNT(*) FROM booking_tokens t JOIN booking_token_audit a ON a.tenant_id = t.tenant_id AND a.token_hash = t.token_hash JOIN booking_events e ON e.tenant_id = t.tenant_id AND e.id = a.booking_id AND e.room_id = t.room_id WHERE t.tenant_id = :tenant AND t.token_hash = :hash AND t.consumed = true AND t.revoked = false AND t.expires_at > {utc_now} AND a.action = 'consumed' AND a.booking_id = :booking AND e.starts_at = :starts AND e.ends_at = :ends AND e.units = :units AND e.customer_email = :email AND e.request_key_hash = :request_hash AND e.status = 'Confirmed'"),
                params: vec![("tenant".into(), QueryValue::Int(tenant_id)), ("hash".into(), QueryValue::String(digest.clone())), ("booking".into(), QueryValue::Int(booking_id)), ("starts".into(), QueryValue::Timestamp(input.starts_at)), ("ends".into(), QueryValue::Timestamp(input.ends_at)), ("units".into(), QueryValue::Int(input.units)), ("email".into(), QueryValue::String(input.customer_email)), ("request_hash".into(), QueryValue::String(request_hash))],
            })?;
            if checked.rows.first().and_then(|row| row.first()).map(String::as_str) != Some("1") { return Err(error("postcondition-failed")) }
            Ok(booking_id)
        });
        match result {
            Ok(id) => {
                let mut result = Response::json(201, serde_json::json!({"booking_id": id}).to_string());
                result.headers.push(("Referrer-Policy".into(), "no-referrer".into()));
                result.headers.push(("X-Content-Type-Options".into(), "nosniff".into()));
                no_store(result)
            }
            Err(error) if error.message == "invalid-token" => response(404, "BookingUnavailable"),
            Err(error) if error.message == "booking-denied" => response(409, "BookingUnavailable"),
            Err(_) => response(503, "BookingUnavailable"),
        }
    })
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 30,
            window_seconds: 60,
        }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotsRequest {
    token: String,
    local_date: String,
    duration_minutes: i64,
    units: i64,
}

fn parse_local_date(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || bytes
            .iter()
            .enumerate()
            .any(|(index, byte)| !matches!(index, 4 | 7) && !byte.is_ascii_digit())
    {
        return None;
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
    (1970..=2200)
        .contains(&date.year())
        .then(|| date.format("%Y-%m-%d").to_string())
}

/// Return bounded, token-scoped read-only suggestions. The project function
/// derives availability and occupancy only from the verified token tenant and
/// resource; the final booking route rechecks everything under its lock.
pub(super) fn slots_route(
    program: &Program,
    database_url: Option<String>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> Result<ApiRoute, String> {
    if !compatible_program(program) {
        return Err(
            "public slot browsing requires the native booking token and slot-query contract".into(),
        );
    }
    let database_url = database_url.ok_or("public slot browsing requires a configured database")?;
    if grants.is_some_and(|grants| {
        !grants.contains("Database")
            && (!grants.contains("Database(read)") || !grants.contains("Database(write)"))
    }) {
        return Err("public slot browsing requires database read and write capabilities".into());
    }
    let program = Arc::new(program.clone());
    let grants = grants.cloned();
    let policy = policy.cloned();
    Ok(ApiRoute::new("POST", SLOTS_PATH, move |request, _| {
        if request.target != SLOTS_PATH {
            return response(404, "SlotsUnavailable");
        }
        if request.body.len() > MAX_BODY_BYTES {
            return response(413, "RequestTooLarge");
        }
        let json = request.headers.get("content-type").is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
        });
        if !json {
            return response(415, "UnsupportedMediaType");
        }
        let Ok(input) = serde_json::from_str::<SlotsRequest>(&request.body) else {
            return response(400, "InvalidRequest");
        };
        let Some(local_date) = parse_local_date(&input.local_date) else {
            return response(400, "InvalidRequest");
        };
        let valid_token = input.token.len() == 72
            && input
                .token
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
        if !valid_token || !(1..=720).contains(&input.duration_minutes) || input.units <= 0 {
            return response(400, "InvalidRequest");
        }

        let digest = format!("{:x}", Sha256::digest(input.token.as_bytes()));
        let utc_now = if is_postgres_url(&database_url) {
            "clock_timestamp()"
        } else {
            "UTC_TIMESTAMP(6)"
        };
        let db_error = |message: &str| DatabaseError {
            message: message.into(),
        };
        let result = with_advisory_decision_transaction(
            &database_url,
            &format!("calendar-public-slots:{digest}"),
            |transaction| {
                let resources = transaction.execute(&Query {
                    sql: format!("SELECT t.tenant_id, t.room_id, r.capacity, r.time_zone FROM booking_tokens t JOIN booking_rooms r ON r.tenant_id = t.tenant_id AND r.id = t.room_id WHERE t.token_hash = :hash AND t.consumed = false AND t.revoked = false AND t.expires_at > {utc_now} AND r.enabled = true LIMIT 2"),
                    params: vec![("hash".into(), QueryValue::String(digest.clone()))],
                })?;
                let [row] = resources.rows.as_slice() else {
                    return Err(db_error("invalid-token"));
                };
                if row.len() != 4 {
                    return Err(db_error("invalid-token"));
                }
                let tenant_id = row[0]
                    .parse::<i64>()
                    .ok()
                    .filter(|value| *value > 0)
                    .ok_or_else(|| db_error("invalid-token"))?;
                let room_id = row[1]
                    .parse::<i64>()
                    .ok()
                    .filter(|value| *value > 0)
                    .ok_or_else(|| db_error("invalid-token"))?;
                let _capacity = row[2]
                    .parse::<i64>()
                    .ok()
                    .filter(|value| *value > 0)
                    .ok_or_else(|| db_error("slot-query-failed"))?;
                let time_zone = row[3].clone();
                let outcome = {
                    let mut query = |query: &Query| {
                        transaction
                            .execute(query)
                            .map_err(|error| error.to_string())
                    };
                    execute_api_function_captured_with_transactional_query(
                        &program,
                        "public_booking_slots",
                        vec![
                            Value::Int(tenant_id),
                            Value::Int(room_id),
                            Value::Date(local_date.clone()),
                            Value::Int(input.duration_minutes),
                            Value::Int(input.units),
                        ],
                        VerifiedApiTransactionContext {
                            database_url: &database_url,
                            grants: grants.as_ref(),
                            policy: policy.as_ref(),
                            tenant_id,
                        },
                        &mut query,
                    )
                };
                let slots = match outcome.value {
                    Some(Value::Result(Ok(value))) => match *value {
                        Value::Array(values) => values,
                        _ => return Err(db_error("slot-query-failed")),
                    },
                    Some(Value::Result(Err(_))) => return Err(db_error("slot-query-failed")),
                    _ => return Err(db_error("slot-query-failed")),
                };
                if slots.len() > 256 {
                    return Err(db_error("slot-query-failed"));
                }
                let mut output = Vec::with_capacity(slots.len());
                for slot in slots {
                    let Value::Tuple(bounds) = slot else {
                        return Err(db_error("slot-query-failed"));
                    };
                    let [Value::Timestamp(starts_at), Value::Timestamp(ends_at)] = bounds.as_slice() else {
                        return Err(db_error("slot-query-failed"));
                    };
                    if ends_at <= starts_at {
                        return Err(db_error("slot-query-failed"));
                    }
                    output.push(serde_json::json!({"starts_at":starts_at,"ends_at":ends_at}));
                }
                let more_available = output.len() == 256;
                Ok(serde_json::json!({
                    "time_zone": time_zone,
                    "slots": output,
                    "more_available": more_available,
                }).to_string())
            },
        );
        match result {
            Ok(body) => {
                let mut result = Response::json(200, body);
                result.headers.push(("Referrer-Policy".into(), "no-referrer".into()));
                result.headers.push(("X-Content-Type-Options".into(), "nosniff".into()));
                no_store(result)
            }
            Err(error) if error.message == "invalid-token" => response(404, "SlotsUnavailable"),
            Err(_) => response(503, "SlotsUnavailable"),
        }
    })
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 30,
            window_seconds: 60,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn rows_for_booking(url: &str, tenant: i64) -> i64 {
        zelyra_database::execute_query(url, "SELECT id FROM booking_events WHERE tenant_id = :tenant AND status = 'Confirmed' ORDER BY id LIMIT 1", vec![("tenant".into(), QueryValue::Int(tenant))]).unwrap().rows[0][0].parse().unwrap()
    }

    #[test]
    fn public_route_requires_globally_unique_hash_and_checked_handler() {
        let source = include_str!("../../examples/native_calendar_booking.zyl");
        let parse = |text: &str| zelyra_parser::parse(&zelyra_lexer::lex(text).unwrap()).unwrap();
        assert!(compatible_program(&parse(source)));
        assert!(compatible_cancellation(&parse(source)));
        assert!(compatible_rescheduling(&parse(source)));
        assert!(compatible_feed(&parse(source)));
        assert!(!compatible_feed(&parse(&source.replace(
            "table booking_feed_tokens scoped by tenant_id: TenantId",
            "table booking_feed_tokens"
        ))));
        assert!(!compatible_rescheduling(&parse(&source.replace(
            "fn reschedule_with_token(",
            "fn renamed_reschedule_handler("
        ))));
        assert!(!compatible_rescheduling(&parse(&source.replace(
            "table booking_reschedule_tokens scoped by tenant_id: TenantId",
            "table booking_reschedule_tokens"
        ))));
        assert!(!compatible_cancellation(&parse(&source.replace(
            "fn cancel_with_token(",
            "fn renamed_cancel_handler("
        ))));
        assert!(!compatible_cancellation(&parse(&source.replace(
            "table booking_cancel_tokens scoped by tenant_id: TenantId",
            "table booking_cancel_tokens"
        ))));
        assert!(!compatible_program(&parse(&source.replace(
            "token_hash: String(64) required unique",
            "token_hash: String(64) required"
        ))));
        assert!(!compatible_program(&parse(&source.replace(
            "fn reserve_with_booking_token(",
            "fn renamed_booking_handler("
        ))));
        assert!(!compatible_program(&parse(&source.replace(
            "fn public_booking_slots(",
            "fn renamed_public_booking_slots("
        ))));
        assert!(!compatible_program(&parse(&source.replace(
            "table booking_token_audit scoped by tenant_id: TenantId",
            "table booking_token_audit"
        ))));
        assert!(!compatible_program(&parse(
            &source.replace("type TenantId = Id", "type TenantId = String")
        )));
        assert!(!compatible_program(&parse(&source.replace(
            "request_key_hash: String(64) required unique within tenant",
            "request_key_hash: Int required"
        ))));
        assert!(parse_feed_subscription_target(&format!(
            "{FEED_PATH}?token={}&starts_at=1704067200000&ends_at=1704081600000",
            "a".repeat(72)
        ))
        .is_some());
        assert!(parse_feed_subscription_target(&format!(
            "{FEED_PATH}?token={}&starts_at=1704067200000&starts_at=1704067200000&ends_at=1704081600000",
            "a".repeat(72)
        ))
        .is_none());
        assert!(parse_feed_subscription_target(&format!(
            "{FEED_PATH}?token={}&starts_at=1704067200000&ends_at=1704081600000&tenant_id=9",
            "a".repeat(72)
        ))
        .is_none());
    }

    #[test]
    fn public_slot_dates_are_strict_and_bounded() {
        assert_eq!(
            parse_local_date("2026-12-05").as_deref(),
            Some("2026-12-05")
        );
        assert!(parse_local_date("2024-02-31").is_none());
        assert!(parse_local_date("2026-2-05").is_none());
        assert!(parse_local_date("2201-01-01").is_none());
    }

    #[test]
    fn public_calendar_ui_keeps_secrets_out_of_the_response_and_shows_only_enabled_actions() {
        let app = zelyra_web::WebApp::new(Vec::new(), Vec::new()).with_apis(vec![
            public_ui_route(true, false, true),
            public_ui_script_route(),
        ]);
        let request = |target: &str, headers: HashMap<String, String>| zelyra_web::Request {
            method: "GET".into(),
            target: target.into(),
            path: target.split('?').next().unwrap_or(target).into(),
            headers,
            body: String::new(),
            remote_addr: None,
        };
        let page = app.dispatch(&request(
            PUBLIC_UI_PATH,
            HashMap::from([
                ("host".into(), "localhost".into()),
                ("sec-fetch-site".into(), "none".into()),
                ("sec-fetch-mode".into(), "navigate".into()),
                ("sec-fetch-dest".into(), "document".into()),
            ]),
        ));
        assert_eq!(page.status, 200);
        assert!(page.body.contains("data-calendar-action=\"booking\""));
        assert!(!page.body.contains("data-calendar-action=\"cancellation\""));
        assert!(page.body.contains("data-calendar-action=\"rescheduling\""));
        assert!(page
            .body
            .contains(&format!("src=\"{PUBLIC_UI_SCRIPT_PATH}\"")));
        assert!(!page.body.contains("token"));
        assert!(page.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("content-security-policy")
                && value.contains("script-src 'self'")
                && value.contains("form-action 'none'")
        }));
        assert!(page.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("referrer-policy") && value == "no-referrer"
        }));
        assert!(page.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("cache-control") && value.contains("no-store")
        }));

        let script = app.dispatch(&request(
            PUBLIC_UI_SCRIPT_PATH,
            HashMap::from([
                ("host".into(), "localhost".into()),
                ("origin".into(), "http://localhost".into()),
                ("sec-fetch-site".into(), "same-origin".into()),
                ("sec-fetch-mode".into(), "no-cors".into()),
                ("sec-fetch-dest".into(), "script".into()),
                (
                    "referer".into(),
                    format!("http://localhost{PUBLIC_UI_PATH}"),
                ),
            ]),
        ));
        assert_eq!(script.status, 200);
        assert!(script.body.contains("history.replaceState"));
        assert!(script.body.contains("credentials: \"omit\""));
        assert!(script.body.contains("/__zelyra/calendar/slots"));
        assert!(script.body.contains("textContent = message"));
        let query = app.dispatch(&request(
            &format!("{PUBLIC_UI_PATH}?token={}", "a".repeat(72)),
            HashMap::from([
                ("host".into(), "localhost".into()),
                ("sec-fetch-site".into(), "none".into()),
                ("sec-fetch-mode".into(), "navigate".into()),
                ("sec-fetch-dest".into(), "document".into()),
            ]),
        ));
        assert_eq!(query.status, 404);
    }

    #[test]
    fn public_booking_is_opt_in_and_rejects_invalid_configuration() {
        let directory = std::env::temp_dir().join(format!(
            "zelyra-public-booking-config-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("main.zyl");
        std::fs::write(&source, "fn main() {}\n").unwrap();
        let config = directory.join("zelyra.toml");
        std::fs::write(&config, "[project]\nname = 'test'\n").unwrap();
        assert!(!project_enabled(source.to_str().unwrap()).unwrap());
        std::fs::write(&config, "[calendar]\npublic_booking = true\n").unwrap();
        assert!(project_enabled(source.to_str().unwrap()).unwrap());
        std::fs::write(&config, "[calendar]\npublic_booking = false\n").unwrap();
        assert!(!project_enabled(source.to_str().unwrap()).unwrap());
        std::fs::write(&config, "[calendar]\npublic_feed = true\n").unwrap();
        assert!(feed_enabled(source.to_str().unwrap()).unwrap());
        assert!(!project_enabled(source.to_str().unwrap()).unwrap());
        std::fs::write(&config, "[calendar]\npublic_feed = 'true'\n").unwrap();
        assert!(feed_enabled(source.to_str().unwrap()).is_err());
        std::fs::write(&config, "[calendar]\npublic_rescheduling = true\n").unwrap();
        assert!(rescheduling_enabled(source.to_str().unwrap()).unwrap());
        assert!(!project_enabled(source.to_str().unwrap()).unwrap());
        std::fs::write(&config, "[calendar]\npublic_rescheduling = 'true'\n").unwrap();
        assert!(rescheduling_enabled(source.to_str().unwrap()).is_err());
        std::fs::write(&config, "[calendar]\npublic_cancellation = true\n").unwrap();
        assert!(cancellation_enabled(source.to_str().unwrap()).unwrap());
        assert!(!project_enabled(source.to_str().unwrap()).unwrap());
        std::fs::write(&config, "[calendar]\npublic_cancellation = 'true'\n").unwrap();
        assert!(cancellation_enabled(source.to_str().unwrap()).is_err());
        std::fs::write(&config, "[calendar]\npublic_booking = 'true'\n").unwrap();
        assert!(project_enabled(source.to_str().unwrap()).is_err());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    #[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_calendar197_test"]
    fn public_booking_resolves_tenant_and_commits_token_booking_and_audit_atomically() {
        use std::{
            collections::HashMap,
            sync::{Arc, Barrier},
            thread,
        };
        let url =
            std::env::var("ZELYRA_TEST_DATABASE_URL").expect("set disposable test database URL");
        assert_eq!(
            url::Url::parse(&url).unwrap().path(),
            "/zelyra_calendar197_test"
        );
        let postgres = is_postgres_url(&url);
        let source = include_str!("../../examples/native_calendar_booking.zyl");
        let source = if postgres {
            source.replace("engine: mariadb", "engine: postgres")
        } else {
            source.to_owned()
        };
        let program = zelyra_parser::parse(&zelyra_lexer::lex(&source).unwrap()).unwrap();
        zelyra_runtime::check(&program).unwrap();
        let apply = |sql: &str| {
            if postgres {
                zelyra_database::apply_postgres(&url, sql).unwrap()
            } else {
                zelyra_database::apply_mariadb(&url, sql).unwrap()
            }
        };
        let cleanup = "DROP TABLE IF EXISTS booking_schedule_audit; DROP TABLE IF EXISTS booking_date_exception_windows; DROP TABLE IF EXISTS booking_date_exceptions; DROP TABLE IF EXISTS booking_weekly_rules; DROP TABLE IF EXISTS booking_token_admin_audit; DROP TABLE IF EXISTS booking_feed_token_admin_audit; DROP TABLE IF EXISTS booking_cancel_token_admin_audit; DROP TABLE IF EXISTS booking_reschedule_token_admin_audit; DROP TABLE IF EXISTS booking_token_audit; DROP TABLE IF EXISTS booking_tokens; DROP TABLE IF EXISTS booking_cancel_token_audit; DROP TABLE IF EXISTS booking_cancel_tokens; DROP TABLE IF EXISTS booking_reschedule_token_audit; DROP TABLE IF EXISTS booking_reschedule_tokens; DROP TABLE IF EXISTS booking_feed_token_audit; DROP TABLE IF EXISTS booking_feed_tokens; DROP TABLE IF EXISTS booking_events; DROP TABLE IF EXISTS booking_windows; DROP TABLE IF EXISTS booking_rooms;";
        apply(cleanup);
        zelyra_database::outbox::ensure_outbox(&url).unwrap();
        apply(
            &zelyra_database::build_schema(&program)
                .unwrap()
                .create_sql(),
        );
        apply("INSERT INTO booking_rooms (id, tenant_id, capacity, enabled) VALUES (11, 7, 2, true), (99, 9, 2, true);
               INSERT INTO booking_windows (tenant_id, room_id, starts_at, ends_at, enabled) VALUES
               (7, 11, '2024-01-01 00:00:00', '2024-01-01 04:00:00', true),
               (9, 99, '2024-01-01 00:00:00', '2024-01-01 04:00:00', true);");
        let issue = |tenant: i64, room: i64| {
            match zelyra_runtime::execute_api_function_with_capabilities_and_policies(
                &program,
                "issue_booking_token",
                vec![Value::Int(tenant), Value::Int(room)],
                Some(&url),
                None,
                None,
                Some(tenant),
            )
            .unwrap()
            {
                Value::Result(Ok(value)) => match *value {
                    Value::String(token) => token,
                    _ => panic!("invalid token result"),
                },
                _ => panic!("token issuance failed"),
            }
        };
        let app = Arc::new(
            zelyra_web::WebApp::with_database_url(Vec::new(), Vec::new(), Some(url.clone()))
                .with_apis(vec![
                    api_route(&program, Some(url.clone()), None, None).unwrap()
                ])
                .with_database_capability(true),
        );
        let make_request = |token: &str, start: i64, key: &str| {
            zelyra_web::Request {
            method: "POST".into(), target: PATH.into(), path: PATH.into(),
            headers: HashMap::from([("host".into(), "localhost".into()), ("content-type".into(), "application/json".into())]),
            body: serde_json::json!({"token":token,"starts_at":start,"ends_at":start+3_600_000,"request_key":key,"customer_email":"calendar@example.test","units":1}).to_string(),
            remote_addr: None,
        }
        };
        let token = issue(7, 11);
        let invalid = app.dispatch(&make_request(
            &token,
            1_704_067_200_000 + 5 * 3_600_000,
            "outside",
        ));
        assert_eq!(invalid.status, 409);
        let mut forged = make_request(&token, 1_704_067_200_000, "forged");
        let mut body: serde_json::Value = serde_json::from_str(&forged.body).unwrap();
        body["tenant_id"] = 9.into();
        forged.body = body.to_string();
        assert_eq!(app.dispatch(&forged).status, 400);
        let accepted = app.dispatch(&make_request(&token, 1_704_067_200_000, "first"));
        assert_eq!(accepted.status, 201, "{}", accepted.body);
        assert!(accepted
            .headers
            .iter()
            .any(|(key, value)| key.eq_ignore_ascii_case("cache-control")
                && value.contains("no-store")));
        assert!(!accepted.body.contains(&token) && !accepted.body.contains("calendar@example"));
        assert_eq!(
            app.dispatch(&make_request(&token, 1_704_067_200_000, "first"))
                .status,
            404
        );
        let rows = zelyra_database::execute_query(
            &url,
            "SELECT tenant_id FROM booking_events WHERE request_key_hash = :hash",
            vec![(
                "hash".into(),
                QueryValue::String(format!("{:x}", Sha256::digest(b"first"))),
            )],
        )
        .unwrap();
        assert_eq!(rows.rows[0][0], "7");
        let other = issue(9, 99);
        assert_eq!(
            app.dispatch(&make_request(&other, 1_704_067_200_000, "tenant-nine"))
                .status,
            201
        );
        let rows = zelyra_database::execute_query(
            &url,
            "SELECT tenant_id FROM booking_events WHERE request_key_hash = :hash",
            vec![(
                "hash".into(),
                QueryValue::String(format!("{:x}", Sha256::digest(b"tenant-nine"))),
            )],
        )
        .unwrap();
        assert_eq!(rows.rows[0][0], "9");
        let race = issue(7, 11);
        let request = make_request(&race, 1_704_070_800_000, "race");
        let gate = Arc::new(Barrier::new(3));
        let statuses = thread::scope(|scope| {
            let first_app = Arc::clone(&app);
            let first_gate = Arc::clone(&gate);
            let first_request = request.clone();
            let first = scope.spawn(move || {
                first_gate.wait();
                first_app.dispatch(&first_request).status
            });
            let second_app = Arc::clone(&app);
            let second_gate = Arc::clone(&gate);
            let second_request = request.clone();
            let second = scope.spawn(move || {
                second_gate.wait();
                second_app.dispatch(&second_request).status
            });
            gate.wait();
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert_eq!(
            statuses.iter().filter(|status| **status == 201).count(),
            1,
            "{statuses:?}"
        );
        assert_eq!(
            statuses.iter().filter(|status| **status == 404).count(),
            1,
            "{statuses:?}"
        );
        let audit = zelyra_database::execute_query(
            &url,
            "SELECT COUNT(*) FROM booking_token_audit WHERE action = 'consumed'",
            vec![],
        )
        .unwrap();
        assert_eq!(audit.rows[0][0], "3");
        let revoked = issue(7, 11);
        assert!(
            matches!(zelyra_runtime::execute_api_function_with_capabilities_and_policies(
            &program, "revoke_booking_token", vec![Value::Int(7), Value::String(revoked.clone())],
            Some(&url), None, None, Some(7)).unwrap(), Value::Result(Ok(value)) if matches!(*value, Value::Bool(true)))
        );
        assert_eq!(
            app.dispatch(&make_request(&revoked, 1_704_067_200_000, "revoked"))
                .status,
            404
        );
        let expired = issue(7, 11);
        zelyra_database::execute_query(
            &url,
            "UPDATE booking_tokens SET expires_at = :expired WHERE token_hash = :hash",
            vec![
                ("expired".into(), QueryValue::Timestamp(1_577_836_800_000)),
                (
                    "hash".into(),
                    QueryValue::String(format!("{:x}", Sha256::digest(expired.as_bytes()))),
                ),
            ],
        )
        .unwrap();
        assert_eq!(
            app.dispatch(&make_request(&expired, 1_704_067_200_000, "expired"))
                .status,
            404
        );

        let dummy_source = r#"fn reserve_with_booking_token(tenant_id: TenantId, token: String, starts_at: Timestamp, ends_at: Timestamp, request_key: String, customer_email: String, requested_units: Int) -> Result<Id, String> uses Database(write: [booking_rooms]) { sql { UPDATE booking_rooms SET capacity = 999 WHERE tenant_id = :tenant_id AND id = 11 } return Ok(json_decode<Id>("1")) }"#;
        let dummy = zelyra_parser::parse(&zelyra_lexer::lex(dummy_source).unwrap()).unwrap();
        let mut unsafe_program = program.clone();
        let handler = unsafe_program
            .functions
            .iter_mut()
            .find(|f| f.name == "reserve_with_booking_token")
            .unwrap();
        handler.body = dummy.functions[0].body.clone();
        handler.capabilities = dummy.functions[0].capabilities.clone();
        let unsafe_app =
            zelyra_web::WebApp::with_database_url(Vec::new(), Vec::new(), Some(url.clone()))
                .with_apis(vec![api_route(
                    &unsafe_program,
                    Some(url.clone()),
                    None,
                    None,
                )
                .unwrap()])
                .with_database_capability(true);
        let unconsumed = issue(7, 11);
        assert_eq!(
            unsafe_app
                .dispatch(&make_request(
                    &unconsumed,
                    1_704_067_200_000,
                    "unsafe-handler"
                ))
                .status,
            503
        );
        let state = zelyra_database::execute_query(
            &url,
            "SELECT consumed FROM booking_tokens WHERE token_hash = :hash",
            vec![(
                "hash".into(),
                QueryValue::String(format!("{:x}", Sha256::digest(unconsumed.as_bytes()))),
            )],
        )
        .unwrap();
        assert!(matches!(state.rows[0][0].as_str(), "0" | "false" | "f"));
        let room = zelyra_database::execute_query(
            &url,
            "SELECT capacity FROM booking_rooms WHERE tenant_id = 7 AND id = 11",
            vec![],
        )
        .unwrap();
        assert_eq!(
            room.rows[0][0], "2",
            "an unsuccessful handler must not persist a write"
        );

        // Keep the table present for storage preflight but reject the audit
        // insert after the reservation has been attempted.
        apply("DELETE FROM booking_token_audit WHERE action = 'consumed'; ALTER TABLE booking_token_audit ADD CONSTRAINT reject_consumption CHECK (action <> 'consumed');");
        let fail_audit = issue(7, 11);
        assert_eq!(
            app.dispatch(&make_request(
                &fail_audit,
                1_704_067_200_000 + 2 * 3_600_000,
                "audit-failure"
            ))
            .status,
            503
        );
        let rows = zelyra_database::execute_query(
            &url,
            "SELECT COUNT(*) FROM booking_events WHERE request_key_hash = :hash",
            vec![(
                "hash".into(),
                QueryValue::String(format!("{:x}", Sha256::digest(b"audit-failure"))),
            )],
        )
        .unwrap();
        assert_eq!(rows.rows[0][0], "0");
        let state = zelyra_database::execute_query(
            &url,
            "SELECT consumed FROM booking_tokens WHERE token_hash = :hash",
            vec![(
                "hash".into(),
                QueryValue::String(format!("{:x}", Sha256::digest(fail_audit.as_bytes()))),
            )],
        )
        .unwrap();
        assert!(matches!(state.rows[0][0].as_str(), "0" | "false" | "f"));
        apply("INSERT INTO booking_rooms (id, tenant_id, capacity, enabled) VALUES (12, 7, 1, true); INSERT INTO booking_windows (tenant_id, room_id, starts_at, ends_at, enabled) VALUES (7, 12, '2024-01-01 00:00:00', '2024-01-01 04:00:00', true);");
        let booking = zelyra_runtime::execute_api_function_with_capabilities_and_policies(
            &program,
            "reserve_booking",
            vec![
                Value::Int(7),
                Value::Int(12),
                Value::Timestamp(1_704_067_200_000),
                Value::Timestamp(1_704_070_800_000),
                Value::String("reschedule-route".into()),
                Value::String("reschedule@example.test".into()),
                Value::Int(1),
            ],
            Some(&url),
            None,
            None,
            Some(7),
        )
        .unwrap();
        let booking = match booking {
            Value::Result(Ok(id)) => match *id {
                Value::Int(id) => id,
                _ => panic!("invalid booking"),
            },
            other => panic!("reservation failed {other:?}"),
        };
        let issue_reschedule =
            || match zelyra_runtime::execute_api_function_with_capabilities_and_policies(
                &program,
                "issue_reschedule_token",
                vec![Value::Int(7), Value::Int(booking)],
                Some(&url),
                None,
                None,
                Some(7),
            )
            .unwrap()
            {
                Value::Result(Ok(value)) => match *value {
                    Value::String(token) => token,
                    _ => panic!("invalid token"),
                },
                other => panic!("issuance failed {other:?}"),
            };
        let reschedule_app = Arc::new(
            zelyra_web::WebApp::with_database_url(Vec::new(), Vec::new(), Some(url.clone()))
                .with_apis(vec![rescheduling_route(
                    &program,
                    Some(url.clone()),
                    None,
                    None,
                )
                .unwrap()])
                .with_database_capability(true),
        );
        let make_reschedule = |token: &str| {
            zelyra_web::Request { method: "POST".into(), target: RESCHEDULE_PATH.into(), path: RESCHEDULE_PATH.into(), headers: HashMap::from([("host".into(), "localhost".into()), ("content-type".into(), "application/json".into())]), body: serde_json::json!({"token":token,"starts_at":1_704_070_800_000_i64,"ends_at":1_704_074_400_000_i64}).to_string(), remote_addr: None }
        };
        let reschedule_token = issue_reschedule();
        let mut forged = make_reschedule(&reschedule_token);
        forged.body = serde_json::json!({"token":reschedule_token,"starts_at":1_704_070_800_000_i64,"ends_at":1_704_074_400_000_i64,"room_id":99}).to_string();
        assert_eq!(reschedule_app.dispatch(&forged).status, 400);
        let barrier = Arc::new(Barrier::new(3));
        let statuses = thread::scope(|scope| {
            let handles = (0..2)
                .map(|_| {
                    let app = reschedule_app.clone();
                    let barrier = barrier.clone();
                    let request = make_reschedule(&reschedule_token);
                    scope.spawn(move || {
                        barrier.wait();
                        app.dispatch(&request).status
                    })
                })
                .collect::<Vec<_>>();
            barrier.wait();
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(
            statuses.iter().filter(|s| **s == 200).count(),
            1,
            "{statuses:?}"
        );
        assert_eq!(
            reschedule_app
                .dispatch(&make_reschedule(&reschedule_token))
                .status,
            404
        );
        let failed_token = issue_reschedule();
        apply("DELETE FROM booking_reschedule_token_audit WHERE action = 'consumed'; ALTER TABLE booking_reschedule_token_audit ADD CONSTRAINT reject_reschedule_consumption CHECK (action <> 'consumed');");
        let mut request = make_reschedule(&failed_token);
        request.body = serde_json::json!({"token":failed_token,"starts_at":1_704_074_400_000_i64,"ends_at":1_704_078_000_000_i64}).to_string();
        assert_eq!(reschedule_app.dispatch(&request).status, 503);
        let reschedule_state = zelyra_database::execute_query(&url, "SELECT t.consumed, e.starts_at FROM booking_reschedule_tokens t JOIN booking_events e ON e.id = t.booking_id AND e.tenant_id = t.tenant_id WHERE t.token_hash = :hash", vec![("hash".into(), QueryValue::String(format!("{:x}", Sha256::digest(failed_token.as_bytes()))))]).unwrap();
        assert!(matches!(
            reschedule_state.rows[0][0].as_str(),
            "0" | "false" | "f"
        ));
        assert!(reschedule_state.rows[0][1].contains("01:00:00"));

        let feed_app =
            zelyra_web::WebApp::with_database_url(Vec::new(), Vec::new(), Some(url.clone()))
                .with_apis(vec![
                    feed_route(&program, Some(url.clone()), None).unwrap(),
                    feed_subscription_route(&program, Some(url.clone()), None).unwrap(),
                ])
                .with_database_capability(true);
        let issue_feed = |tenant: i64, room: i64| {
            match zelyra_runtime::execute_api_function_with_capabilities_and_policies(
                &program,
                "issue_feed_token",
                vec![Value::Int(tenant), Value::Int(room)],
                Some(&url),
                None,
                None,
                Some(tenant),
            )
            .unwrap()
            {
                Value::Result(Ok(value)) => match *value {
                    Value::String(token) => token,
                    _ => panic!("invalid token"),
                },
                other => panic!("issuance failed {other:?}"),
            }
        };
        let make_feed = |token: &str| {
            zelyra_web::Request { method: "POST".into(), target: FEED_PATH.into(), path: FEED_PATH.into(), headers: HashMap::from([("host".into(), "localhost".into()), ("content-type".into(), "application/json".into())]), body: serde_json::json!({"token":token,"starts_at":1_704_067_200_000_i64,"ends_at":1_704_081_600_000_i64}).to_string(), remote_addr: None }
        };
        let make_feed_subscription = |token: &str| {
            let target =
                format!("{FEED_PATH}?token={token}&starts_at=1704067200000&ends_at=1704081600000");
            zelyra_web::Request {
                method: "GET".into(),
                path: FEED_PATH.into(),
                target,
                headers: HashMap::from([
                    ("host".into(), "localhost".into()),
                    ("sec-fetch-site".into(), "none".into()),
                    ("sec-fetch-mode".into(), "navigate".into()),
                    ("sec-fetch-dest".into(), "document".into()),
                ]),
                body: String::new(),
                remote_addr: None,
            }
        };
        let feed_token = issue_feed(7, 11);
        let feed = feed_app.dispatch(&make_feed(&feed_token));
        assert_eq!(feed.status, 200, "{}", feed.body);
        assert!(feed.content_type.starts_with("text/calendar"));
        assert!(feed.body.contains("BEGIN:VCALENDAR") && feed.body.contains("BEGIN:VEVENT"));
        assert!(!feed.body.contains("calendar@example.test") && !feed.body.contains(&feed_token));
        let foreign_id = rows_for_booking(&url, 9);
        assert!(!feed.body.contains(&format!("booking-{foreign_id}@zelyra")));
        assert!(
            !feed.body.contains(&format!("booking-{booking}@zelyra")),
            "same-tenant events for other resources must remain private"
        );
        assert!(
            !feed.body.contains(&format!("UID:booking-{booking}@zelyra")),
            "public feed UIDs must not disclose sequential booking IDs"
        );
        let subscription = feed_app.dispatch(&make_feed_subscription(&feed_token));
        assert_eq!(subscription.status, 200, "{}", subscription.body);
        assert!(subscription.content_type.starts_with("text/calendar"));
        assert!(
            subscription.body.contains("BEGIN:VCALENDAR")
                && subscription.body.contains("BEGIN:VEVENT")
        );
        assert!(
            !subscription.body.contains("calendar@example.test")
                && !subscription.body.contains(&feed_token)
        );
        assert!(subscription
            .headers
            .iter()
            .any(|(name, value)| name.eq_ignore_ascii_case("referrer-policy")
                && value == "no-referrer"));
        assert!(subscription
            .headers
            .iter()
            .any(|(name, value)| name.eq_ignore_ascii_case("cache-control")
                && value.to_ascii_lowercase().contains("no-store")));
        let mut duplicate_parameter = make_feed_subscription(&feed_token);
        duplicate_parameter
            .target
            .push_str("&starts_at=1704067200000");
        assert_eq!(feed_app.dispatch(&duplicate_parameter).status, 400);
        assert_eq!(
            feed_app.dispatch(&make_feed(&feed_token)).status,
            200,
            "feed tokens are reusable"
        );
        let mut forged = make_feed(&feed_token);
        forged.body = serde_json::json!({"token":feed_token,"starts_at":1_704_067_200_000_i64,"ends_at":1_704_081_600_000_i64,"tenant_id":9}).to_string();
        assert_eq!(feed_app.dispatch(&forged).status, 400);
        let mut too_wide = make_feed(&feed_token);
        too_wide.body = serde_json::json!({"token":feed_token,"starts_at":1_704_067_200_000_i64,"ends_at":1_704_067_200_000_i64 + 367_i64 * 86_400_000}).to_string();
        assert_eq!(feed_app.dispatch(&too_wide).status, 400);
        let rows = (0..1001).map(|id| {
            let key = format!("{:x}", Sha256::digest(format!("feed-limit-{id}").as_bytes()));
            format!("(7,11,'2024-01-01 03:00:00','2024-01-01 03:30:00',1,'private@example.test','calendar@example.test','Confirmed','{key}','feed-limit')")
        }).collect::<Vec<_>>().join(",");
        apply(&format!("INSERT INTO booking_events (tenant_id, room_id, starts_at, ends_at, units, customer_email, organizer_email, status, request_key_hash, request_hash) VALUES {rows}"));
        assert_eq!(feed_app.dispatch(&make_feed(&feed_token)).status, 503);
        apply("DELETE FROM booking_events WHERE tenant_id = 7 AND request_hash = 'feed-limit'");
        let denied = zelyra_runtime::execute_api_function_with_capabilities_and_policies(
            &program,
            "revoke_feed_token",
            vec![Value::Int(7), Value::String(feed_token.clone())],
            Some(&url),
            None,
            None,
            Some(7),
        )
        .unwrap();
        assert!(matches!(denied, Value::Result(Ok(value)) if matches!(*value, Value::Bool(true))));
        assert_eq!(feed_app.dispatch(&make_feed(&feed_token)).status, 404);
        assert_eq!(
            feed_app
                .dispatch(&make_feed_subscription(&feed_token))
                .status,
            404
        );
        let expired = issue_feed(9, 99);
        let hash = format!("{:x}", Sha256::digest(expired.as_bytes()));
        zelyra_database::execute_query(&url, "UPDATE booking_feed_tokens SET expires_at = '2000-01-01 00:00:00' WHERE token_hash = :hash", vec![("hash".into(), QueryValue::String(hash))]).unwrap();
        assert_eq!(feed_app.dispatch(&make_feed(&expired)).status, 404);
        let failed_feed = issue_feed(7, 11);
        apply("DELETE FROM booking_feed_token_audit WHERE action = 'accessed'; ALTER TABLE booking_feed_token_audit ADD CONSTRAINT reject_feed_access CHECK (action <> 'accessed');");
        assert_eq!(feed_app.dispatch(&make_feed(&failed_feed)).status, 503);

        let cancel_app = Arc::new(
            zelyra_web::WebApp::with_database_url(Vec::new(), Vec::new(), Some(url.clone()))
                .with_apis(vec![cancellation_route(
                    &program,
                    Some(url.clone()),
                    None,
                    None,
                )
                .unwrap()])
                .with_database_capability(true),
        );
        let booking_id = rows_for_booking(&url, 7);
        let issue_cancel =
            || match zelyra_runtime::execute_api_function_with_capabilities_and_policies(
                &program,
                "issue_cancel_token",
                vec![Value::Int(7), Value::Int(booking_id)],
                Some(&url),
                None,
                None,
                Some(7),
            )
            .unwrap()
            {
                Value::Result(Ok(value)) => match *value {
                    Value::String(token) => token,
                    _ => panic!("invalid cancel token"),
                },
                other => panic!("cancel issue failed: {other:?}"),
            };
        let make_cancel = |token: &str| zelyra_web::Request {
            method: "POST".into(),
            target: CANCEL_PATH.into(),
            path: CANCEL_PATH.into(),
            headers: HashMap::from([
                ("host".into(), "localhost".into()),
                ("content-type".into(), "application/json".into()),
            ]),
            body: serde_json::json!({"token":token}).to_string(),
            remote_addr: None,
        };
        let expired_token = issue_cancel();
        let expired_hash = format!("{:x}", Sha256::digest(expired_token.as_bytes()));
        zelyra_database::execute_query(&url, "UPDATE booking_cancel_tokens SET expires_at = '2000-01-01 00:00:00' WHERE token_hash = :hash", vec![("hash".into(), QueryValue::String(expired_hash))]).unwrap();
        assert_eq!(
            cancel_app.dispatch(&make_cancel(&expired_token)).status,
            404
        );
        let revoked_token = issue_cancel();
        let revoked_hash = format!("{:x}", Sha256::digest(revoked_token.as_bytes()));
        zelyra_database::execute_query(
            &url,
            "UPDATE booking_cancel_tokens SET revoked = true WHERE token_hash = :hash",
            vec![("hash".into(), QueryValue::String(revoked_hash))],
        )
        .unwrap();
        assert_eq!(
            cancel_app.dispatch(&make_cancel(&revoked_token)).status,
            404
        );
        let cancel_token = issue_cancel();
        let mut forged = make_cancel(&cancel_token);
        forged.body = serde_json::json!({"token":cancel_token, "tenant_id":9}).to_string();
        assert_eq!(cancel_app.dispatch(&forged).status, 400);
        let barrier = Arc::new(Barrier::new(3));
        let statuses = thread::scope(|scope| {
            let handles = (0..2)
                .map(|_| {
                    let app = cancel_app.clone();
                    let barrier = barrier.clone();
                    let request = make_cancel(&cancel_token);
                    scope.spawn(move || {
                        barrier.wait();
                        app.dispatch(&request).status
                    })
                })
                .collect::<Vec<_>>();
            barrier.wait();
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(
            statuses.iter().filter(|s| **s == 200).count(),
            1,
            "{statuses:?}"
        );
        assert_eq!(cancel_app.dispatch(&make_cancel(&cancel_token)).status, 404);
        let event = zelyra_database::execute_query(
            &url,
            "SELECT status FROM booking_events WHERE tenant_id = :tenant AND id = :id",
            vec![
                ("tenant".into(), QueryValue::Int(7)),
                ("id".into(), QueryValue::Int(booking_id)),
            ],
        )
        .unwrap();
        assert_eq!(event.rows[0][0], "Cancelled");
        let other_id = rows_for_booking(&url, 9);
        let other_token = match zelyra_runtime::execute_api_function_with_capabilities_and_policies(
            &program,
            "issue_cancel_token",
            vec![Value::Int(9), Value::Int(other_id)],
            Some(&url),
            None,
            None,
            Some(9),
        )
        .unwrap()
        {
            Value::Result(Ok(value)) => match *value {
                Value::String(token) => token,
                _ => panic!("invalid cancel token"),
            },
            _ => panic!("cancel issue failed"),
        };
        apply("DELETE FROM booking_cancel_token_audit WHERE action = 'consumed'; ALTER TABLE booking_cancel_token_audit ADD CONSTRAINT reject_cancel_consumption CHECK (action <> 'consumed')");
        assert_eq!(cancel_app.dispatch(&make_cancel(&other_token)).status, 503);
        let state = zelyra_database::execute_query(&url, "SELECT e.status, t.consumed FROM booking_cancel_tokens t JOIN booking_events e ON e.id = t.booking_id AND e.tenant_id = t.tenant_id WHERE t.tenant_id = :tenant AND t.booking_id = :id", vec![("tenant".into(), QueryValue::Int(9)), ("id".into(), QueryValue::Int(other_id))]).unwrap();
        assert_eq!(state.rows[0][0], "Confirmed");
        assert!(matches!(state.rows[0][1].as_str(), "0" | "false" | "f"));
        apply(cleanup);
    }
}
