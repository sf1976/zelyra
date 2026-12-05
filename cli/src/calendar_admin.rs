//! Authenticated schedule administration for the native calendar example.
//! Mutations execute the project's checked schedule functions inside one
//! decision transaction and verify their actor audit rows before commit.

use std::collections::{HashMap, HashSet};

use chrono::{Datelike, NaiveDate, NaiveTime};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use zelyra_ast::{Program, Type};
use zelyra_database::{
    execute_read_only_query, with_advisory_decision_transaction, DatabaseError, Query, QueryValue,
};
use zelyra_runtime::{
    execute_api_function_captured_with_transactional_query, RuntimePolicy, Value,
    VerifiedApiTransactionContext,
};
use zelyra_web::{ApiRoute, AuthRoute, Response};

use super::file_retention_admin::no_store;

pub(super) const MANAGE_UI_PATH: &str = "/__zelyra/calendar/manage";
pub(super) const MANAGE_UI_SCRIPT_PATH: &str = "/__zelyra/calendar/manage.js";
pub(super) const MANAGE_SCHEDULE_PATH: &str = "/__zelyra/calendar/manage/schedule";
pub(super) const MANAGE_TOKENS_UI_PATH: &str = "/__zelyra/calendar/manage/tokens";
pub(super) const MANAGE_TOKENS_SCRIPT_PATH: &str = "/__zelyra/calendar/manage/tokens.js";
pub(super) const MANAGE_TOKENS_PATH: &str = "/__zelyra/calendar/manage/tokens/data";

const MAX_BODY_BYTES: usize = 128 * 1024;
const MAX_ROOMS: usize = 500;
const MAX_RULES: usize = 1000;
const MAX_EXCEPTIONS: usize = 100;
const MAX_EXCEPTION_WINDOWS_PER_DATE: usize = 1000;
const MAX_LISTED_EXCEPTION_WINDOWS: usize = 100_000;

const MANAGE_UI_SCRIPT: &str = r##"(() => {
  const roomSelect = document.querySelector("#room-id");
  const status = document.querySelector("#status");
  const rulesBody = document.querySelector("#weekly-rules");
  const exceptionsBody = document.querySelector("#date-exceptions");
  const tokenAdminLink = document.querySelector("#manage-tokens-link");
  const tenantForLink = new URLSearchParams(location.search).get("tenant_id");
  if (tokenAdminLink && tenantForLink) tokenAdminLink.href += `?tenant_id=${encodeURIComponent(tenantForLink)}`;

  function show(message) { status.textContent = message; }
  function el(name, text) {
    const node = document.createElement(name);
    if (text !== undefined) node.textContent = text;
    return node;
  }
  async function request(method, payload, roomId) {
    const url = new URL("/__zelyra/calendar/manage/schedule", location.origin);
    const tenantId = new URLSearchParams(location.search).get("tenant_id");
    if (tenantId) url.searchParams.set("tenant_id", tenantId);
    if (roomId) url.searchParams.set("room_id", roomId);
    const response = await fetch(url, {
      method,
      headers: payload ? { "content-type": "application/json" } : {},
      body: payload ? JSON.stringify(payload) : undefined,
      credentials: "same-origin",
      referrerPolicy: "same-origin",
      cache: "no-store",
      redirect: "error"
    });
    const value = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(value.message || "The schedule request failed.");
    return value;
  }
  function renderRules(rows) {
    rulesBody.replaceChildren();
    for (const rule of rows) {
      const tr = el("tr");
      tr.append(el("td", String(rule.id)), el("td", String(rule.weekday)),
        el("td", `${rule.starts_at}–${rule.ends_at}`), el("td", rule.enabled ? "Enabled" : "Disabled"));
      const action = el("td");
      if (rule.enabled) {
        const button = el("button", "Disable");
        button.type = "button";
        button.addEventListener("click", async () => {
          button.disabled = true;
          try {
            await request("POST", { action: "disable_weekly", room_id: Number(roomSelect.value), rule_id: rule.id });
            await loadSchedule();
            show("Weekly rule disabled.");
          } catch (error) { show(error.message); button.disabled = false; }
        });
        action.append(button);
      }
      tr.append(action);
      rulesBody.append(tr);
    }
    if (!rows.length) {
      const tr = el("tr"); tr.append(el("td", "No weekly rules.")); rulesBody.append(tr);
    }
  }
  function renderExceptions(rows) {
    exceptionsBody.replaceChildren();
    for (const exception of rows) {
      const tr = el("tr");
      tr.append(el("td", exception.on_date), el("td", exception.closed ? "Closed" : exception.windows.map((w) => `${w.starts_at}–${w.ends_at}`).join(", ")));
      const action = el("td");
      const button = el("button", "Clear override");
      button.type = "button";
      button.addEventListener("click", async () => {
        button.disabled = true;
        try {
          await request("POST", { action: "clear_exception", room_id: Number(roomSelect.value), on_date: exception.on_date });
          await loadSchedule();
          show("Date override cleared.");
        } catch (error) { show(error.message); button.disabled = false; }
      });
      action.append(button);
      tr.append(action);
      exceptionsBody.append(tr);
    }
    if (!rows.length) {
      const tr = el("tr"); tr.append(el("td", "No date overrides.")); exceptionsBody.append(tr);
    }
  }
  async function loadSchedule() {
    if (!roomSelect.value) return;
    const data = await request("GET", null, roomSelect.value);
    renderRules(data.weekly_rules || []);
    renderExceptions(data.date_exceptions || []);
  }
  roomSelect.addEventListener("change", () => loadSchedule().catch((error) => show(error.message)));
  document.querySelector("#weekly-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const form = event.currentTarget;
    const values = new FormData(form);
    try {
      await request("POST", {
        action: "add_weekly", room_id: Number(roomSelect.value), weekday: Number(values.get("weekday")),
        starts_at: values.get("starts_at"), ends_at: values.get("ends_at")
      });
      form.reset();
      await loadSchedule();
      show("Weekly rule added.");
    } catch (error) { show(error.message); }
  });
  document.querySelector("#exception-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const form = event.currentTarget;
    const values = new FormData(form);
    try {
      const intervals = String(values.get("windows")).split(",").map((part) => part.trim()).filter(Boolean);
      const windows = intervals.map((part) => {
        const match = /^(\d{2}:\d{2}(?::\d{2})?)-(\d{2}:\d{2}(?::\d{2})?)$/.exec(part);
        if (!match) throw new Error("Use HH:MM-HH:MM intervals separated by commas; leave empty to close the date.");
        return { starts_at: match[1], ends_at: match[2] };
      });
      await request("POST", { action: "set_exception", room_id: Number(roomSelect.value), on_date: values.get("on_date"), windows });
      form.querySelector('[name="windows"]').value = "";
      await loadSchedule();
      show(windows.length ? "Date override saved." : "Date marked closed.");
    } catch (error) { show(error.message); }
  });
  document.querySelector("#clear-exception-date").addEventListener("click", async () => {
    const date = document.querySelector("#exception-form [name=on_date]").value;
    if (!date) { show("Choose a date first."); return; }
    try {
      await request("POST", { action: "clear_exception", room_id: Number(roomSelect.value), on_date: date });
      await loadSchedule();
      show("Date override cleared.");
    } catch (error) { show(error.message); }
  });
  request("GET", null).then((data) => {
    for (const room of data.rooms || []) {
      const option = el("option", `Resource ${room.id} · capacity ${room.capacity} · ${room.time_zone}`);
      option.value = room.id;
      roomSelect.append(option);
    }
    if (roomSelect.options.length) {
      roomSelect.selectedIndex = 0;
      return loadSchedule();
    }
    show("No resources are configured for this tenant.");
  }).catch((error) => show(error.message));
})();"##;

