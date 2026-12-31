use crate::*;
use std::collections::BTreeMap;

pub const DEFAULT_SAFETY_TITLES: [&str; 8] = [
    "Работа без СИЗов (перчатки, очки, кепка)",
    "Хождение операторов по площадке / покидание рабочего места",
    "Выполнение участниками не своих функций",
    "Складирование тары в несколько ярусов",
    "Пользование мобильными телефонами",
    "Перемещение тары с комплектующими в руках",
    "Падение комплектующих со стола",
    "Подвижность (ножки не закреплены) рабочих столов",
];

/// A fresh, independent set of the eight standard safety observations.
pub fn create_default_safety_block() -> SafetyBlock {
    SafetyBlock {
        violations: DEFAULT_SAFETY_TITLES
            .iter()
            .enumerate()
            .map(|(index, title)| SafetyViolationItem {
                id: format!("ot_{}", index + 1),
                title: (*title).into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// New shifts require explicit confirmation of time units before calculation.
pub fn create_default_shift_config(shift_label: impl Into<String>) -> ShiftConfig {
    ShiftConfig {
        shift_label: shift_label.into(),
        duration_min: 20.0,
        takt_sec: 120.0,
        target_output: 10.0,
        vpp_limit_min: 10.0,
        quality_yield_pct: 100.0,
        initial_wip_by_edge: Some(BTreeMap::new()),
        single_shared_logist: true,
        marks_mode: "auto".into(),
        control_mark_minutes: Some((1..=10).map(|index| f64::from(index * 2)).collect()),
        plan_profile: Some("linear".into()),
        ..Default::default()
    }
}

/// Financial inputs use an explicit provisional normalized period.
pub fn create_default_financial_config() -> FinancialConfig {
    FinancialConfig {
        operator_wage_rub: 15_000.0,
        logist_wage_rub: 17_000.0,
        logist_count: 0.0,
        otk_wage_rub: 8_000.0,
        otk_count: 0.0,
        prod_lead_wage_rub: 40_000.0,
        labor_manager_wage_rub: 25_000.0,
        impr_manager_wage_rub: 20_000.0,
        impr_manager_count: 2.0,
        area_rate_per_sqm_rub: 1_800.0,
        total_area_sqm: 0.0,
        table_cost_rub: 6_000.0,
        screwdriver_cost_rub: 12_000.0,
        screwdrivers_count: 0.0,
        material_cost_per_unit_rub: 15_000.0,
        fixed_overhead_ohr_rub: 95_000.0,
        safety_fine_per_violation_rub: 2_000.0,
        revenue_per_unit_rub: 70_000.0,
        client_claims_rub: 0.0,
        cost_period: "shift".into(),
        shift_count_per_period: 1.0,
        working_days_per_period: 1.0,
        depreciation_period_shifts: 1.0,
        depreciation_mode: "per_period_allocated".into(),
        cost_accounting_mode: "normalized_period".into(),
        derive_counts_from_graph: true,
        fixed_overhead_allocation_factor: 1.0,
        ..Default::default()
    }
}

pub fn create_default_personnel_satisfaction() -> PersonnelSatisfaction {
    PersonnelSatisfaction {
        work_score: 8.0,
        team_score: 8.0,
        leader_score: 8.0,
        idle_limit_pct: 10.0,
        ..Default::default()
    }
}

/// Build the canonical warehouse → workstation → output starter sheet.
pub fn create_empty_sheet(id: impl Into<String>, name: impl Into<String>) -> ProcessSheet {
    let id = id.into();
    let name = name.into();
    let warehouse_id = format!("{id}_wh");
    let operation_id = format!("{id}_op_1");
    let output_id = format!("{id}_out");
    let node =
        |id: String, kind: &str, title: &str, x: f64, duration: f64, staff: f64| ProcessNode {
            id,
            kind: kind.into(),
            title: title.into(),
            x,
            y: 180.0,
            time_value: Some(duration),
            time_unit: Some("сек".into()),
            staff,
            ..Default::default()
        };
    let edge = |suffix: &str, from: String, to: String| ProcessEdge {
        id: format!("{id}_edge_{suffix}"),
        from,
        to,
        method: "Вручную".into(),
        time_value: Some(2.0),
        time_unit: Some("сек".into()),
        batch_size: 1.0,
        buffer_capacity: OptionalNullable::Null,
        ..Default::default()
    };
    let mut operation = node(
        operation_id.clone(),
        "workstation",
        "Рабочее место 1",
        320.0,
        60.0,
        1.0,
    );
    operation.execution_mode = Some("serial".into());
    ProcessSheet {
        id: id.clone(),
        name: name.clone(),
        schema_version: CURRENT_SCHEMA_VERSION,
        view_level: "stations".into(),
        shift_config: create_default_shift_config(name),
        nodes: vec![
            node(warehouse_id.clone(), "warehouse", "Склад", 80.0, 0.0, 0.0),
            operation,
            node(output_id.clone(), "output", "Выпуск", 560.0, 0.0, 0.0),
        ],
        edges: vec![
            edge("1", warehouse_id, operation_id.clone()),
            edge("2", operation_id, output_id),
        ],
        safety: create_default_safety_block(),
        personnel: create_default_personnel_satisfaction(),
        finance: create_default_financial_config(),
        ..Default::default()
    }
}

/// The timestamp is supplied by the caller to keep construction deterministic.
pub fn create_empty_project(
    id: impl Into<String>,
    team_id: impl Into<String>,
    name: impl Into<String>,
    updated_at: impl Into<String>,
) -> ProjectDocument {
    ProjectDocument {
        id: id.into(),
        team_id: team_id.into(),
        name: name.into(),
        template_code: "custom".into(),
        schema_version: CURRENT_SCHEMA_VERSION,
        active_sheet_id: "sheet_1".into(),
        sheets: vec![create_empty_sheet("sheet_1", "Смена 1 (Базовая)")],
        version: 1.0,
        updated_at: updated_at.into(),
        ..Default::default()
    }
}
