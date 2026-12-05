//! Shared, deterministic standard-library operations used by AST and MIR runtimes.

use super::*;
use chrono::{
    Datelike, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Utc,
};

const MAX_CALENDAR_AVAILABILITY_DAYS: i64 = 366;
const MAX_CALENDAR_AVAILABILITY_RULES: usize = 1_000;
const MAX_CALENDAR_DATE_EXCEPTIONS: usize = 366;
const MAX_ICALENDAR_EVENTS: usize = 10_000;
const MAX_ICALENDAR_ATTENDEES: usize = 100;
const MAX_ICALENDAR_TEXT_BYTES: usize = 16 * 1024;
const MAX_ICALENDAR_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

fn builtin_error(span: Span, message: impl Into<String>) -> RuntimeError {
    RuntimeError {
        message: message.into(),
        span,
    }
}

pub fn is_pure_builtin(name: &str) -> bool {
    matches!(
        name,
        "assert"
            | "assert_eq"
            | "assert_ne"
            | "assert_ok"
            | "assert_err"
            | "verify_ledger_balance"
            | "einvoice_xml"
            | "einvoice_validate"
            | "redact"
            | "render_markdown"
            | "markdown_toc"
            | "Some"
            | "None"
            | "Ok"
            | "Err"
            | "len"
            | "csv_decode_result"
            | "csv_encode"
            | "decimal_scaled_result"
            | "format_scaled_result"
            | "decimal_quantize_result"
            | "append"
            | "array_replace_result"
            | "entries"
            | "get"
            | "contains"
            | "get_or"
            | "get_or_default"
            | "has_key"
            | "keys"
            | "values"
            | "map_remove"
            | "map_merge"
            | "map_increment"
            | "array_sum"
            | "avg"
            | "min_of"
            | "max_of"
            | "set"
            | "set_add"
            | "set_remove"
            | "set_union"
            | "set_intersection"
            | "set_difference"
            | "range"
            | "to_string"
            | "to_int"
            | "to_float"
            | "abs"
            | "min"
            | "max"
            | "clamp"
            | "sqrt"
            | "pow"
            | "floor"
            | "ceil"
            | "round"
            | "decimal"
            | "text_contains"
            | "text_trim"
            | "text_chars"
            | "text_to_lower"
            | "text_to_upper"
            | "text_ucfirst"
            | "text_starts_with"
            | "text_ends_with"
            | "text_replace"
            | "text_split"
            | "split"
            | "text_pad_left"
            | "text_pad_right"
            | "parse_bool"
            | "text_replace_result"
            | "text_split_result"
            | "text_trim_start"
            | "text_trim_end"
            | "text_is_blank"
            | "text_substring"
            | "text_index_of"
            | "text_repeat"
            | "text_is_empty"
            | "text_capitalize"
            | "parse_int"
            | "parse_decimal"
            | "parse_date"
            | "parse_time"
            | "parse_float"
            | "sort"
            | "sort_desc"
            | "reverse"
            | "slice"
            | "unique"
            | "chunk"
            | "flatten"
            | "concat"
            | "join"
            | "zip"
            | "dedup"
            | "date_add_days"
            | "date_diff_days"
            | "date"
            | "time"
            | "duration_ms"
            | "timestamp_add_result"
            | "timestamp_difference_result"
            | "resolve_local_datetime_result"
            | "calendar_free_windows_result"
            | "calendar_capacity_available_result"
            | "calendar_weighted_capacity_available_result"
            | "calendar_icalendar_result"
            | "calendar_icalendar_request_result"
            | "calendar_icalendar_cancel_result"
            | "calendar_weekly_windows_result"
            | "date_add_days_result"
            | "date_add_months_result"
            | "date_days_between_result"
            | "hash_sha256"
            | "base64_encode"
            | "base64_decode"
            | "url_encode"
            | "url_decode"
            | "is_ok"
            | "is_err"
            | "is_some"
            | "is_none"
            | "is_before"
            | "is_after"
    )
}

/// PHP 8.2+ `ucfirst` compatibility: uppercase an initial ASCII `a` through
/// `z` byte only. Non-ASCII leading characters and the remainder are unchanged.
pub(crate) fn text_ucfirst(text: &str) -> String {
    let Some(first) = text.as_bytes().first().copied() else {
        return String::new();
    };
    if !first.is_ascii_lowercase() {
        return text.to_owned();
    }
    let mut result = text.to_owned();
    result.replace_range(0..1, &char::from(first.to_ascii_uppercase()).to_string());
    result
}

