use pf_domain::*;
use serde_json::{Value, json};

fn project() -> Value {
    serde_json::to_value(create_empty_project(
        "project",
        "team",
        "Процесс",
        "2026-12-30T00:00:00Z",
    ))
    .unwrap()
}

fn versioned(version: u32) -> Value {
    let mut document = project();
    document["schemaVersion"] = json!(version);
    document["sheets"][0]["schemaVersion"] = json!(version);
    document
}

fn equivalent_numbers(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(l, r)| equivalent_numbers(l, r))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .all(|(key, l)| right.get(key).is_some_and(|r| equivalent_numbers(l, r)))
        }
        _ => left == right,
    }
}

#[test]
fn starter_sheet_matches_the_original_frontend_output() {
    let expected: Value =
        serde_json::from_str(include_str!("fixtures/default-sheet.json")).unwrap();
    let actual = serde_json::to_value(create_empty_sheet("default", "Лист 1")).unwrap();
    assert!(equivalent_numbers(&actual, &expected), "{actual:#?}");
    let typed: ProcessSheet = serde_json::from_value(expected).unwrap();
    assert_eq!(typed, create_empty_sheet("default", "Лист 1"));
}

#[test]
fn analysis_contract_roundtrips_the_original_frontend_output() {
    let expected: Value =
        serde_json::from_str(include_str!("fixtures/default-analysis.json")).unwrap();
    let analysis: SheetAnalysisResult = serde_json::from_value(expected.clone()).unwrap();
    assert!(equivalent_numbers(
        &serde_json::to_value(analysis).unwrap(),
        &expected
    ));
}

#[test]
fn factories_create_independent_values_with_unconfirmed_units() {
    let mut first = create_empty_project("p", "t", "n", "timestamp");
    let second = first.clone();
    first.sheets[0]
        .shift_config
        .control_mark_minutes
        .as_mut()
        .unwrap()
        .push(99.0);
    first.sheets[0].safety.violations[0].count = 7.0;
    assert_eq!(
        second.sheets[0]
            .shift_config
            .control_mark_minutes
            .as_ref()
            .unwrap()
            .len(),
        10
    );
    assert_eq!(second.sheets[0].safety.violations[0].count, 0.0);
    assert!(!second.sheets[0].shift_config.time_unit_confirmed);
    assert_eq!(second.sheets[0].schema_version, 3);
    assert_eq!(CURRENT_ENGINE_VERSION, "2.2.0-provisional");
}

#[test]
fn current_documents_roundtrip_unknown_fields_and_nullable_optional_values() {
    let mut raw = project();
    raw["customRoot"] = json!({"keep": [null, false, -3]});
    raw["sheets"][0]["customSheet"] = json!("retain");
    raw["sheets"][0]["nodes"][1]["customNode"] = json!(17);
    raw["sheets"][0]["nodes"][1]["elapsedCycleSec"] = Value::Null;
    raw["sheets"][0]["finance"]["customFinance"] = json!({"field": "value"});
    let typed: ProjectDocument = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(
        typed.sheets[0].nodes[1].elapsed_cycle_sec,
        OptionalNullable::Null
    );
    assert_eq!(
        typed.sheets[0].nodes[0].elapsed_cycle_sec,
        OptionalNullable::Missing
    );
    assert!(equivalent_numbers(
        &serde_json::to_value(typed).unwrap(),
        &raw
    ));
    let migrated = migrate_project_document_value(&raw).unwrap();
    assert_eq!(migrated.document, raw);
    assert!(!migrated.migrated);
    assert!(migrated.warnings.is_empty());
}

#[test]
fn optional_nullable_distinguishes_omission_null_and_value() {
    let raw = serde_json::to_value(create_empty_sheet("sheet", "name")).unwrap();
    for expected in [
        OptionalNullable::Missing,
        OptionalNullable::Null,
        OptionalNullable::Value(12.5),
    ] {
        let mut sheet: ProcessSheet = serde_json::from_value(raw.clone()).unwrap();
        sheet.nodes[1].elapsed_cycle_sec = expected;
        let value = serde_json::to_value(&sheet).unwrap();
        assert_eq!(
            value["nodes"][1].get("elapsedCycleSec").is_none(),
            expected.is_missing()
        );
        let decoded: ProcessSheet = serde_json::from_value(value).unwrap();
        assert_eq!(decoded.nodes[1].elapsed_cycle_sec, expected);
    }
}

#[test]
fn v2_migration_changes_only_schema_labels_and_preserves_invalid_drafts() {
    let mut raw = versioned(2);
    raw["sheets"][0]["finance"]
        .as_object_mut()
        .unwrap()
        .remove("costPeriod");
    raw["sheets"][0]["finance"]["operatorWageRub"] = json!("invalid numeric draft");
    raw["sheets"][0]["personnel"]["workScore"] = Value::Null;
    let before = raw.clone();
    let mut expected = before.clone();
    expected["schemaVersion"] = json!(3);
    expected["sheets"][0]["schemaVersion"] = json!(3);
    let migrated = migrate_project_document_value(&raw).unwrap();
    assert_eq!(migrated.document, expected);
    assert!(migrated.migrated);
    assert!(migrated.warnings.is_empty());
    assert_eq!(raw, before);
    assert!(migrate_project_document(&raw).is_err());
}

