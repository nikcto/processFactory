use crate::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Import errors retain machine-readable version and field-path information.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub received_version: Option<Box<Value>>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub supported_versions: Vec<u32>,
}

impl std::fmt::Display for DocumentError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}
impl std::error::Error for DocumentError {}

impl DocumentError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: "INVALID_DOCUMENT".into(),
            message: message.into(),
            field_path: None,
            received_version: None,
            supported_versions: vec![],
        }
    }
    fn unsupported(path: &str, value: Option<&Value>, supported: &[u32]) -> Self {
        let versions = supported
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        Self {
            code: "UNSUPPORTED_SCHEMA_VERSION".into(),
            message: format!(
                "Неподдерживаемая версия схемы в {path}. Поддерживаются версии: {versions}."
            ),
            field_path: Some(path.into()),
            received_version: value.cloned().map(Box::new),
            supported_versions: supported.to_vec(),
        }
    }
}

/// Lossless editable-JSON migration, including deliberately invalid current drafts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentValueMigrationResult {
    pub document: Value,
    pub migrated: bool,
    pub warnings: Vec<ValidationDiagnostic>,
}

fn checked_version(
    value: Option<&Value>,
    path: &str,
    supported: &[u32],
    allow_missing: bool,
) -> Result<u32, DocumentError> {
    let effective = if value.is_none() && allow_missing {
        Some(1.0)
    } else {
        value.and_then(Value::as_f64)
    };
    for &version in supported {
        if effective == Some(f64::from(version)) {
            return Ok(version);
        }
    }
    Err(DocumentError::unsupported(path, value, supported))
}

/// Check the complete version envelope before inspecting or changing editable data.
pub fn assert_supported_document_versions(raw: &Value) -> Result<(), DocumentError> {
    let document = raw.as_object().ok_or_else(|| {
        DocumentError::invalid("Некорректный формат документа проекта: ожидался JSON-объект.")
    })?;
    let root_version = checked_version(
        document.get("schemaVersion"),
        "schemaVersion",
        &[1, 2, 3],
        true,
    )?;
    let sheets = document
        .get("sheets")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            DocumentError::invalid(
                "Некорректный формат документа проекта: sheets должен быть массивом.",
            )
        })?;
    for (index, value) in sheets.iter().enumerate() {
        let sheet = value.as_object().ok_or_else(|| {
            DocumentError::invalid(format!(
                "Лист с индексом {index} имеет некорректную структуру."
            ))
        })?;
        checked_version(
            sheet.get("schemaVersion"),
            &format!("sheets[{index}].schemaVersion"),
            &[root_version],
            root_version == 1,
        )?;
        if root_version < 3 && sheet.contains_key("hierarchy") {
            return Err(DocumentError::invalid(format!(
                "Поле sheets[{index}].hierarchy допустимо только в схеме 3."
            )));
        }
    }
    Ok(())
}

/// Validate the selected root fields without repairing their values.
pub fn is_valid_loss_root_source(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let Some(whys) = record.get("whys").and_then(Value::as_array) else {
        return false;
    };
    let Some(index) = record.get("rootWhyIndex").and_then(Value::as_f64) else {
        return false;
    };
    let Some(ishikawa) = record.get("ishikawa6M").and_then(Value::as_object) else {
        return false;
    };
    if whys.len() > 5
        || whys.iter().any(|why| !why.is_string())
        || index.fract() != 0.0
        || index < -1.0
        || index >= whys.len() as f64
        || ISHIKAWA_BRANCHES
            .iter()
            .any(|branch| !ishikawa.get(*branch).is_some_and(Value::is_string))
    {
        return false;
    }
    let Some(branch_value) = record
        .get("rootIshikawaBranch")
        .filter(|branch| !branch.is_null())
    else {
        return true;
    };
    let Some(branch) = branch_value.as_str() else {
        return false;
    };
    ISHIKAWA_BRANCHES.contains(&branch)
        && index == -1.0
        && ishikawa
            .get(branch)
            .and_then(Value::as_str)
            .is_some_and(crate::has_text)
}

/// Return the selected non-empty root while preserving the original source text.
pub fn get_loss_root(loss: &LossCase8D) -> Option<LossRoot> {
    if let Some(branch) = loss.root_ishikawa_branch.as_ref() {
        let text = loss.ishikawa6_m.branch(branch)?;
        return (loss.root_why_index == -1.0 && crate::has_text(text)).then(|| {
            LossRoot::Ishikawa {
                branch: branch.clone(),
                text: text.into(),
            }
        });
    }
    let index = loss.root_why_index;
    if !index.is_finite() || index < 0.0 || index.fract() != 0.0 {
        return None;
    }
    let text = loss.whys.get(index as usize)?;
    (crate::has_text(text)).then(|| LossRoot::Why {
        index: index as usize,
        text: text.clone(),
    })
}