pub fn execute_pure_builtin(
    name: &str,
    arguments: Vec<Value>,
    span: Span,
) -> Result<Value, RuntimeError> {
    match name {
        "date" | "time" | "duration_ms" => {
            let [value] = arguments.as_slice() else {
                return Err(builtin_error(span, format!("{name} expects exactly one argument")));
            };
            match (name, value) {
                ("date", Value::String(value)) if valid_date(value) => Ok(Value::Date(value.clone())),
                ("time", Value::String(value)) if valid_time(value) => Ok(Value::Time(value.clone())),
                ("duration_ms", Value::Int(value)) => Ok(Value::Duration(*value)),
                ("date" | "time", Value::String(value)) => Err(builtin_error(span, format!(
                    "{name} received invalid value `{value}`; expected {}",
                    if name == "date" { "YYYY-MM-DD" } else { "HH:MM:SS" }
                ))),
                _ => Err(builtin_error(span, format!("{name} expects {}, found {}",
                    if name == "duration_ms" { "Int" } else { "String" }, value.ty()))),
            }
        }
        "timestamp_add_result" | "timestamp_difference_result" => {
            let [left, right] = arguments.as_slice() else {
                return Err(builtin_error(span, format!("{name} expects two arguments and no type arguments")));
            };
            let result = match (name, left, right) {
                ("timestamp_add_result", Value::Timestamp(timestamp), Value::Duration(duration)) => timestamp
                    .checked_add(*duration)
                    .filter(|value| timestamp_bounds_millis().is_some_and(|(min, max)| (min..=max).contains(value)))
                    .map(Value::Timestamp)
                    .ok_or_else(|| "timestamp arithmetic is outside years 0001 through 9999".to_owned()),
                ("timestamp_difference_result", Value::Timestamp(end), Value::Timestamp(start)) => end
                    .checked_sub(*start).map(Value::Duration).ok_or_else(|| "timestamp difference overflow".to_owned()),
                ("timestamp_add_result", _, _) => Err("timestamp_add_result expects Timestamp and Duration".to_owned()),
                _ => Err("timestamp_difference_result expects two Timestamps".to_owned()),
            };
            Ok(Value::Result(result.map(Box::new).map_err(|message| Box::new(Value::String(message)))))
        }

        "calendar_free_windows_result" if arguments.len() == 5 => {
            let [Value::Timestamp(window_start), Value::Timestamp(window_end), Value::Array(busy), Value::Duration(buffer_before), Value::Duration(buffer_after)] = arguments.as_slice() else {
                return Err(builtin_error(
                    span,
                    "calendar_free_windows_result expects Timestamp, Timestamp, (Timestamp, Timestamp)[], Duration, and Duration",
                ));
            };
            let result = calendar_free_windows(
                *window_start,
                *window_end,
                busy,
                *buffer_before,
                *buffer_after,
            )
            .map(|windows| {
                Value::Array(
                    windows
                        .into_iter()
                        .map(|(start, end)| {
                            Value::Tuple(vec![Value::Timestamp(start), Value::Timestamp(end)])
                        })
                        .collect(),
                )
            });
            Ok(Value::Result(
                result
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "calendar_capacity_available_result" if arguments.len() == 5 => {
            let result = match arguments.as_slice() {
                [
                    Value::Timestamp(window_start),
                    Value::Timestamp(window_end),
                    Value::Array(busy),
                    Value::Int(capacity),
                    Value::Int(requested_units),
                ] => calendar_capacity_available(
                    *window_start,
                    *window_end,
                    busy,
                    *capacity,
                    *requested_units,
                    false,
                )
                .map(Value::Bool),
                [start, end, busy, capacity, requested] => Err(format!(
                    "calendar_capacity_available_result expects Timestamp, Timestamp, (Timestamp, Timestamp)[], Int capacity, and Int requested units; found {}, {}, {}, {}, {}",
                    start.ty(),
                    end.ty(),
                    busy.ty(),
                    capacity.ty(),
                    requested.ty()
                )),
                _ => unreachable!("the arity guard ensures five arguments"),
            };
            Ok(Value::Result(
                result
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "calendar_weighted_capacity_available_result" if arguments.len() == 5 => {
            let result = match arguments.as_slice() {
                [
                    Value::Timestamp(window_start),
                    Value::Timestamp(window_end),
                    Value::Array(busy),
                    Value::Int(capacity),
                    Value::Int(requested_units),
                ] => calendar_capacity_available(
                    *window_start,
                    *window_end,
                    busy,
                    *capacity,
                    *requested_units,
                    true,
                )
                .map(Value::Bool),
                [start, end, busy, capacity, requested] => Err(format!(
                    "calendar_weighted_capacity_available_result expects Timestamp, Timestamp, (Timestamp, Timestamp, Int)[], Int capacity, and Int requested units; found {}, {}, {}, {}, {}",
                    start.ty(),
                    end.ty(),
                    busy.ty(),
                    capacity.ty(),
                    requested.ty()
                )),
                _ => unreachable!("the arity guard ensures five arguments"),
            };
            Ok(Value::Result(
                result
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "calendar_icalendar_result" if arguments.len() == 2 => {
            let result = match arguments.as_slice() {
                [Value::Array(events), Value::Timestamp(generated_at)] => {
                    calendar_icalendar(events, *generated_at).map(Value::String)
                }
                [events, generated_at] => Err(format!(
                    "calendar_icalendar_result expects (String, Timestamp, Timestamp, String, String)[] and a generated-at Timestamp; found {} and {}",
                    events.ty(),
                    generated_at.ty()
                )),
                _ => unreachable!("the arity guard ensures two arguments"),
            };
            Ok(Value::Result(
                result
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "calendar_icalendar_request_result" | "calendar_icalendar_cancel_result"
            if arguments.len() == 2 =>
        {
            let cancellation = name == "calendar_icalendar_cancel_result";
            let result = match arguments.as_slice() {
                [Value::Array(events), Value::Timestamp(generated_at)] => {
                    calendar_icalendar_schedule(events, *generated_at, cancellation)
                        .map(Value::String)
                }
                [events, generated_at] => Err(format!(
                    "{name} expects (String, Timestamp, Timestamp, String, String, String, String[], Int)[] and a generated-at Timestamp; found {} and {}",
                    events.ty(),
                    generated_at.ty()
                )),
                _ => unreachable!("the arity guard ensures two arguments"),
            };
            Ok(Value::Result(
                result
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "calendar_weekly_windows_result" if arguments.len() == 6 => {
            let result = match arguments.as_slice() {
                [
                    Value::Timestamp(window_start),
                    Value::Timestamp(window_end),
                    Value::String(time_zone),
                    Value::Array(weekly_rules),
                    Value::Array(date_exceptions),
                    Value::String(policy),
                ] => calendar_weekly_windows(
                    *window_start,
                    *window_end,
                    time_zone,
                    weekly_rules,
                    date_exceptions,
                    policy,
                )
                .map(|windows| {
                    Value::Array(
                        windows
                            .into_iter()
                            .map(|(start, end)| {
                                Value::Tuple(vec![Value::Timestamp(start), Value::Timestamp(end)])
                            })
                            .collect(),
                    )
                }),
                [start, end, zone, rules, exceptions, policy] => Err(format!(
                    "calendar_weekly_windows_result expects Timestamp, Timestamp, String time zone, (Int, Time, Time)[], (Date, (Time, Time)[])[], and String policy; found {}, {}, {}, {}, {}, {}",
                    start.ty(),
                    end.ty(),
                    zone.ty(),
                    rules.ty(),
                    exceptions.ty(),
                    policy.ty()
                )),
                _ => unreachable!("the arity guard ensures six arguments"),
            };
            Ok(Value::Result(
                result
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "calendar_weekly_windows_result" => Err(builtin_error(
            span,
            "calendar_weekly_windows_result expects six arguments and no type arguments",
        )),
        "calendar_free_windows_result" => Err(builtin_error(
            span,
            "calendar_free_windows_result expects five arguments and no type arguments",
        )),
        "calendar_capacity_available_result" => Err(builtin_error(
            span,
            "calendar_capacity_available_result expects five arguments and no type arguments",
        )),
        "calendar_weighted_capacity_available_result" => Err(builtin_error(
            span,
            "calendar_weighted_capacity_available_result expects five arguments and no type arguments",
        )),
        "calendar_icalendar_result" => Err(builtin_error(
            span,
            "calendar_icalendar_result expects two arguments and no type arguments",
        )),
        "calendar_icalendar_request_result" | "calendar_icalendar_cancel_result" => {
            Err(builtin_error(
                span,
                format!("{name} expects two arguments and no type arguments"),
            ))
        }
        "resolve_local_datetime_result" if arguments.len() == 4 => {
            let result = match arguments.as_slice() {
                [Value::Date(date), Value::Time(time), Value::String(time_zone), Value::String(policy)] => {
                    resolve_local_datetime(date, time, time_zone, policy).map(Value::Timestamp)
                }
                [date, time, time_zone, policy] => Err(format!(
                    "resolve_local_datetime_result expects Date, Time, String time zone, and String policy; found {}, {}, {}, {}",
                    date.ty(),
                    time.ty(),
                    time_zone.ty(),
                    policy.ty()
                )),
                _ => unreachable!("the arity guard ensures four arguments"),
            };
            Ok(Value::Result(
                result
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "resolve_local_datetime_result" => Err(builtin_error(
            span,
            "resolve_local_datetime_result expects Date, Time, String time zone, String policy, and no type arguments",
        )),
        "render_markdown" if arguments.len() == 1 => match &arguments[0] {
            Value::String(source) => render_markdown(source)
                .map(Value::String)
                .map_err(|error| builtin_error(span, error)),
            other => Err(builtin_error(
                span,
                format!("render_markdown expects String, found {}", other.ty()),
            )),
        },
        "render_markdown" => Err(builtin_error(
            span,
            "render_markdown expects exactly one String and no type arguments",
        )),
        "markdown_toc" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::String(source), Value::String(label)] => markdown_toc(source, label)
                .map(Value::String)
                .map_err(|error| builtin_error(span, error)),
            [source, label] => Err(builtin_error(
                span,
                format!(
                    "markdown_toc expects String and String, found {} and {}",
                    source.ty(),
                    label.ty()
                ),
            )),
            _ => unreachable!("the arity guard ensures two arguments"),
        },
        "markdown_toc" => Err(builtin_error(
            span,
            "markdown_toc expects exactly two Strings and no type arguments",
        )),
        "assert" if (1..=2).contains(&arguments.len()) => match arguments.as_slice() {
            [Value::Bool(true)] | [Value::Bool(true), Value::String(_)] => Ok(Value::Unit),
            [Value::Bool(false)] => Err(builtin_error(span, "assertion failed")),
            [Value::Bool(false), Value::String(message)] => {
                Err(builtin_error(span, message.clone()))
            }
            [condition] | [condition, _] if !matches!(condition, Value::Bool(_)) => {
                Err(builtin_error(span, "`assert` expects a Bool condition"))
            }
            [_, message] if !matches!(message, Value::String(_)) => {
                Err(builtin_error(span, "`assert` message must be a String"))
            }
            _ => Err(builtin_error(
                span,
                "`assert` expects a Bool condition and an optional String message",
            )),
        },
        "assert" => Err(builtin_error(
            span,
            "`assert` expects a Bool condition and an optional String message",
        )),
        "assert_eq" | "assert_ne" if (2..=3).contains(&arguments.len()) => {
            let message = match arguments.get(2) {
                Some(Value::String(message)) => Some(message.clone()),
                Some(_) => {
                    return Err(builtin_error(
                        span,
                        format!("`{name}` message must be a String"),
                    ));
                }
                None => None,
            };
            let equal = arguments[0] == arguments[1];
            let passed = if name == "assert_eq" { equal } else { !equal };
            if passed {
                Ok(Value::Unit)
            } else {
                let op = if name == "assert_eq" { "==" } else { "!=" };
                Err(builtin_error(
                    span,
                    message.unwrap_or_else(|| {
                        format!(
                            "assertion failed: expected `{}` {op} `{}`",
                            arguments[0].output(),
                            arguments[1].output()
                        )
                    }),
                ))
            }
        }
        "assert_eq" | "assert_ne" => Err(builtin_error(
            span,
            format!("`{name}` expects two values and an optional String message"),
        )),
        "assert_ok" | "assert_err" if (1..=2).contains(&arguments.len()) => {
            let message = match arguments.get(1) {
                Some(Value::String(message)) => Some(message.clone()),
                Some(_) => {
                    return Err(builtin_error(
                        span,
                        format!("`{name}` message must be a String"),
                    ));
                }
                None => None,
            };
            match &arguments[0] {
                Value::Result(Ok(inner)) if name == "assert_ok" => Ok((**inner).clone()),
                Value::Result(Err(err)) if name == "assert_ok" => Err(builtin_error(
                    span,
                    message.unwrap_or_else(|| {
                        format!("assertion failed: expected Ok, found Err({})", err.output())
                    }),
                )),
                Value::Result(Err(inner)) if name == "assert_err" => Ok((**inner).clone()),
                Value::Result(Ok(val)) if name == "assert_err" => Err(builtin_error(
                    span,
                    message.unwrap_or_else(|| {
                        format!("assertion failed: expected Err, found Ok({})", val.output())
                    }),
                )),
                other => Err(builtin_error(
                    span,
                    format!("`{name}` expects Result, found {}", other.ty()),
                )),
            }
        }
        "assert_ok" | "assert_err" => Err(builtin_error(
            span,
            format!("`{name}` expects a Result and an optional String message"),
        )),
        "verify_ledger_balance" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Array(debits), Value::Array(credits)] => {
                let mut debit_sum: i128 = 0;
                for item in debits {
                    match item {
                        Value::Decimal(v) if *v >= 0 => {
                            debit_sum = debit_sum.checked_add(*v).ok_or_else(|| {
                                builtin_error(span, "verify_ledger_balance: debit sum overflow")
                            })?;
                        }
                        Value::Decimal(_) => {
                            return Ok(Value::Result(Err(Box::new(Value::String(
                                "verify_ledger_balance: negative debit entry is forbidden".into(),
                            )))));
                        }
                        other => {
                            return Err(builtin_error(
                                span,
                                format!(
                                    "verify_ledger_balance expects Decimal[], found {}",
                                    other.ty()
                                ),
                            ));
                        }
                    }
                }
                let mut credit_sum: i128 = 0;
                for item in credits {
                    match item {
                        Value::Decimal(v) if *v >= 0 => {
                            credit_sum = credit_sum.checked_add(*v).ok_or_else(|| {
                                builtin_error(span, "verify_ledger_balance: credit sum overflow")
                            })?;
                        }
                        Value::Decimal(_) => {
                            return Ok(Value::Result(Err(Box::new(Value::String(
                                "verify_ledger_balance: negative credit entry is forbidden".into(),
                            )))));
                        }
                        other => {
                            return Err(builtin_error(
                                span,
                                format!(
                                    "verify_ledger_balance expects Decimal[], found {}",
                                    other.ty()
                                ),
                            ));
                        }
                    }
                }
                if debit_sum == credit_sum {
                    Ok(Value::Result(Ok(Box::new(Value::Decimal(debit_sum)))))
                } else {
                    Ok(Value::Result(Err(Box::new(Value::String(
                        "ledger imbalance: sum(debit) != sum(credit)".into(),
                    )))))
                }
            }
            _ => Err(builtin_error(
                span,
                "verify_ledger_balance expects two Decimal[] arrays",
            )),
        },
        "verify_ledger_balance" => Err(builtin_error(
            span,
            "verify_ledger_balance expects exactly two Decimal[] arrays",
        )),
        "einvoice_xml" if arguments.len() == 8 => match arguments.as_slice() {
            [Value::String(inv), Value::String(date), Value::String(curr), Value::String(seller), Value::String(buyer), Value::Decimal(net), Value::Decimal(tax), Value::Decimal(gross)] => {
                match crate::einvoice::generate_en16931_xml(
                    inv, date, curr, seller, buyer, *net, *tax, *gross,
                ) {
                    Ok(xml) => Ok(Value::Result(Ok(Box::new(Value::String(xml))))),
                    Err(err) => Ok(Value::Result(Err(Box::new(Value::String(err))))),
                }
            }
            _ => Err(builtin_error(
                span,
                "einvoice_xml expects 5 Strings and 3 Decimals",
            )),
        },
        "einvoice_xml" => Err(builtin_error(span, "einvoice_xml expects 8 arguments")),
        "einvoice_validate" if arguments.len() == 1 => match &arguments[0] {
            Value::String(xml) => match crate::einvoice::validate_en16931_xml(xml) {
                Ok(valid) => Ok(Value::Result(Ok(Box::new(Value::Bool(valid))))),
                Err(err) => Ok(Value::Result(Err(Box::new(Value::String(err))))),
            },
            other => Err(builtin_error(
                span,
                format!("einvoice_validate expects String, found {}", other.ty()),
            )),
        },
        "einvoice_validate" => Err(builtin_error(
            span,
            "einvoice_validate expects exactly one String",
        )),
        "redact" if arguments.len() == 1 => match &arguments[0] {
            Value::String(_) => Ok(Value::String("[REDACTED]".into())),
            other => Err(builtin_error(
                span,
                format!("redact expects String, found {}", other.ty()),
            )),
        },
        "redact" => Err(builtin_error(span, "redact expects exactly one String")),
        "None" if arguments.is_empty() => Ok(Value::Option(None)),
        "Some" if arguments.len() == 1 => Ok(Value::Option(Some(Box::new(arguments[0].clone())))),
        "Ok" if arguments.len() == 1 => Ok(Value::Result(Ok(Box::new(arguments[0].clone())))),
        "Err" if arguments.len() == 1 => Ok(Value::Result(Err(Box::new(arguments[0].clone())))),
        "is_ok" | "is_err" if arguments.len() == 1 => match &arguments[0] {
            Value::Result(result) => Ok(Value::Bool(if name == "is_ok" {
                result.is_ok()
            } else {
                result.is_err()
            })),
            other => Err(builtin_error(
                span,
                format!("{name} expects Result, found {}", other.ty()),
            )),
        },
        "is_some" | "is_none" if arguments.len() == 1 => match &arguments[0] {
            Value::Option(option) => Ok(Value::Bool(if name == "is_some" {
                option.is_some()
            } else {
                option.is_none()
            })),
            other => Err(builtin_error(
                span,
                format!("{name} expects Option, found {}", other.ty()),
            )),
        },
        "is_before" | "is_after" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Date(left), Value::Date(right)] => {
                let left = zelyra_ast::temporal::date_epoch_days(left)
                    .ok_or_else(|| builtin_error(span, "invalid Date"))?;
                let right = zelyra_ast::temporal::date_epoch_days(right)
                    .ok_or_else(|| builtin_error(span, "invalid Date"))?;
                Ok(Value::Bool(if name == "is_before" {
                    left < right
                } else {
                    left > right
                }))
            }
            _ => Err(builtin_error(span, format!("{name} expects two Dates"))),
        },
        "date_add_days" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Date(date), Value::Int(days)] => zelyra_ast::temporal::date_epoch_days(date)
                .and_then(|start| start.checked_add(*days))
                .and_then(zelyra_ast::temporal::epoch_days_date)
                .map(Value::Date)
                .ok_or_else(|| {
                    builtin_error(span, "date arithmetic is outside years 0001 through 9999")
                }),
            _ => Err(builtin_error(span, "date_add_days expects Date and Int")),
        },
        "date_diff_days" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Date(start), Value::Date(end)] => zelyra_ast::temporal::date_epoch_days(end)
                .and_then(|end| {
                    zelyra_ast::temporal::date_epoch_days(start)
                        .and_then(|start| start.checked_sub(end))
                })
                .map(Value::Int)
                .ok_or_else(|| builtin_error(span, "date difference overflow")),
            _ => Err(builtin_error(span, "date_diff_days expects two Dates")),
        },
        "date_add_days_result" | "date_add_months_result" | "date_days_between_result"
            if arguments.len() == 2 =>
        {
            let result = if name == "date_add_days_result" {
                match arguments.as_slice() {
                    [Value::Date(date), Value::Int(days)] => {
                        zelyra_ast::temporal::date_epoch_days(date)
                            .and_then(|start| start.checked_add(*days))
                            .and_then(zelyra_ast::temporal::epoch_days_date)
                            .map(Value::Date)
                            .ok_or_else(|| {
                                "date arithmetic is outside years 0001 through 9999".to_owned()
                            })
                    }
                    _ => Err("date_add_days_result expects Date and Int".to_owned()),
                }
            } else if name == "date_add_months_result" {
                match arguments.as_slice() {
                    [Value::Date(date), Value::Int(months)] => {
                        zelyra_ast::temporal::date_add_months(date, *months)
                            .map(Value::Date)
                            .ok_or_else(|| {
                                "date arithmetic is outside years 0001 through 9999".to_owned()
                            })
                    }
                    _ => Err("date_add_months_result expects Date and Int".to_owned()),
                }
            } else {
                match arguments.as_slice() {
                    [Value::Date(start), Value::Date(end)] => {
                        zelyra_ast::temporal::date_epoch_days(end)
                            .and_then(|end| {
                                zelyra_ast::temporal::date_epoch_days(start)
                                    .and_then(|start| end.checked_sub(start))
                            })
                            .map(Value::Int)
                            .ok_or_else(|| "date difference overflow".to_owned())
                    }
                    _ => Err("date_days_between_result expects two Dates".to_owned()),
                }
            };
            Ok(Value::Result(
                result
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "hash_sha256" if arguments.len() == 1 => match &arguments[0] {
            Value::String(value) => {
                let mut hasher = Sha256::new();
                hasher.update(value.as_bytes());
                Ok(Value::String(format!("{:x}", hasher.finalize())))
            }
            _ => Err(builtin_error(span, "hash_sha256 expects a String")),
        },
        "base64_encode" if arguments.len() == 1 => match &arguments[0] {
            Value::String(value) => Ok(Value::String(base64_encode_bytes(value.as_bytes()))),
            _ => Err(builtin_error(span, "base64_encode expects a String")),
        },
        "base64_decode" if arguments.len() == 1 => match &arguments[0] {
            Value::String(value) => Ok(Value::Result(
                base64_decode_str(value)
                    .map(|decoded| Box::new(Value::String(decoded)))
                    .map_err(|error| Box::new(Value::String(error))),
            )),
            _ => Err(builtin_error(span, "base64_decode expects a String")),
        },
        "url_encode" if arguments.len() == 1 => match &arguments[0] {
            Value::String(value) => Ok(Value::String(url_encode_str(value))),
            _ => Err(builtin_error(span, "url_encode expects a String")),
        },
        "url_decode" if arguments.len() == 1 => match &arguments[0] {
            Value::String(value) => Ok(Value::Result(
                url_decode_str(value)
                    .map(|decoded| Box::new(Value::String(decoded)))
                    .map_err(|error| Box::new(Value::String(error))),
            )),
            _ => Err(builtin_error(span, "url_decode expects a String")),
        },
        "text_pad_left" | "text_pad_right" if arguments.len() == 3 => match arguments.as_slice() {
            [Value::String(text), Value::Int(target_len), Value::String(pad)] => {
                pad_text_to_codepoints(text, *target_len, pad, name == "text_pad_left")
                    .map(Value::String)
                    .map_err(|message| builtin_error(span, message))
            }
            _ => Err(builtin_error(
                span,
                format!("{name} expects String, Int, and String"),
            )),
        },
        "array_replace_result" => {
            if arguments.len() != 3 {
                return Err(builtin_error(
                    span,
                    "array_replace_result expects an array, Int index, and value",
                ));
            }
            let [Value::Array(values), Value::Int(index), replacement] = arguments.as_slice()
            else {
                return Err(builtin_error(
                    span,
                    "array_replace_result expects an array and Int index",
                ));
            };
            let result = match usize::try_from(*index) {
                Ok(index) => {
                    let mut updated = values.clone();
                    if let Some(slot) = updated.get_mut(index) {
                        *slot = replacement.clone();
                        Ok(Value::Array(updated))
                    } else {
                        Err("array_replace_result index is out of bounds".to_owned())
                    }
                }
                Err(_) => Err("array_replace_result index is out of bounds".to_owned()),
            };
            Ok(Value::Result(
                result
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "entries" => {
            if arguments.len() != 1 {
                return Err(builtin_error(span, "entries expects a Map"));
            }
            match &arguments[0] {
                Value::Map(entries) => Ok(Value::Array(
                    entries
                        .iter()
                        .map(|(key, value)| Value::Tuple(vec![key.clone(), value.clone()]))
                        .collect(),
                )),
                _ => Err(builtin_error(span, "entries expects a Map")),
            }
        }
        "zip" => {
            if arguments.len() != 2 {
                return Err(builtin_error(span, "zip expects two Arrays"));
            }
            match arguments.as_slice() {
                [Value::Array(left), Value::Array(right)] => Ok(Value::Array(
                    left.iter()
                        .zip(right)
                        .map(|(left, right)| Value::Tuple(vec![left.clone(), right.clone()]))
                        .collect(),
                )),
                _ => Err(builtin_error(span, "zip expects two Arrays")),
            }
        }
        "dedup" => {
            if arguments.len() != 1 {
                return Err(builtin_error(span, "dedup expects an Array"));
            }
            match &arguments[0] {
                Value::Array(values) => {
                    let mut unique = Vec::new();
                    for value in values {
                        if !unique.contains(value) {
                            unique.push(value.clone());
                        }
                    }
                    Ok(Value::Array(unique))
                }
                _ => Err(builtin_error(span, "dedup expects an Array")),
            }
        }
        "parse_bool" => {
            if arguments.len() != 1 {
                return Err(builtin_error(span, "parse_bool expects one String"));
            }
            match &arguments[0] {
                Value::String(text) => {
                    let parsed = match text.trim().to_ascii_lowercase().as_str() {
                        "true" | "1" => Ok(Value::Bool(true)),
                        "false" | "0" => Ok(Value::Bool(false)),
                        _ => Err(Value::String(format!("invalid boolean string: {text}"))),
                    };
                    Ok(Value::Result(parsed.map(Box::new).map_err(Box::new)))
                }
                _ => Err(builtin_error(span, "parse_bool expects a String")),
            }
        }
        "text_replace_result" => {
            if arguments.len() != 3 {
                return Err(builtin_error(
                    span,
                    "text_replace_result expects text, search, and replacement",
                ));
            }
            let [Value::String(text), Value::String(search), Value::String(replacement)] =
                arguments.as_slice()
            else {
                return Ok(Value::Result(Err(Box::new(Value::String(
                    "text_replace_result expects String arguments".into(),
                )))));
            };
            let result = if search.is_empty() {
                Err(Value::String(
                    "text_replace_result requires a non-empty search text".into(),
                ))
            } else {
                Ok(Value::String(text.replace(search, replacement)))
            };
            Ok(Value::Result(result.map(Box::new).map_err(Box::new)))
        }
        "text_split_result" => {
            if arguments.len() != 2 {
                return Err(builtin_error(
                    span,
                    "text_split_result expects text and separator",
                ));
            }
            let [Value::String(text), Value::String(separator)] = arguments.as_slice() else {
                return Ok(Value::Result(Err(Box::new(Value::String(
                    "text_split_result expects String arguments".into(),
                )))));
            };
            let result = if separator.is_empty() {
                Err(Value::String(
                    "text_split_result requires a non-empty separator".into(),
                ))
            } else {
                Ok(Value::Array(
                    text.split(separator)
                        .map(|part| Value::String(part.to_owned()))
                        .collect(),
                ))
            };
            Ok(Value::Result(result.map(Box::new).map_err(Box::new)))
        }
        "text_trim_start" | "text_trim_end" | "text_is_blank" => {
            if arguments.len() != 1 {
                return Err(builtin_error(span, format!("{name} expects one String")));
            }
            let Value::String(text) = &arguments[0] else {
                return Err(builtin_error(span, format!("{name} expects a String")));
            };
            match name {
                "text_trim_start" => Ok(Value::String(text.trim_start().to_owned())),
                "text_trim_end" => Ok(Value::String(text.trim_end().to_owned())),
                _ => Ok(Value::Bool(text.trim().is_empty())),
            }
        }
        "text_substring" => {
            if arguments.len() != 3 {
                return Err(builtin_error(
                    span,
                    "text_substring expects String, start, and length",
                ));
            }
            let [Value::String(text), Value::Int(start), Value::Int(length)] = arguments.as_slice()
            else {
                return Err(builtin_error(
                    span,
                    "text_substring expects String, Int, and Int",
                ));
            };
            let characters = text.chars().collect::<Vec<_>>();
            let start = usize::try_from((*start).max(0))
                .unwrap_or(usize::MAX)
                .min(characters.len());
            let length = usize::try_from((*length).max(0))
                .unwrap_or(usize::MAX)
                .min(characters.len() - start);
            Ok(Value::String(
                characters[start..start + length].iter().collect(),
            ))
        }
        "text_index_of" => {
            if arguments.len() != 2 {
                return Err(builtin_error(
                    span,
                    "text_index_of expects text and substring",
                ));
            }
            let [Value::String(text), Value::String(needle)] = arguments.as_slice() else {
                return Err(builtin_error(span, "text_index_of expects two Strings"));
            };
            Ok(Value::Option(text.find(needle).map(|byte_pos| {
                Box::new(Value::Int(text[..byte_pos].chars().count() as i64))
            })))
        }
        "text_repeat" => {
            if arguments.len() != 2 {
                return Err(builtin_error(span, "text_repeat expects text and count"));
            }
            let [Value::String(text), Value::Int(count)] = arguments.as_slice() else {
                return Err(builtin_error(span, "text_repeat expects String and Int"));
            };
            if *count < 0 {
                return Err(builtin_error(
                    span,
                    "text_repeat count must be non-negative",
                ));
            }
            if text.is_empty() || *count == 0 {
                return Ok(Value::String(String::new()));
            }
            let count = usize::try_from(*count).map_err(|_| {
                builtin_error(span, "text_repeat output exceeds the 16 MiB text limit")
            })?;
            let output_bytes = text.len().checked_mul(count);
            if output_bytes.is_none_or(|bytes| bytes > MAX_TEXT_BUILTIN_OUTPUT_BYTES) {
                return Err(builtin_error(
                    span,
                    "text_repeat output exceeds the 16 MiB text limit",
                ));
            }
            Ok(Value::String(text.repeat(count)))
        }
        "text_is_empty" => {
            if arguments.len() != 1 {
                return Err(builtin_error(span, "text_is_empty expects one String"));
            }
            match &arguments[0] {
                Value::String(text) => Ok(Value::Bool(text.is_empty())),
                other => Err(builtin_error(
                    span,
                    format!("text_is_empty expects String, found {}", other.ty()),
                )),
            }
        }
        "text_capitalize" => {
            if arguments.len() != 1 {
                return Err(builtin_error(span, "text_capitalize expects one String"));
            }
            match &arguments[0] {
                Value::String(text) => {
                    let mut chars = text.chars();
                    let capitalized = match chars.next() {
                        None => String::new(),
                        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    };
                    Ok(Value::String(capitalized))
                }
                other => Err(builtin_error(
                    span,
                    format!("text_capitalize expects String, found {}", other.ty()),
                )),
            }
        }
        "len" if arguments.len() == 1 => {
            let length = match &arguments[0] {
                Value::Array(values) | Value::Tuple(values) | Value::Set(values) => values.len(),
                Value::Map(entries) => entries.len(),
                Value::String(value) => value.chars().count(),
                Value::Bytes(value) => value.len(),
                other => {
                    return Err(builtin_error(
                        span,
                        format!("`len` does not support `{}`", other.ty()),
                    ));
                }
            };
            i64::try_from(length)
                .map(Value::Int)
                .map_err(|_| builtin_error(span, "collection length exceeds Int range"))
        }
        "csv_decode_result" if arguments.len() == 2 => {
            let [Value::String(source), Value::Char(delimiter)] = arguments.as_slice() else {
                return Err(builtin_error(
                    span,
                    "csv_decode_result expects a String and Char",
                ));
            };
            let decoded = super::csv::decode(source, *delimiter).map(|rows| {
                Value::Array(
                    rows.into_iter()
                        .map(|row| {
                            Value::Array(row.into_iter().map(Value::String).collect::<Vec<_>>())
                        })
                        .collect::<Vec<_>>(),
                )
            });
            Ok(Value::Result(
                decoded
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "csv_encode" if arguments.len() == 2 => {
            let [Value::Array(rows), Value::Char(delimiter)] = arguments.as_slice() else {
                return Err(builtin_error(
                    span,
                    "csv_encode expects String[][] rows and a Char",
                ));
            };
            let rows = rows
                .iter()
                .map(|row| match row {
                    Value::Array(fields) => fields
                        .iter()
                        .map(|field| match field {
                            Value::String(value) => Ok(value.clone()),
                            _ => Err("csv_encode expects String[][] rows".to_owned()),
                        })
                        .collect::<Result<Vec<_>, _>>(),
                    _ => Err("csv_encode expects String[][] rows".to_owned()),
                })
                .collect::<Result<Vec<_>, _>>();
            let encoded = rows
                .and_then(|rows| super::csv::encode(&rows, *delimiter))
                .map(Value::String);
            Ok(Value::Result(
                encoded
                    .map(Box::new)
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "decimal_scaled_result" if arguments.len() == 2 => {
            let [Value::String(source), Value::Int(scale)] = arguments.as_slice() else {
                return Err(builtin_error(
                    span,
                    "decimal_scaled_result expects a String and scale Int",
                ));
            };
            Ok(Value::Result(
                super::csv::decimal_to_scaled(source, *scale)
                    .map(|value| Box::new(Value::Int(value)))
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "format_scaled_result" if arguments.len() == 2 => {
            let [Value::Int(value), Value::Int(scale)] = arguments.as_slice() else {
                return Err(builtin_error(
                    span,
                    "format_scaled_result expects Int arguments",
                ));
            };
            Ok(Value::Result(
                super::csv::format_scaled(*value, *scale)
                    .map(|text| Box::new(Value::String(text)))
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "decimal_quantize_result" if arguments.len() == 3 => {
            let [Value::Decimal(value), Value::Int(scale), Value::String(mode)] =
                arguments.as_slice()
            else {
                return Ok(Value::Result(Err(Box::new(Value::String(
                    "decimal_quantize_result expects Decimal, Int, and String".into(),
                )))));
            };
            let result = u32::try_from(*scale)
                .map_err(|_| "decimal scale must be between 0 and 9".to_owned())
                .and_then(|scale| super::quantize_decimal(*value, scale, mode));
            Ok(Value::Result(
                result
                    .map(|value| Box::new(Value::Decimal(value)))
                    .map_err(|message| Box::new(Value::String(message))),
            ))
        }
        "append" if arguments.len() == 2 => {
            let mut arguments = arguments.into_iter();
            match (arguments.next(), arguments.next()) {
                (Some(Value::Array(mut items)), Some(value)) => {
                    items.push(value);
                    Ok(Value::Array(items))
                }
                (Some(other), Some(_)) => Err(builtin_error(
                    span,
                    format!("`append` expects Array, got `{}`", other.ty()),
                )),
                _ => unreachable!("arity checked by match guard"),
            }
        }
        "contains" if arguments.len() == 2 => {
            let [collection, searched] = arguments.as_slice() else {
                unreachable!("arity checked by match guard");
            };
            match collection {
                Value::Array(values) | Value::Set(values) => {
                    Ok(Value::Bool(values.contains(searched)))
                }
                Value::Map(entries) => {
                    Ok(Value::Bool(entries.iter().any(|(key, _)| key == searched)))
                }
                other => Err(builtin_error(
                    span,
                    format!("`contains` does not support `{}`", other.ty()),
                )),
            }
        }
        "get" if arguments.len() == 2 => {
            let [Value::Map(entries), key] = arguments.as_slice() else {
                return Err(builtin_error(span, "`get` expects a Map and one key"));
            };
            Ok(Value::Option(
                entries
                    .iter()
                    .find(|(existing, _)| existing == key)
                    .map(|(_, value)| Box::new(value.clone())),
            ))
        }
        "map_remove" if arguments.len() == 2 => match (&arguments[0], &arguments[1]) {
            (Value::Map(entries), key) => Ok(Value::Map(
                entries
                    .iter()
                    .filter(|(entry_key, _)| entry_key != key)
                    .cloned()
                    .collect(),
            )),
            (other, _) => Err(builtin_error(
                span,
                format!("map_remove expects a Map, found {}", other.ty()),
            )),
        },
        "get_or" | "get_or_default" if arguments.len() == 3 => {
            match (&arguments[0], &arguments[1], &arguments[2]) {
                (Value::Map(entries), key, fallback) => Ok(entries
                    .iter()
                    .find(|(entry_key, _)| entry_key == key)
                    .map(|(_, value)| value.clone())
                    .unwrap_or_else(|| fallback.clone())),
                (other, _, _) => Err(builtin_error(
                    span,
                    format!("{name} expects a Map, found {}", other.ty()),
                )),
            }
        }
        "has_key" if arguments.len() == 2 => match (&arguments[0], &arguments[1]) {
            (Value::Map(entries), key) => Ok(Value::Bool(
                entries.iter().any(|(entry_key, _)| entry_key == key),
            )),
            (other, _) => Err(builtin_error(
                span,
                format!("has_key expects a Map, found {}", other.ty()),
            )),
        },
        "keys" | "values" if arguments.len() == 1 => match &arguments[0] {
            Value::Map(entries) if name == "keys" => Ok(Value::Array(
                entries.iter().map(|(key, _)| key.clone()).collect(),
            )),
            Value::Map(entries) => Ok(Value::Array(
                entries.iter().map(|(_, value)| value.clone()).collect(),
            )),
            other => Err(builtin_error(
                span,
                format!("`{name}` expects a Map, found {}", other.ty()),
            )),
        },
        "map_merge" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Map(left), Value::Map(right)] => {
                let mut merged = left.clone();
                for (right_key, right_value) in right {
                    if let Some(position) = merged
                        .iter()
                        .position(|(left_key, _)| left_key == right_key)
                    {
                        merged[position] = (right_key.clone(), right_value.clone());
                    } else {
                        merged.push((right_key.clone(), right_value.clone()));
                    }
                }
                Ok(Value::Map(merged))
            }
            _ => Err(builtin_error(span, "map_merge expects two Maps")),
        },
        "map_increment" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Map(existing), key] => {
                let mut entries = existing.clone();
                let current = entries.iter().position(|(existing, _)| existing == key);
                let next = match current {
                    Some(index) => match &entries[index].1 {
                        Value::Int(value) => match value.checked_add(1) {
                            Some(next) => next,
                            None => {
                                return Ok(Value::Result(Err(Box::new(Value::String(
                                    "map counter overflow".into(),
                                )))));
                            }
                        },
                        other => {
                            return Err(builtin_error(
                                span,
                                format!("map_increment expects Int values, found {}", other.ty()),
                            ));
                        }
                    },
                    None => 1,
                };
                if let Some(index) = current {
                    entries[index].1 = Value::Int(next);
                } else {
                    entries.push((key.clone(), Value::Int(next)));
                }
                Ok(Value::Result(Ok(Box::new(Value::Map(entries)))))
            }
            _ => Err(builtin_error(span, "map_increment expects a Map and key")),
        },
        "array_sum" if arguments.len() == 1 => match &arguments[0] {
            Value::Array(items) if items.is_empty() => Ok(Value::Int(0)),
            Value::Array(items) => match &items[0] {
                Value::Int(_) => {
                    let mut sum = 0_i64;
                    for item in items {
                        if let Value::Int(value) = item {
                            sum = sum
                                .checked_add(*value)
                                .ok_or_else(|| builtin_error(span, "sum integer overflow"))?;
                        }
                    }
                    Ok(Value::Int(sum))
                }
                Value::Float(_) => {
                    let mut sum = 0.0_f64;
                    for item in items {
                        if let Value::Float(value) = item {
                            if !value.is_finite() {
                                return Err(builtin_error(
                                    span,
                                    "array_sum requires finite Float elements",
                                ));
                            }
                            sum += value;
                            if !sum.is_finite() {
                                return Err(builtin_error(span, "array_sum Float overflow"));
                            }
                        }
                    }
                    Ok(Value::Float(sum))
                }
                Value::Decimal(_) => {
                    let mut sum = 0_i128;
                    for item in items {
                        if let Value::Decimal(value) = item {
                            sum = sum
                                .checked_add(*value)
                                .ok_or_else(|| builtin_error(span, "sum decimal overflow"))?;
                        }
                    }
                    Ok(Value::Decimal(sum))
                }
                other => Err(builtin_error(
                    span,
                    format!("sum expects numbers, found {}", other.ty()),
                )),
            },
            other => Err(builtin_error(
                span,
                format!("sum expects array, found {}", other.ty()),
            )),
        },
        "avg" if arguments.len() == 1 => match &arguments[0] {
            Value::Array(items) if items.is_empty() => {
                Err(builtin_error(span, "avg of empty array is undefined"))
            }
            Value::Array(items) => {
                let count = items.len() as f64;
                match &items[0] {
                    Value::Int(_) => {
                        let mut sum = 0.0_f64;
                        for item in items {
                            if let Value::Int(value) = item {
                                sum += *value as f64;
                            }
                        }
                        Ok(Value::Float(sum / count))
                    }
                    Value::Float(_) => {
                        let mut sum = 0.0_f64;
                        for item in items {
                            if let Value::Float(value) = item {
                                if !value.is_finite() {
                                    return Err(builtin_error(
                                        span,
                                        "avg requires finite Float elements",
                                    ));
                                }
                                sum += value;
                                if !sum.is_finite() {
                                    return Err(builtin_error(span, "avg Float overflow"));
                                }
                            }
                        }
                        Ok(Value::Float(sum / count))
                    }
                    Value::Decimal(_) => {
                        let mut sum = 0_i128;
                        for item in items {
                            if let Value::Decimal(value) = item {
                                sum = sum
                                    .checked_add(*value)
                                    .ok_or_else(|| builtin_error(span, "avg decimal overflow"))?;
                            }
                        }
                        Ok(Value::Decimal(sum / items.len() as i128))
                    }
                    other => Err(builtin_error(
                        span,
                        format!("avg expects numbers, found {}", other.ty()),
                    )),
                }
            }
            other => Err(builtin_error(
                span,
                format!("avg expects array, found {}", other.ty()),
            )),
        },
        "min_of" | "max_of" if arguments.len() == 1 => match &arguments[0] {
            Value::Array(items) if items.is_empty() => Ok(Value::Option(None)),
            Value::Array(items) => {
                if items
                    .iter()
                    .any(|item| matches!(item, Value::Float(value) if !value.is_finite()))
                {
                    return Err(builtin_error(
                        span,
                        format!("{name} requires finite Float elements"),
                    ));
                }
                let mut best = items[0].clone();
                for item in &items[1..] {
                    let replace = match (&best, item) {
                        (Value::Int(left), Value::Int(right)) => {
                            if name == "min_of" {
                                right < left
                            } else {
                                right > left
                            }
                        }
                        (Value::UInt(left), Value::UInt(right)) => {
                            if name == "min_of" {
                                right < left
                            } else {
                                right > left
                            }
                        }
                        (Value::Float(left), Value::Float(right)) => {
                            if name == "min_of" {
                                right < left
                            } else {
                                right > left
                            }
                        }
                        (Value::Decimal(left), Value::Decimal(right)) => {
                            if name == "min_of" {
                                right < left
                            } else {
                                right > left
                            }
                        }
                        (Value::String(left), Value::String(right)) => {
                            if name == "min_of" {
                                right < left
                            } else {
                                right > left
                            }
                        }
                        _ => false,
                    };
                    if replace {
                        best = item.clone();
                    }
                }
                Ok(Value::Option(Some(Box::new(best))))
            }
            other => Err(builtin_error(
                span,
                format!("{name} expects array, found {}", other.ty()),
            )),
        },
        "set" if arguments.len() == 1 => match arguments.into_iter().next() {
            Some(Value::Array(mut values)) => {
                values.sort_by_key(Value::output);
                values.dedup();
                Ok(Value::Set(values))
            }
            Some(other) => Err(builtin_error(
                span,
                format!("set expects an array, found {}", other.ty()),
            )),
            None => unreachable!("arity checked by match guard"),
        },
        "set_add" | "set_remove" if arguments.len() == 2 => {
            let [collection, element] = arguments.as_slice() else {
                unreachable!("arity checked by match guard");
            };
            let Value::Set(existing) = collection else {
                return Err(builtin_error(
                    span,
                    format!("{name} expects a Set, found {}", collection.ty()),
                ));
            };
            let mut values = existing.clone();
            if name == "set_add" {
                if !values.contains(element) {
                    values.push(element.clone());
                }
            } else {
                values.retain(|value| value != element);
            }
            values.sort_by_key(Value::output);
            values.dedup();
            Ok(Value::Set(values))
        }
        "set_union" | "set_intersection" | "set_difference" if arguments.len() == 2 => {
            match arguments.as_slice() {
                [Value::Set(left), Value::Set(right)] => {
                    let result = match name {
                        "set_union" => {
                            let mut values = left.clone();
                            for item in right {
                                if !values.contains(item) {
                                    values.push(item.clone());
                                }
                            }
                            values
                        }
                        "set_intersection" => left
                            .iter()
                            .filter(|item| right.contains(item))
                            .cloned()
                            .collect(),
                        _ => left
                            .iter()
                            .filter(|item| !right.contains(item))
                            .cloned()
                            .collect(),
                    };
                    Ok(Value::Set(result))
                }
                _ => Err(builtin_error(span, format!("{name} expects two Sets"))),
            }
        }
        "range" if (2..=3).contains(&arguments.len()) => {
            let (Value::Int(start), Value::Int(end)) = (&arguments[0], &arguments[1]) else {
                return Err(builtin_error(span, "`range` expects Int bounds"));
            };
            let step = match arguments.get(2) {
                Some(Value::Int(step)) => *step,
                Some(other) => {
                    return Err(builtin_error(
                        span,
                        format!("`range` step must be Int, got `{}`", other.ty()),
                    ));
                }
                None => 1,
            };
            if step == 0 {
                return Err(builtin_error(span, "`range` step must not be zero"));
            }
            let mut values = Vec::new();
            let mut current = *start;
            let before_end = |value: i64| if step > 0 { value < *end } else { value > *end };
            while before_end(current) {
                if values.len() >= 1_000_000 {
                    return Err(builtin_error(
                        span,
                        "`range` exceeds the 1,000,000 item limit",
                    ));
                }
                values.push(Value::Int(current));
                let Some(next) = current.checked_add(step) else {
                    break;
                };
                current = next;
            }
            Ok(Value::Array(values))
        }
        "sort" | "sort_desc" if arguments.len() == 1 => match &arguments[0] {
            Value::Array(items) => {
                let mut items = items.clone();
                items.sort_by(|left, right| {
                    let ordering = match (left, right) {
                        (Value::Int(left), Value::Int(right)) => left.cmp(right),
                        (Value::UInt(left), Value::UInt(right)) => left.cmp(right),
                        (Value::Float(left), Value::Float(right)) => {
                            left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal)
                        }
                        (Value::Decimal(left), Value::Decimal(right)) => left.cmp(right),
                        (Value::String(left), Value::String(right)) => left.cmp(right),
                        _ => std::cmp::Ordering::Equal,
                    };
                    if name == "sort_desc" {
                        ordering.reverse()
                    } else {
                        ordering
                    }
                });
                Ok(Value::Array(items))
            }
            other => Err(builtin_error(
                span,
                format!("{name} expects array, found {}", other.ty()),
            )),
        },
        "reverse" if arguments.len() == 1 => match &arguments[0] {
            Value::Array(items) => {
                let mut items = items.clone();
                items.reverse();
                Ok(Value::Array(items))
            }
            other => Err(builtin_error(
                span,
                format!("reverse expects array, found {}", other.ty()),
            )),
        },
        "unique" if arguments.len() == 1 => match &arguments[0] {
            Value::Array(items) => {
                let mut unique = Vec::new();
                for item in items {
                    if !unique.iter().any(|existing| existing == item) {
                        unique.push(item.clone());
                    }
                }
                Ok(Value::Array(unique))
            }
            other => Err(builtin_error(
                span,
                format!("unique expects array, found {}", other.ty()),
            )),
        },
        "chunk" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Array(items), Value::Int(size)] if *size > 0 => {
                let size = usize::try_from(*size)
                    .map_err(|_| builtin_error(span, "chunk size exceeds platform limit"))?;
                Ok(Value::Array(
                    items
                        .chunks(size)
                        .map(|chunk| Value::Array(chunk.to_vec()))
                        .collect(),
                ))
            }
            [Value::Array(_), Value::Int(_)] => {
                Err(builtin_error(span, "chunk size must be greater than zero"))
            }
            _ => Err(builtin_error(span, "chunk expects array and Int size")),
        },
        "flatten" if arguments.len() == 1 => match &arguments[0] {
            Value::Array(items) => {
                let mut flattened = Vec::new();
                for item in items {
                    match item {
                        Value::Array(nested) => flattened.extend(nested.iter().cloned()),
                        other => {
                            return Err(builtin_error(
                                span,
                                format!(
                                    "flatten expects array of arrays, found element of type {}",
                                    other.ty()
                                ),
                            ));
                        }
                    }
                }
                Ok(Value::Array(flattened))
            }
            other => Err(builtin_error(
                span,
                format!("flatten expects array, found {}", other.ty()),
            )),
        },
        "slice" if arguments.len() == 3 => match arguments.as_slice() {
            [Value::Array(items), Value::Int(start), Value::Int(length)] => {
                if *start < 0 || *length < 0 {
                    return Err(builtin_error(span, "slice indices must be non-negative"));
                }
                let start = *start as usize;
                let length = *length as usize;
                if start > items.len() {
                    return Ok(Value::Array(Vec::new()));
                }
                let end = start.saturating_add(length).min(items.len());
                Ok(Value::Array(items[start..end].to_vec()))
            }
            _ => Err(builtin_error(
                span,
                "slice expects array, Int start, and Int length",
            )),
        },
        "concat" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Array(left), Value::Array(right)] => {
                let mut values = left.clone();
                values.extend(right.iter().cloned());
                Ok(Value::Array(values))
            }
            _ => Err(builtin_error(span, "concat expects two arrays")),
        },
        "join" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Array(items), Value::String(delimiter)] => Ok(Value::String(
                items
                    .iter()
                    .map(Value::output)
                    .collect::<Vec<_>>()
                    .join(delimiter),
            )),
            _ => Err(builtin_error(
                span,
                "join expects array and String delimiter",
            )),
        },
        "to_string" if arguments.len() == 1 => Ok(Value::String(arguments[0].output())),
        "abs" if arguments.len() == 1 => match &arguments[0] {
            Value::Int(value) => value
                .checked_abs()
                .map(Value::Int)
                .ok_or_else(|| builtin_error(span, "Int overflow in abs")),
            Value::Float(value) if value.is_finite() => Ok(Value::Float(value.abs())),
            Value::Float(_) => Err(builtin_error(span, "abs requires a finite Float")),
            Value::Decimal(value) => value
                .checked_abs()
                .map(Value::Decimal)
                .ok_or_else(|| builtin_error(span, "Decimal overflow in abs")),
            other => Err(builtin_error(
                span,
                format!("abs expects numeric value, found {}", other.ty()),
            )),
        },
        "clamp" if arguments.len() == 3 => {
            let [value, minimum, maximum] = arguments.as_slice() else {
                unreachable!("arity checked by match guard");
            };
            match (value, minimum, maximum) {
                (Value::Int(value), Value::Int(minimum), Value::Int(maximum)) => {
                    if minimum > maximum {
                        return Err(builtin_error(span, "clamp minimum must not exceed maximum"));
                    }
                    Ok(Value::Int(*value.max(minimum).min(maximum)))
                }
                (Value::UInt(value), Value::UInt(minimum), Value::UInt(maximum)) => {
                    if minimum > maximum {
                        return Err(builtin_error(span, "clamp minimum must not exceed maximum"));
                    }
                    Ok(Value::UInt(*value.max(minimum).min(maximum)))
                }
                (Value::Float(value), Value::Float(minimum), Value::Float(maximum))
                    if value.is_finite() && minimum.is_finite() && maximum.is_finite() =>
                {
                    if minimum > maximum {
                        return Err(builtin_error(span, "clamp minimum must not exceed maximum"));
                    }
                    Ok(Value::Float(value.max(*minimum).min(*maximum)))
                }
                (Value::Float(_), Value::Float(_), Value::Float(_)) => {
                    Err(builtin_error(span, "clamp requires finite Float arguments"))
                }
                (Value::Decimal(value), Value::Decimal(minimum), Value::Decimal(maximum)) => {
                    if minimum > maximum {
                        return Err(builtin_error(span, "clamp minimum must not exceed maximum"));
                    }
                    Ok(Value::Decimal(*value.max(minimum).min(maximum)))
                }
                _ => Err(builtin_error(
                    span,
                    "clamp expects matching numeric arguments",
                )),
            }
        }
        "min" | "max" if arguments.len() == 2 => {
            let [left, right] = arguments.as_slice() else {
                unreachable!("arity checked by match guard");
            };
            match (left, right) {
                (Value::Int(left), Value::Int(right)) => Ok(Value::Int(if name == "min" {
                    *left.min(right)
                } else {
                    *left.max(right)
                })),
                (Value::UInt(left), Value::UInt(right)) => Ok(Value::UInt(if name == "min" {
                    *left.min(right)
                } else {
                    *left.max(right)
                })),
                (Value::Float(left), Value::Float(right))
                    if left.is_finite() && right.is_finite() =>
                {
                    Ok(Value::Float(if name == "min" {
                        left.min(*right)
                    } else {
                        left.max(*right)
                    }))
                }
                (Value::Float(_), Value::Float(_)) => Err(builtin_error(
                    span,
                    format!("{name} requires finite Float arguments"),
                )),
                (Value::Decimal(left), Value::Decimal(right)) => {
                    Ok(Value::Decimal(if name == "min" {
                        *left.min(right)
                    } else {
                        *left.max(right)
                    }))
                }
                (Value::String(left), Value::String(right)) => {
                    let selected =
                        if (name == "min" && left <= right) || (name == "max" && left >= right) {
                            left.clone()
                        } else {
                            right.clone()
                        };
                    Ok(Value::String(selected))
                }
                _ => Err(builtin_error(
                    span,
                    format!("{name} expects matching numeric or String arguments"),
                )),
            }
        }
        "decimal" if arguments.len() == 1 => match &arguments[0] {
            Value::String(source) => {
                zelyra_ast::decimal::parse_scaled(source, zelyra_ast::decimal::SCALE_DIGITS)
                    .map(Value::Decimal)
                    .ok_or_else(|| {
                        builtin_error(
                            span,
                            "decimal expects a base-10 value with at most 9 fractional digits",
                        )
                    })
            }
            other => Err(builtin_error(
                span,
                format!("decimal expects String, found {}", other.ty()),
            )),
        },
        "sqrt" if arguments.len() == 1 => match &arguments[0] {
            Value::Float(value) if value.is_finite() && *value >= 0.0 => {
                Ok(Value::Float(value.sqrt()))
            }
            Value::Float(_) => Err(builtin_error(
                span,
                "sqrt requires a finite non-negative Float",
            )),
            other => Err(builtin_error(
                span,
                format!("sqrt expects Float, found {}", other.ty()),
            )),
        },
        "pow" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Float(base), Value::Float(exponent)] => {
                let result = base.powf(*exponent);
                if !base.is_finite() || !exponent.is_finite() || !result.is_finite() {
                    Err(builtin_error(
                        span,
                        "pow is undefined or outside the finite Float range",
                    ))
                } else {
                    Ok(Value::Float(result))
                }
            }
            _ => Err(builtin_error(span, "pow expects Float arguments")),
        },
        "floor" | "ceil" if arguments.len() == 1 => match &arguments[0] {
            Value::Float(value) if value.is_finite() => Ok(Value::Float(if name == "floor" {
                value.floor()
            } else {
                value.ceil()
            })),
            Value::Float(_) => Err(builtin_error(
                span,
                format!("{name} requires a finite Float"),
            )),
            other => Err(builtin_error(
                span,
                format!("{name} expects Float, found {}", other.ty()),
            )),
        },
        "round" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::Float(value), Value::Int(places)] => {
                if !value.is_finite() {
                    return Err(builtin_error(span, "round requires a finite Float"));
                }
                if !(-15..=15).contains(places) {
                    return Err(builtin_error(
                        span,
                        "round decimal places must be between -15 and 15",
                    ));
                }
                let factor = (10.0_f64).powi(*places as i32);
                let rounded = (value * factor).round() / factor;
                if !rounded.is_finite() {
                    Err(builtin_error(
                        span,
                        "round result is outside the finite Float range",
                    ))
                } else {
                    Ok(Value::Float(rounded))
                }
            }
            _ => Err(builtin_error(span, "round expects Float and Int")),
        },
        "text_contains" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::String(text), Value::String(search)] => Ok(Value::Bool(text.contains(search))),
            _ => Err(builtin_error(
                span,
                "text_contains expects String arguments",
            )),
        },
        "text_trim" if arguments.len() == 1 => match &arguments[0] {
            Value::String(text) => Ok(Value::String(text.trim().to_owned())),
            _ => Err(builtin_error(span, "text_trim expects a String")),
        },
        "text_chars" if arguments.len() == 1 => match &arguments[0] {
            Value::String(text) => Ok(Value::Array(
                text.chars()
                    .map(|character| Value::String(character.to_string()))
                    .collect(),
            )),
            _ => Err(builtin_error(span, "text_chars expects a String")),
        },
        "text_to_lower" if arguments.len() == 1 => match &arguments[0] {
            Value::String(text) => Ok(Value::String(text.to_lowercase())),
            _ => Err(builtin_error(span, "text_to_lower expects a String")),
        },
        "text_to_upper" if arguments.len() == 1 => match &arguments[0] {
            Value::String(text) => Ok(Value::String(text.to_uppercase())),
            _ => Err(builtin_error(span, "text_to_upper expects a String")),
        },
        "text_ucfirst" if arguments.len() == 1 => match &arguments[0] {
            Value::String(text) => Ok(Value::String(text_ucfirst(text))),
            _ => Err(builtin_error(span, "text_ucfirst expects a String")),
        },
        "text_starts_with" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::String(text), Value::String(prefix)] => {
                Ok(Value::Bool(text.starts_with(prefix)))
            }
            _ => Err(builtin_error(span, "text_starts_with expects two Strings")),
        },
        "text_ends_with" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::String(text), Value::String(suffix)] => Ok(Value::Bool(text.ends_with(suffix))),
            _ => Err(builtin_error(span, "text_ends_with expects two Strings")),
        },
        "text_replace" if arguments.len() == 3 => match arguments.as_slice() {
            [Value::String(text), Value::String(search), Value::String(replacement)] => {
                Ok(Value::String(text.replace(search, replacement)))
            }
            _ => Err(builtin_error(span, "text_replace expects three Strings")),
        },
        "text_split" | "split" if arguments.len() == 2 => match arguments.as_slice() {
            [Value::String(text), Value::String(delimiter)] => Ok(Value::Array(
                text.split(delimiter)
                    .map(|part| Value::String(part.to_owned()))
                    .collect(),
            )),
            _ => Err(builtin_error(span, format!("{name} expects two Strings"))),
        },
        "parse_int" if arguments.len() == 1 => match &arguments[0] {
            Value::String(text) => match text.trim().parse::<i64>() {
                Ok(parsed) => Ok(Value::Result(Ok(Box::new(Value::Int(parsed))))),
                Err(_) => Ok(Value::Result(Err(Box::new(Value::String(format!(
                    "invalid integer: {text}"
                )))))),
            },
            _ => Err(builtin_error(span, "parse_int expects a String")),
        },
        "parse_decimal" if arguments.len() == 1 => match &arguments[0] {
            Value::String(text) => {
                match zelyra_ast::decimal::parse_scaled(text, zelyra_ast::decimal::SCALE_DIGITS) {
                    Some(value) => Ok(Value::Result(Ok(Box::new(Value::Decimal(value))))),
                    None => Ok(Value::Result(Err(Box::new(Value::String(format!(
                        "invalid decimal: {text}"
                    )))))),
                }
            }
            _ => Err(builtin_error(span, "parse_decimal expects a String")),
        },
        "parse_date" if arguments.len() == 1 => match &arguments[0] {
            Value::String(text) => {
                if zelyra_ast::temporal::valid_date(text) {
                    Ok(Value::Result(Ok(Box::new(Value::Date(text.clone())))))
                } else {
                    Ok(Value::Result(Err(Box::new(Value::String(format!(
                        "invalid date: {text}"
                    ))))))
                }
            }
            _ => Err(builtin_error(span, "parse_date expects a String")),
        },
        "parse_time" if arguments.len() == 1 => match &arguments[0] {
            Value::String(text) => {
                if zelyra_ast::temporal::valid_time(text) {
                    Ok(Value::Result(Ok(Box::new(Value::Time(text.clone())))))
                } else {
                    Ok(Value::Result(Err(Box::new(Value::String(format!(
                        "invalid time: {text}"
                    ))))))
                }
            }
            _ => Err(builtin_error(span, "parse_time expects a String")),
        },
        "to_float" if arguments.len() == 1 => match &arguments[0] {
            Value::Float(value) if value.is_finite() => Ok(Value::Float(*value)),
            Value::Float(_) => Err(builtin_error(span, "to_float requires a finite value")),
            Value::Int(value) => Ok(Value::Float(*value as f64)),
            Value::UInt(value) => Ok(Value::Float(*value as f64)),
            Value::String(value) => match value.trim().parse::<f64>() {
                Ok(parsed) if parsed.is_finite() => Ok(Value::Float(parsed)),
                Err(_) => Err(builtin_error(
                    span,
                    format!("to_float cannot convert `{value}` to Float"),
                )),
                Ok(_) => Err(builtin_error(
                    span,
                    format!("to_float cannot convert `{value}` to a finite Float"),
                )),
            },
            other => Err(builtin_error(
                span,
                format!("to_float cannot convert {} to Float", other.ty()),
            )),
        },
        "to_int" if arguments.len() == 1 => match &arguments[0] {
            Value::Int(value) => Ok(Value::Int(*value)),
            Value::UInt(value) => i64::try_from(*value).map(Value::Int).map_err(|_| {
                builtin_error(span, format!("to_int cannot convert `{value}` to Int"))
            }),
            Value::Float(value)
                if value.is_finite()
                    && *value >= i64::MIN as f64
                    && *value < -(i64::MIN as f64) =>
            {
                Ok(Value::Int(*value as i64))
            }
            Value::Float(_) => Err(builtin_error(
                span,
                "to_int Float must be finite and within the Int range",
            )),
            Value::Bool(value) => Ok(Value::Int(i64::from(*value))),
            Value::String(value) => match value.trim().parse::<i64>() {
                Ok(parsed) => Ok(Value::Int(parsed)),
                Err(_) => Err(builtin_error(
                    span,
                    format!("to_int cannot convert `{value}` to Int"),
                )),
            },
            other => Err(builtin_error(
                span,
                format!("to_int cannot convert {} to Int", other.ty()),
            )),
        },
        "parse_float" if arguments.len() == 1 => match &arguments[0] {
            Value::String(text) => match text.trim().parse::<f64>() {
                Ok(parsed) if parsed.is_finite() => {
                    Ok(Value::Result(Ok(Box::new(Value::Float(parsed)))))
                }
                _ => Ok(Value::Result(Err(Box::new(Value::String(format!(
                    "invalid float: {text}"
                )))))),
            },
            _ => Err(builtin_error(span, "parse_float expects a String")),
        },
        _ => Err(builtin_error(
            span,
            format!("`{name}` received an unsupported argument count"),
        )),
    }
}

/// Computes half-open UTC free windows after expanding each occupied interval
/// by the supplied buffers. Results are ordered, clipped to the requested
/// window, and merge touching or overlapping occupied intervals.
fn calendar_free_windows(
    window_start: i64,
    window_end: i64,
    busy_intervals: &[Value],
    buffer_before: i64,
    buffer_after: i64,
) -> Result<Vec<(i64, i64)>, String> {
    let Some((minimum_timestamp, maximum_timestamp)) = timestamp_bounds_millis() else {
        return Err("supported UTC timestamp bounds are unavailable".into());
    };
    let valid_timestamp =
        |timestamp: i64| (minimum_timestamp..=maximum_timestamp).contains(&timestamp);
    if !valid_timestamp(window_start) || !valid_timestamp(window_end) || window_start >= window_end
    {
        return Err("calendar search window must be a non-empty, valid UTC interval".into());
    }
    if buffer_before < 0 || buffer_after < 0 {
        return Err("calendar buffers must be non-negative durations".into());
    }
    if busy_intervals.len() > crate::calendar::MAX_CALENDAR_BUSY_INTERVALS {
        return Err(format!(
            "calendar query exceeds the limit of {} occupied intervals",
            crate::calendar::MAX_CALENDAR_BUSY_INTERVALS
        ));
    }

    let mut occupied = Vec::with_capacity(busy_intervals.len());
    for (index, interval) in busy_intervals.iter().enumerate() {
        let Value::Tuple(bounds) = interval else {
            return Err(format!(
                "calendar occupied interval {} must be a (Timestamp, Timestamp) pair",
                index + 1
            ));
        };
        let [Value::Timestamp(start), Value::Timestamp(end)] = bounds.as_slice() else {
            return Err(format!(
                "calendar occupied interval {} must be a (Timestamp, Timestamp) pair",
                index + 1
            ));
        };
        if !valid_timestamp(*start) || !valid_timestamp(*end) || start >= end {
            return Err(format!(
                "calendar occupied interval {} must be a non-empty, valid UTC interval",
                index + 1
            ));
        }
        let buffered_start = start.checked_sub(buffer_before).ok_or_else(|| {
            "calendar buffer moves an occupied interval outside the supported UTC range".to_owned()
        })?;
        let buffered_end = end.checked_add(buffer_after).ok_or_else(|| {
            "calendar buffer moves an occupied interval outside the supported UTC range".to_owned()
        })?;
        if !valid_timestamp(buffered_start) || !valid_timestamp(buffered_end) {
            return Err(
                "calendar buffer moves an occupied interval outside the supported UTC range".into(),
            );
        }
        let clipped_start = buffered_start.max(window_start);
        let clipped_end = buffered_end.min(window_end);
        if clipped_start < clipped_end {
            occupied.push((clipped_start, clipped_end));
        }
    }

    occupied.sort_unstable();
    let mut merged = Vec::<(i64, i64)>::with_capacity(occupied.len());
    for (start, end) in occupied {
        if let Some((_, previous_end)) = merged.last_mut() {
            if start <= *previous_end {
                *previous_end = (*previous_end).max(end);
                continue;
            }
        }
        merged.push((start, end));
    }

    let mut free = Vec::with_capacity(merged.len() + 1);
    let mut cursor = window_start;
    for (start, end) in merged {
        if cursor < start {
            free.push((cursor, start));
        }
        cursor = cursor.max(end);
    }
    if cursor < window_end {
        free.push((cursor, window_end));
    }
    Ok(free)
}

/// Checks whether caller-supplied occupied events leave enough resource
/// capacity for the proposed half-open UTC interval. Each occupied event
/// consumes one unit; callers provide only already-authorized intervals.
fn calendar_capacity_available(
    window_start: i64,
    window_end: i64,
    busy_intervals: &[Value],
    capacity: i64,
    requested_units: i64,
    weighted_events: bool,
) -> Result<bool, String> {
    let Some((minimum_timestamp, maximum_timestamp)) = timestamp_bounds_millis() else {
        return Err("supported UTC timestamp bounds are unavailable".into());
    };
    let valid_timestamp =
        |timestamp: i64| (minimum_timestamp..=maximum_timestamp).contains(&timestamp);
    if !valid_timestamp(window_start) || !valid_timestamp(window_end) || window_start >= window_end
    {
        return Err("calendar search window must be a non-empty, valid UTC interval".into());
    }
    if capacity <= 0 || requested_units <= 0 || requested_units > capacity {
        return Err("calendar capacity and requested units must be positive, and units cannot exceed capacity".into());
    }
    if busy_intervals.len() > crate::calendar::MAX_CALENDAR_BUSY_INTERVALS {
        return Err(format!(
            "calendar query exceeds the limit of {} occupied intervals",
            crate::calendar::MAX_CALENDAR_BUSY_INTERVALS
        ));
    }

    let mut changes = Vec::with_capacity(busy_intervals.len().saturating_mul(2) + 2);
    changes.push((window_start, requested_units));
    changes.push((window_end, -requested_units));
    for (index, interval) in busy_intervals.iter().enumerate() {
        let Value::Tuple(bounds) = interval else {
            return Err(format!(
                "calendar occupied interval {} must be a tuple",
                index + 1
            ));
        };
        let (start, end, event_units) = match bounds.as_slice() {
            [Value::Timestamp(start), Value::Timestamp(end)] if !weighted_events => (start, end, 1),
            [Value::Timestamp(start), Value::Timestamp(end), Value::Int(units)]
                if weighted_events =>
            {
                if *units <= 0 {
                    return Err(format!(
                        "calendar occupied interval {} must have positive units",
                        index + 1
                    ));
                }
                (start, end, *units)
            }
            _ => {
                let expected = if weighted_events {
                    "(Timestamp, Timestamp, Int)"
                } else {
                    "(Timestamp, Timestamp)"
                };
                return Err(format!(
                    "calendar occupied interval {} must be a {expected} tuple",
                    index + 1
                ));
            }
        };
        if !valid_timestamp(*start) || !valid_timestamp(*end) || start >= end {
            return Err(format!(
                "calendar occupied interval {} must be a non-empty, valid UTC interval",
                index + 1
            ));
        }
        let clipped_start = (*start).max(window_start);
        let clipped_end = (*end).min(window_end);
        if clipped_start < clipped_end {
            changes.push((clipped_start, event_units));
            changes.push((clipped_end, -event_units));
        }
    }

    changes.sort_unstable_by_key(|(timestamp, _)| *timestamp);
    let mut active_units = 0i64;
    let mut index = 0;
    while index < changes.len() {
        let timestamp = changes[index].0;
        let mut delta = 0i64;
        while index < changes.len() && changes[index].0 == timestamp {
            delta = delta
                .checked_add(changes[index].1)
                .ok_or_else(|| "calendar capacity counter overflow".to_owned())?;
            index += 1;
        }
        active_units = active_units
            .checked_add(delta)
            .ok_or_else(|| "calendar capacity counter overflow".to_owned())?;
        if active_units < 0 {
            return Err("calendar capacity intervals are inconsistent".into());
        }
        if active_units > capacity {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Builds a bounded read-only iCalendar feed. Input events use UTC timestamps
/// and caller-supplied stable UIDs; text fields are escaped and UTF-8 lines are
/// folded to the RFC 5545 recommended octet length.
fn calendar_icalendar(events: &[Value], generated_at: i64) -> Result<String, String> {
    let Some((minimum_timestamp, maximum_timestamp)) = timestamp_bounds_millis() else {
        return Err("supported UTC timestamp bounds are unavailable".into());
    };
    if !(minimum_timestamp..=maximum_timestamp).contains(&generated_at) {
        return Err("calendar feed timestamp must be a valid UTC instant".into());
    }
    if events.len() > MAX_ICALENDAR_EVENTS {
        return Err(format!(
            "calendar feed exceeds the limit of {MAX_ICALENDAR_EVENTS} events"
        ));
    }
    let generated_at = format_ical_utc_timestamp(generated_at)?;
    let mut parsed_events = Vec::with_capacity(events.len());
    let mut seen_uids = std::collections::HashSet::with_capacity(events.len());
    for (index, event) in events.iter().enumerate() {
        let Value::Tuple(fields) = event else {
            return Err(format!(
                "calendar feed event {} must be a (String, Timestamp, Timestamp, String, String) tuple",
                index + 1
            ));
        };
        let [Value::String(uid), Value::Timestamp(start), Value::Timestamp(end), Value::String(summary), Value::String(description)] =
            fields.as_slice()
        else {
            return Err(format!(
                "calendar feed event {} must be a (String, Timestamp, Timestamp, String, String) tuple",
                index + 1
            ));
        };
        if uid.trim().is_empty() || uid.len() > 1_024 {
            return Err(format!(
                "calendar feed event {} must have a non-empty UID up to 1024 bytes",
                index + 1
            ));
        }
        if !seen_uids.insert(uid.as_str()) {
            return Err("calendar feed event UIDs must be unique".into());
        }
        if !(minimum_timestamp..=maximum_timestamp).contains(start)
            || !(minimum_timestamp..=maximum_timestamp).contains(end)
            || start >= end
        {
            return Err(format!(
                "calendar feed event {} must have a non-empty, valid UTC interval",
                index + 1
            ));
        }
        if summary.len() > MAX_ICALENDAR_TEXT_BYTES || description.len() > MAX_ICALENDAR_TEXT_BYTES
        {
            return Err(format!(
                "calendar feed event {} text exceeds the 16 KiB limit",
                index + 1
            ));
        }
        parsed_events.push((
            uid.clone(),
            *start,
            *end,
            escape_ical_text(summary)?,
            escape_ical_text(description)?,
        ));
    }
    parsed_events.sort_by(|left, right| left.1.cmp(&right.1).then_with(|| left.0.cmp(&right.0)));

    let mut output = String::new();
    for line in [
        "BEGIN:VCALENDAR".to_owned(),
        "VERSION:2.0".to_owned(),
        "PRODID:-//Zelyra//Native Calendar//EN".to_owned(),
        "CALSCALE:GREGORIAN".to_owned(),
    ] {
        append_ical_line(&mut output, &line)?;
    }
    for (uid, start, end, summary, description) in parsed_events {
        for line in [
            "BEGIN:VEVENT".to_owned(),
            format!("UID:{}", escape_ical_text(&uid)?),
            format!("DTSTAMP:{generated_at}"),
            format!("DTSTART:{}", format_ical_utc_timestamp(start)?),
            format!("DTEND:{}", format_ical_utc_timestamp(end)?),
            format!("SUMMARY:{summary}"),
            format!("DESCRIPTION:{description}"),
            "END:VEVENT".to_owned(),
        ] {
            append_ical_line(&mut output, &line)?;
        }
    }
    append_ical_line(&mut output, "END:VCALENDAR")?;
    Ok(output)
}

/// Builds an iTIP scheduling request or cancellation from caller-authorized
/// events. Each tuple is `(uid, start, end, summary, description, organizer,
/// attendees, sequence)`; it deliberately does not resolve identities or
/// authorize recipients.
fn calendar_icalendar_schedule(
    events: &[Value],
    generated_at: i64,
    cancellation: bool,
) -> Result<String, String> {
    if events.len() != 1 {
        return Err("calendar scheduling messages must contain exactly one event".into());
    }
    let Some((minimum_timestamp, maximum_timestamp)) = timestamp_bounds_millis() else {
        return Err("supported UTC timestamp bounds are unavailable".into());
    };
    if !(minimum_timestamp..=maximum_timestamp).contains(&generated_at) {
        return Err("calendar event timestamp must be a valid UTC instant".into());
    }
    if events.len() > MAX_ICALENDAR_EVENTS {
        return Err(format!(
            "calendar scheduling message exceeds the limit of {MAX_ICALENDAR_EVENTS} events"
        ));
    }
    let generated_at = format_ical_utc_timestamp(generated_at)?;
    let mut parsed_events = Vec::with_capacity(events.len());
    let mut seen_uids = std::collections::HashSet::with_capacity(events.len());
    for (index, event) in events.iter().enumerate() {
        let Some(fields) = (match event {
            Value::Tuple(fields) => Some(fields.as_slice()),
            _ => None,
        }) else {
            return Err(format!(
                "calendar scheduling event {} must be a (String, Timestamp, Timestamp, String, String, String, String[], Int) tuple",
                index + 1
            ));
        };
        let [Value::String(uid), Value::Timestamp(start), Value::Timestamp(end), Value::String(summary), Value::String(description), Value::String(organizer), Value::Array(attendees), Value::Int(sequence)] =
            fields
        else {
            return Err(format!(
                "calendar scheduling event {} must be a (String, Timestamp, Timestamp, String, String, String, String[], Int) tuple",
                index + 1
            ));
        };
        if uid.trim().is_empty() || uid.len() > 1_024 {
            return Err(format!(
                "calendar scheduling event {} must have a non-empty UID up to 1024 bytes",
                index + 1
            ));
        }
        if !seen_uids.insert(uid.as_str()) {
            return Err("calendar scheduling event UIDs must be unique".into());
        }
        if !(minimum_timestamp..=maximum_timestamp).contains(start)
            || !(minimum_timestamp..=maximum_timestamp).contains(end)
            || start >= end
        {
            return Err(format!(
                "calendar scheduling event {} must have a non-empty, valid UTC interval",
                index + 1
            ));
        }
        if summary.len() > MAX_ICALENDAR_TEXT_BYTES || description.len() > MAX_ICALENDAR_TEXT_BYTES
        {
            return Err(format!(
                "calendar scheduling event {} text exceeds the 16 KiB limit",
                index + 1
            ));
        }
        if !(0..=i32::MAX as i64).contains(sequence) {
            return Err(format!(
                "calendar scheduling event {} sequence must be between 0 and {}",
                index + 1,
                i32::MAX
            ));
        }
        validate_icalendar_email(organizer).map_err(|_| {
            format!(
                "calendar scheduling event {} has an invalid organizer address",
                index + 1
            )
        })?;
        if attendees.is_empty() || attendees.len() > MAX_ICALENDAR_ATTENDEES {
            return Err(format!(
                "calendar scheduling event {} must have 1 to {MAX_ICALENDAR_ATTENDEES} attendees",
                index + 1
            ));
        }
        let mut parsed_attendees = Vec::with_capacity(attendees.len());
        let mut seen_attendees = std::collections::HashSet::with_capacity(attendees.len());
        for attendee in attendees {
            let Value::String(attendee) = attendee else {
                return Err(format!(
                    "calendar scheduling event {} attendees must be String email addresses",
                    index + 1
                ));
            };
            validate_icalendar_email(attendee).map_err(|_| {
                format!(
                    "calendar scheduling event {} has an invalid attendee address",
                    index + 1
                )
            })?;
            if !seen_attendees.insert(attendee.as_str()) {
                return Err(format!(
                    "calendar scheduling event {} attendee addresses must be unique",
                    index + 1
                ));
            }
            parsed_attendees.push(attendee.clone());
        }
        parsed_attendees.sort();
        parsed_events.push((
            uid.clone(),
            *start,
            *end,
            escape_ical_text(summary)?,
            escape_ical_text(description)?,
            organizer.clone(),
            parsed_attendees,
            *sequence,
        ));
    }
    parsed_events.sort_by(|left, right| left.1.cmp(&right.1).then_with(|| left.0.cmp(&right.0)));

    let method = if cancellation { "CANCEL" } else { "REQUEST" };
    let status = if cancellation {
        "CANCELLED"
    } else {
        "CONFIRMED"
    };
    let mut output = String::new();
    for line in [
        "BEGIN:VCALENDAR".to_owned(),
        "VERSION:2.0".to_owned(),
        "PRODID:-//Zelyra//Native Calendar//EN".to_owned(),
        "CALSCALE:GREGORIAN".to_owned(),
        format!("METHOD:{method}"),
    ] {
        append_ical_line(&mut output, &line)?;
    }
    for (uid, start, end, summary, description, organizer, attendees, sequence) in parsed_events {
        for line in [
            "BEGIN:VEVENT".to_owned(),
            format!("UID:{}", escape_ical_text(&uid)?),
            format!("DTSTAMP:{generated_at}"),
            format!("SEQUENCE:{sequence}"),
            format!("DTSTART:{}", format_ical_utc_timestamp(start)?),
            format!("DTEND:{}", format_ical_utc_timestamp(end)?),
            format!("SUMMARY:{summary}"),
            format!("DESCRIPTION:{description}"),
            format!("ORGANIZER:mailto:{organizer}"),
        ] {
            append_ical_line(&mut output, &line)?;
        }
        for attendee in attendees {
            let line = if cancellation {
                format!("ATTENDEE:mailto:{attendee}")
            } else {
                format!("ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:{attendee}")
            };
            append_ical_line(&mut output, &line)?;
        }
        for line in [format!("STATUS:{status}"), "END:VEVENT".to_owned()] {
            append_ical_line(&mut output, &line)?;
        }
    }
    append_ical_line(&mut output, "END:VCALENDAR")?;
    Ok(output)
}

fn validate_icalendar_email(address: &str) -> Result<(), ()> {
    if address.len() > 254 || !address.is_ascii() {
        return Err(());
    }
    let mut parts = address.split('@');
    let local = parts.next().ok_or(())?;
    let domain = parts.next().ok_or(())?;
    if parts.next().is_some()
        || local.is_empty()
        || local.len() > 64
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '+' | '-')
        })
    {
        return Err(());
    }
    let labels = domain.split('.').collect::<Vec<_>>();
    if labels.len() < 2
        || labels.iter().any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '-')
        })
    {
        return Err(());
    }
    Ok(())
}

fn escape_ical_text(value: &str) -> Result<String, String> {
    let mut escaped = String::with_capacity(value.len());
    let mut characters = value.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            ';' => escaped.push_str("\\;"),
            ',' => escaped.push_str("\\,"),
            '\r' => {
                if characters.peek() == Some(&'\n') {
                    characters.next();
                }
                escaped.push_str("\\n");
            }
            '\n' => escaped.push_str("\\n"),
            control if control.is_control() => {
                return Err("calendar feed text contains an unsupported control character".into());
            }
            other => escaped.push(other),
        }
    }
    Ok(escaped)
}

fn format_ical_utc_timestamp(timestamp: i64) -> Result<String, String> {
    chrono::DateTime::<Utc>::from_timestamp_millis(timestamp)
        .map(|value| value.format("%Y%m%dT%H%M%SZ").to_string())
        .ok_or_else(|| "calendar feed timestamp is outside the supported UTC range".into())
}

fn append_ical_line(output: &mut String, line: &str) -> Result<(), String> {
    let mut folded = String::with_capacity(line.len().saturating_add(16));
    let mut current_octets = 0usize;
    for character in line.chars() {
        let width = character.len_utf8();
        if current_octets + width > 75 {
            folded.push_str("\r\n ");
            current_octets = 1;
        }
        folded.push(character);
        current_octets += width;
    }
    folded.push_str("\r\n");
    if output
        .len()
        .checked_add(folded.len())
        .is_none_or(|length| length > MAX_ICALENDAR_OUTPUT_BYTES)
    {
        return Err("calendar feed exceeds the 8 MiB output limit".into());
    }
    output.push_str(&folded);
    Ok(())
}

/// Expands tenant-provided weekly local-time rules and date overrides into
/// bounded, clipped UTC intervals. Weekday values use ISO numbering: Monday 1
/// through Sunday 7. A date override replaces that date's weekly windows; an
/// empty override closes the day. Windows must stay within one local day.
fn calendar_weekly_windows(
    window_start: i64,
    window_end: i64,
    time_zone: &str,
    weekly_rules: &[Value],
    date_exceptions: &[Value],
    policy: &str,
) -> Result<Vec<(i64, i64)>, String> {
    let Some((minimum_timestamp, maximum_timestamp)) = timestamp_bounds_millis() else {
        return Err("supported UTC timestamp bounds are unavailable".into());
    };
    if window_start < minimum_timestamp
        || window_end > maximum_timestamp
        || window_start >= window_end
    {
        return Err("calendar search window must be a non-empty, valid UTC interval".into());
    }
    if !matches!(policy, "reject" | "earlier" | "later" | "next_valid") {
        return Err("local time policy must be reject, earlier, later, or next_valid".into());
    }
    if weekly_rules.len() > MAX_CALENDAR_AVAILABILITY_RULES {
        return Err(format!(
            "calendar supports at most {MAX_CALENDAR_AVAILABILITY_RULES} weekly availability rules"
        ));
    }
    if date_exceptions.len() > MAX_CALENDAR_DATE_EXCEPTIONS {
        return Err(format!(
            "calendar supports at most {MAX_CALENDAR_DATE_EXCEPTIONS} date exceptions"
        ));
    }
    let zone = time_zone
        .parse::<chrono_tz::Tz>()
        .map_err(|_| "time zone must be a supported IANA name".to_owned())?;
    let first_local_instant = chrono::DateTime::<Utc>::from_timestamp_millis(window_start)
        .ok_or_else(|| "calendar search window is outside the supported UTC range".to_owned())?;
    let last_utc_millis = window_end
        .checked_sub(1)
        .ok_or_else(|| "calendar search window is outside the supported UTC range".to_owned())?;
    let last_local_instant = chrono::DateTime::<Utc>::from_timestamp_millis(last_utc_millis)
        .ok_or_else(|| "calendar search window is outside the supported UTC range".to_owned())?;
    let first_date = first_local_instant.with_timezone(&zone).date_naive();
    let last_date = last_local_instant.with_timezone(&zone).date_naive();
    let date_count = last_date
        .signed_duration_since(first_date)
        .num_days()
        .checked_add(1)
        .ok_or_else(|| "calendar search window is too large".to_owned())?;
    if !(1..=MAX_CALENDAR_AVAILABILITY_DAYS).contains(&date_count) {
        return Err(format!(
            "calendar availability search is limited to {MAX_CALENDAR_AVAILABILITY_DAYS} local dates"
        ));
    }

    let parse_period = |start: &str, end: &str| -> Result<(NaiveTime, NaiveTime), String> {
        let start = NaiveTime::parse_from_str(start, "%H:%M:%S")
            .map_err(|_| "availability start time must be a valid HH:MM:SS value".to_owned())?;
        let end = NaiveTime::parse_from_str(end, "%H:%M:%S")
            .map_err(|_| "availability end time must be a valid HH:MM:SS value".to_owned())?;
        if start >= end {
            return Err(
                "availability windows must end later on the same local date; split overnight windows at midnight"
                    .into(),
            );
        }
        Ok((start, end))
    };

    let mut weekly = Vec::with_capacity(weekly_rules.len());
    for (index, rule) in weekly_rules.iter().enumerate() {
        let Value::Tuple(fields) = rule else {
            return Err(format!(
                "weekly availability rule {} must be an (Int, Time, Time) tuple",
                index + 1
            ));
        };
        let [Value::Int(weekday), Value::Time(start), Value::Time(end)] = fields.as_slice() else {
            return Err(format!(
                "weekly availability rule {} must be an (Int, Time, Time) tuple",
                index + 1
            ));
        };
        if !(1..=7).contains(weekday) {
            return Err(format!(
                "weekly availability rule {} weekday must be between 1 (Monday) and 7 (Sunday)",
                index + 1
            ));
        }
        weekly.push((*weekday as u32, parse_period(start, end)?));
    }

    let mut exceptions = std::collections::HashMap::with_capacity(date_exceptions.len());
    for (index, exception) in date_exceptions.iter().enumerate() {
        let Value::Tuple(fields) = exception else {
            return Err(format!(
                "calendar date exception {} must be a (Date, (Time, Time)[]) tuple",
                index + 1
            ));
        };
        let [Value::Date(date_text), Value::Array(period_values)] = fields.as_slice() else {
            return Err(format!(
                "calendar date exception {} must be a (Date, (Time, Time)[]) tuple",
                index + 1
            ));
        };
        let date = NaiveDate::parse_from_str(date_text, "%Y-%m-%d")
            .map_err(|_| format!("calendar date exception {} has an invalid date", index + 1))?;
        if exceptions.contains_key(&date) {
            return Err(format!(
                "calendar date exception {} duplicates an earlier date",
                index + 1
            ));
        }
        if period_values.len() > MAX_CALENDAR_AVAILABILITY_RULES {
            return Err(format!(
                "calendar date exception {} has too many availability windows",
                index + 1
            ));
        }
        let mut periods = Vec::with_capacity(period_values.len());
        for (period_index, period) in period_values.iter().enumerate() {
            let Value::Tuple(fields) = period else {
                return Err(format!(
                    "calendar date exception {} window {} must be a (Time, Time) tuple",
                    index + 1,
                    period_index + 1
                ));
            };
            let [Value::Time(start), Value::Time(end)] = fields.as_slice() else {
                return Err(format!(
                    "calendar date exception {} window {} must be a (Time, Time) tuple",
                    index + 1,
                    period_index + 1
                ));
            };
            periods.push(parse_period(start, end)?);
        }
        exceptions.insert(date, periods);
    }

    let mut intervals = Vec::new();
    let mut date = first_date;
    loop {
        let periods = if let Some(exception) = exceptions.get(&date) {
            exception.clone()
        } else {
            let weekday = date.weekday().number_from_monday();
            weekly
                .iter()
                .filter(|(rule_weekday, _)| *rule_weekday == weekday)
                .map(|(_, period)| *period)
                .collect::<Vec<_>>()
        };
        for (local_start, local_end) in periods {
            let start = resolve_local_datetime_in_zone(
                NaiveDateTime::new(date, local_start),
                &zone,
                policy,
            )?;
            let end =
                resolve_local_datetime_in_zone(NaiveDateTime::new(date, local_end), &zone, policy)?;
            if start >= end {
                return Err("resolved availability window is empty or reversed".into());
            }
            let start = start.max(window_start);
            let end = end.min(window_end);
            if start < end {
                intervals.push((start, end));
                if intervals.len() > crate::calendar::MAX_CALENDAR_BUSY_INTERVALS {
                    return Err(format!(
                        "calendar availability exceeds the limit of {} windows",
                        crate::calendar::MAX_CALENDAR_BUSY_INTERVALS
                    ));
                }
            }
        }
        if date >= last_date {
            break;
        }
        date = date
            .checked_add_signed(TimeDelta::days(1))
            .ok_or_else(|| "calendar date is outside the supported range".to_owned())?;
    }

    intervals.sort_unstable();
    let mut merged = Vec::<(i64, i64)>::with_capacity(intervals.len());
    for (start, end) in intervals {
        if let Some((_, previous_end)) = merged.last_mut() {
            if start <= *previous_end {
                *previous_end = (*previous_end).max(end);
                continue;
            }
        }
        merged.push((start, end));
    }
    Ok(merged)
}

fn resolve_local_datetime(
    date: &str,
    time: &str,
    time_zone: &str,
    policy: &str,
) -> Result<i64, String> {
    if !matches!(policy, "reject" | "earlier" | "later" | "next_valid") {
        return Err("local time policy must be reject, earlier, later, or next_valid".to_owned());
    }
    let date = NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map_err(|_| "local date is invalid".to_owned())?;
    let time = NaiveTime::parse_from_str(time, "%H:%M:%S")
        .map_err(|_| "local time is invalid".to_owned())?;
    let zone = time_zone
        .parse::<chrono_tz::Tz>()
        .map_err(|_| "time zone must be a supported IANA name".to_owned())?;
    resolve_local_datetime_in_zone(NaiveDateTime::new(date, time), &zone, policy)
}

fn resolve_local_datetime_in_zone(
    local: NaiveDateTime,
    zone: &chrono_tz::Tz,
    policy: &str,
) -> Result<i64, String> {
    if !matches!(policy, "reject" | "earlier" | "later" | "next_valid") {
        return Err("local time policy must be reject, earlier, later, or next_valid".to_owned());
    }
    let instant = match zone.from_local_datetime(&local) {
        LocalResult::Single(value) => value.with_timezone(&Utc),
        LocalResult::Ambiguous(first, second) => match policy {
            "earlier" => first.min(second).with_timezone(&Utc),
            "later" => first.max(second).with_timezone(&Utc),
            _ => {
                return Err(
                    "local time occurs twice; choose the earlier or later occurrence".to_owned(),
                );
            }
        },
        LocalResult::None if policy == "next_valid" => {
            let mut found = None;
            for minute in 1..=1_440 {
                let candidate = local
                    .checked_add_signed(TimeDelta::minutes(minute))
                    .ok_or_else(|| "local time is outside the supported range".to_owned())?;
                match zone.from_local_datetime(&candidate) {
                    LocalResult::Single(value) => {
                        found = Some(value.with_timezone(&Utc));
                        break;
                    }
                    LocalResult::Ambiguous(_, _) => {
                        return Err(
                            "next_valid reaches an ambiguous local time; choose earlier or later"
                                .to_owned(),
                        );
                    }
                    LocalResult::None => {}
                }
            }
            found.ok_or_else(|| "no valid local time found within the next 24 hours".to_owned())?
        }
        LocalResult::None => {
            return Err(
                "local time does not exist because of a time-zone transition; choose next_valid to advance to the first valid minute".to_owned(),
            );
        }
    };
    let timestamp = instant.timestamp_millis();
    zelyra_ast::temporal::valid_timestamp_millis(timestamp)
        .then_some(timestamp)
        .ok_or_else(|| "resolved timestamp is outside years 0001 through 9999".to_owned())
}

fn pad_text_to_codepoints(
    text: &str,
    target_len: i64,
    pad: &str,
    left: bool,
) -> Result<String, String> {
    const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
    let target_len = usize::try_from(target_len)
        .map_err(|_| "padding target length must be non-negative".to_owned())?;
    if target_len > MAX_OUTPUT_BYTES {
        return Err("padding target length exceeds the 16 MiB text limit".into());
    }
    let text_len = text.chars().count();
    if text_len >= target_len {
        return Ok(text.to_owned());
    }

    let pad_chars = if pad.is_empty() {
        vec![' ']
    } else {
        pad.chars().collect::<Vec<_>>()
    };
    let needed = target_len - text_len;
    let fill_bytes = (0..needed).try_fold(0usize, |bytes, index| {
        bytes.checked_add(pad_chars[index % pad_chars.len()].len_utf8())
    });
    let Some(output_bytes) = fill_bytes.and_then(|fill| text.len().checked_add(fill)) else {
        return Err("padded text size overflow".into());
    };
    if output_bytes > MAX_OUTPUT_BYTES {
        return Err("padded text exceeds the 16 MiB text limit".into());
    }

    let fill = (0..needed)
        .map(|index| pad_chars[index % pad_chars.len()])
        .collect::<String>();
    Ok(if left {
        format!("{fill}{text}")
    } else {
        format!("{text}{fill}")
    })
}

#[cfg(test)]
mod calendar_time_tests {
    use super::*;

    #[test]
    fn resolves_daylight_saving_folds_and_gaps_explicitly() {
        let earlier =
            resolve_local_datetime("2024-10-27", "02:30:00", "Europe/Berlin", "earlier").unwrap();
        let later =
            resolve_local_datetime("2024-10-27", "02:30:00", "Europe/Berlin", "later").unwrap();
        assert_eq!(later - earlier, 60 * 60 * 1000);
        assert!(
            resolve_local_datetime("2024-10-27", "02:30:00", "Europe/Berlin", "reject",).is_err()
        );

        assert!(
            resolve_local_datetime("2024-03-31", "02:30:00", "Europe/Berlin", "reject",).is_err()
        );
        assert_eq!(
            resolve_local_datetime("2024-03-31", "02:30:00", "Europe/Berlin", "next_valid",)
                .unwrap(),
            Utc.with_ymd_and_hms(2024, 3, 31, 1, 0, 0)
                .unwrap()
                .timestamp_millis()
        );
    }
}