#[test]
fn legacy_migration_moves_wip_applies_only_period_defaults_and_retains_source() {
    let mut raw = versioned(1);
    raw.as_object_mut().unwrap().remove("schemaVersion");
    let sheet = raw["sheets"][0].as_object_mut().unwrap();
    sheet.remove("schemaVersion");
    sheet.remove("viewLevel");
    sheet.insert("initialWipByEdge".into(), json!({"edge": 3}));
    sheet["shiftConfig"]
        .as_object_mut()
        .unwrap()
        .remove("initialWipByEdge");
    let finance = sheet.get_mut("finance").unwrap().as_object_mut().unwrap();
    finance.remove("costPeriod");
    finance.remove("fixedOverheadAllocationFactor");
    finance.insert("shiftCountPerPeriod".into(), json!(2.9));
    let before = raw.clone();
    let migrated = migrate_project_document_value(&raw).unwrap();
    assert_eq!(migrated.document["schemaVersion"], 3);
    let sheet = &migrated.document["sheets"][0];
    assert_eq!(sheet["schemaVersion"], 3);
    assert!(sheet.get("initialWipByEdge").is_none());
    assert_eq!(sheet["shiftConfig"]["initialWipByEdge"], json!({"edge": 3}));
    assert_eq!(sheet["finance"]["costPeriod"], "shift");
    assert_eq!(sheet["finance"]["shiftCountPerPeriod"], json!(2.9));
    assert_eq!(
        sheet["finance"]["fixedOverheadAllocationFactor"],
        json!(0.5)
    );
    assert_eq!(migrated.warnings.len(), 1);
    assert_eq!(
        migrated.warnings[0].code,
        "PROVISIONAL_FINANCE_DEFAULTS_APPLIED"
    );
    assert_eq!(raw, before);
}

#[test]
fn legacy_wip_does_not_override_explicit_current_null_or_existing_values() {
    for existing in [Value::Null, json!({"current": 4})] {
        let mut raw = versioned(1);
        raw["sheets"][0]["initialWipByEdge"] = json!({"legacy": 2});
        raw["sheets"][0]["shiftConfig"]["initialWipByEdge"] = existing.clone();
        let migrated = migrate_project_document_value(&raw).unwrap();
        assert_eq!(
            migrated.document["sheets"][0]["shiftConfig"]["initialWipByEdge"],
            existing
        );
    }
}

#[test]
fn invalid_and_future_versions_are_rejected_before_any_relabelling() {
    for version in [
        json!(4),
        json!(99),
        json!(0),
        json!(-1),
        json!(1.5),
        json!("2"),
        Value::Null,
        json!(false),
    ] {
        let mut raw = project();
        raw["schemaVersion"] = version.clone();
        let before = raw.clone();
        let error = migrate_project_document_value(&raw).unwrap_err();
        assert_eq!(error.code, "UNSUPPORTED_SCHEMA_VERSION");
        assert_eq!(error.field_path.as_deref(), Some("schemaVersion"));
        assert_eq!(error.received_version.as_deref(), Some(&version));
        assert_eq!(error.supported_versions, vec![1, 2, 3]);
        assert_eq!(raw, before);
    }
    for (root, sheet) in [(1, 2), (2, 1), (2, 3), (3, 2), (3, 4)] {
        let mut raw = versioned(root);
        raw["sheets"][0]["schemaVersion"] = json!(sheet);
        let error = migrate_project_document_value(&raw).unwrap_err();
        assert_eq!(error.field_path.as_deref(), Some("sheets[0].schemaVersion"));
    }
}

#[test]
fn old_schemas_reject_even_null_hierarchy() {
    for version in [1, 2] {
        let mut raw = versioned(version);
        raw["sheets"][0]["hierarchy"] = Value::Null;
        assert!(
            migrate_project_document_value(&raw)
                .unwrap_err()
                .message
                .contains("hierarchy")
        );
    }
    let mut current = versioned(3);
    current["sheets"][0]["hierarchy"] = Value::Null;
    assert_eq!(
        migrate_project_document_value(&current).unwrap().document,
        current
    );
}

#[test]
fn malformed_document_and_loss_roots_are_rejected() {
    for raw in [Value::Null, json!([]), json!({}), json!({"sheets":[null]})] {
        assert!(migrate_project_document_value(&raw).is_err());
    }
    let mut raw = project();
    raw["losses"] = json!([{"whys": [], "rootWhyIndex": -1, "ishikawa6M": {}}]);
    assert!(
        migrate_project_document_value(&raw)
            .unwrap_err()
            .message
            .contains("losses[0]")
    );
}

