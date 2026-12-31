//! Deterministic calculation engine. Inputs and timestamps are supplied by callers.
mod analysis;
mod finance;
mod graph;
mod hash;
mod input;
use input::sheet_value;
mod optimizer;
mod preflight;
mod runtime;
mod simulation;

pub use analysis::{
    MetricsOutputBasis, MetricsResult, MetricsSimulationInput, analyze_sheet, analyze_sheet_value,
    compute_metrics_and_bzp, resolve_metrics_output,
};
pub use finance::{calculate_finance, calculate_nzp};
pub use graph::{
    CriticalPathResult, SheetValidationResult, compute_critical_path_lower_bound,
    validate_and_normalize_sheet,
};
pub use hash::{compute_input_hash, compute_input_hash_value, sha256};
pub use optimizer::{
    apply_optimization_proposal, propose_optimizations, propose_optimizations_value,
};
use serde_json::{Value, json};
pub use simulation::{
    FiniteSimulationOptions, LinearFlowResult, SimulationRun, edge_buffers_at,
    run_discrete_simulation, run_finite_simulation, simulate_linear_flow,
};
use std::collections::BTreeSet;

pub(crate) const MAX_SAFE: f64 = 9_007_199_254_740_991.0;
pub(crate) fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
pub(crate) fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
pub(crate) fn n(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}
pub(crate) fn b(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}
pub(crate) fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}
pub(crate) fn strings(v: &Value) -> Vec<String> {
    arr(v).iter().map(|v| s(v).to_owned()).collect()
}
pub(crate) fn diag(code: &str, message: &str, path: &str, ids: &[String], severity: &str) -> Value {
    json!({"code":code,"severity":severity,"messageRu":message,"entityIds":ids,"fieldPath":path})
}
pub(crate) fn warning(code: &str, message: &str, path: &str, ids: &[String]) -> Value {
    diag(code, message, path, ids, "warning")
}
pub(crate) fn error(code: &str, message: &str, path: &str, ids: &[String]) -> Value {
    diag(code, message, path, ids, "error")
}
pub(crate) fn unique(items: Vec<Value>) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    items
        .into_iter()
        .filter(|v| seen.insert(v.to_string()))
        .collect()
}
pub(crate) fn is_error(v: &Value) -> bool {
    s(&v["severity"]) == "error"
}
pub(crate) fn active(kind: &str) -> bool {
    !matches!(kind, "warehouse" | "output" | "ref")
}
pub(crate) fn cmp_ids(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}
