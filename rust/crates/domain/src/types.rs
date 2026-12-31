//! JSON-compatible process documents and calculation contracts.
//!
//! Open string discriminants preserve invalid draft values for the calculation validator.
use crate::{OptionalNullable, ProcessHierarchy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

// Serde otherwise accepts both null and omission for every Option field.
// A missing optional field uses default; a present value must decode as T.
pub(crate) fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

fn schema_version<'de, D: serde::Deserializer<'de>>(input: D) -> Result<u32, D::Error> {
    let n = f64::deserialize(input)?;
    if n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&n) {
        Ok(n as u32)
    } else {
        Err(serde::de::Error::custom(
            "expected an unsigned integer version",
        ))
    }
}

pub const CURRENT_SCHEMA_VERSION: u32 = 3;
pub const CURRENT_ENGINE_VERSION: &str = "2.2.0-provisional";
pub const ISHIKAWA_BRANCHES: [&str; 6] = [
    "Люди",
    "Оборудование",
    "Материалы",
    "Методы",
    "Среда",
    "Измерения",
];
pub type TimeUnit = Option<String>;
pub type NodeKind = String;
pub type TransportMethod = String;
pub type MudaType = String;
pub type IshikawaBranch = String;
pub type ExecutionMode = String;
pub type CycleTimeSource = String;
pub type PlanProfile = String;
pub type CostPeriod = String;
pub type DepreciationMode = String;
pub type CostAccountingMode = String;
pub type SyncState = String;
pub type DiagnosticSeverity = String;
pub type DiagnosticCode = String;
pub type TaktStatus = String;
pub type OptimizationProposalKind = String;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkstationGroup {
    pub id: String,
    pub code: String,
    pub title: String,
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub staff: f64,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub execution_mode: Option<ExecutionMode>,
    #[serde(default, skip_serializing_if = "OptionalNullable::is_missing")]
    pub elapsed_cycle_sec: OptionalNullable<f64>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cycle_time_source: Option<CycleTimeSource>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub assigned_staff_ids: Option<Vec<String>>,
    pub table_cost_rub: f64,
    pub equipment_cost_rub: f64,
    pub area_sqm: f64,
    pub locked: bool,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub collapsed: Option<bool>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessNode {
    pub id: String,
    pub kind: NodeKind,
    pub title: String,
    pub x: f64,
    pub y: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub time_value: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub time_unit: TimeUnit,
    pub staff: f64,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub execution_mode: Option<ExecutionMode>,
    #[serde(default, skip_serializing_if = "OptionalNullable::is_missing")]
    pub elapsed_cycle_sec: OptionalNullable<f64>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cycle_time_source: Option<CycleTimeSource>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub assigned_staff_ids: Option<Vec<String>>,
    pub overhead_rub: f64,
    pub locked: bool,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub station_group_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub step_no: Option<f64>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub depends_on_step_ids: Option<Vec<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub quality_criterion: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub tooling: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub required_skill: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub stock_qty: Option<f64>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub capacity_qty: Option<f64>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub unit_price_rub: Option<f64>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub target_rate_per_shift: Option<f64>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub storage_rule: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ref_sheet_id: Option<String>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessEdge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub method: TransportMethod,
    #[serde(deserialize_with = "Option::deserialize")]
    pub time_value: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub time_unit: TimeUnit,
    pub batch_size: f64,
    #[serde(default, skip_serializing_if = "OptionalNullable::is_missing")]
    pub buffer_capacity: OptionalNullable<f64>,
    pub cost_rub: f64,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StickyNote {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub text: String,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShiftConfig {
    pub shift_label: String,
    pub duration_min: f64,
    pub takt_sec: f64,
    pub target_output: f64,
    pub vpp_limit_min: f64,
    pub time_unit_confirmed: bool,
    pub quality_yield_pct: f64,
    pub rework_units: f64,
    pub defect_units: f64,
    pub initial_pipeline_wip: bool,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub initial_wip_by_edge: Option<BTreeMap<String, f64>>,
    pub single_shared_logist: bool,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub simulation_seed: Option<f64>,
    pub marks_mode: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub control_mark_minutes: Option<Vec<f64>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub plan_profile: Option<PlanProfile>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub custom_plan_by_minute: Option<BTreeMap<String, f64>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub defect_sequence: Option<Vec<bool>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub rework_sequence: Option<Vec<bool>>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShiftMark {
    pub minute: f64,
    pub plan: f64,
    pub fact: f64,
    pub reason: String,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputedShiftMark {
    pub minute: f64,
    pub plan: f64,
    pub fact: f64,
    pub reason: String,
    pub deviation: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NzpItem {
    pub id: String,
    pub name: String,
    pub price_rub: f64,
    pub qty_start: f64,
    pub qty_end: f64,
    pub is_fastener: bool,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafetyViolationItem {
    pub id: String,
    pub title: String,
    pub count: f64,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafetyBlock {
    pub accidents_count: f64,
    pub near_miss_count: f64,
    pub violations: Vec<SafetyViolationItem>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonnelSatisfaction {
    pub work_score: f64,
    pub team_score: f64,
    pub leader_score: f64,
    pub idle_limit_pct: f64,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinancialConfig {
    pub operator_wage_rub: f64,
    pub logist_wage_rub: f64,
    pub logist_count: f64,
    pub otk_wage_rub: f64,
    pub otk_count: f64,
    pub prod_lead_wage_rub: f64,
    pub labor_manager_wage_rub: f64,
    pub impr_manager_wage_rub: f64,
    pub impr_manager_count: f64,
    pub area_rate_per_sqm_rub: f64,
    pub total_area_sqm: f64,
    pub table_cost_rub: f64,
    pub screwdriver_cost_rub: f64,
    pub screwdrivers_count: f64,
    pub material_cost_per_unit_rub: f64,
    pub fixed_overhead_ohr_rub: f64,
    pub safety_fine_per_violation_rub: f64,
    pub revenue_per_unit_rub: f64,
    pub client_claims_rub: f64,
    pub cost_period: CostPeriod,
    pub shift_count_per_period: f64,
    pub working_days_per_period: f64,
    pub depreciation_period_shifts: f64,
    pub depreciation_mode: DepreciationMode,
    pub cost_accounting_mode: CostAccountingMode,
    pub derive_counts_from_graph: bool,
    pub fixed_overhead_allocation_factor: f64,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LossCase8D {
    pub id: String,
    pub sheet_id: String,
    pub node_or_edge_id: String,
    pub node_title: String,
    pub muda_type: MudaType,
    pub observation: String,
    pub whys: Vec<String>,
    pub root_why_index: f64,
    #[serde(default, skip_serializing_if = "OptionalNullable::is_missing")]
    pub root_ishikawa_branch: OptionalNullable<IshikawaBranch>,
    pub ishikawa6_m: Ishikawa6M,
    pub d3_containment: String,
    pub d5_action: String,
    pub target_metric: String,
    pub d8_standardization: String,
    pub status: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub linked_optimization_action: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub version: Option<f64>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub updated_at: Option<String>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessSheet {
    pub id: String,
    pub name: String,
    #[serde(deserialize_with = "schema_version")]
    pub schema_version: u32,
    pub view_level: String,
    pub shift_config: ShiftConfig,
    pub groups: Vec<WorkstationGroup>,
    pub nodes: Vec<ProcessNode>,
    pub edges: Vec<ProcessEdge>,
    pub stickies: Vec<StickyNote>,
    pub manual_marks: Vec<ShiftMark>,
    pub nzp_items: Vec<NzpItem>,
    pub safety: SafetyBlock,
    pub personnel: PersonnelSatisfaction,
    pub finance: FinancialConfig,
    pub test_div_zero_mode: bool,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub hierarchy: Option<ProcessHierarchy>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncMetadata {
    pub local_revision: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub server_version: Option<f64>,
    pub sync_state: SyncState,
    #[serde(deserialize_with = "Option::deserialize")]
    pub last_synced_at: Option<String>,
    #[serde(default, skip_serializing_if = "OptionalNullable::is_missing")]
    pub conflict_server_version: OptionalNullable<f64>,
    #[serde(default, skip_serializing_if = "OptionalNullable::is_missing")]
    pub conflict_server_updated_at: OptionalNullable<String>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDocument {
    pub id: String,
    pub team_id: String,
    pub name: String,
    pub template_code: String,
    #[serde(deserialize_with = "schema_version")]
    pub schema_version: u32,
    pub active_sheet_id: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub compare_baseline_sheet_id: Option<String>,
    pub sheets: Vec<ProcessSheet>,
    pub losses: Vec<LossCase8D>,
    pub version: f64,
    pub updated_at: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub sync_metadata: Option<SyncMetadata>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationDiagnostic {
    pub code: DiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub message_ru: String,
    pub entity_ids: Vec<String>,
    pub field_path: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalculationMetadata {
    pub engine_version: String,
    #[serde(deserialize_with = "schema_version")]
    pub schema_version: u32,
    pub input_hash: String,
    pub calculated_at: String,
    pub is_provisional: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedStation {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub code: String,
    pub is_group: bool,
    pub is_otk: bool,
    pub locked: bool,
    pub staff: f64,
    pub execution_mode: ExecutionMode,
    #[serde(deserialize_with = "Option::deserialize")]
    pub duration_sec: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub elapsed_cycle_sec: Option<f64>,
    pub cycle_time_source: CycleTimeSource,
    pub step_ids: Vec<String>,
    pub overhead_rub: f64,
    pub table_cost_rub: f64,
    pub equipment_cost_rub: f64,
    pub area_sqm: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedEdge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub method: TransportMethod,
    #[serde(deserialize_with = "Option::deserialize")]
    pub transport_time_sec: Option<f64>,
    pub batch_size: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub buffer_capacity: Option<f64>,
    pub requires_shared_logist: bool,
    pub cost_rub: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedGraph {
    pub stations: Vec<NormalizedStation>,
    pub edges: Vec<NormalizedEdge>,
    pub source_ids: Vec<String>,
    pub output_ids: Vec<String>,
    pub excluded_ref_node_ids: Vec<String>,
    pub topological_order: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationMetrics {
    pub station_id: String,
    pub title: String,
    pub code: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub duration_sec: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub elapsed_cycle_sec: Option<f64>,
    pub staff: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub load_pct: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub is_over_takt: Option<bool>,
    pub simulated_utilization_pct: f64,
    pub busy_time_sec: f64,
    pub available_time_sec: f64,
    pub processed_units: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BottleneckResult {
    #[serde(deserialize_with = "Option::deserialize")]
    pub station_id: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub title: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub load_pct: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub elapsed_cycle_sec: Option<f64>,
    pub confidence: String,
    pub reason_ru: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeBufferState {
    pub edge_id: String,
    pub ready_qty: f64,
    pub in_transit_qty: f64,
    pub received_qty: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeBufferChange {
    pub edge_id: String,
    pub ready_qty: f64,
    pub in_transit_qty: f64,
    pub received_qty: f64,
    pub time_sec: f64,
    pub observation_sequence: f64,
    pub cause: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimulationResult {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub edge_buffer_history: Option<EdgeBufferHistory>,
    pub completed: bool,
    pub horizon_sec: f64,
    pub raw_output: f64,
    pub good_output: f64,
    pub defect_units: f64,
    pub rework_units: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub first_raw_output_lead_time_sec: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub first_good_output_lead_time_sec: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub mean_good_lead_time_sec: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub median_good_lead_time_sec: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub simulated_vpp_sec: Option<f64>,
    pub logist_busy_time_sec: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub logist_utilization_pct: Option<f64>,
    pub va_time_sec: f64,
    pub nva_time_sec: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NzpResult {
    pub total_qty_without_fasteners: f64,
    pub total_rub_without_fasteners: f64,
    pub delta_qty_without_fasteners: f64,
    pub fasteners_qty: f64,
    pub items: Vec<NzpResultItem>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinanceCostBreakdown {
    pub operators_labor_rub: f64,
    pub otk_labor_rub: f64,
    pub logist_labor_rub: f64,
    pub management_labor_rub: f64,
    pub area_rent_rub: f64,
    pub tables_and_equipment_rub: f64,
    pub fixed_overhead_rub: f64,
    pub node_overhead_rub: f64,
    pub transport_cost_rub: f64,
    pub materials_consumed_rub: f64,
    pub safety_fines_rub: f64,
    pub client_claims_rub: f64,
    pub ending_wip_reference_rub: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinanceResult {
    pub accounting_status: String,
    pub cost_period: CostPeriod,
    pub cost_accounting_mode: CostAccountingMode,
    pub depreciation_mode: DepreciationMode,
    pub derived_operator_count: f64,
    pub derived_otk_count: f64,
    pub derived_logist_count: f64,
    pub derived_tables_count: f64,
    pub breakdown: FinanceCostBreakdown,
    pub total_period_cost_rub: f64,
    pub revenue_rub: f64,
    pub profit_rub: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub unit_cost_rub: Option<f64>,
    pub division_by_zero: bool,
    pub cost_scope_label_ru: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonnelMetrics {
    pub total_operators_count: f64,
    pub total_available_person_sec: f64,
    pub total_busy_person_sec: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub personnel_idle_pct: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub station_idle_pct: Option<f64>,
    pub idle_limit_pct: f64,
    pub exceeds_idle_limit: bool,
    pub work_score: f64,
    pub team_score: f64,
    pub leader_score: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BzpSummary {
    pub safety_ok: bool,
    #[serde(deserialize_with = "Option::deserialize")]
    pub quality_yield_pct: Option<f64>,
    pub order_completion_pct: f64,
    pub profit_rub: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub personnel_idle_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetAnalysisResult {
    pub is_valid: bool,
    pub validation: Vec<ValidationDiagnostic>,
    pub errors: Vec<ValidationDiagnostic>,
    pub warnings: Vec<ValidationDiagnostic>,
    pub normalized_graph: NormalizedGraph,
    pub station_metrics: Vec<StationMetrics>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub critical_path_lower_bound_sec: Option<f64>,
    pub critical_path_station_ids: Vec<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub simulated_vpp_sec: Option<f64>,
    pub simulated_valid_output: f64,
    pub simulated_raw_output: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub effective_valid_output: Option<f64>,
    pub output_status: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub simulation: Option<SimulationResult>,
    pub marks: Vec<ComputedShiftMark>,
    pub nzp: NzpResult,
    pub finance: FinanceResult,
    pub bottleneck: BottleneckResult,
    pub personnel: PersonnelMetrics,
    pub bzp: BzpSummary,
    pub takt_status: TaktStatus,
    pub calculation_metadata: CalculationMetadata,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovedStepRecord {
    pub step_id: String,
    pub step_title: String,
    pub from_station_id: String,
    pub from_station_code: String,
    pub to_station_id: String,
    pub to_station_code: String,
    pub duration_sec: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizationSnapshotSummary {
    #[serde(deserialize_with = "Option::deserialize")]
    pub effective_valid_output: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub critical_path_lower_bound_sec: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub simulated_vpp_sec: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub bottleneck_station_id: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub bottleneck_title: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub bottleneck_load_pct: Option<f64>,
    pub station_count: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub unit_cost_rub: Option<f64>,
    pub profit_rub: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizationDeltaSummary {
    #[serde(deserialize_with = "Option::deserialize")]
    pub output_delta: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub critical_path_delta_sec: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub vpp_delta_sec: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub bottleneck_load_delta_pct: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub unit_cost_delta_rub: Option<f64>,
    pub profit_delta_rub: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizationProposal {
    pub id: OptimizationProposalKind,
    pub kind: OptimizationProposalKind,
    pub title_ru: String,
    pub description_ru: String,
    pub applicable: bool,
    pub preconditions_ru: Vec<String>,
    pub warnings_ru: Vec<String>,
    pub moved_steps: Vec<MovedStepRecord>,
    pub before: OptimizationSnapshotSummary,
    pub after: OptimizationSnapshotSummary,
    pub delta: OptimizationDeltaSummary,
    pub proposed_sheet: ProcessSheet,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentMigrationResult {
    pub document: ProjectDocument,
    pub migrated: bool,
    pub warnings: Vec<ValidationDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Ishikawa6M {
    #[serde(rename = "Люди")]
    pub people: String,
    #[serde(rename = "Оборудование")]
    pub equipment: String,
    #[serde(rename = "Материалы")]
    pub materials: String,
    #[serde(rename = "Методы")]
    pub methods: String,
    #[serde(rename = "Среда")]
    pub environment: String,
    #[serde(rename = "Измерения")]
    pub measurements: String,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Ishikawa6M {
    pub fn branch(&self, branch: &str) -> Option<&str> {
        match branch {
            "Люди" => Some(&self.people),
            "Оборудование" => Some(&self.equipment),
            "Материалы" => Some(&self.materials),
            "Методы" => Some(&self.methods),
            "Среда" => Some(&self.environment),
            "Измерения" => Some(&self.measurements),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum LossRoot {
    Why {
        index: usize,
        text: String,
    },
    Ishikawa {
        branch: IshikawaBranch,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EdgeBufferHistory {
    Available {
        #[serde(rename = "timelineVersion")]
        timeline_version: u32,
        source: String,
        initial: Vec<EdgeBufferState>,
        changes: Vec<EdgeBufferChange>,
        #[serde(rename = "final")]
        final_state: Vec<EdgeBufferState>,
    },
    NotRecorded {
        #[serde(rename = "timelineVersion")]
        timeline_version: u32,
        source: String,
        #[serde(rename = "final")]
        final_state: Vec<EdgeBufferState>,
    },
    LimitExceeded {
        #[serde(rename = "timelineVersion")]
        timeline_version: u32,
        source: String,
        #[serde(rename = "final")]
        final_state: Vec<EdgeBufferState>,
    },
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NzpResultItem {
    pub id: String,
    pub name: String,
    pub price_rub: f64,
    pub qty_start: f64,
    pub qty_end: f64,
    pub is_fastener: bool,
    pub row_total_rub: f64,
    pub share_pct: f64,
    pub included_in_total: bool,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}
