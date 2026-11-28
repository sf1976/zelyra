use super::*;
use std::collections::BTreeSet;

const MAX_BUSINESS_MODEL_BYTES: usize = 4 * 1024 * 1024;

pub(super) fn inspect(
    state: &EditorState,
    request: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let entry = safe_editor_path(&state.root, "main.zyl", false)?;
    let mut project_files = Vec::new();
    collect_editor_files(&state.root, &state.root, 0, &mut project_files)?;
    if project_files.len() >= EDITOR_MAX_FILES {
        return Err((
            413,
            "business model is limited to 2,000 project files".into(),
        ));
    }
    let mut total_source_bytes = 0_u64;
    for relative in project_files.iter().filter(|path| path.ends_with(".zyl")) {
        let path = safe_editor_path(&state.root, relative, false)?;
        let size = fs::metadata(path)
            .map_err(|_| (500, "could not inspect project source".into()))?
            .len();
        total_source_bytes = total_source_bytes.saturating_add(size);
        if size > EDITOR_MAX_FILE_BYTES as u64 || total_source_bytes > 32 * 1024 * 1024 {
            return Err((
                413,
                "business model source is limited to 1 MiB per file and 32 MiB total".into(),
            ));
        }
    }
    let overlays = editor_analysis_overlays(state, request)?;
    let analysis = language_service::analyze(&entry, &overlays);
    let program = analysis.program.as_ref().ok_or((
        422,
        "business model is unavailable until project sources parse".into(),
    ))?;
    let total_columns = program
        .tables
        .iter()
        .map(|table| table.columns.len())
        .sum::<usize>();
    let total_transitions = program
        .tables
        .iter()
        .flat_map(|table| &table.state_machines)
        .map(|machine| machine.transitions.len())
        .sum::<usize>();
    if program.tables.len() > EDITOR_DATABASE_MAX_TABLES
        || total_columns > EDITOR_DATABASE_MAX_TOTAL_COLUMNS
        || total_transitions > EDITOR_DATABASE_MAX_FOREIGN_KEYS
        || program.workflows.len() > EDITOR_DATABASE_MAX_TABLES
    {
        return Err((
            413,
            "business model exceeds Studio limits for tables, columns, transitions, or workflows"
                .into(),
        ));
    }

    let mut tables = program.tables.iter().collect::<Vec<_>>();
    tables.sort_by(|left, right| left.name.cmp(&right.name));
    let tables = tables
        .into_iter()
        .map(|table| {
            let mut columns = table.columns.iter().collect::<Vec<_>>();
            columns.sort_by(|left, right| left.name.cmp(&right.name));
            let columns = columns
                .into_iter()
                .map(|column| {
                    json!({
                        "name": column.name,
                        "type": column.ty.to_string(),
                        "required": column.required,
                        "privacy": column.privacy.as_str(),
                        "redacted": column.redact,
                    })
                })
                .collect::<Vec<_>>();
            let pii_fields = table
                .columns
                .iter()
                .filter(|column| {
                    column.privacy != zelyra_ast::PrivacyClass::Public || column.redact
                })
                .map(|column| {
                    json!({
                        "name": column.name,
                        "privacy": column.privacy.as_str(),
                        "redacted": column.redact,
                    })
                })
                .collect::<Vec<_>>();
            let mut state_machines = table
                .state_machines
                .iter()
                .map(|machine| {
                    let mut state_names = BTreeSet::new();
                    let mut final_states = BTreeSet::new();
                    let mut transitions = Vec::new();
                    for transition in &machine.transitions {
                        state_names.insert(transition.from.clone());
                        state_names.extend(transition.to.iter().cloned());
                        if transition.is_final {
                            final_states.insert(transition.from.clone());
                        }
                        let mut targets = transition.to.clone();
                        targets.sort();
                        let mut required_roles = transition.required_roles.clone();
                        required_roles.sort();
                        transitions.push(json!({
                            "from": transition.from,
                            "to": targets,
                            "final": transition.is_final,
                            "guarded": transition.guard.is_some(),
                            "required_roles": required_roles,
                            "four_eyes": transition.four_eyes_column.is_some(),
                        }));
                    }
                    transitions.sort_by(|left, right| {
                        left["from"]
                            .as_str()
                            .cmp(&right["from"].as_str())
                            .then_with(|| left["to"].to_string().cmp(&right["to"].to_string()))
                    });
                    json!({
                        "column": machine.column,
                        "initial": machine.initial_state(table),
                        "states": state_names,
                        "final_states": final_states,
                        "transitions": transitions,
                    })
                })
                .collect::<Vec<_>>();
            state_machines
                .sort_by(|left, right| left["column"].as_str().cmp(&right["column"].as_str()));
            let source = analysis
                .sources
                .get(table.span.source_id as usize)
                .map(|source| source.path.as_str());
            json!({
                "name": table.name,
                "source": source,
                "columns": columns,
                "privacy_fields": pii_fields,
                "state_machines": state_machines,
            })
        })
        .collect::<Vec<_>>();

    let mut workflows = program.workflows.iter().collect::<Vec<_>>();
    workflows.sort_by(|left, right| left.name.cmp(&right.name));
    let workflows = workflows
        .into_iter()
        .map(|workflow| {
            let mut timers = workflow
                .timers
                .iter()
                .map(|timer| {
                    json!({
                        "after_seconds": timer.duration_seconds,
                        "from": timer.state,
                        "to": timer.target,
                    })
                })
                .collect::<Vec<_>>();
            timers.sort_by(|left, right| {
                left["from"]
                    .as_str()
                    .cmp(&right["from"].as_str())
                    .then_with(|| {
                        left["after_seconds"]
                            .as_u64()
                            .cmp(&right["after_seconds"].as_u64())
                    })
                    .then_with(|| left["to"].as_str().cmp(&right["to"].as_str()))
            });
            let mut hooks = workflow
                .hooks
                .iter()
                .map(|hook| {
                    let mut capabilities = hook.capabilities.clone();
                    capabilities.sort();
                    let kind = match hook.kind {
                        zelyra_ast::WorkflowHookKind::OnEnter => "on_enter",
                        zelyra_ast::WorkflowHookKind::Compensate => "compensate",
                    };
                    json!({"kind":kind,"state":hook.state,"capabilities":capabilities})
                })
                .collect::<Vec<_>>();
            hooks.sort_by(|left, right| {
                left["kind"]
                    .as_str()
                    .cmp(&right["kind"].as_str())
                    .then_with(|| left["state"].as_str().cmp(&right["state"].as_str()))
            });
            json!({
                "name": workflow.name,
                "table": workflow.table,
                "column": workflow.column,
                "timers": timers,
                "hooks": hooks,
            })
        })
        .collect::<Vec<_>>();

    let pii_field_count = tables
        .iter()
        .map(|table| table["privacy_fields"].as_array().map_or(0, Vec::len))
        .sum::<usize>();
    let response = json!({
        "schema_version": 1,
        "status": if analysis.success { "valid" } else { "incomplete" },
        "semantic_checks_passed": analysis.success,
        "source_data_included": false,
        "summary": {
            "tables": tables.len(),
            "columns": total_columns,
            "state_machines": tables.iter().map(|table| table["state_machines"].as_array().map_or(0, Vec::len)).sum::<usize>(),
            "workflows": workflows.len(),
            "classified_fields": pii_field_count,
        },
        "tables": tables,
        "workflows": workflows,
        "limitations": [
            "This view contains source declarations only and never reads live database rows.",
            "Secret and PII values, SQL defaults, guard text, and workflow bodies are not included.",
            "An incomplete project analysis may omit declarations; completeness is not inferred.",
        ],
    });
    let body = response.to_string();
    if body.len() > MAX_BUSINESS_MODEL_BYTES {
        return Err((
            413,
            "business model output exceeds the 4 MiB Studio limit".into(),
        ));
    }
    Ok((200, "application/json; charset=utf-8", body))
}
