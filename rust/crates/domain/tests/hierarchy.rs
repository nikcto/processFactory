use pf_domain::*;
use serde_json::{Value, json};

fn sheet(hierarchy: Value) -> Value {
    json!({"groups":[], "nodes":[{"id":"station", "kind":"operation"}], "edges":[], "stickies":[], "hierarchy":hierarchy})
}
fn container(id: &str, parent: Value, members: Value) -> Value {
    json!({"id":id,"title":"Процесс","parentContainerId":parent,"memberEntityIds":members})
}
fn codes(value: &Value) -> Vec<String> {
    validate_hierarchy_value(value)
        .diagnostics
        .into_iter()
        .map(|d| d.code)
        .collect()
}

#[test]
fn valid_nested_hierarchy_and_absence_do_not_require_other_production_fields() {
    assert!(validate_hierarchy_value(&json!({})).is_valid);
    let raw = sheet(
        json!({"containers":[container("parent", Value::Null, json!([])),container("child", json!("parent"), json!(["station"]))]}),
    );
    assert!(validate_hierarchy_value(&raw).is_valid);
}

#[test]
fn invalid_structure_is_reported_before_reference_errors() {
    for raw in [
        Value::Null,
        json!([]),
        json!({}),
        json!({"containers":false}),
        json!({"containers":[null]}),
        json!({"containers":[{"id":"a","title":"valid","memberEntityIds":[]}]}),
    ] {
        assert!(codes(&sheet(raw)).contains(&"HIERARCHY_INVALID_STRUCTURE".into()));
    }
    assert_eq!(
        codes(&sheet(json!({"containers":[]}))),
        vec!["HIERARCHY_EMPTY_CONTAINER"]
    );
    let mut node = container("container", Value::Null, json!(["station"]));
    node["unexpected"] = json!(1);
    let diagnostics = validate_hierarchy_value(&sheet(json!({"containers":[node]}))).diagnostics;
    assert_eq!(
        diagnostics[0].field_path,
        "hierarchy.containers[0].unexpected"
    );
}

#[test]
fn duplicate_ids_memberships_and_ineligible_entities_are_rejected() {
    let duplicate =
        sheet(json!({"containers":[container("station",Value::Null,json!(["station"]))]}));
    assert_eq!(codes(&duplicate), vec!["HIERARCHY_DUPLICATE_ID"]);
    let repeated = sheet(
        json!({"containers":[container("a",Value::Null,json!(["station"])),container("b",Value::Null,json!(["station"]))]}),
    );
    assert_eq!(codes(&repeated), vec!["HIERARCHY_DUPLICATE_MEMBERSHIP"]);
    let mut ineligible =
        sheet(json!({"containers":[container("a",Value::Null,json!(["station"]))]}));
    ineligible["nodes"][0]["kind"] = json!("warehouse");
    assert_eq!(codes(&ineligible), vec!["HIERARCHY_INVALID_STRUCTURE"]);
}

#[test]
fn dangling_parents_members_and_cycles_have_specific_diagnostics() {
    let missing = sheet(json!({"containers":[container("a",json!("missing"),json!(["unknown"]))]}));
    assert_eq!(
        codes(&missing),
        vec![
            "HIERARCHY_DANGLING_REFERENCE",
            "HIERARCHY_DANGLING_REFERENCE"
        ]
    );
    let cycle = sheet(
        json!({"containers":[container("a",json!("b"),json!(["station"])),container("b",json!("a"),json!([]))]}),
    );
    assert_eq!(codes(&cycle), vec!["HIERARCHY_PARENT_CYCLE"]);
    let self_cycle = sheet(json!({"containers":[container("a",json!("a"),json!(["station"]))]}));
    assert_eq!(codes(&self_cycle), vec!["HIERARCHY_PARENT_CYCLE"]);
}

#[test]
fn empty_containers_and_excessive_depth_are_rejected() {
    let empty = sheet(json!({"containers":[container("a",Value::Null,json!([]))]}));
    assert_eq!(codes(&empty), vec!["HIERARCHY_EMPTY_CONTAINER"]);
    let containers: Vec<Value> = (0..33)
        .map(|index| {
            container(
                &format!("c{index}"),
                if index == 0 {
                    Value::Null
                } else {
                    json!(format!("c{}", index - 1))
                },
                if index == 32 {
                    json!(["station"])
                } else {
                    json!([])
                },
            )
        })
        .collect();
    assert_eq!(
        codes(&sheet(json!({"containers":containers}))),
        vec!["HIERARCHY_LIMIT_EXCEEDED"]
    );
}