const TOKEN_MANAGE_UI_SCRIPT: &str = r##"(() => {
  const kindSelect = document.querySelector("#token-kind");
  const roomWrap = document.querySelector("#token-room-wrap");
  const bookingWrap = document.querySelector("#token-booking-wrap");
  const lifetimeWrap = document.querySelector("#feed-lifetime-wrap");
  const roomSelect = document.querySelector("#token-room-id");
  const bookingSelect = document.querySelector("#token-booking-id");
  const tokenRows = document.querySelector("#managed-tokens");
  const status = document.querySelector("#token-status");
  const secretSection = document.querySelector("#issued-token");
  const secretLink = document.querySelector("#issued-token-link");

  function show(message) { status.textContent = message; }
  function el(name, text) {
    const node = document.createElement(name);
    if (text !== undefined) node.textContent = text;
    return node;
  }
  function requestUrl() {
    const url = new URL("/__zelyra/calendar/manage/tokens/data", location.origin);
    const tenantId = new URLSearchParams(location.search).get("tenant_id");
    if (tenantId) url.searchParams.set("tenant_id", tenantId);
    return url;
  }
  async function request(method, payload) {
    const response = await fetch(requestUrl(), {
      method,
      headers: payload ? { "content-type": "application/json" } : {},
      body: payload ? JSON.stringify(payload) : undefined,
      credentials: "same-origin",
      referrerPolicy: "same-origin",
      cache: "no-store",
      redirect: "error"
    });
    const value = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(value.message || "The token request failed.");
    return value;
  }
  function renderTokens(rows) {
    tokenRows.replaceChildren();
    for (const token of rows) {
      const tr = el("tr");
      tr.dataset.tokenKind = token.kind;
      tr.dataset.tokenId = String(token.id);
      const subject = token.booking_id ? `Booking ${token.booking_id} · Resource ${token.room_id}` : `Resource ${token.room_id}`;
      const state = token.consumed ? "Consumed" : token.revoked ? "Revoked" : "Available";
      tr.append(el("td", token.kind), el("td", String(token.id)), el("td", subject),
        el("td", token.expires_at), el("td", state));
      const action = el("td");
      if (!token.consumed && !token.revoked) {
        const button = el("button", "Revoke");
        button.type = "button";
        button.addEventListener("click", async () => {
          button.disabled = true;
          try {
            const result = await request("POST", { action: "revoke", token_kind: token.kind, token_id: token.id });
            secretLink.value = "";
            secretSection.hidden = true;
            await loadTokens();
            show(result.changed ? `${token.kind} token ${token.id} revoked.` : "Token already unavailable.");
          } catch (error) { show(error.message); button.disabled = false; }
        });
        action.append(button);
      }
      tr.append(action);
      tokenRows.append(tr);
    }
    if (!rows.length) {
      const tr = el("tr"); tr.append(el("td", "No public tokens are configured for this tenant.")); tokenRows.append(tr);
    }
  }
  let tokenData = { rooms: [], bookings: [], tokens: [] };
  async function loadTokens() {
    tokenData = await request("GET", null);
    renderTokens(tokenData.tokens || []);
  }
  function updateIssueFields() {
    const kind = kindSelect.value;
    const usesBooking = kind === "cancellation" || kind === "rescheduling";
    roomWrap.hidden = usesBooking;
    bookingWrap.hidden = !usesBooking;
    lifetimeWrap.hidden = !kind.startsWith("feed_");
  }
  kindSelect.addEventListener("change", updateIssueFields);
  document.querySelector("#token-issue-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const button = event.currentTarget.querySelector("button[type=submit]");
    button.disabled = true;
    secretLink.value = "";
    secretSection.hidden = true;
    const selected = kindSelect.value;
    const payload = { action: "issue" };
    if (selected === "booking") {
      payload.token_kind = "booking";
      payload.room_id = Number(roomSelect.value);
    } else if (selected === "cancellation" || selected === "rescheduling") {
      payload.token_kind = selected;
      payload.booking_id = Number(bookingSelect.value);
    } else {
      payload.token_kind = "feed";
      payload.feed_lifetime = selected === "feed_subscription" ? "subscription" : "request";
      payload.room_id = Number(roomSelect.value);
    }
    try {
      const result = await request("POST", payload);
      if (typeof result.token !== "string" || !/^[A-Za-z0-9-]{72}$/.test(result.token)) {
        throw new Error("The token could not be issued.");
      }
      const fragments = { booking: "booking", cancellation: "cancellation", rescheduling: "rescheduling" };
      if (fragments[selected]) {
        secretLink.value = `${location.origin}/__zelyra/calendar/public#${fragments[selected]}=${result.token}`;
      } else {
        secretLink.value = result.token;
      }
      secretSection.hidden = false;
      await loadTokens();
      show(`${selected.replaceAll("_", " ")} token ${result.token_id} issued. Copy the private value now.`);
    } catch (error) { show(error.message); }
    finally { button.disabled = false; }
  });
  request("GET", null).then((data) => {
    tokenData = data;
    for (const room of data.rooms || []) {
      const option = el("option", `Resource ${room.id} · capacity ${room.capacity} · ${room.time_zone}`);
      option.value = room.id;
      roomSelect.append(option);
    }
    for (const booking of data.bookings || []) {
      const option = el("option", `Booking ${booking.id} · Resource ${booking.room_id} · ${booking.starts_at}`);
      option.value = booking.id;
      bookingSelect.append(option);
    }
    updateIssueFields();
    renderTokens(data.tokens || []);
  }).catch((error) => show(error.message));
})();"##;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WeeklyRuleRequest {
    action: String,
    room_id: i64,
    #[serde(default)]
    weekday: Option<i64>,
    #[serde(default)]
    starts_at: Option<String>,
    #[serde(default)]
    ends_at: Option<String>,
    #[serde(default)]
    rule_id: Option<i64>,
    #[serde(default)]
    on_date: Option<String>,
    #[serde(default)]
    windows: Option<Vec<ExceptionWindow>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExceptionWindow {
    starts_at: String,
    ends_at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenAdminRequest {
    action: String,
    #[serde(default)]
    token_kind: Option<String>,
    #[serde(default)]
    room_id: Option<i64>,
    #[serde(default)]
    booking_id: Option<i64>,
    #[serde(default)]
    feed_lifetime: Option<String>,
    #[serde(default)]
    token_id: Option<i64>,
}

#[derive(Clone, Copy)]
enum TokenAdminKind {
    Booking,
    Cancellation,
    Rescheduling,
    Feed,
}

impl TokenAdminKind {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "booking" => Some(Self::Booking),
            "cancellation" => Some(Self::Cancellation),
            "rescheduling" => Some(Self::Rescheduling),
            "feed" => Some(Self::Feed),
            _ => None,
        }
    }

    fn family(self) -> &'static str {
        match self {
            Self::Booking => "booking",
            Self::Cancellation => "cancellation",
            Self::Rescheduling => "rescheduling",
            Self::Feed => "feed",
        }
    }

    fn table(self) -> &'static str {
        match self {
            Self::Booking => "booking_tokens",
            Self::Cancellation => "booking_cancel_tokens",
            Self::Rescheduling => "booking_reschedule_tokens",
            Self::Feed => "booking_feed_tokens",
        }
    }

    fn base_audit(self) -> &'static str {
        match self {
            Self::Booking => "booking_token_audit",
            Self::Cancellation => "booking_cancel_token_audit",
            Self::Rescheduling => "booking_reschedule_token_audit",
            Self::Feed => "booking_feed_token_audit",
        }
    }

    fn actor_audit(self) -> &'static str {
        match self {
            Self::Booking => "booking_token_admin_audit",
            Self::Cancellation => "booking_cancel_token_admin_audit",
            Self::Rescheduling => "booking_reschedule_token_admin_audit",
            Self::Feed => "booking_feed_token_admin_audit",
        }
    }

    fn subject_column(self) -> &'static str {
        match self {
            Self::Booking | Self::Feed => "room_id",
            Self::Cancellation | Self::Rescheduling => "booking_id",
        }
    }

    fn issue_function(self) -> &'static str {
        match self {
            Self::Booking => "issue_booking_token_for_actor",
            Self::Cancellation => "issue_cancel_token_for_actor",
            Self::Rescheduling => "issue_reschedule_token_for_actor",
            Self::Feed => "issue_feed_token_for_actor",
        }
    }

    fn revoke_function(self) -> &'static str {
        match self {
            Self::Booking => "revoke_booking_token_by_id_for_actor",
            Self::Cancellation => "revoke_cancel_token_by_id_for_actor",
            Self::Rescheduling => "revoke_reschedule_token_by_id_for_actor",
            Self::Feed => "revoke_feed_token_by_id_for_actor",
        }
    }
}