#[test]
fn selected_loss_root_preserves_nonempty_original_text() {
    let mut loss = LossCase8D {
        whys: vec!["  причина  ".into()],
        root_why_index: 0.0,
        ..Default::default()
    };
    assert_eq!(
        get_loss_root(&loss),
        Some(LossRoot::Why {
            index: 0,
            text: "  причина  ".into()
        })
    );
    loss.root_why_index = -1.0;
    loss.root_ishikawa_branch = OptionalNullable::Value("Люди".into());
    loss.ishikawa6_m.people = "  обучение  ".into();
    assert_eq!(
        get_loss_root(&loss),
        Some(LossRoot::Ishikawa {
            branch: "Люди".into(),
            text: "  обучение  ".into()
        })
    );
    let serialized = serde_json::to_value(&loss).unwrap();
    assert!(is_valid_loss_root_source(&serialized));
    assert!(serialized.get("ishikawa6M").is_some());
    loss.root_why_index = 0.0;
    assert!(get_loss_root(&loss).is_none());
    assert!(!is_valid_loss_root_source(
        &serde_json::to_value(loss).unwrap()
    ));
}

#[test]
fn historical_and_new_buffer_histories_deserialize() {
    let mut raw: Value =
        serde_json::from_str(include_str!("fixtures/default-analysis.json")).unwrap();
    let simulation = json!({"completed":true,"horizonSec":20,"rawOutput":1,"goodOutput":1,
        "defectUnits":0,"reworkUnits":0,"firstRawOutputLeadTimeSec":1,"firstGoodOutputLeadTimeSec":1,
        "meanGoodLeadTimeSec":1,"medianGoodLeadTimeSec":1,"simulatedVppSec":1,
        "logistBusyTimeSec":0,"logistUtilizationPct":null,"vaTimeSec":1,"nvaTimeSec":0});
    raw["simulation"] = simulation;
    let historical: SheetAnalysisResult = serde_json::from_value(raw.clone()).unwrap();
    assert!(historical.simulation.unwrap().edge_buffer_history.is_none());
    for status in ["available", "not_recorded", "limit_exceeded"] {
        let mut history =
            json!({"timelineVersion":1,"source":"simulation","status":status,"final":[]});
        if status == "available" {
            history["initial"] = json!([]);
            history["changes"] = json!([]);
        }
        raw["simulation"]["edgeBufferHistory"] = history.clone();
        let typed: SheetAnalysisResult = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(typed.simulation.unwrap().edge_buffer_history.unwrap()).unwrap(),
            history
        );
    }
}
#[test]
fn typed_import_rejects_invalid_omissions_and_nulls_while_raw_migration_preserves_them() {
    for path in [
        "/sheets/0/nodes/1/executionMode",
        "/sheets/0/shiftConfig/initialWipByEdge",
        "/sheets/0/hierarchy",
        "/syncMetadata",
    ] {
        let mut raw = project();
        let (parent, key) = path.rsplit_once('/').unwrap();
        raw.pointer_mut(parent).unwrap()[key] = Value::Null;
        assert!(migrate_project_document(&raw).is_err(), "{path}");
        assert_eq!(migrate_project_document_value(&raw).unwrap().document, raw);
    }
    for (path, field) in [
        ("/sheets/0/nodes/0", "timeUnit"),
        ("/sheets/0/edges/0", "timeValue"),
        ("", "compareBaselineSheetId"),
    ] {
        let mut raw = project();
        raw.pointer_mut(path)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field)
            .unwrap();
        assert!(migrate_project_document(&raw).is_err(), "{field}");
        assert_eq!(migrate_project_document_value(&raw).unwrap().document, raw);
    }
}

#[test]
fn integral_json_versions_accept_exponents_and_missing_current_sheet_versions_fail() {
    let mut raw = project();
    raw["schemaVersion"] = json!(3.0);
    raw["sheets"][0]["schemaVersion"] = serde_json::from_str("3e0").unwrap();
    assert!(!migrate_project_document(&raw).unwrap().migrated);
    for version in [2, 3] {
        let mut raw = versioned(version);
        raw["sheets"][0]
            .as_object_mut()
            .unwrap()
            .remove("schemaVersion");
        assert_eq!(
            migrate_project_document_value(&raw)
                .unwrap_err()
                .field_path
                .as_deref(),
            Some("sheets[0].schemaVersion")
        );
    }
}

#[test]
fn typed_loss_preserves_extra_ishikawa_values_and_selected_root() {
    let mut raw = project();
    let mut loss = LossCase8D {
        root_why_index: -1.0,
        root_ishikawa_branch: OptionalNullable::Value("Среда".into()),
        ..Default::default()
    };
    loss.ishikawa6_m.environment = "Освещение".into();
    raw["losses"] = json!([loss]);
    raw["losses"][0]["ishikawa6M"]["extra"] = json!("text");
    let typed = migrate_project_document(&raw).unwrap().document;
    assert!(equivalent_numbers(&json!(typed), &raw));
}
