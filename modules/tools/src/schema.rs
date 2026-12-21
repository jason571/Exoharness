// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use crate::{Result, ToolError};
use serde_json::{Value, json};
/// Network resolution is deliberately disabled: schemas cannot fetch URLs.
pub fn validate(schema: &Value, input: &Value) -> Result<()> {
    if let Some(report) = input_diagnostics(schema, input)? {
        return Err(ToolError::Input(format!(
            "工具参数不符合 Schema；未执行：{report}"
        )));
    }
    Ok(())
}

/// Diagnostics contain schema paths/constraints, never the entire rejected
/// source or binary data. Invalid schemas are NOT model-correctable inputs.
pub fn input_diagnostics(schema: &Value, input: &Value) -> Result<Option<Value>> {
    let validator = jsonschema::validator_for(schema)
        .map_err(|_| ToolError::Input("工具 Schema 无效或包含未解析的外部引用；未执行".into()))?;
    let mut errors = Vec::new();
    for error in validator.iter_errors(input).take(8) {
        collect(schema, &error, &mut errors, 0);
    }
    Ok((!errors.is_empty()).then(|| json!({"errors":errors})))
}

fn collect(
    schema: &Value,
    error: &jsonschema::ValidationError<'_>,
    out: &mut Vec<Value>,
    depth: usize,
) {
    if out.len() >= 12 {
        return;
    }
    use jsonschema::error::ValidationErrorKind;
    if depth < 4
        && let ValidationErrorKind::OneOfNotValid { context }
        | ValidationErrorKind::AnyOf { context } = &error.kind
    {
        for branch in context {
            for error in branch {
                collect(schema, error, out, depth + 1);
            }
        }
        return;
    }
    let path = error.schema_path.to_string();
    let expected = schema
        .pointer(&path)
        .filter(|v| serde_json::to_vec(v).is_ok_and(|v| v.len() <= 2048));
    let mut diagnostic = json!({"instance_path":error.instance_path.to_string(),"schema_path":path,"keyword":path.rsplit('/').next().unwrap_or("validation"),"expected":expected});
    // Keep the enclosing alternative's explanation next to its constraints.
    // A flattened oneOf error otherwise hides which input mode was rejected.
    let parts: Vec<_> = path.split('/').collect();
    for index in (1..parts.len().saturating_sub(1)).rev() {
        if matches!(parts[index], "oneOf" | "anyOf") && parts[index + 1].parse::<usize>().is_ok() {
            let branch_path = parts[..=index + 1].join("/");
            if let Some(branch) = schema.pointer(&branch_path) {
                let mut mode = serde_json::Map::new();
                for key in ["title", "description"] {
                    if let Some(text) = branch[key].as_str().filter(|s| s.len() <= 2048) {
                        mode.insert(key.into(), json!(text));
                    }
                }
                if !mode.is_empty() {
                    diagnostic["alternative"] = Value::Object(mode);
                    break;
                }
            }
        }
    }
    match &error.kind {
        ValidationErrorKind::Required { property } => {
            diagnostic["missing_field"] = property.clone()
        }
        ValidationErrorKind::AdditionalProperties { unexpected } => {
            diagnostic["unexpected_fields"] = json!(unexpected)
        }
        _ => {}
    }
    out.push(diagnostic);
}