#[test]
fn unicode_limits_count_scalar_values_and_total_members_are_bounded() {
    let mut node = container("container", Value::Null, json!(["station"]));
    node["title"] = json!("🛠".repeat(200));
    assert!(validate_hierarchy_value(&sheet(json!({"containers":[node.clone()]}))).is_valid);
    node["title"] = json!("🛠".repeat(201));
    assert_eq!(
        codes(&sheet(json!({"containers":[node]}))),
        vec!["HIERARCHY_INVALID_STRUCTURE"]
    );
    assert_eq!(
        codes(&sheet(
            json!({"containers":[container("a",Value::Null,json!(vec!["station";6001]))]})
        )),
        vec!["HIERARCHY_LIMIT_EXCEEDED"]
    );
}
fn compare_cases(key: &str, run: impl Fn(&Value, &Value) -> Value) {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/hierarchy.json")).unwrap();
    for (index, case) in fixture[key].as_array().unwrap().iter().enumerate() {
        let mut sheet = fixture["sheet"].clone();
        sheet
            .as_object_mut()
            .unwrap()
            .extend(case["patch"].as_object().unwrap().clone());
        let before = sheet.clone();
        assert_eq!(run(&sheet, case), case["expected"], "{key}[{index}]");
        assert_eq!(sheet, before);
    }
}

#[test]
fn projections_match_original_port_ids_coverage_dependency_rules_and_flat_recovery() {
    compare_cases("projections", |sheet, case| {
        json!(project_hierarchy_value(sheet, &case["focus"]))
    });
}

#[test]
fn command_plans_match_original_cascades_membership_deltas_and_rejections() {
    compare_cases("commands", |sheet, case| {
        json!(prepare_hierarchy_command_value(
            sheet,
            &case["intent"],
            case.get("confirmed")
        ))
    });
}

#[test]
fn typed_patch_at_depth_32_leaves_production_unchanged_and_rejects_depth_33() {
    let mut sheet = create_empty_sheet("s", "Лист");
    let id = sheet.nodes[1].id.clone();
    sheet.hierarchy = Some(ProcessHierarchy {
        containers: (1..=32)
            .map(|i| ProcessContainer {
                id: format!("c{i}"),
                title: format!("Level {i}"),
                parent_container_id: (i > 1).then(|| format!("c{}", i - 1)),
                member_entity_ids: if i == 32 { vec![id.clone()] } else { vec![] },
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    });
    let before = sheet.clone();
    assert!(validate_hierarchy(&sheet).is_valid);
    let projection = project_hierarchy(&sheet, &HierarchyFocus::Sheet);
    assert!(projection.is_valid);
    assert_eq!(projection.edge_coverage.len(), sheet.edges.len());
    assert_eq!(projection.ports.len(), 2);
    let intent = HierarchyIntent::Create {
        id: "c33".into(),
        title: "Too deep".into(),
        parent_container_id: Some("c32".into()),
        member_entity_ids: vec![id.clone()],
    };
    let HierarchyCommandResult::Rejected {
        reason,
        diagnostics,
    } = prepare_hierarchy_command(&sheet, &intent, None)
    else {
        panic!()
    };
    assert_eq!(reason, "intent");
    assert_eq!(diagnostics[0].code, "HIERARCHY_LIMIT_EXCEEDED");
    let dissolve = HierarchyIntent::Dissolve {
        container_id: "c32".into(),
    };
    let HierarchyCommandResult::Ready { plan } =
        prepare_hierarchy_command(&sheet, &dissolve, Some(&["c32".into()]))
    else {
        panic!()
    };
    let HierarchyPatch::Set { hierarchy } = plan.patch else {
        panic!()
    };
    assert_eq!(hierarchy.containers[30].member_entity_ids, vec![id]);
    assert_eq!(sheet, before);
    let raw = json!(sheet);
    assert_eq!(serde_json::from_value::<ProcessSheet>(raw).unwrap(), sheet);
}

#[test]
fn nonconvex_membership_keeps_both_original_material_edges() {
    let raw = json!({"groups":[{"id":"a"},{"id":"b"},{"id":"c"}],"nodes":[],"stickies":[],"edges":[{"id":"ab","from":"a","to":"b"},{"id":"bc","from":"b","to":"c"}],"hierarchy":{"containers":[container("AC",Value::Null,json!(["a","c"]))]}});
    let p = project_hierarchy_value(&raw, &json!({"kind":"sheet"}));
    assert!(p.is_valid);
    assert_eq!(
        p.material_links
            .iter()
            .map(|link| link.edge_id.as_str())
            .collect::<Vec<_>>(),
        ["ab", "bc"]
    );
    assert_eq!(p.ports.len(), 2);
    assert!(p.edge_coverage.iter().all(|e| e.visibility == "visible"));
}
#[test]
fn unicode_whitespace_and_diagnostic_order_match_javascript() {
    let mut c = container("id", Value::Null, json!(["station"]));
    c["title"] = json!("\u{feff}");
    assert_eq!(
        codes(&sheet(json!({"containers":[c.clone()]}))),
        ["HIERARCHY_INVALID_STRUCTURE"]
    );
    c["title"] = json!("\u{85}");
    let mut raw = sheet(json!({"containers":[c]}));
    assert!(validate_hierarchy_value(&raw).is_valid);
    raw["hierarchy"]["\u{e001}"] = json!(true);
    raw["hierarchy"]["🛠"] = json!(true);
    let d = validate_hierarchy_value(&raw).diagnostics;
    assert_eq!(d[0].field_path, "hierarchy.🛠");
    let typed = ProcessSheet {
        hierarchy: Some(serde_json::from_value(raw["hierarchy"].clone()).unwrap()),
        ..Default::default()
    };
    assert_eq!(validate_hierarchy(&typed).diagnostics, d);
}
