use crate::{
    graph::{Graph, Validation},
    preflight::*,
    runtime::Runtime,
    *,
};
use pf_domain::{
    ComputedShiftMark, EdgeBufferHistory, EdgeBufferState, NormalizedGraph, PersonnelMetrics,
    ProcessSheet, SimulationResult, StationMetrics,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FiniteSimulationOptions {
    pub source_units_by_id: Option<BTreeMap<String, f64>>,
    pub horizon_sec: Option<f64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimulationRun {
    pub simulation: SimulationResult,
    pub station_metrics: Vec<StationMetrics>,
    pub marks: Vec<ComputedShiftMark>,
    pub personnel: PersonnelMetrics,
    pub diagnostics: Vec<Value>,
    pub outputs: Vec<Value>,
    pub trace: Vec<Value>,
    pub remaining_by_edge: BTreeMap<String, usize>,
}
pub fn run_finite_simulation(
    graph: &NormalizedGraph,
    sheet: &ProcessSheet,
    options: &FiniteSimulationOptions,
) -> SimResult<SimulationRun> {
    run_discrete_simulation(graph, sheet, options)
}
pub fn run_discrete_simulation(
    graph: &NormalizedGraph,
    sheet: &ProcessSheet,
    options: &FiniteSimulationOptions,
) -> SimResult<SimulationRun> {
    let sheet = sheet_value(sheet);
    let validation = graph::validate(&sheet);
    let mut g = graph.clone();
    g.stations.sort_by(|a, b| cmp_ids(&a.id, &b.id));
    g.edges.sort_by(|a, b| cmp_ids(&a.id, &b.id));
    simulate(&g, &sheet, &validation, options, true)
}
pub fn edge_buffers_at(
    history: &EdgeBufferHistory,
    time_sec: f64,
    horizon_sec: f64,
) -> Result<Option<Vec<EdgeBufferState>>, String> {
    if !horizon_sec.is_finite() || !(0.0..=horizon_sec).contains(&time_sec) {
        return Err(
            "Время среза должно находиться в пределах конечного неотрицательного горизонта.".into(),
        );
    }
    let EdgeBufferHistory::Available {
        initial, changes, ..
    } = history
    else {
        return Ok(None);
    };
    let mut states: BTreeMap<_, _> = initial.iter().map(|v| (&v.edge_id, v.clone())).collect();
    for c in changes.iter().take_while(|c| c.time_sec <= time_sec) {
        states.insert(
            &c.edge_id,
            EdgeBufferState {
                edge_id: c.edge_id.clone(),
                ready_qty: c.ready_qty,
                in_transit_qty: c.in_transit_qty,
                received_qty: c.received_qty,
            },
        );
    }
    let mut result: Vec<_> = states.into_values().collect();
    result.sort_by(|a, b| cmp_ids(&a.edge_id, &b.edge_id));
    Ok(Some(result))
}
fn sum_time(intervals: &[(f64, f64)], h: f64) -> f64 {
    intervals
        .iter()
        .map(|&(start, end)| (end.min(h) - start).max(0.))
        .fold(0.0, |sum, interval| sum + interval)
}
fn calendar(intervals: &[(f64, f64)], h: f64) -> f64 {
    let mut prev: f64 = 0.;
    let mut total = 0.;
    for &(start, end) in intervals {
        let end = end.min(h);
        total += (end - prev.max(start)).max(0.);
        prev = prev.max(end)
    }
    total
}
fn marks(
    sheet: &Value,
    good: &[f64],
    ds: &mut Vec<Value>,
    h: f64,
) -> SimResult<Vec<ComputedShiftMark>> {
    let cfg = &sheet["shiftConfig"];
    if s(&cfg["marksMode"]) == "manual" {
        return Ok(manual_marks(sheet));
    }
    let custom = s(&cfg["planProfile"]) == "custom";
    if !custom {
        ds.push(warning(
            "PROVISIONAL_PLAN_PROFILE",
            "План выпуска рассчитан линейно по длительности смены.",
            "shiftConfig.planProfile",
            &[],
        ))
    }
    let duration = n(&cfg["durationMin"]);
    graph::control_minutes(sheet)
        .into_iter()
        .filter(|m| *m <= duration && m * 60. <= h)
        .map(|minute| {
            let plan = if custom {
                n(&cfg["customPlanByMinute"][hash::js_number(minute)])
            } else {
                (n(&cfg["targetOutput"]) * minute / duration).round()
            };
            if !plan.is_finite() || plan < 0. {
                return Err(invalid(
                    "Для каждой контрольной отметки нужен явный пользовательский план.",
                    "shiftConfig.customPlanByMinute",
                    None,
                ));
            }
            let fact = good.partition_point(|&t| t <= minute * 60.) as f64;
            Ok(ComputedShiftMark {
                minute,
                plan,
                fact,
                deviation: fact - plan,
                reason: String::new(),
            })
        })
        .collect()
}
pub(crate) fn manual_marks(sheet: &Value) -> Vec<ComputedShiftMark> {
    arr(&sheet["manualMarks"])
        .iter()
        .map(|m| ComputedShiftMark {
            minute: n(&m["minute"]),
            plan: n(&m["plan"]),
            fact: n(&m["fact"]),
            reason: s(&m["reason"]).into(),
            deviation: n(&m["fact"]) - n(&m["plan"]),
        })
        .collect()
}
pub(crate) fn personnel_base(sheet: &Value) -> PersonnelMetrics {
    let p = &sheet["personnel"];
    PersonnelMetrics {
        idle_limit_pct: num(&p["idleLimitPct"]).unwrap_or_default(),
        work_score: num(&p["workScore"]).unwrap_or_default(),
        team_score: num(&p["teamScore"]).unwrap_or_default(),
        leader_score: num(&p["leaderScore"]).unwrap_or_default(),
        ..Default::default()
    }
}
pub(crate) fn simulate(
    g: &Graph,
    sheet: &Value,
    validation: &Validation,
    options: &FiniteSimulationOptions,
    capture: bool,
) -> SimResult<SimulationRun> {
    let settings = prepare(g, sheet, validation, options)?;
    let mut rt = Runtime::execute(g, &settings, capture)?;
    let mut diagnostics = settings.diagnostics;
    let h = settings.horizon;
    let cfg = &sheet["shiftConfig"];
    let quality = n(&cfg["qualityYieldPct"]);
    let mut good = vec![];
    let mut outputs = vec![];
    let (mut defects, mut reworks) = (0., 0.);
    for (i, (id, to, t)) in rt.outputs.iter().enumerate() {
        let defect = if let Some(seq) = cfg.get("defectSequence") {
            b(&seq[i])
        } else {
            (((i + 1) as f64 * quality) / 100.).floor() == (i as f64 * quality / 100.).floor()
        };
        let status = if defect {
            defects += 1.;
            "defect"
        } else if b(&cfg["reworkSequence"][i]) {
            reworks += 1.;
            "rework"
        } else {
            good.push(*t);
            "good"
        };
        if capture {
            outputs.push(json!({"unitId":format!("unit_{id}"),"outputId":to,"timeSec":t,"enteredAtSec":0,"leadTimeSec":t,"status":status}))
        }
    }
    let history = rt.history();
    if matches!(history, EdgeBufferHistory::LimitExceeded { .. }) {
        diagnostics.push(warning("BUFFER_HISTORY_LIMIT_EXCEEDED","История очередей не записана: превышен лимит 200 000 изменений. Итоговое состояние буферов доступно.","simulation.edgeBufferHistory",&[]))
    }
    if rt.stalled {
        diagnostics.push(warning("SIMULATION_STALLED","Поток остановился с остатком НЗП: неполная партия, недостающий комплект или заблокированный буфер.","",&[]))
    }
    let mut station_metrics = vec![];
    let logist_busy_time_sec = sum_time(&rt.logistics, h);
    let mut busy = logist_busy_time_sec;
    let (mut staff, mut otk, mut calendar_total, mut va) = (0., 0., 0., 0.);
    let overflow = || limit("Переполнение агрегатов симуляции.", "");
    for (st, service) in g
        .stations
        .iter()
        .zip(&rt.services)
        .filter(|(st, _)| active(&st.kind))
    {
        let elapsed = sum_time(&service.intervals, h);
        let available = h * if st.execution_mode == "parallel_independent" {
            st.staff
        } else {
            1.
        };
        let utilization = 100. * elapsed / available;
        if !utilization.is_finite() {
            return Err(overflow());
        }
        station_metrics.push(StationMetrics {
            station_id: st.id.clone(),
            title: st.title.clone(),
            code: st.code.clone(),
            duration_sec: st.duration_sec,
            elapsed_cycle_sec: st.elapsed_cycle_sec,
            staff: st.staff,
            simulated_utilization_pct: utilization,
            busy_time_sec: elapsed,
            available_time_sec: available,
            processed_units: service.processed as f64,
            ..Default::default()
        });
        va += elapsed;
        staff += st.staff;
        if st.is_otk {
            otk += st.staff
        }
        busy += elapsed
            * if st.execution_mode == "parallel_split" {
                st.staff
            } else {
                1.
            };
        calendar_total += calendar(&service.intervals, h)
    }
    let finance = &sheet["finance"];
    staff += settings.logistics as f64
        + if b(&finance["deriveCountsFromGraph"]) {
            0.
        } else {
            (n(&finance["otkCount"]) - otk).max(0.)
        };
    let available = staff * h;
    let idle = (available != 0.).then_some(100. * (1. - busy / available));
    let mut personnel = personnel_base(sheet);
    personnel.total_operators_count = staff;
    personnel.total_available_person_sec = available;
    personnel.total_busy_person_sec = busy;
    personnel.personnel_idle_pct = idle;
    personnel.exceeds_idle_limit = idle.is_some_and(|pct| pct > personnel.idle_limit_pct);
    personnel.station_idle_pct = (!station_metrics.is_empty())
        .then_some(100. * (1. - calendar_total / (station_metrics.len() as f64 * h)));
    let first = good.first().copied();
    let middle = good.len() / 2;
    let median = first.map(|_| {
        if good.len() % 2 == 1 {
            good[middle]
        } else {
            (good[middle - 1] + good[middle]) / 2.
        }
    });
    let mean = first.map(|_| good.iter().sum::<f64>() / good.len() as f64);
    let logist_utilization_pct = (settings.logistics > 0)
        .then_some(100. * logist_busy_time_sec / (h * settings.logistics as f64));
    if [
        mean,
        median,
        logist_utilization_pct,
        idle,
        personnel.station_idle_pct,
        Some(va),
        Some(rt.nva),
        Some(busy),
    ]
    .into_iter()
    .flatten()
    .any(|v| !v.is_finite())
    {
        return Err(overflow());
    }
    let simulation = SimulationResult {
        edge_buffer_history: Some(history),
        completed: rt.completed,
        horizon_sec: h,
        raw_output: rt.outputs.len() as f64,
        good_output: good.len() as f64,
        defect_units: defects,
        rework_units: reworks,
        first_raw_output_lead_time_sec: rt.outputs.first().map(|v| v.2),
        first_good_output_lead_time_sec: first,
        mean_good_lead_time_sec: mean,
        median_good_lead_time_sec: median,
        simulated_vpp_sec: first,
        logist_busy_time_sec,
        logist_utilization_pct,
        va_time_sec: va,
        nva_time_sec: rt.nva,
    };
    let marks = marks(sheet, &good, &mut diagnostics, h)?;
    Ok(SimulationRun {
        simulation,
        station_metrics,
        marks,
        personnel,
        diagnostics,
        outputs,
        trace: rt.trace,
        remaining_by_edge: rt.remaining,
    })
}

/// Legacy adapter for a single unbranched flow. All accounting uses the same
/// runtime as the full analysis, including service cut off at the horizon.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinearFlowResult {
    pub completed: bool,
    pub input_units: f64,
    pub horizon_sec: f64,
    pub raw_output: f64,
    pub first_raw_output_lead_time_sec: Option<f64>,
    pub mean_raw_lead_time_sec: Option<f64>,
    pub output_lead_times_sec: Vec<f64>,
    pub station_busy_time_sec: BTreeMap<String, f64>,
    pub station_available_time_sec: BTreeMap<String, f64>,
    pub va_time_sec: f64,
    pub nva_time_sec: f64,
    pub model_status: String,
}
pub fn simulate_linear_flow(
    graph: &NormalizedGraph,
    input_units: f64,
    horizon_sec: f64,
) -> SimResult<LinearFlowResult> {
    let mut incoming = BTreeSet::new();
    let mut outgoing = BTreeSet::new();
    if graph.source_ids.len() != 1
        || graph.output_ids.len() != 1
        || graph.edges.iter().any(|e| {
            e.batch_size != 1.
                || e.buffer_capacity.is_some()
                || e.requires_shared_logist
                || !incoming.insert(&e.to)
                || !outgoing.insert(&e.from)
        })
        || graph
            .stations
            .iter()
            .any(|st| st.execution_mode == "parallel_split")
    {
        return Err(invalid(
            "Линейный адаптер допускает только простую цепочку без партий, буферов и общего логиста.",
            "",
            None,
        ));
    }
    let mut sheet = pf_domain::create_empty_sheet("linear-adapter", "Лист 1");
    sheet.shift_config.duration_min = horizon_sec / 60.;
    sheet.shift_config.control_mark_minutes = Some(vec![]);
    sheet.nodes = graph
        .stations
        .iter()
        .map(|st| pf_domain::ProcessNode {
            id: st.id.clone(),
            kind: if st.kind == "zone" {
                "operation".into()
            } else {
                st.kind.clone()
            },
            title: st.title.clone(),
            time_value: st.duration_sec,
            time_unit: st.duration_sec.map(|_| "сек".into()),
            staff: if matches!(st.kind.as_str(), "warehouse" | "output") {
                0.
            } else {
                st.staff
            },
            execution_mode: Some(st.execution_mode.clone()),
            elapsed_cycle_sec: st
                .elapsed_cycle_sec
                .filter(|v| *v > 0.)
                .map(Into::into)
                .unwrap_or_default(),
            stock_qty: (st.kind == "warehouse").then_some(input_units),
            ..Default::default()
        })
        .collect();
    sheet.edges = graph
        .edges
        .iter()
        .map(|e| pf_domain::ProcessEdge {
            id: e.id.clone(),
            from: e.from.clone(),
            to: e.to.clone(),
            method: e.method.clone(),
            time_value: e.transport_time_sec,
            time_unit: e.transport_time_sec.map(|_| "сек".into()),
            batch_size: 1.,
            ..Default::default()
        })
        .collect();
    let mut normalized = graph.clone();
    for st in &mut normalized.stations {
        if matches!(st.kind.as_str(), "warehouse" | "output") {
            st.staff = 0.;
            st.duration_sec = Some(0.);
            st.elapsed_cycle_sec = Some(0.)
        }
    }
    let result = run_discrete_simulation(
        &normalized,
        &sheet,
        &FiniteSimulationOptions {
            horizon_sec: Some(horizon_sec),
            ..Default::default()
        },
    )?;
    let output_lead_times_sec: Vec<_> = result
        .outputs
        .iter()
        .map(|v| n(&v["leadTimeSec"]))
        .collect();
    let sim = result.simulation;
    Ok(LinearFlowResult {
        completed: sim.completed,
        input_units,
        horizon_sec,
        raw_output: sim.raw_output,
        first_raw_output_lead_time_sec: sim.first_raw_output_lead_time_sec,
        mean_raw_lead_time_sec: (!output_lead_times_sec.is_empty())
            .then(|| output_lead_times_sec.iter().sum::<f64>() / sim.raw_output),
        output_lead_times_sec,
        station_busy_time_sec: result
            .station_metrics
            .iter()
            .map(|m| (m.station_id.clone(), m.busy_time_sec))
            .collect(),
        station_available_time_sec: result
            .station_metrics
            .iter()
            .map(|m| (m.station_id.clone(), m.available_time_sec))
            .collect(),
        va_time_sec: sim.va_time_sec,
        nva_time_sec: sim.nva_time_sec,
        model_status: "PROVISIONAL".into(),
    })
}