pub(super) fn compatible_program(program: &Program) -> bool {
    if !program
        .types
        .iter()
        .any(|alias| alias.name == "TenantId" && alias.target == Type::Named("Id".into()))
    {
        return false;
    }
    let table_ok = |name: &str, required: &[(&str, Type)]| {
        let Some(table) = program.tables.iter().find(|table| table.name == name) else {
            return false;
        };
        if !table.tenant_scope.as_ref().is_some_and(|scope| {
            scope.column == "tenant_id" && scope.tenant_type == Type::Named("TenantId".into())
        }) {
            return false;
        }
        required.iter().all(|(column_name, ty)| {
            table.columns.iter().any(|column| {
                column.name == *column_name
                    && column.ty == *ty
                    && column.required
                    && column
                        .storage_name
                        .as_deref()
                        .is_none_or(|name| name == *column_name)
            })
        }) && table
            .columns
            .iter()
            .any(|column| column.name == "id" && column.primary_key && column.auto)
    };
    let optional_columns_ok = |name: &str, columns: &[(&str, Type)]| {
        program
            .tables
            .iter()
            .find(|table| table.name == name)
            .is_some_and(|table| {
                columns.iter().all(|(column_name, ty)| {
                    table.columns.iter().any(|column| {
                        column.name == *column_name
                            && column.ty == *ty
                            && !column.required
                            && column
                                .storage_name
                                .as_deref()
                                .is_none_or(|name| name == *column_name)
                    })
                })
            })
    };
    let rules = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("room", Type::Named("booking_rooms".into())),
        ("weekday", Type::Int),
        ("starts_at", Type::Time),
        ("ends_at", Type::Time),
        ("enabled", Type::Bool),
    ];
    let exceptions = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("room", Type::Named("booking_rooms".into())),
        ("on_date", Type::Date),
        ("closed", Type::Bool),
    ];
    let exception_windows = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("exception", Type::Named("booking_date_exceptions".into())),
        ("starts_at", Type::Time),
        ("ends_at", Type::Time),
    ];
    let audit = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("actor_user_id", Type::Named("Id".into())),
        ("room_id", Type::Named("Id".into())),
        ("action", Type::String),
    ];
    let audit_optional = [
        ("rule_id", Type::Option(Box::new(Type::Named("Id".into())))),
        ("weekday", Type::Option(Box::new(Type::Int))),
        ("on_date", Type::Option(Box::new(Type::Date))),
    ];
    let token_table = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("room", Type::Named("booking_rooms".into())),
        ("token_hash", Type::String),
        ("expires_at", Type::Timestamp),
        ("consumed", Type::Bool),
        ("revoked", Type::Bool),
    ];
    let token_admin_audit = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("actor_user_id", Type::Named("Id".into())),
        ("token", Type::Named("booking_tokens".into())),
        ("room_id", Type::Named("Id".into())),
        ("action", Type::String),
    ];
    let feed_token = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("room", Type::Named("booking_rooms".into())),
        ("token_hash", Type::String),
        ("expires_at", Type::Timestamp),
        ("revoked", Type::Bool),
    ];
    let feed_token_admin_audit = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("actor_user_id", Type::Named("Id".into())),
        ("token", Type::Named("booking_feed_tokens".into())),
        ("room_id", Type::Named("Id".into())),
        ("action", Type::String),
    ];
    let cancel_token = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("booking", Type::Named("booking_events".into())),
        ("token_hash", Type::String),
        ("expires_at", Type::Timestamp),
        ("consumed", Type::Bool),
        ("revoked", Type::Bool),
    ];
    let cancel_token_admin_audit = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("actor_user_id", Type::Named("Id".into())),
        ("token", Type::Named("booking_cancel_tokens".into())),
        ("booking_id", Type::Named("Id".into())),
        ("action", Type::String),
    ];
    let reschedule_token = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("booking", Type::Named("booking_events".into())),
        ("room_id", Type::Named("Id".into())),
        ("token_hash", Type::String),
        ("expires_at", Type::Timestamp),
        ("consumed", Type::Bool),
        ("revoked", Type::Bool),
    ];
    let reschedule_token_admin_audit = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("actor_user_id", Type::Named("Id".into())),
        ("token", Type::Named("booking_reschedule_tokens".into())),
        ("booking_id", Type::Named("Id".into())),
        ("room_id", Type::Named("Id".into())),
        ("action", Type::String),
    ];
    let booking_event = [
        ("tenant_id", Type::Named("TenantId".into())),
        ("room", Type::Named("booking_rooms".into())),
        ("starts_at", Type::Timestamp),
        ("ends_at", Type::Timestamp),
        ("status", Type::String),
    ];
    if !table_ok(
        "booking_rooms",
        &[
            ("tenant_id", Type::Named("TenantId".into())),
            ("capacity", Type::Int),
            ("time_zone", Type::String),
            ("dst_policy", Type::String),
            ("enabled", Type::Bool),
        ],
    ) || !table_ok("booking_weekly_rules", &rules)
        || !table_ok("booking_date_exceptions", &exceptions)
        || !table_ok("booking_date_exception_windows", &exception_windows)
        || !table_ok("booking_schedule_audit", &audit)
        || !optional_columns_ok("booking_schedule_audit", &audit_optional)
        || !table_ok("booking_events", &booking_event)
        || !table_ok("booking_tokens", &token_table)
        || !table_ok("booking_token_admin_audit", &token_admin_audit)
        || !table_ok("booking_feed_tokens", &feed_token)
        || !table_ok("booking_feed_token_admin_audit", &feed_token_admin_audit)
        || !table_ok("booking_cancel_tokens", &cancel_token)
        || !table_ok(
            "booking_cancel_token_admin_audit",
            &cancel_token_admin_audit,
        )
        || !table_ok("booking_reschedule_tokens", &reschedule_token)
        || !table_ok(
            "booking_reschedule_token_admin_audit",
            &reschedule_token_admin_audit,
        )
    {
        return false;
    }
    let result_bool = Type::Result(Box::new(Type::Bool), Box::new(Type::String));
    let function_signature_ok = |name: &str, args: &[Type], result: &Type| {
        program.functions.iter().any(|function| {
            function.name == name
                && function.type_params.is_empty()
                && function
                    .params
                    .iter()
                    .map(|param| &param.ty)
                    .eq(args.iter())
                && function.return_type.as_ref() == Some(result)
        })
    };
    let function_ok = |name: &str, args: &[Type]| function_signature_ok(name, args, &result_bool);
    function_ok(
        "add_weekly_availability",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
            Type::Int,
            Type::Time,
            Type::Time,
        ],
    ) && function_ok(
        "disable_weekly_availability",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
        ],
    ) && function_ok(
        "set_date_exception",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
            Type::Date,
            Type::Array(Box::new(Type::Tuple(vec![Type::Time, Type::Time]))),
        ],
    ) && function_ok(
        "clear_date_exception",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
            Type::Date,
        ],
    ) && function_signature_ok(
        "issue_booking_token_for_actor",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
        ],
        &Type::Result(Box::new(Type::String), Box::new(Type::String)),
    ) && function_ok(
        "revoke_booking_token_by_id_for_actor",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
        ],
    ) && function_signature_ok(
        "issue_feed_token_for_actor",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
            Type::Int,
        ],
        &Type::Result(Box::new(Type::String), Box::new(Type::String)),
    ) && function_ok(
        "revoke_feed_token_by_id_for_actor",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
        ],
    ) && function_signature_ok(
        "issue_cancel_token_for_actor",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
        ],
        &Type::Result(Box::new(Type::String), Box::new(Type::String)),
    ) && function_ok(
        "revoke_cancel_token_by_id_for_actor",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
        ],
    ) && function_signature_ok(
        "issue_reschedule_token_for_actor",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
        ],
        &Type::Result(Box::new(Type::String), Box::new(Type::String)),
    ) && function_ok(
        "revoke_reschedule_token_by_id_for_actor",
        &[
            Type::Named("TenantId".into()),
            Type::Named("Id".into()),
            Type::Named("Id".into()),
        ],
    )
}

