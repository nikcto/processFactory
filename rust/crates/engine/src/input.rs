//! serde_json represents non-finite f64 values as null. A draft may contain
//! them before persistence. Restore the engine's canonical number markers so
//! validation and hashing can distinguish a missing input from an invalid one.
use crate::*;
fn marker(v: f64) -> Value {
    json!({"$number":if v.is_nan(){"NaN"}else if v.is_sign_negative(){"-Infinity"}else{"Infinity"}})
}
macro_rules! preserve {
    ($object:expr, $($key:literal => $value:expr),+) => {
        $(if let Some(number) = Option::<f64>::from($value).filter(|v| !v.is_finite()) {
            $object[$key] = marker(number);
        })+
    };
}
pub(crate) fn sheet_value(sheet: &pf_domain::ProcessSheet) -> Value {
    let mut raw = json!(sheet);
    for (i, item) in sheet.groups.iter().enumerate() {
        preserve!(raw["groups"][i],
            "staff" => item.staff,
            "elapsedCycleSec" => item.elapsed_cycle_sec.into_option(),
            "tableCostRub" => item.table_cost_rub,
            "equipmentCostRub" => item.equipment_cost_rub,
            "areaSqm" => item.area_sqm
        );
    }
    for (i, item) in sheet.nodes.iter().enumerate() {
        preserve!(raw["nodes"][i],
            "timeValue" => item.time_value,
            "staff" => item.staff,
            "elapsedCycleSec" => item.elapsed_cycle_sec.into_option(),
            "overheadRub" => item.overhead_rub,
            "stepNo" => item.step_no,
            "stockQty" => item.stock_qty,
            "capacityQty" => item.capacity_qty,
            "unitPriceRub" => item.unit_price_rub,
            "targetRatePerShift" => item.target_rate_per_shift
        );
    }
    for (i, item) in sheet.edges.iter().enumerate() {
        preserve!(raw["edges"][i],
            "timeValue" => item.time_value,
            "batchSize" => item.batch_size,
            "bufferCapacity" => item.buffer_capacity.into_option(),
            "costRub" => item.cost_rub
        );
    }
    for (i, item) in sheet.manual_marks.iter().enumerate() {
        preserve!(raw["manualMarks"][i],
            "minute" => item.minute,
            "plan" => item.plan,
            "fact" => item.fact
        );
    }
    for (i, item) in sheet.nzp_items.iter().enumerate() {
        preserve!(raw["nzpItems"][i],
            "priceRub" => item.price_rub,
            "qtyStart" => item.qty_start,
            "qtyEnd" => item.qty_end
        );
    }
    for (i, item) in sheet.safety.violations.iter().enumerate() {
        preserve!(raw["safety"]["violations"][i],
            "count" => item.count
        );
    }
    preserve!(raw["shiftConfig"],
        "durationMin" => sheet.shift_config.duration_min,
        "taktSec" => sheet.shift_config.takt_sec,
        "targetOutput" => sheet.shift_config.target_output,
        "vppLimitMin" => sheet.shift_config.vpp_limit_min,
        "qualityYieldPct" => sheet.shift_config.quality_yield_pct,
        "reworkUnits" => sheet.shift_config.rework_units,
        "defectUnits" => sheet.shift_config.defect_units,
        "simulationSeed" => sheet.shift_config.simulation_seed
    );
    preserve!(raw["safety"],
        "accidentsCount" => sheet.safety.accidents_count,
        "nearMissCount" => sheet.safety.near_miss_count
    );
    preserve!(raw["finance"],
        "operatorWageRub" => sheet.finance.operator_wage_rub,
        "logistWageRub" => sheet.finance.logist_wage_rub,
        "logistCount" => sheet.finance.logist_count,
        "otkWageRub" => sheet.finance.otk_wage_rub,
        "otkCount" => sheet.finance.otk_count,
        "prodLeadWageRub" => sheet.finance.prod_lead_wage_rub,
        "laborManagerWageRub" => sheet.finance.labor_manager_wage_rub,
        "imprManagerWageRub" => sheet.finance.impr_manager_wage_rub,
        "imprManagerCount" => sheet.finance.impr_manager_count,
        "areaRatePerSqmRub" => sheet.finance.area_rate_per_sqm_rub,
        "totalAreaSqm" => sheet.finance.total_area_sqm,
        "tableCostRub" => sheet.finance.table_cost_rub,
        "screwdriverCostRub" => sheet.finance.screwdriver_cost_rub,
        "screwdriversCount" => sheet.finance.screwdrivers_count,
        "materialCostPerUnitRub" => sheet.finance.material_cost_per_unit_rub,
        "fixedOverheadOhrRub" => sheet.finance.fixed_overhead_ohr_rub,
        "safetyFinePerViolationRub" => sheet.finance.safety_fine_per_violation_rub,
        "revenuePerUnitRub" => sheet.finance.revenue_per_unit_rub,
        "clientClaimsRub" => sheet.finance.client_claims_rub,
        "shiftCountPerPeriod" => sheet.finance.shift_count_per_period,
        "workingDaysPerPeriod" => sheet.finance.working_days_per_period,
        "depreciationPeriodShifts" => sheet.finance.depreciation_period_shifts,
        "fixedOverheadAllocationFactor" => sheet.finance.fixed_overhead_allocation_factor
    );
    preserve!(raw["personnel"],
        "workScore" => sheet.personnel.work_score,
        "teamScore" => sheet.personnel.team_score,
        "leaderScore" => sheet.personnel.leader_score,
        "idleLimitPct" => sheet.personnel.idle_limit_pct
    );
    let cfg = &sheet.shift_config;
    for (key, map) in [
        ("initialWipByEdge", &cfg.initial_wip_by_edge),
        ("customPlanByMinute", &cfg.custom_plan_by_minute),
    ] {
        for (id, &v) in map.iter().flatten() {
            if !v.is_finite() {
                raw["shiftConfig"][key][id] = marker(v)
            }
        }
    }
    for (i, &v) in cfg.control_mark_minutes.iter().flatten().enumerate() {
        if !v.is_finite() {
            raw["shiftConfig"]["controlMarkMinutes"][i] = marker(v)
        }
    }
    raw
}