fn legacy_sheet(
    sheet: &mut Map<String, Value>,
    index: usize,
    warnings: &mut Vec<ValidationDiagnostic>,
) {
    let id = sheet
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("sheet_{}", index + 1));
    sheet.insert("schemaVersion".into(), json!(CURRENT_SCHEMA_VERSION));
    if !matches!(
        sheet.get("viewLevel").and_then(Value::as_str),
        Some("stations" | "steps")
    ) {
        sheet.insert("viewLevel".into(), json!("stations"));
    }
    let mut shift = sheet
        .get("shiftConfig")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(wip) = sheet.remove("initialWipByEdge")
        && !shift.contains_key("initialWipByEdge")
        && wip
            .as_object()
            .is_some_and(|map| map.values().all(Value::is_number))
    {
        shift.insert("initialWipByEdge".into(), wip);
    }
    sheet.insert("shiftConfig".into(), Value::Object(shift));
    let mut finance = sheet
        .get("finance")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let shifts = finance
        .get("shiftCountPerPeriod")
        .and_then(Value::as_f64)
        .filter(|value| *value >= 1.0 && value.is_finite())
        .map(f64::trunc)
        .unwrap_or(1.0);
    let defaults = json!({"costPeriod":"shift", "shiftCountPerPeriod":shifts,
        "workingDaysPerPeriod":1, "depreciationPeriodShifts":1,
        "depreciationMode":"per_period_allocated", "costAccountingMode":"normalized_period",
        "deriveCountsFromGraph":true, "fixedOverheadAllocationFactor":1.0/shifts});
    let mut applied = false;
    for (key, value) in defaults.as_object().expect("literal object") {
        if finance.get(key).is_none_or(Value::is_null) {
            finance.insert(key.clone(), value.clone());
            applied = true;
        }
    }
    if applied {
        warnings.push(ValidationDiagnostic { code: "PROVISIONAL_FINANCE_DEFAULTS_APPLIED".into(), severity: "warning".into(),
            message_ru: "Для листа применены предварительные значения по умолчанию для периода и амортизации финансов (PROVISIONAL).".into(),
            entity_ids: vec![id], field_path: format!("sheets[{index}].finance") });
    }
    sheet.insert("finance".into(), Value::Object(finance));
    for key in [
        "groups",
        "nodes",
        "edges",
        "stickies",
        "manualMarks",
        "nzpItems",
    ] {
        if !sheet.get(key).is_some_and(Value::is_array) {
            sheet.insert(key.into(), json!([]));
        }
    }
    if !sheet.get("testDivZeroMode").is_some_and(Value::is_boolean) {
        sheet.insert("testDivZeroMode".into(), json!(false));
    }
}

/// Migrate legacy/v1 → v2 → v3. Current/v2 drafts retain all unrelated values.
///
/// Use this JSON boundary for editable drafts; the typed adapter below rejects
/// malformed required values rather than silently inventing calculation inputs.
pub fn migrate_project_document_value(
    raw: &Value,
) -> Result<DocumentValueMigrationResult, DocumentError> {
    assert_supported_document_versions(raw)?;
    let original = raw.as_object().expect("validated object");
    let empty_losses = Vec::new();
    let losses = original
        .get("losses")
        .and_then(Value::as_array)
        .unwrap_or(&empty_losses);
    for (index, loss) in losses.iter().enumerate() {
        if !is_valid_loss_root_source(loss) {
            return Err(DocumentError::invalid(format!(
                "Карточка потерь losses[{index}] содержит некорректный источник коренной причины."
            )));
        }
    }
    let mut document = raw.clone();
    let cloned = document.as_object_mut().expect("validated object");
    let root_version = cloned
        .get("schemaVersion")
        .and_then(Value::as_f64)
        .unwrap_or(1.0);
    if root_version == 2.0 || root_version == f64::from(CURRENT_SCHEMA_VERSION) {
        let migrated = root_version != f64::from(CURRENT_SCHEMA_VERSION);
        if migrated {
            cloned.insert("schemaVersion".into(), json!(CURRENT_SCHEMA_VERSION));
            for sheet in cloned
                .get_mut("sheets")
                .and_then(Value::as_array_mut)
                .expect("validated sheets")
            {
                sheet["schemaVersion"] = json!(CURRENT_SCHEMA_VERSION);
            }
        }
        return Ok(DocumentValueMigrationResult {
            document,
            migrated,
            warnings: vec![],
        });
    }
    cloned.insert("schemaVersion".into(), json!(CURRENT_SCHEMA_VERSION));
    if !cloned
        .get("templateCode")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty())
    {
        cloned.insert("templateCode".into(), json!("custom"));
    }
    cloned
        .entry("compareBaselineSheetId")
        .or_insert(Value::Null);
    cloned.insert("losses".into(), Value::Array(losses.clone()));
    if !cloned.get("version").is_some_and(Value::is_number) {
        cloned.insert("version".into(), json!(1));
    }
    if !cloned
        .get("updatedAt")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty())
    {
        cloned.insert("updatedAt".into(), json!("1970-01-01T00:00:00.000Z"));
    }
    let mut warnings = vec![];
    let sheets = cloned
        .get_mut("sheets")
        .and_then(Value::as_array_mut)
        .expect("validated sheets");
    for (index, sheet) in sheets.iter_mut().enumerate() {
        legacy_sheet(
            sheet.as_object_mut().expect("validated sheet"),
            index,
            &mut warnings,
        );
    }
    let active = original.get("activeSheetId").and_then(Value::as_str);
    if active.is_none()
        || (!sheets.is_empty()
            && !sheets
                .iter()
                .any(|sheet| sheet.get("id").and_then(Value::as_str) == active))
    {
        let first = sheets
            .first()
            .and_then(|sheet| sheet.get("id"))
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(json!(""));
        cloned.insert("activeSheetId".into(), first);
    }
    Ok(DocumentValueMigrationResult {
        document,
        migrated: true,
        warnings,
    })
}

/// Typed import for valid documents, after lossless version migration.
pub fn migrate_project_document(raw: &Value) -> Result<DocumentMigrationResult, DocumentError> {
    let migrated = migrate_project_document_value(raw)?;
    let document = serde_json::from_value(migrated.document).map_err(|error| {
        DocumentError::invalid(format!("Некорректные данные документа проекта: {error}"))
    })?;
    Ok(DocumentMigrationResult {
        document,
        migrated: migrated.migrated,
        warnings: migrated.warnings,
    })
}