pub(super) fn routes(
    program: &Program,
    auth_route: Option<&AuthRoute>,
    database_url: Option<String>,
    capability_grants: Option<&HashSet<String>>,
    runtime_policy: Option<&RuntimePolicy>,
) -> Vec<ApiRoute> {
    if auth_route.is_none() {
        return Vec::new();
    }
    let Some(tenant_column) = program.tables.iter().find_map(|table| {
        table
            .tenant_scope
            .as_ref()
            .map(|scope| scope.column.clone())
    }) else {
        return Vec::new();
    };
    let Some(database_url) = database_url else {
        return Vec::new();
    };
    if !compatible_program(program)
        || capability_grants.is_some_and(|grants| {
            !grants.contains("Database")
                && (!grants.contains("Database(read)") || !grants.contains("Database(write)"))
        })
    {
        return Vec::new();
    }
    let program = std::sync::Arc::new(program.clone());
    let grants = capability_grants.cloned();
    let policy = runtime_policy.cloned();
    let mut routes = Vec::new();
    routes.push(
        ApiRoute::new_with_verified_context(
            "GET",
            MANAGE_SCHEDULE_PATH,
            Some(tenant_column.clone()),
            {
                let database_url = database_url.clone();
                move |request, _, tenant_id, actor| {
                    let Some((tenant_id, _actor)) = verified_context(tenant_id, actor) else {
                        return json_error(401, "Unauthorized", "verified tenant session required");
                    };
                    match read_schedule(&database_url, tenant_id, &request.target) {
                        Ok(body) => no_store(Response::json(200, body)),
                        Err(ReadError::Invalid) => {
                            json_error(400, "InvalidRequest", "invalid schedule query")
                        }
                        Err(ReadError::Unavailable) => unavailable(),
                    }
                }
            },
        )
        .with_auth(true, vec!["calendar.manage".into()])
        .with_session_user_id(true)
        .with_metadata(
            Some("v1".into()),
            false,
            Some(zelyra_ast::ApiRateLimit {
                requests: 60,
                window_seconds: 60,
            }),
        ),
    );
    routes.push(
        ApiRoute::new_with_verified_context(
            "POST",
            MANAGE_SCHEDULE_PATH,
            Some(tenant_column.clone()),
            {
                let database_url = database_url.clone();
                let program = program.clone();
                let grants = grants.clone();
                let policy = policy.clone();
                move |request, _, tenant_id, actor| {
                    let Some((tenant_id, actor)) = verified_context(tenant_id, actor) else {
                        return json_error(401, "Unauthorized", "verified tenant session required");
                    };
                    if request.body.len() > MAX_BODY_BYTES {
                        return json_error(413, "RequestTooLarge", "request is too large");
                    }
                    if !request.headers.get("content-type").is_some_and(|value| {
                        value.split(';').next().is_some_and(|value| {
                            value.trim().eq_ignore_ascii_case("application/json")
                        })
                    }) {
                        return json_error(
                            415,
                            "UnsupportedMediaType",
                            "application/json is required",
                        );
                    }
                    let Ok(input) = serde_json::from_str::<WeeklyRuleRequest>(&request.body) else {
                        return json_error(400, "InvalidRequest", "invalid schedule request");
                    };
                    if input.room_id <= 0 {
                        return json_error(400, "InvalidRequest", "invalid resource id");
                    }
                    match mutate_schedule(
                        &database_url,
                        &program,
                        grants.as_ref(),
                        policy.as_ref(),
                        tenant_id,
                        actor,
                        input,
                    ) {
                        Ok(changed) => {
                            no_store(Response::json(200, json!({"changed": changed}).to_string()))
                        }
                        Err(MutationError::Invalid) => {
                            json_error(400, "InvalidRequest", "invalid schedule request")
                        }
                        Err(MutationError::Denied) => json_error(
                            409,
                            "ScheduleUnavailable",
                            "the requested schedule change is unavailable",
                        ),
                        Err(MutationError::Unavailable) => unavailable(),
                    }
                }
            },
        )
        .with_auth(true, vec!["calendar.manage".into()])
        .with_session_user_id(true)
        .with_metadata(
            Some("v1".into()),
            false,
            Some(zelyra_ast::ApiRateLimit {
                requests: 20,
                window_seconds: 60,
            }),
        ),
    );
    routes.extend(token_management_routes(
        program.clone(),
        tenant_column.clone(),
        database_url.clone(),
        grants.clone(),
        policy.clone(),
    ));
    routes.push(
        ApiRoute::new_with_verified_context("GET", MANAGE_UI_PATH, Some(tenant_column), move |_, _, tenant_id, actor| {
            if verified_context(tenant_id, actor).is_none() {
                return no_store(Response::html(401, "<h1>Unauthorized</h1>"));
            }
            let mut response = Response::html(200, management_html());
            response.headers.extend([
                ("Content-Security-Policy".into(), "default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'".into()),
                ("Referrer-Policy".into(), "same-origin".into()),
                ("X-Content-Type-Options".into(), "nosniff".into()),
                ("X-Frame-Options".into(), "DENY".into()),
            ]);
            no_store(response)
        })
        .with_top_level_navigation()
        .with_auth(true, vec!["calendar.manage".into()])
        .with_session_user_id(true)
        .with_metadata(Some("v1".into()), false, Some(zelyra_ast::ApiRateLimit { requests: 60, window_seconds: 60 })),
    );
    routes.push(
        ApiRoute::new("GET", MANAGE_UI_SCRIPT_PATH, |request, _| {
            if request.target != MANAGE_UI_SCRIPT_PATH || !request.body.is_empty() {
                return no_store(Response::empty(404));
            }
            let mut response = Response::javascript(200, MANAGE_UI_SCRIPT);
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
        ),
    );
    routes
}

fn token_management_routes(
    program: std::sync::Arc<Program>,
    tenant_column: String,
    database_url: String,
    grants: Option<HashSet<String>>,
    policy: Option<RuntimePolicy>,
) -> Vec<ApiRoute> {
    let mut routes = Vec::new();
    routes.push(
        ApiRoute::new_with_verified_context(
            "GET",
            MANAGE_TOKENS_PATH,
            Some(tenant_column.clone()),
            {
                let database_url = database_url.clone();
                move |request, _, tenant_id, actor| {
                    let Some((tenant_id, _actor)) = verified_context(tenant_id, actor) else {
                        return json_error(401, "Unauthorized", "verified tenant session required");
                    };
                    match read_tokens(&database_url, tenant_id, &request.target) {
                        Ok(body) => no_store(Response::json(200, body)),
                        Err(ReadError::Invalid) => {
                            json_error(400, "InvalidRequest", "invalid token query")
                        }
                        Err(ReadError::Unavailable) => unavailable(),
                    }
                }
            },
        )
        .with_auth(true, vec!["calendar.manage".into()])
        .with_session_user_id(true)
        .with_metadata(
            Some("v1".into()),
            false,
            Some(zelyra_ast::ApiRateLimit {
                requests: 60,
                window_seconds: 60,
            }),
        ),
    );
    routes.push(
        ApiRoute::new_with_verified_context(
            "POST",
            MANAGE_TOKENS_PATH,
            Some(tenant_column.clone()),
            {
                let database_url = database_url.clone();
                let program = program.clone();
                let grants = grants.clone();
                let policy = policy.clone();
                move |request, _, tenant_id, actor| {
                    let Some((tenant_id, actor)) = verified_context(tenant_id, actor) else {
                        return json_error(401, "Unauthorized", "verified tenant session required");
                    };
                    if request.body.len() > MAX_BODY_BYTES {
                        return json_error(413, "RequestTooLarge", "request is too large");
                    }
                    if !request.headers.get("content-type").is_some_and(|value| {
                        value.split(';').next().is_some_and(|value| {
                            value.trim().eq_ignore_ascii_case("application/json")
                        })
                    }) {
                        return json_error(
                            415,
                            "UnsupportedMediaType",
                            "application/json is required",
                        );
                    }
                    let Ok(input) = serde_json::from_str::<TokenAdminRequest>(&request.body) else {
                        return json_error(400, "InvalidRequest", "invalid token request");
                    };
                    match mutate_token_admin(
                        &database_url,
                        &program,
                        grants.as_ref(),
                        policy.as_ref(),
                        tenant_id,
                        actor,
                        input,
                    ) {
                        Ok(TokenAdminMutation::Issued { token_id, token }) => {
                            no_store(Response::json(
                                200,
                                json!({"changed":true,"token_id":token_id,"token":token})
                                    .to_string(),
                            ))
                        }
                        Ok(TokenAdminMutation::Revoked(changed)) => {
                            no_store(Response::json(200, json!({"changed":changed}).to_string()))
                        }
                        Err(MutationError::Invalid) => {
                            json_error(400, "InvalidRequest", "invalid token request")
                        }
                        Err(MutationError::Denied) => json_error(
                            409,
                            "TokenUnavailable",
                            "the requested token action is unavailable",
                        ),
                        Err(MutationError::Unavailable) => unavailable(),
                    }
                }
            },
        )
        .with_auth(true, vec!["calendar.manage".into()])
        .with_session_user_id(true)
        .with_metadata(
            Some("v1".into()),
            false,
            Some(zelyra_ast::ApiRateLimit {
                requests: 20,
                window_seconds: 60,
            }),
        ),
    );
    routes.push(
        ApiRoute::new_with_verified_context(
            "GET",
            MANAGE_TOKENS_UI_PATH,
            Some(tenant_column),
            move |_, _, tenant_id, actor| {
                if verified_context(tenant_id, actor).is_none() {
                    return no_store(Response::html(401, "<h1>Unauthorized</h1>"));
                }
                let mut response = Response::html(200, token_management_html());
                response.headers.extend([
                    ("Content-Security-Policy".into(), "default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'".into()),
                    ("Referrer-Policy".into(), "same-origin".into()),
                    ("X-Content-Type-Options".into(), "nosniff".into()),
                    ("X-Frame-Options".into(), "DENY".into()),
                ]);
                no_store(response)
            },
        )
        .with_top_level_navigation()
        .with_auth(true, vec!["calendar.manage".into()])
        .with_session_user_id(true)
        .with_metadata(
            Some("v1".into()),
            false,
            Some(zelyra_ast::ApiRateLimit {
                requests: 60,
                window_seconds: 60,
            }),
        ),
    );
    routes.push(
        ApiRoute::new("GET", MANAGE_TOKENS_SCRIPT_PATH, |request, _| {
            if request.target != MANAGE_TOKENS_SCRIPT_PATH || !request.body.is_empty() {
                return no_store(Response::empty(404));
            }
            let mut response = Response::javascript(200, TOKEN_MANAGE_UI_SCRIPT);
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
        ),
    );
    routes
}

fn management_html() -> String {
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Calendar schedule</title><script src="{MANAGE_UI_SCRIPT_PATH}" defer></script><style>body{{font-family:sans-serif;max-width:70rem;margin:2rem auto;padding:0 1rem;color:#18181b}}label{{display:block;margin:.7rem 0}}input,select,button{{font:inherit;padding:.35rem}}table{{border-collapse:collapse;width:100%;margin:1rem 0}}th,td{{border:1px solid #d4d4d8;padding:.5rem;text-align:left}}section{{margin:2rem 0}}#status{{min-height:1.5em}}.note{{color:#52525b}}</style></head><body><main><h1>Calendar schedule</h1><p class="note">Times are local to the selected resource. An empty date override closes that date. Changes are audited.</p><p><a id="manage-tokens-link" href="/__zelyra/calendar/manage/tokens">Manage booking tokens</a></p><label for="room-id">Resource</label><select id="room-id"></select><section><h2>Weekly availability</h2><form id="weekly-form"><label>ISO weekday <input name="weekday" type="number" min="1" max="7" required></label><label>Starts at <input name="starts_at" type="time" required></label><label>Ends at <input name="ends_at" type="time" required></label><button type="submit">Add weekly rule</button></form><table><thead><tr><th>ID</th><th>Weekday</th><th>Time</th><th>Status</th><th>Action</th></tr></thead><tbody id="weekly-rules"></tbody></table></section><section><h2>Date override</h2><form id="exception-form"><label>Date <input name="on_date" type="date" required></label><label>Replacement windows <input name="windows" placeholder="09:00-12:00,13:00-17:00"></label><p class="note">Enter one or more comma-separated HH:MM-HH:MM ranges. Leave blank to close the date. The list shows the 100 most recent overrides.</p><button type="submit">Save date override</button><button id="clear-exception-date" type="button">Clear override for this date</button></form><table><thead><tr><th>Date</th><th>Schedule</th><th>Action</th></tr></thead><tbody id="date-exceptions"></tbody></table></section><p id="status" role="status" aria-live="polite"></p></main></body></html>"#
    )
}

fn token_management_html() -> String {
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Calendar token management</title><script src="{MANAGE_TOKENS_SCRIPT_PATH}" defer></script><style>body{{font-family:sans-serif;max-width:70rem;margin:2rem auto;padding:0 1rem;color:#18181b}}label{{display:block;margin:.7rem 0}}input,select,button,textarea{{font:inherit;padding:.35rem}}table{{border-collapse:collapse;width:100%;margin:1rem 0}}th,td{{border:1px solid #d4d4d8;padding:.5rem;text-align:left}}section{{margin:2rem 0}}#token-status{{min-height:1.5em}}.note{{color:#52525b}}textarea{{display:block;width:100%;min-height:4rem}}</style></head><body><main><h1>Calendar token management</h1><p class="note">Issue or revoke public booking, cancellation, rescheduling and feed tokens. All changes are audited with the signed-in operator. A bearer value is shown once and never appears in token lists.</p><label for="token-kind">Token type</label><select id="token-kind"><option value="booking">Booking link (one use, 15 minutes)</option><option value="cancellation">Cancellation link (one use, 15 minutes)</option><option value="rescheduling">Rescheduling link (one use, 15 minutes)</option><option value="feed_request">Feed request token (15 minutes)</option><option value="feed_subscription">Feed subscription token (30 days)</option></select><div id="token-room-wrap"><label for="token-room-id">Resource</label><select id="token-room-id"></select></div><div id="token-booking-wrap" hidden><label for="token-booking-id">Confirmed booking</label><select id="token-booking-id"></select></div><div id="feed-lifetime-wrap" hidden><p class="note">Feed tokens allow read-only access to bounded iCalendar ranges. Protect them like passwords; GET subscription URLs contain a bearer value.</p></div><form id="token-issue-form"><button type="submit">Issue token</button></form><section id="issued-token" hidden><h2>Copy this private value now</h2><textarea id="issued-token-link" readonly aria-label="One-time private token value"></textarea><p class="note">Action links carry their bearer in a URL fragment. Feed tokens are shown as values for use with the feed API; transmit them only through a private channel.</p></section><section><h2>Recent public tokens</h2><p class="note">Up to 200 rows per token type are listed. Up to 500 confirmed bookings are available for issuing action links. Raw bearer values and hashes are never listed.</p><table><thead><tr><th>Type</th><th>ID</th><th>Subject</th><th>Expires</th><th>Status</th><th>Action</th></tr></thead><tbody id="managed-tokens"></tbody></table></section><p id="token-status" role="status" aria-live="polite"></p></main></body></html>"#
    )
}

fn verified_context(tenant: Option<i64>, actor: Option<i64>) -> Option<(i64, i64)> {
    Some((
        tenant.filter(|value| *value > 0)?,
        actor.filter(|value| *value > 0)?,
    ))
}

fn no_store_json_error(status: u16, code: &str, message: &str) -> Response {
    no_store(Response::json(
        status,
        json!({"error":{"code":code,"message":message}}).to_string(),
    ))
}

fn json_error(status: u16, code: &str, message: &str) -> Response {
    no_store_json_error(status, code, message)
}

fn unavailable() -> Response {
    json_error(
        503,
        "CalendarScheduleUnavailable",
        "calendar schedule is temporarily unavailable",
    )
}

enum ReadError {
    Invalid,
    Unavailable,
}

fn parse_room_query(target: &str) -> Result<Option<i64>, ()> {
    let Some((path, query)) = target.split_once('?') else {
        return (target == MANAGE_SCHEDULE_PATH).then_some(None).ok_or(());
    };
    if path != MANAGE_SCHEDULE_PATH || query.is_empty() {
        return Err(());
    }
    let mut room_id = None;
    let mut tenant_id_seen = false;
    for pair in query.split('&').filter(|part| !part.is_empty()) {
        let (key, value) = pair.split_once('=').ok_or(())?;
        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(());
        }
        let id = value.parse::<i64>().map_err(|_| ())?;
        if id <= 0 {
            return Err(());
        }
        match key {
            "room_id" if room_id.is_none() => room_id = Some(id),
            "tenant_id" if !tenant_id_seen => tenant_id_seen = true,
            _ => return Err(()),
        }
    }
    Ok(room_id)
}

fn read_schedule(database_url: &str, tenant_id: i64, target: &str) -> Result<String, ReadError> {
    let room_id = parse_room_query(target).map_err(|_| ReadError::Invalid)?;
    if let Some(room_id) = room_id {
        let room = execute_read_only_query(database_url,
            "SELECT id, capacity, time_zone, dst_policy, enabled FROM booking_rooms WHERE tenant_id = :tenant_id AND id = :room_id",
            vec![("tenant_id".into(), QueryValue::Int(tenant_id)), ("room_id".into(), QueryValue::Int(room_id))])
            .map_err(|_| ReadError::Unavailable)?;
        let [row] = room.rows.as_slice() else {
            return Err(ReadError::Invalid);
        };
        let rules = execute_read_only_query(database_url,
            "SELECT id, weekday, starts_at, ends_at, enabled FROM booking_weekly_rules WHERE tenant_id = :tenant_id AND room_id = :room_id ORDER BY weekday, starts_at, id LIMIT 1001",
            vec![("tenant_id".into(), QueryValue::Int(tenant_id)), ("room_id".into(), QueryValue::Int(room_id))])
            .map_err(|_| ReadError::Unavailable)?;
        if rules.rows.len() > MAX_RULES {
            return Err(ReadError::Unavailable);
        }
        let exceptions = execute_read_only_query(database_url,
            "SELECT id, on_date, closed FROM booking_date_exceptions WHERE tenant_id = :tenant_id AND room_id = :room_id ORDER BY on_date DESC LIMIT 101",
            vec![("tenant_id".into(), QueryValue::Int(tenant_id)), ("room_id".into(), QueryValue::Int(room_id))])
            .map_err(|_| ReadError::Unavailable)?;
        if exceptions.rows.len() > MAX_EXCEPTIONS {
            return Err(ReadError::Unavailable);
        }
        let windows = execute_read_only_query(database_url,
            "SELECT w.exception_id, w.starts_at, w.ends_at FROM (SELECT id, on_date FROM booking_date_exceptions WHERE tenant_id = :tenant_id AND room_id = :room_id ORDER BY on_date DESC LIMIT 100) recent_exceptions JOIN booking_date_exception_windows w ON w.tenant_id = :tenant_id AND w.exception_id = recent_exceptions.id ORDER BY recent_exceptions.on_date DESC, w.starts_at LIMIT 100001",
            vec![("tenant_id".into(), QueryValue::Int(tenant_id)), ("room_id".into(), QueryValue::Int(room_id))])
            .map_err(|_| ReadError::Unavailable)?;
        if windows.rows.len() > MAX_LISTED_EXCEPTION_WINDOWS {
            return Err(ReadError::Unavailable);
        }
        let room_value = room_json(row)?;
        let rule_values = rules
            .rows
            .iter()
            .map(|row| rule_json(row))
            .collect::<Result<Vec<_>, _>>()?;
        let mut window_map: HashMap<String, Vec<serde_json::Value>> = HashMap::new();
        for row in &windows.rows {
            if row.len() != 3 {
                return Err(ReadError::Unavailable);
            }
            window_map
                .entry(row[0].clone())
                .or_default()
                .push(json!({"starts_at":row[1],"ends_at":row[2]}));
        }
        let mut exception_values = Vec::new();
        for row in &exceptions.rows {
            if row.len() != 3 {
                return Err(ReadError::Unavailable);
            }
            exception_values.push(json!({"id":row[0].parse::<i64>().map_err(|_|ReadError::Unavailable)?,"on_date":row[1],"closed":db_bool(&row[2]),"windows":window_map.remove(&row[0]).unwrap_or_default()}));
        }
        return Ok(json!({"room":room_value,"weekly_rules":rule_values,"date_exceptions":exception_values}).to_string());
    }
    let rooms = execute_read_only_query(database_url,
        "SELECT id, capacity, time_zone, dst_policy, enabled FROM booking_rooms WHERE tenant_id = :tenant_id ORDER BY id LIMIT 501",
        vec![("tenant_id".into(), QueryValue::Int(tenant_id))]).map_err(|_|ReadError::Unavailable)?;
    let truncated = rooms.rows.len() > MAX_ROOMS;
    let room_values = rooms
        .rows
        .iter()
        .take(MAX_ROOMS)
        .map(|row| room_json(row))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"rooms":room_values,"truncated":truncated}).to_string())
}

