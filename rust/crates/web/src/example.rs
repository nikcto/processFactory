//! Synthetic training shifts. All reported output comes from the simulator.
use pf_domain::{ProcessEdge, ProcessNode, ProcessSheet, create_empty_sheet};
use serde_json::{Value, json};
use uuid::Uuid;

pub fn example_project(mut project: Value) -> Value {
    // Move seal preparation upstream without changing the total work or staffing.
    let before = pump_sheet("До улучшения", 0.0);
    let after = pump_sheet("После улучшения", 40.0);
    project["name"] = json!("Сборка насосов");
    project["compareBaselineSheetId"] = json!(before.id);
    project["activeSheetId"] = json!(after.id);
    project["sheets"] = json!([before, after]);
    project
}

fn pump_sheet(name: &str, transferred_sec: f64) -> ProcessSheet {
    let mut sheet = create_empty_sheet(Uuid::new_v4().to_string(), name);
    let shift = &mut sheet.shift_config;
    shift.shift_label = format!("Учебная смена · {name}");
    shift.time_unit_confirmed = true;
    shift.duration_min = 20.0;
    shift.target_output = 10.0;
    shift.takt_sec = shift.duration_min * 60.0 / shift.target_output;

    let mut warehouse = sheet.nodes[0].clone();
    warehouse.title = "Склад деталей".into();
    warehouse.stock_qty = Some(12.0);
    let mut customer = sheet.nodes[2].clone();
    customer.target_rate_per_shift = Some(shift.target_output);
    customer.title = "Потребитель".into();
    customer.x = 1040.0;
    let station = |n: u32, title: &str, seconds: f64| ProcessNode {
        id: format!("{}_op_{n}", sheet.id),
        title: title.into(),
        x: 80.0 + f64::from(n) * 240.0,
        time_value: Some(seconds),
        ..sheet.nodes[1].clone()
    };
    sheet.nodes = vec![
        warehouse,
        station(1, "Подготовка деталей", 48.0 + transferred_sec),
        station(2, "Сборка насоса", 140.0 - transferred_sec),
        station(3, "Проверка на течь", 60.0),
        customer,
    ];
    sheet.edges = sheet
        .nodes
        .windows(2)
        .enumerate()
        .map(|(i, pair)| ProcessEdge {
            id: format!("{}_edge_{}", sheet.id, i + 1),
            from: pair[0].id.clone(),
            to: pair[1].id.clone(),
            ..sheet.edges[0].clone()
        })
        .collect();
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_domain::{create_empty_project, migrate_project_document};
    use pf_engine::analyze_sheet;

    #[test]
    fn rebalancing_meets_the_plan_with_the_same_work_content() {
        let now = "2026-12-30T12:00:00Z";
        let source = json!(create_empty_project("project", "team", "", now));
        let example = example_project(source);
        let imported = migrate_project_document(&example).unwrap();
        assert!(!imported.migrated);
        let project = imported.document;
        let [before, after] = project.sheets.as_slice() else {
            panic!("expected two shifts")
        };
        assert_eq!(project.compare_baseline_sheet_id.as_ref(), Some(&before.id));
        assert_eq!(project.active_sheet_id, after.id);
        let work = |s: &ProcessSheet| s.nodes.iter().filter_map(|n| n.time_value).sum::<f64>();
        assert_eq!(work(before), work(after));
        let plan = before.shift_config.target_output;
        assert_eq!(plan, after.shift_config.target_output);
        let a = analyze_sheet(before, now);
        let b = analyze_sheet(after, now);
        assert!(a.is_valid && b.is_valid, "{:?} {:?}", a.errors, b.errors);
        assert_eq!(a.bottleneck.title.as_deref(), Some("Сборка насоса"));
        assert_eq!(a.takt_status, "OVER_TAKT");
        assert_eq!(b.takt_status, "WITHIN_TAKT");
        assert_eq!(a.simulated_valid_output, 7.0);
        assert_eq!(b.simulated_valid_output, plan);
        assert!(b.simulated_valid_output > a.simulated_valid_output);
    }
}