fn admin_target_matches(target: &str, expected_path: &str) -> bool {
    let Some((path, query)) = target.split_once('?') else {
        return target == expected_path;
    };
    if path != expected_path || query.is_empty() {
        return false;
    }
    let mut tenant_seen = false;
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            return false;
        };
        if key != "tenant_id"
            || tenant_seen
            || value.is_empty()
            || !value.bytes().all(|byte| byte.is_ascii_digit())
            || value.parse::<i64>().ok().is_none_or(|value| value <= 0)
        {
            return false;
        }
        tenant_seen = true;
    }
    tenant_seen
}

fn read_tokens(database_url: &str, tenant_id: i64, target: &str) -> Result<String, ReadError> {
    if !admin_target_matches(target, MANAGE_TOKENS_PATH) {
        return Err(ReadError::Invalid);
    }
    let rooms = execute_read_only_query(
        database_url,
        "SELECT id, capacity, time_zone, dst_policy, enabled FROM booking_rooms WHERE tenant_id = :tenant_id ORDER BY id LIMIT 501",
        vec![("tenant_id".into(), QueryValue::Int(tenant_id))],
    )
    .map_err(|_| ReadError::Unavailable)?;
    let truncated = rooms.rows.len() > MAX_ROOMS;
    let room_values = rooms
        .rows
        .iter()
        .take(MAX_ROOMS)
        .map(|row| room_json(row))
        .collect::<Result<Vec<_>, _>>()?;
    let bookings = execute_read_only_query(
        database_url,
        "SELECT id, room_id, starts_at, ends_at FROM booking_events WHERE tenant_id = :tenant_id AND status = 'Confirmed' ORDER BY starts_at DESC, id DESC LIMIT 501",
        vec![("tenant_id".into(), QueryValue::Int(tenant_id))],
    )
    .map_err(|_| ReadError::Unavailable)?;
    let bookings_truncated = bookings.rows.len() > 500;
    let booking_values = bookings
        .rows
        .iter()
        .take(500)
        .map(|row| {
            if row.len() != 4 {
                return Err(ReadError::Unavailable);
            }
            Ok(json!({
                "id": row[0].parse::<i64>().map_err(|_| ReadError::Unavailable)?,
                "room_id": row[1].parse::<i64>().map_err(|_| ReadError::Unavailable)?,
                "starts_at": row[2],
                "ends_at": row[3],
            }))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut tokens_truncated = false;
    let mut token_values = Vec::new();
    let mut append = |kind: &str, sql: &str, shape: &str| -> Result<(), ReadError> {
        let rows = execute_read_only_query(
            database_url,
            sql,
            vec![("tenant_id".into(), QueryValue::Int(tenant_id))],
        )
        .map_err(|_| ReadError::Unavailable)?;
        tokens_truncated |= rows.rows.len() > 200;
        for row in rows.rows.iter().take(200) {
            let parse = |index: usize| {
                row.get(index)
                    .and_then(|value| value.parse::<i64>().ok())
                    .ok_or(ReadError::Unavailable)
            };
            let value = match shape {
                "room" if row.len() == 5 => json!({
                    "kind": kind,
                    "id": parse(0)?,
                    "room_id": parse(1)?,
                    "booking_id": null,
                    "expires_at": row[2],
                    "consumed": db_bool(&row[3]),
                    "revoked": db_bool(&row[4]),
                }),
                "booking" if row.len() == 6 => json!({
                    "kind": kind,
                    "id": parse(0)?,
                    "booking_id": parse(1)?,
                    "room_id": parse(2)?,
                    "expires_at": row[3],
                    "consumed": db_bool(&row[4]),
                    "revoked": db_bool(&row[5]),
                }),
                "feed" if row.len() == 4 => json!({
                    "kind": kind,
                    "id": parse(0)?,
                    "room_id": parse(1)?,
                    "booking_id": null,
                    "expires_at": row[2],
                    "consumed": false,
                    "revoked": db_bool(&row[3]),
                }),
                _ => return Err(ReadError::Unavailable),
            };
            token_values.push(value);
        }
        Ok(())
    };
    let params = " WHERE tenant_id = :tenant_id ORDER BY id DESC LIMIT 201";
    append(
        "booking",
        &format!("SELECT id, room_id, expires_at, consumed, revoked FROM booking_tokens{params}"),
        "room",
    )?;
    append(
        "cancellation",
        "SELECT t.id, t.booking_id, e.room_id, t.expires_at, t.consumed, t.revoked FROM booking_cancel_tokens t JOIN booking_events e ON e.tenant_id = t.tenant_id AND e.id = t.booking_id WHERE t.tenant_id = :tenant_id ORDER BY t.id DESC LIMIT 201",
        "booking",
    )?;
    append(
        "rescheduling",
        &format!("SELECT id, booking_id, room_id, expires_at, consumed, revoked FROM booking_reschedule_tokens{params}"),
        "booking",
    )?;
    append(
        "feed",
        &format!("SELECT id, room_id, expires_at, revoked FROM booking_feed_tokens{params}"),
        "feed",
    )?;
    Ok(json!({"rooms":room_values,"rooms_truncated":truncated,"bookings":booking_values,"bookings_truncated":bookings_truncated,"tokens":token_values,"tokens_truncated":tokens_truncated}).to_string())
}

fn room_json(row: &[String]) -> Result<serde_json::Value, ReadError> {
    if row.len() != 5 {
        return Err(ReadError::Unavailable);
    }
    Ok(
        json!({"id":row[0].parse::<i64>().map_err(|_|ReadError::Unavailable)?,"capacity":row[1].parse::<i64>().map_err(|_|ReadError::Unavailable)?,"time_zone":row[2],"dst_policy":row[3],"enabled":db_bool(&row[4])}),
    )
}

fn rule_json(row: &[String]) -> Result<serde_json::Value, ReadError> {
    if row.len() != 5 {
        return Err(ReadError::Unavailable);
    }
    Ok(
        json!({"id":row[0].parse::<i64>().map_err(|_|ReadError::Unavailable)?,"weekday":row[1].parse::<i64>().map_err(|_|ReadError::Unavailable)?,"starts_at":row[2],"ends_at":row[3],"enabled":db_bool(&row[4])}),
    )
}

fn db_bool(value: &str) -> bool {
    matches!(value, "1" | "true" | "TRUE" | "t" | "T")
}

#[derive(Debug)]
enum MutationError {
    Invalid,
    Denied,
    Unavailable,
}

fn mutate_schedule(
    database_url: &str,
    program: &Program,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    tenant_id: i64,
    actor_id: i64,
    input: WeeklyRuleRequest,
) -> Result<bool, MutationError> {
    let room_id = input.room_id;
    let (function, args, action, audit_filter, overlap) = match input.action.as_str() {
        "add_weekly" => {
            if input.rule_id.is_some() || input.on_date.is_some() || input.windows.is_some() {
                return Err(MutationError::Invalid);
            }
            let weekday = input
                .weekday
                .filter(|value| (1..=7).contains(value))
                .ok_or(MutationError::Invalid)?;
            let starts_at = parse_time(input.starts_at.as_deref().ok_or(MutationError::Invalid)?)?;
            let ends_at = parse_time(input.ends_at.as_deref().ok_or(MutationError::Invalid)?)?;
            if starts_at >= ends_at {
                return Err(MutationError::Invalid);
            }
            (
                "add_weekly_availability",
                vec![
                    Value::Int(tenant_id),
                    Value::Int(actor_id),
                    Value::Int(room_id),
                    Value::Int(weekday),
                    Value::Time(starts_at.clone()),
                    Value::Time(ends_at.clone()),
                ],
                "weekly_rule_added",
                AuditFilter::Weekday(weekday),
                Some((weekday, starts_at, ends_at)),
            )
        }
        "disable_weekly" => {
            if input.weekday.is_some()
                || input.starts_at.is_some()
                || input.ends_at.is_some()
                || input.on_date.is_some()
                || input.windows.is_some()
            {
                return Err(MutationError::Invalid);
            }
            let rule_id = input
                .rule_id
                .filter(|value| *value > 0)
                .ok_or(MutationError::Invalid)?;
            (
                "disable_weekly_availability",
                vec![
                    Value::Int(tenant_id),
                    Value::Int(actor_id),
                    Value::Int(room_id),
                    Value::Int(rule_id),
                ],
                "weekly_rule_disabled",
                AuditFilter::Rule(rule_id),
                None,
            )
        }
        "set_exception" => {
            if input.weekday.is_some()
                || input.starts_at.is_some()
                || input.ends_at.is_some()
                || input.rule_id.is_some()
            {
                return Err(MutationError::Invalid);
            }
            let date = parse_date(input.on_date.as_deref().ok_or(MutationError::Invalid)?)?;
            let windows = parse_windows(input.windows.ok_or(MutationError::Invalid)?)?;
            (
                "set_date_exception",
                vec![
                    Value::Int(tenant_id),
                    Value::Int(actor_id),
                    Value::Int(room_id),
                    Value::Date(date.clone()),
                    Value::Array(
                        windows
                            .into_iter()
                            .map(|(start, end)| {
                                Value::Tuple(vec![Value::Time(start), Value::Time(end)])
                            })
                            .collect(),
                    ),
                ],
                "date_exception_set",
                AuditFilter::Date(date),
                None,
            )
        }
        "clear_exception" => {
            if input.weekday.is_some()
                || input.starts_at.is_some()
                || input.ends_at.is_some()
                || input.rule_id.is_some()
                || input.windows.is_some()
            {
                return Err(MutationError::Invalid);
            }
            let date = parse_date(input.on_date.as_deref().ok_or(MutationError::Invalid)?)?;
            (
                "clear_date_exception",
                vec![
                    Value::Int(tenant_id),
                    Value::Int(actor_id),
                    Value::Int(room_id),
                    Value::Date(date.clone()),
                ],
                "date_exception_cleared",
                AuditFilter::Date(date),
                None,
            )
        }
        _ => return Err(MutationError::Invalid),
    };
    let db_error = |message: &str| DatabaseError {
        message: message.into(),
    };
    let audit_action = action.to_owned();
    let result = with_advisory_decision_transaction(
        database_url,
        &format!("calendar-manage:{tenant_id}:{room_id}"),
        |transaction| {
            let rooms = transaction.execute(&Query {
            sql: "SELECT id FROM booking_rooms WHERE tenant_id = :tenant_id AND id = :room_id FOR UPDATE".into(),
            params: vec![("tenant_id".into(), QueryValue::Int(tenant_id)), ("room_id".into(), QueryValue::Int(room_id))],
        })?;
            if rooms.rows.len() != 1 {
                return Err(db_error("calendar-schedule-denied"));
            }
            if let Some((weekday, start, end)) = overlap.as_ref() {
                let conflicts = transaction.execute(&Query {
                sql: "SELECT id FROM booking_weekly_rules WHERE tenant_id = :tenant_id AND room_id = :room_id AND weekday = :weekday AND enabled = true AND starts_at < :ends_at AND ends_at > :starts_at LIMIT 1".into(),
                params: vec![("tenant_id".into(), QueryValue::Int(tenant_id)), ("room_id".into(), QueryValue::Int(room_id)), ("weekday".into(), QueryValue::Int(*weekday)), ("starts_at".into(), QueryValue::Time(start.clone())), ("ends_at".into(), QueryValue::Time(end.clone()))],
            })?;
                if !conflicts.rows.is_empty() {
                    return Err(db_error("calendar-schedule-denied"));
                }
            }
            let before = audit_count(
                transaction,
                tenant_id,
                actor_id,
                room_id,
                &audit_action,
                &audit_filter,
            )?;
            let outcome = {
                let mut query = |query: &Query| {
                    transaction
                        .execute(query)
                        .map_err(|error| error.to_string())
                };
                execute_api_function_captured_with_transactional_query(
                    program,
                    function,
                    args,
                    VerifiedApiTransactionContext {
                        database_url,
                        grants,
                        policy,
                        tenant_id,
                    },
                    &mut query,
                )
            };
            let changed = match outcome.value {
                Some(Value::Result(Ok(value))) => match *value {
                    Value::Bool(changed) => changed,
                    _ => return Err(db_error("calendar-schedule-handler-failed")),
                },
                Some(Value::Result(Err(_))) => return Err(db_error("calendar-schedule-denied")),
                _ => return Err(db_error("calendar-schedule-handler-failed")),
            };
            let after = audit_count(
                transaction,
                tenant_id,
                actor_id,
                room_id,
                &audit_action,
                &audit_filter,
            )?;
            let expected = before + i64::from(changed);
            if after != expected {
                return Err(db_error("calendar-schedule-audit-failed"));
            }
            Ok(changed)
        },
    );
    match result {
        Ok(changed) => Ok(changed),
        Err(error) if error.message == "calendar-schedule-denied" => Err(MutationError::Denied),
        Err(_) => Err(MutationError::Unavailable),
    }
}

enum TokenAdminMutation {
    Issued { token_id: i64, token: String },
    Revoked(bool),
}

struct TokenAdminContext<'a> {
    program: &'a Program,
    database_url: &'a str,
    grants: Option<&'a HashSet<String>>,
    policy: Option<&'a RuntimePolicy>,
    tenant_id: i64,
}

fn mutate_token_admin(
    database_url: &str,
    program: &Program,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    tenant_id: i64,
    actor_id: i64,
    input: TokenAdminRequest,
) -> Result<TokenAdminMutation, MutationError> {
    let context = TokenAdminContext {
        program,
        database_url,
        grants,
        policy,
        tenant_id,
    };
    match input.action.as_str() {
        "issue" => {
            if input.token_id.is_some() {
                return Err(MutationError::Invalid);
            }
            let kind =
                TokenAdminKind::parse(input.token_kind.as_deref().ok_or(MutationError::Invalid)?)
                    .ok_or(MutationError::Invalid)?;
            let (subject_id, mut args) = match kind {
                TokenAdminKind::Booking | TokenAdminKind::Feed => {
                    if input.booking_id.is_some() {
                        return Err(MutationError::Invalid);
                    }
                    let room_id = input
                        .room_id
                        .filter(|value| *value > 0)
                        .ok_or(MutationError::Invalid)?;
                    (
                        room_id,
                        vec![
                            Value::Int(tenant_id),
                            Value::Int(actor_id),
                            Value::Int(room_id),
                        ],
                    )
                }
                TokenAdminKind::Cancellation | TokenAdminKind::Rescheduling => {
                    if input.room_id.is_some() {
                        return Err(MutationError::Invalid);
                    }
                    let booking_id = input
                        .booking_id
                        .filter(|value| *value > 0)
                        .ok_or(MutationError::Invalid)?;
                    (
                        booking_id,
                        vec![
                            Value::Int(tenant_id),
                            Value::Int(actor_id),
                            Value::Int(booking_id),
                        ],
                    )
                }
            };
            if matches!(kind, TokenAdminKind::Feed) {
                let lifetime = match input.feed_lifetime.as_deref() {
                    Some("request") => 900_000,
                    Some("subscription") => 2_592_000_000,
                    _ => return Err(MutationError::Invalid),
                };
                args.push(Value::Int(lifetime));
            } else if input.feed_lifetime.is_some() {
                return Err(MutationError::Invalid);
            }
            let result = with_advisory_decision_transaction(
                database_url,
                &format!(
                    "calendar-token-issue:{}:{tenant_id}:{subject_id}",
                    kind.family()
                ),
                |transaction| {
                    let outcome = call_token_admin_function(
                        transaction,
                        &context,
                        kind.issue_function(),
                        args,
                    )?;
                    let token = match outcome {
                        Value::Result(Ok(value)) => match *value {
                            Value::String(token) => token,
                            _ => return Err(token_db_error("calendar-token-handler-failed")),
                        },
                        Value::Result(Err(_)) => {
                            return Err(token_db_error("calendar-token-denied"))
                        }
                        _ => return Err(token_db_error("calendar-token-handler-failed")),
                    };
                    if token.len() != 72
                        || !token
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                    {
                        return Err(token_db_error("calendar-token-handler-failed"));
                    }
                    let digest = format!("{:x}", Sha256::digest(token.as_bytes()));
                    let token_rows = transaction.execute(&Query {
                        sql: format!(
                            "SELECT id FROM {} WHERE tenant_id = :tenant_id AND {} = :subject_id AND token_hash = :token_hash",
                            kind.table(),
                            kind.subject_column()
                        ),
                        params: vec![
                            ("tenant_id".into(), QueryValue::Int(tenant_id)),
                            ("subject_id".into(), QueryValue::Int(subject_id)),
                            ("token_hash".into(), QueryValue::String(digest.clone())),
                        ],
                    })?;
                    let [row] = token_rows.rows.as_slice() else {
                        return Err(token_db_error("calendar-token-audit-failed"));
                    };
                    let token_id = row
                        .first()
                        .and_then(|value| value.parse::<i64>().ok())
                        .filter(|value| *value > 0)
                        .ok_or_else(|| token_db_error("calendar-token-audit-failed"))?;
                    let actor_audits = transaction.execute(&Query {
                        sql: format!(
                            "SELECT COUNT(*) FROM {} WHERE tenant_id = :tenant_id AND actor_user_id = :actor_id AND token_id = :token_id AND action = 'issued'",
                            kind.actor_audit()
                        ),
                        params: vec![
                            ("tenant_id".into(), QueryValue::Int(tenant_id)),
                            ("actor_id".into(), QueryValue::Int(actor_id)),
                            ("token_id".into(), QueryValue::Int(token_id)),
                        ],
                    })?;
                    if result_count(&actor_audits) != Some(1) {
                        return Err(token_db_error("calendar-token-audit-failed"));
                    }
                    let base_audits = transaction.execute(&Query {
                        sql: format!(
                            "SELECT COUNT(*) FROM {} WHERE tenant_id = :tenant_id AND {} = :subject_id AND token_hash = :token_hash AND action = 'issued'",
                            kind.base_audit(),
                            kind.subject_column()
                        ),
                        params: vec![
                            ("tenant_id".into(), QueryValue::Int(tenant_id)),
                            ("subject_id".into(), QueryValue::Int(subject_id)),
                            ("token_hash".into(), QueryValue::String(digest)),
                        ],
                    })?;
                    if result_count(&base_audits) != Some(1) {
                        return Err(token_db_error("calendar-token-audit-failed"));
                    }
                    Ok(TokenAdminMutation::Issued { token_id, token })
                },
            );
            match result {
                Ok(mutation) => Ok(mutation),
                Err(error) if error.message == "calendar-token-denied" => {
                    Err(MutationError::Denied)
                }
                Err(_) => Err(MutationError::Unavailable),
            }
        }
        "revoke" => {
            if input.room_id.is_some()
                || input.booking_id.is_some()
                || input.feed_lifetime.is_some()
            {
                return Err(MutationError::Invalid);
            }
            let kind =
                TokenAdminKind::parse(input.token_kind.as_deref().ok_or(MutationError::Invalid)?)
                    .ok_or(MutationError::Invalid)?;
            let token_id = input
                .token_id
                .filter(|value| *value > 0)
                .ok_or(MutationError::Invalid)?;
            let result = with_advisory_decision_transaction(
                database_url,
                &format!(
                    "calendar-token-revoke:{}:{tenant_id}:{token_id}",
                    kind.family()
                ),
                |transaction| {
                    let before = token_admin_audit_count(
                        transaction,
                        tenant_id,
                        actor_id,
                        token_id,
                        "revoked",
                        kind,
                    )?;
                    let outcome = call_token_admin_function(
                        transaction,
                        &context,
                        kind.revoke_function(),
                        vec![
                            Value::Int(tenant_id),
                            Value::Int(actor_id),
                            Value::Int(token_id),
                        ],
                    )?;
                    let changed = match outcome {
                        Value::Result(Ok(value)) => match *value {
                            Value::Bool(changed) => changed,
                            _ => return Err(token_db_error("calendar-token-handler-failed")),
                        },
                        Value::Result(Err(_)) => {
                            return Err(token_db_error("calendar-token-denied"))
                        }
                        _ => return Err(token_db_error("calendar-token-handler-failed")),
                    };
                    let after = token_admin_audit_count(
                        transaction,
                        tenant_id,
                        actor_id,
                        token_id,
                        "revoked",
                        kind,
                    )?;
                    if after != before + i64::from(changed) {
                        return Err(token_db_error("calendar-token-audit-failed"));
                    }
                    if changed {
                        let state = transaction.execute(&Query {
                            sql: if matches!(kind, TokenAdminKind::Feed) {
                                format!(
                                    "SELECT token_hash, {}, revoked FROM {} WHERE tenant_id = :tenant_id AND id = :token_id",
                                    kind.subject_column(),
                                    kind.table()
                                )
                            } else {
                                format!(
                                    "SELECT token_hash, {}, consumed, revoked FROM {} WHERE tenant_id = :tenant_id AND id = :token_id",
                                    kind.subject_column(),
                                    kind.table()
                                )
                            },
                            params: vec![
                                ("tenant_id".into(), QueryValue::Int(tenant_id)),
                                ("token_id".into(), QueryValue::Int(token_id)),
                            ],
                        })?;
                        let [row] = state.rows.as_slice() else {
                            return Err(token_db_error("calendar-token-audit-failed"));
                        };
                        let (token_hash, subject_id, revoked, consumed) =
                            if matches!(kind, TokenAdminKind::Feed) && row.len() == 3 {
                                (
                                    row[0].clone(),
                                    row[1].parse::<i64>().map_err(|_| {
                                        token_db_error("calendar-token-audit-failed")
                                    })?,
                                    db_bool(&row[2]),
                                    false,
                                )
                            } else if row.len() == 4 {
                                (
                                    row[0].clone(),
                                    row[1].parse::<i64>().map_err(|_| {
                                        token_db_error("calendar-token-audit-failed")
                                    })?,
                                    db_bool(&row[3]),
                                    db_bool(&row[2]),
                                )
                            } else {
                                return Err(token_db_error("calendar-token-audit-failed"));
                            };
                        if !revoked || consumed {
                            return Err(token_db_error("calendar-token-audit-failed"));
                        }
                        let base_audits = transaction.execute(&Query {
                            sql: format!(
                                "SELECT COUNT(*) FROM {} WHERE tenant_id = :tenant_id AND {} = :subject_id AND token_hash = :token_hash AND action = 'revoked'",
                                kind.base_audit(),
                                kind.subject_column()
                            ),
                            params: vec![
                                ("tenant_id".into(), QueryValue::Int(tenant_id)),
                                ("subject_id".into(), QueryValue::Int(subject_id)),
                                ("token_hash".into(), QueryValue::String(token_hash)),
                            ],
                        })?;
                        if result_count(&base_audits) != Some(1) {
                            return Err(token_db_error("calendar-token-audit-failed"));
                        }
                    }
                    Ok(TokenAdminMutation::Revoked(changed))
                },
            );
            match result {
                Ok(mutation) => Ok(mutation),
                Err(error) if error.message == "calendar-token-denied" => {
                    Err(MutationError::Denied)
                }
                Err(_) => Err(MutationError::Unavailable),
            }
        }
        _ => Err(MutationError::Invalid),
    }
}

fn token_db_error(message: &str) -> DatabaseError {
    DatabaseError {
        message: message.into(),
    }
}

fn result_count(result: &zelyra_database::QueryResult) -> Option<i64> {
    result
        .rows
        .first()
        .and_then(|row| row.first())
        .and_then(|value| value.parse::<i64>().ok())
}

fn call_token_admin_function(
    transaction: &mut zelyra_database::DecisionTransaction<'_>,
    context: &TokenAdminContext<'_>,
    function: &str,
    args: Vec<Value>,
) -> Result<Value, DatabaseError> {
    let mut query = |query: &Query| {
        transaction
            .execute(query)
            .map_err(|error| error.to_string())
    };
    execute_api_function_captured_with_transactional_query(
        context.program,
        function,
        args,
        VerifiedApiTransactionContext {
            database_url: context.database_url,
            grants: context.grants,
            policy: context.policy,
            tenant_id: context.tenant_id,
        },
        &mut query,
    )
    .value
    .ok_or_else(|| token_db_error("calendar-token-handler-failed"))
}

fn token_admin_audit_count(
    transaction: &mut zelyra_database::DecisionTransaction<'_>,
    tenant_id: i64,
    actor_id: i64,
    token_id: i64,
    action: &str,
    kind: TokenAdminKind,
) -> Result<i64, DatabaseError> {
    let result = transaction.execute(&Query {
        sql: format!("SELECT COUNT(*) FROM {} WHERE tenant_id = :tenant_id AND actor_user_id = :actor_id AND token_id = :token_id AND action = :action", kind.actor_audit()),
        params: vec![
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            ("actor_id".into(), QueryValue::Int(actor_id)),
            ("token_id".into(), QueryValue::Int(token_id)),
            ("action".into(), QueryValue::String(action.into())),
        ],
    })?;
    result_count(&result).ok_or_else(|| DatabaseError {
        message: "calendar token audit count is invalid".into(),
    })
}

enum AuditFilter {
    Rule(i64),
    Weekday(i64),
    Date(String),
}

fn audit_count(
    transaction: &mut zelyra_database::DecisionTransaction<'_>,
    tenant_id: i64,
    actor_id: i64,
    room_id: i64,
    action: &str,
    filter: &AuditFilter,
) -> Result<i64, DatabaseError> {
    let (column, value) = match filter {
        AuditFilter::Rule(id) => ("rule_id", QueryValue::Int(*id)),
        AuditFilter::Weekday(day) => ("weekday", QueryValue::Int(*day)),
        AuditFilter::Date(date) => ("on_date", QueryValue::Date(date.clone())),
    };
    let result = transaction.execute(&Query {
        sql: format!("SELECT COUNT(*) FROM booking_schedule_audit WHERE tenant_id = :tenant_id AND actor_user_id = :actor_id AND room_id = :room_id AND action = :action AND {column} = :filter_value"),
        params: vec![("tenant_id".into(), QueryValue::Int(tenant_id)), ("actor_id".into(), QueryValue::Int(actor_id)), ("room_id".into(), QueryValue::Int(room_id)), ("action".into(), QueryValue::String(action.into())), ("filter_value".into(), value)],
    })?;
    result
        .rows
        .first()
        .and_then(|row| row.first())
        .and_then(|value| value.parse::<i64>().ok())
        .ok_or_else(|| DatabaseError {
            message: "calendar schedule audit count is invalid".into(),
        })
}

fn parse_time(value: &str) -> Result<String, MutationError> {
    let bytes = value.as_bytes();
    if !matches!(value.len(), 5 | 8)
        || bytes.get(2) != Some(&b':')
        || (value.len() == 8 && bytes.get(5) != Some(&b':'))
        || bytes
            .iter()
            .enumerate()
            .any(|(index, byte)| !matches!(index, 2 | 5) && !byte.is_ascii_digit())
    {
        return Err(MutationError::Invalid);
    }
    let time = NaiveTime::parse_from_str(value, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(value, "%H:%M:%S"))
        .map_err(|_| MutationError::Invalid)?;
    Ok(time.format("%H:%M:%S").to_string())
}

fn parse_date(value: &str) -> Result<String, MutationError> {
    let bytes = value.as_bytes();
    if value.len() != 10
        || bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || bytes
            .iter()
            .enumerate()
            .any(|(index, byte)| !matches!(index, 4 | 7) && !byte.is_ascii_digit())
    {
        return Err(MutationError::Invalid);
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| MutationError::Invalid)?;
    if !(1970..=2200).contains(&date.year()) {
        return Err(MutationError::Invalid);
    }
    Ok(date.format("%Y-%m-%d").to_string())
}

fn parse_windows(windows: Vec<ExceptionWindow>) -> Result<Vec<(String, String)>, MutationError> {
    if windows.len() > MAX_EXCEPTION_WINDOWS_PER_DATE {
        return Err(MutationError::Invalid);
    }
    let mut parsed = windows
        .into_iter()
        .map(|window| {
            let start = parse_time(&window.starts_at)?;
            let end = parse_time(&window.ends_at)?;
            if start >= end {
                return Err(MutationError::Invalid);
            }
            Ok((start, end))
        })
        .collect::<Result<Vec<_>, _>>()?;
    parsed.sort();
    if parsed.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return Err(MutationError::Invalid);
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example_program() -> Program {
        zelyra_parser::parse(
            &zelyra_lexer::lex(include_str!("../../examples/native_calendar_booking.zyl")).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn native_calendar_example_matches_the_authenticated_admin_contract() {
        let program = example_program();
        assert!(compatible_program(&program));
        let altered = include_str!("../../examples/native_calendar_booking.zyl")
            .replace("action: String(32)", "action: Int");
        let altered = zelyra_parser::parse(&zelyra_lexer::lex(&altered).unwrap()).unwrap();
        assert!(!compatible_program(&altered));
        let html = management_html();
        assert!(html.contains(MANAGE_UI_SCRIPT_PATH));
        assert!(html.contains("Weekly availability"));
        assert!(html.contains("Date override"));
        assert!(html.contains(MANAGE_TOKENS_UI_PATH));
        assert!(token_management_html().contains(MANAGE_TOKENS_SCRIPT_PATH));
        assert!(TOKEN_MANAGE_UI_SCRIPT.contains(MANAGE_TOKENS_PATH));
        assert!(TOKEN_MANAGE_UI_SCRIPT.contains("booking: \"booking\""));
        assert!(token_management_html().contains("value=\"booking\""));
        assert!(token_management_html().contains("value=\"cancellation\""));
        assert!(token_management_html().contains("value=\"rescheduling\""));
        assert!(token_management_html().contains("value=\"feed_request\""));
        assert!(token_management_html().contains("value=\"feed_subscription\""));
        let source = include_str!("../../examples/native_calendar_booking.zyl");
        for function in [
            "issue_booking_token_for_actor",
            "revoke_booking_token_by_id_for_actor",
            "issue_cancel_token_for_actor",
            "revoke_cancel_token_by_id_for_actor",
            "issue_reschedule_token_for_actor",
            "revoke_reschedule_token_by_id_for_actor",
            "issue_feed_token_for_actor",
            "revoke_feed_token_by_id_for_actor",
        ] {
            let renamed = source.replace(
                &format!("fn {function}("),
                &format!("fn renamed_{function}("),
            );
            let renamed = zelyra_parser::parse(&zelyra_lexer::lex(&renamed).unwrap()).unwrap();
            assert!(!compatible_program(&renamed), "{function}");
        }
    }

    #[test]
    fn token_admin_query_accepts_only_the_verified_tenant_selector() {
        assert!(admin_target_matches(MANAGE_TOKENS_PATH, MANAGE_TOKENS_PATH));
        assert!(admin_target_matches(
            &format!("{MANAGE_TOKENS_PATH}?tenant_id=7"),
            MANAGE_TOKENS_PATH
        ));
        assert!(!admin_target_matches(
            &format!("{MANAGE_TOKENS_PATH}?tenant_id=7&tenant_id=8"),
            MANAGE_TOKENS_PATH
        ));
        assert!(!admin_target_matches(
            &format!("{MANAGE_TOKENS_PATH}?room_id=7"),
            MANAGE_TOKENS_PATH
        ));
        assert!(!admin_target_matches(
            &format!("{MANAGE_TOKENS_PATH}/extra?tenant_id=7"),
            MANAGE_TOKENS_PATH
        ));
    }

    #[test]
    fn schedule_query_rejects_tenant_and_unknown_parameters() {
        assert_eq!(parse_room_query(MANAGE_SCHEDULE_PATH).unwrap(), None);
        assert_eq!(
            parse_room_query("/__zelyra/calendar/manage/schedule?room_id=7").unwrap(),
            Some(7)
        );
        assert_eq!(
            parse_room_query("/__zelyra/calendar/manage/schedule?tenant_id=9").unwrap(),
            None
        );
        assert!(
            parse_room_query("/__zelyra/calendar/manage/schedule?tenant_id=9&tenant_id=7").is_err()
        );
        assert!(
            parse_room_query("/__zelyra/calendar/manage/schedule?room_id=7&room_id=8").is_err()
        );
        assert!(parse_room_query("/__zelyra/calendar/manage/schedule?room_id=0").is_err());
    }

    #[test]
    fn date_and_time_windows_are_validated_and_non_overlapping() {
        assert!(parse_date("2026-02-29").is_err());
        assert_eq!(parse_time("09:30").unwrap(), "09:30:00");
        assert!(parse_windows(vec![
            ExceptionWindow {
                starts_at: "09:00".into(),
                ends_at: "11:00".into()
            },
            ExceptionWindow {
                starts_at: "10:00".into(),
                ends_at: "12:00".into()
            }
        ])
        .is_err());
        assert!(parse_windows(vec![
            ExceptionWindow {
                starts_at: "09:00".into(),
                ends_at: "11:00".into()
            },
            ExceptionWindow {
                starts_at: "11:00".into(),
                ends_at: "12:00".into()
            }
        ])
        .is_ok());
    }

    #[test]
    fn exception_window_limit_matches_the_native_schedule_contract() {
        let format_time = |seconds| {
            NaiveTime::from_num_seconds_from_midnight_opt(seconds, 0)
                .unwrap()
                .format("%H:%M:%S")
                .to_string()
        };
        let windows = (0..MAX_EXCEPTION_WINDOWS_PER_DATE)
            .map(|index| ExceptionWindow {
                starts_at: format_time((index * 2) as u32),
                ends_at: format_time((index * 2 + 1) as u32),
            })
            .collect();
        assert_eq!(parse_windows(windows).unwrap().len(), 1000);
        let too_many = std::iter::repeat_with(|| ExceptionWindow {
            starts_at: "09:00".into(),
            ends_at: "10:00".into(),
        })
        .take(MAX_EXCEPTION_WINDOWS_PER_DATE + 1)
        .collect();
        assert!(parse_windows(too_many).is_err());
    }

    #[test]
    fn schedule_requests_reject_unknown_and_action_inapplicable_fields() {
        assert!(serde_json::from_str::<WeeklyRuleRequest>(
            r#"{"action":"add_weekly","room_id":7,"weekday":1,"starts_at":"09:00","ends_at":"10:00","tenant_id":9}"#
        )
        .is_err());
        let request: WeeklyRuleRequest = serde_json::from_str(
            r#"{"action":"add_weekly","room_id":7,"weekday":1,"starts_at":"09:00","ends_at":"10:00","rule_id":99}"#,
        )
        .unwrap();
        assert!(matches!(
            mutate_schedule(
                "mariadb://nobody:nobody@127.0.0.1/unused",
                &example_program(),
                None,
                None,
                7,
                1,
                request,
            ),
            Err(MutationError::Invalid)
        ));

        let missing_windows: WeeklyRuleRequest = serde_json::from_str(
            r#"{"action":"set_exception","room_id":7,"on_date":"2026-02-28"}"#,
        )
        .unwrap();
        assert!(matches!(
            mutate_schedule(
                "mariadb://nobody:nobody@127.0.0.1/unused",
                &example_program(),
                None,
                None,
                7,
                1,
                missing_windows,
            ),
            Err(MutationError::Invalid)
        ));
    }
}
