use crate::{graph::Graph, *};
use num_traits::ToPrimitive;
use pf_domain::{
    BottleneckResult, BzpSummary, CURRENT_ENGINE_VERSION, CalculationMetadata, NormalizedStation,
    ProcessSheet, SheetAnalysisResult, StationMetrics, ValidationDiagnostic,
};
use std::collections::BTreeMap;
// Normalize the two significands before division to preserve subnormal ratios.
fn load(duration: f64, slots: f64, takt: f64) -> Option<f64> {
    if duration == 0. {
        return Some(0.);
    }
    let (a, ae) = finance::binary(duration);
    let (b, be) = finance::binary(takt);
    let mut m = a.to_f64()? / b.to_f64()? / slots * 100.;
    let mut e = ae - be;
    while m >= 2. {
        m /= 2.;
        e += 1
    }
    while m < 1. {
        m *= 2.;
        e -= 1
    }
    let v = if e < -1022 {
        m * 2f64.powi(e + 1074) * f64::from_bits(1)
    } else {
        m * 2f64.powi(e)
    };
    v.is_finite().then_some(v)
}
fn completion(target: f64, good: Option<f64>, manual: bool, ds: &mut Vec<Value>) -> f64 {
    let path = "shiftConfig.targetOutput";
    if target == 0. {
        ds.push(warning(
            "DIVISION_BY_ZERO",
            "Процент выполнения не определён при нулевой цели; поле содержит служебный ноль.",
            path,
            &[],
        ))
    } else if let Some(good) = good {
        if target.is_finite() && target > 0. {
            if let Some(v) = load(good, 1., target) {
                return v;
            }
            ds.push(warning(
                "NEGATIVE_VALUE",
                "Процент выполнения не представим; поле содержит служебный ноль.",
                path,
                &[],
            ))
        } else {
            ds.push(warning(
                "NEGATIVE_VALUE",
                "Нужна конечная положительная цель для процента выполнения.",
                path,
                &[],
            ))
        }
    } else {
        ds.push(warning(
            if manual {
                "INCOMPLETE_MANUAL_DATA"
            } else {
                "SIMULATION_INPUT_UNSUPPORTED"
            },
            "Фактический процент выполнения неизвестен; числовое поле содержит служебный ноль.",
            "bzp.orderCompletionPct",
            &[],
        ))
    }
    0.
}
struct Demand<'a> {
    st: &'a NormalizedStation,
    duration: f64,
    slots: f64,
    load: Option<f64>,
}
fn demand<'a>(
    st: &'a NormalizedStation,
    sheet: &Value,
    takt: f64,
    ds: &mut Vec<Value>,
) -> Option<Demand<'a>> {
    let d = st.elapsed_cycle_sec.or(st.duration_sec);
    let split_valid = st.execution_mode != "parallel_split"
        || arr(&sheet[if st.is_group { "groups" } else { "nodes" }])
            .iter()
            .any(|v| s(&v["id"]) == st.id && n(&v["elapsedCycleSec"]) > 0.);
    let ids = std::slice::from_ref(&st.id);
    if !d.is_some_and(|v| v.is_finite() && v >= 0.)
        || !(1.0..=MAX_SAFE).contains(&st.staff)
        || st.staff.fract() != 0.
        || !matches!(
            st.execution_mode.as_str(),
            "serial" | "parallel_split" | "parallel_independent"
        )
        || !split_valid
    {
        ds.push(warning("MISSING_TIME_VALUE","Для ресурсной загрузки нужны корректные время цикла, staff и явный цикл совместной операции.","stations",ids));
        return None;
    }
    let duration = d?;
    let slots = if st.execution_mode == "parallel_independent" {
        st.staff
    } else {
        1.
    };
    let valid = takt.is_finite() && takt > 0.;
    let pct = if valid {
        load(duration, slots, takt)
    } else {
        None
    };
    if valid && pct.is_none() {
        ds.push(warning(
            "NEGATIVE_VALUE",
            "Ресурсная загрузка выходит за представимый числовой диапазон.",
            "shiftConfig.taktSec",
            ids,
        ))
    }
    Some(Demand {
        st,
        duration,
        slots,
        load: pct,
    })
}
fn metrics(
    sheet: &Value,
    g: &Graph,
    input: &MetricsSimulationInput<'_>,
    ds: &mut Vec<Value>,
) -> (Vec<StationMetrics>, BottleneckResult, String) {
    let cfg = &sheet["shiftConfig"];
    let confirmed = b(&cfg["timeUnitConfirmed"]);
    let takt = n(&cfg["taktSec"]);
    let topology = (graph::valid_topology(g)
        || (g.stations.is_empty() && g.topological_order.is_empty() && g.edges.is_empty()))
        && g.edges.iter().map(|e| &e.id).collect::<BTreeSet<_>>().len() == g.edges.len();
    let observations: BTreeMap<_, _> = input
        .station_metrics
        .iter()
        .map(|m| (&m.station_id, m))
        .collect();
    let active_ids: BTreeSet<_> = g
        .stations
        .iter()
        .filter(|st| active(&st.kind))
        .map(|st| &st.id)
        .collect();
    let valid_observations = observations.len() == input.station_metrics.len()
        && observations.keys().all(|id| active_ids.contains(id));
    if !valid_observations {
        ds.push(warning(
            "SIMULATION_INPUT_UNSUPPORTED",
            "Симуляционные метрики содержат чужие или повторные ID станций.",
            "stationMetrics",
            &[],
        ))
    }
    let applicable = topology && takt.is_finite() && takt > 0. && valid_observations;
    if !applicable {
        ds.push(warning("BOTTLENECK_ESTIMATE_ONLY","Для сравнения с тактом требуется корректный DAG, положительный такт и однозначные метрики станций.","graph",&[]))
    }
    let ranks: BTreeMap<_, _> = g
        .topological_order
        .iter()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    let mut ordered: Vec<_> = g.stations.iter().filter(|st| active(&st.kind)).collect();
    if topology {
        ordered.sort_by_key(|st| ranks[&st.id])
    } else {
        ordered.sort_by(|a, b| cmp_ids(&a.id, &b.id))
    }
    let mut incomplete = input.simulation.is_none();
    let mut candidates = vec![];
    let mut measurements = vec![];
    for st in ordered {
        let d = demand(st, sheet, takt, ds);
        let pct = d.as_ref().and_then(|d| d.load);
        incomplete |= pct.is_none();
        if let Some(d) = d.filter(|d| d.duration > 0.) {
            candidates.push(d)
        }
        let mut metric = if let Some(observed) = observations.get(&st.id) {
            (*observed).clone()
        } else {
            incomplete = true;
            ds.push(warning(
                "BOTTLENECK_ESTIMATE_ONLY",
                "Симуляционные измерения станции отсутствуют; нулевые поля являются заполнителями.",
                "stationMetrics",
                std::slice::from_ref(&st.id),
            ));
            StationMetrics {
                station_id: st.id.clone(),
                title: st.title.clone(),
                code: st.code.clone(),
                duration_sec: st.duration_sec,
                elapsed_cycle_sec: st.elapsed_cycle_sec,
                staff: st.staff,
                ..Default::default()
            }
        };
        metric.load_pct = pct.filter(|_| applicable && confirmed);
        metric.is_over_takt = metric.load_pct.map(|l| l > 100.);
        measurements.push(metric)
    }
    let status = if !applicable {
        "NOT_APPLICABLE"
    } else if !confirmed {
        ds.push(warning(
            "UNCONFIRMED_TIME_UNIT",
            "Единицы времени не подтверждены: сравнение с тактом заблокировано.",
            "shiftConfig.timeUnitConfirmed",
            &[],
        ));
        "UNCONFIRMED_UNITS"
    } else if measurements.is_empty() || measurements.iter().any(|m| m.load_pct.is_none()) {
        "NOT_APPLICABLE"
    } else if measurements.iter().any(|m| m.is_over_takt == Some(true)) {
        "OVER_TAKT"
    } else {
        "WITHIN_TAKT"
    };
    let mut bottleneck = BottleneckResult {
        confidence: "UNAVAILABLE".into(),
        reason_ru: "Нет станции с известным положительным временем цикла и корректными ресурсами."
            .into(),
        ..Default::default()
    };
    if let Some(d) = candidates
        .into_iter()
        .min_by(|a, b| {
            finance::compare_ratios(b.duration, b.slots, a.duration, a.slots)
                .then_with(|| cmp_ids(&a.st.id, &b.st.id))
        })
        .filter(|_| applicable)
    {
        let reason = if confirmed {
            "Предполагаемая станция по требуемой ресурсной нагрузке."
        } else {
            "Предполагаемая станция по введённым длительностям; сравнение с тактом заблокировано."
        };
        let detail = if incomplete {
            "Симуляционные измерения или модель неполны. "
        } else {
            ""
        };
        bottleneck = BottleneckResult {
            station_id: Some(d.st.id.clone()),
            title: Some(d.st.title.clone()),
            elapsed_cycle_sec: d.st.elapsed_cycle_sec,
            load_pct: d.load.filter(|_| confirmed),
            confidence: "PROVISIONAL_ESTIMATE".into(),
            reason_ru: format!(
                "{reason} {detail}Конечная подача и ограничения логистики не подтверждают глобальное узкое место."
            ),
        };
        ds.push(warning(
            "BOTTLENECK_ESTIMATE_ONLY",
            &bottleneck.reason_ru,
            "bottleneck",
            std::slice::from_ref(&d.st.id),
        ))
    }
    (measurements, bottleneck, status.into())
}
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsOutputBasis {
    pub source: String,
    pub effective_good_output: Option<f64>,
    pub quality_source: String,
    pub quality_yield_pct: Option<f64>,
    pub diagnostics: Vec<Value>,
}
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsResult {
    pub takt_status: String,
    pub bottleneck: BottleneckResult,
    pub station_metrics: Vec<StationMetrics>,
    pub bzp: BzpSummary,
    pub diagnostics: Vec<Value>,
}
pub struct MetricsSimulationInput<'a> {
    pub simulation: Option<&'a pf_domain::SimulationResult>,
    pub station_metrics: &'a [StationMetrics],
    pub personnel: &'a pf_domain::PersonnelMetrics,
    pub diagnostics: &'a [Value],
}
impl<'a> From<&'a SimulationRun> for MetricsSimulationInput<'a> {
    fn from(r: &'a SimulationRun) -> Self {
        Self {
            simulation: Some(&r.simulation),
            station_metrics: &r.station_metrics,
            personnel: &r.personnel,
            diagnostics: &r.diagnostics,
        }
    }
}
/// Resolve the financial output independently of the physical forecast.
pub fn resolve_metrics_output(
    sheet: &ProcessSheet,
    sim: Option<&pf_domain::SimulationResult>,
) -> MetricsOutputBasis {
    let input = sheet_value(sheet);
    let ds = if sheet.shift_config.marks_mode == "manual" {
        graph::validate(&input).diagnostics
    } else {
        vec![]
    };
    basis(&input, sim, &ds)
}
fn basis(
    sheet: &Value,
    sim: Option<&pf_domain::SimulationResult>,
    validation: &[Value],
) -> MetricsOutputBasis {
    let cfg = &sheet["shiftConfig"];
    let manual = s(&cfg["marksMode"]) == "manual";
    let mut ds: Vec<_> = validation
        .iter()
        .filter(|d| s(&d["fieldPath"]).starts_with("manualMarks"))
        .cloned()
        .collect();
    let manual_invalid = ds.iter().any(is_error);
    let simulated_valid_output = sim.map_or(0., |r| r.good_output);
    let simulated_raw_output = sim.map_or(0., |r| r.raw_output);
    let mut effective = sim.map(|r| r.good_output);
    let quality = (!manual && simulated_raw_output > 0.)
        .then_some(100. * (simulated_valid_output / simulated_raw_output));
    if manual {
        let finals: Vec<_> = arr(&sheet["manualMarks"])
            .iter()
            .filter(|m| n(&m["minute"]) == n(&cfg["durationMin"]))
            .collect();
        effective = if finals.len() == 1 && !manual_invalid {
            num(&finals[0]["fact"]).filter(|v| *v >= 0.)
        } else {
            None
        };
        if effective.is_none() {
            ds.push(warning("INCOMPLETE_MANUAL_DATA","Конечный ручной выпуск неизвестен: нужна единственная корректная отметка конца смены.","manualMarks",&[]))
        }
        ds.push(diag("PROVISIONAL_QUALITY_APPROXIMATION","Ручной годный выпуск не содержит числа первичных предъявлений; фактическое качество неизвестно.","manualMarks",&[],"info"))
    }
    if b(&sheet["testDivZeroMode"]) {
        effective = Some(0.)
    }

    let source = if b(&sheet["testDivZeroMode"]) {
        "test_zero"
    } else if effective.is_none() {
        "unavailable"
    } else if manual {
        "manual"
    } else {
        "simulation"
    };
    MetricsOutputBasis {
        source: source.into(),
        effective_good_output: effective,
        quality_source: if !manual && sim.is_some() {
            "simulation"
        } else {
            "unavailable"
        }
        .into(),
        quality_yield_pct: quality,
        diagnostics: unique(ds),
    }
}
/// Apply observed utilization without rerunning the event queue or finance model.
pub fn compute_metrics_and_bzp<'a>(
    sheet: &ProcessSheet,
    g: &Graph,
    input: impl Into<MetricsSimulationInput<'a>>,
    finance: &pf_domain::FinanceResult,
) -> MetricsResult {
    let input = input.into();
    let basis = resolve_metrics_output(sheet, input.simulation);
    let mut ds = input.diagnostics.to_vec();
    ds.extend(basis.diagnostics);
    if input.simulation.is_none() && input.diagnostics.is_empty() {
        ds.push(warning("SIMULATION_INPUT_UNSUPPORTED","Симуляционные измерения отсутствуют; нулевые числовые заполнители не являются фактом выпуска или простоя.","",&[]))
    }
    aggregate(
        &sheet_value(sheet),
        g,
        &input,
        basis.effective_good_output,
        basis.quality_yield_pct,
        finance.profit_rub,
        ds,
    )
}
fn aggregate(
    sheet: &Value,
    g: &Graph,
    input: &MetricsSimulationInput<'_>,
    effective: Option<f64>,
    quality: Option<f64>,
    profit_rub: f64,
    mut ds: Vec<Value>,
) -> MetricsResult {
    let cfg = &sheet["shiftConfig"];
    let manual = s(&cfg["marksMode"]) == "manual";
    let completion = completion(n(&cfg["targetOutput"]), effective, manual, &mut ds);
    let (station_metrics, bottleneck, takt_status) = metrics(sheet, g, input, &mut ds);
    let safety = &sheet["safety"];
    let bzp = BzpSummary {
        safety_ok: n(&safety["accidentsCount"]) == 0.
            && n(&safety["nearMissCount"]) == 0.
            && arr(&safety["violations"])
                .iter()
                .all(|v| n(&v["count"]) == 0.),
        quality_yield_pct: quality,
        order_completion_pct: completion,
        profit_rub,
        personnel_idle_pct: input.simulation.and(input.personnel.personnel_idle_pct),
    };

    MetricsResult {
        station_metrics,
        bottleneck,
        takt_status,
        bzp,
        diagnostics: unique(ds),
    }
}
fn numeric_failure(e: String, path: &str) -> Value {
    error(
        "NEGATIVE_VALUE",
        &format!("Расчёт недоступен: {e}"),
        path,
        &[],
    )
}
pub fn analyze_sheet(sheet: &ProcessSheet, calculated_at: &str) -> SheetAnalysisResult {
    analyze_sheet_value(&sheet_value(sheet), calculated_at)
}
pub fn analyze_sheet_value(sheet: &Value, calculated_at: &str) -> SheetAnalysisResult {
    let validation = graph::validate(sheet);
    let cfg = &sheet["shiftConfig"];
    let manual = s(&cfg["marksMode"]) == "manual";
    let mut forecast_sheet;
    let forecast = if manual {
        forecast_sheet = sheet.clone();
        forecast_sheet["shiftConfig"]["marksMode"] = json!("auto");
        &forecast_sheet
    } else {
        sheet
    };
    let forecast_validation = if manual {
        graph::validate(forecast)
    } else {
        validation.clone()
    };
    let g = &forecast_validation.graph;
    let (cp, cp_ids, cp_ds) = graph::critical_path(g);
    let mut ds = validation.diagnostics;
    let manual_invalid = ds
        .iter()
        .any(|d| is_error(d) && s(&d["fieldPath"]).starts_with("manualMarks"));
    ds.extend(cp_ds);
    let run = match simulation::simulate(
        g,
        forecast,
        &forecast_validation,
        &Default::default(),
        false,
    ) {
        Ok(mut r) => {
            ds.append(&mut r.diagnostics);
            Some(r)
        }
        Err(errors) => {
            ds.extend(errors);
            None
        }
    };
    let sim = run.as_ref().map(|r| &r.simulation);
    let simulated_valid_output = sim.map_or(0., |r| r.good_output);
    let simulated_raw_output = sim.map_or(0., |r| r.raw_output);
    let basis = basis(sheet, sim, &ds);
    let effective = basis.effective_good_output;
    ds.extend(basis.diagnostics);
    let nzp = match finance::inventory(&sheet["nzpItems"]).and_then(|(value, _)| {
        serde_json::from_value(value).map_err(|_| "Некорректная структура строки НЗП.".to_owned())
    }) {
        Ok(v) => v,
        Err(e) => {
            ds.push(numeric_failure(e, "nzpItems"));
            Default::default()
        }
    };
    let defects = if manual {
        n(&cfg["defectUnits"])
    } else {
        sim.map_or(0., |r| r.defect_units)
    };
    let finance = match finance::calculate(sheet, g, effective, defects) {
        Ok((v, extra)) => {
            ds.extend(extra);
            v
        }
        Err(e) => {
            ds.push(numeric_failure(e, "finance"));
            finance::unavailable(sheet)
        }
    };
    let personnel = run
        .as_ref()
        .map(|r| r.personnel.clone())
        .unwrap_or_else(|| simulation::personnel_base(sheet));
    let input = MetricsSimulationInput {
        simulation: sim,
        station_metrics: run.as_ref().map_or(&[], |r| r.station_metrics.as_slice()),
        personnel: &personnel,
        diagnostics: &[],
    };
    let MetricsResult {
        station_metrics,
        bottleneck,
        takt_status,
        bzp,
        diagnostics: ds,
    } = aggregate(
        sheet,
        g,
        &input,
        effective,
        basis.quality_yield_pct,
        finance.profit_rub,
        ds,
    );
    let validation: Vec<ValidationDiagnostic> = ds
        .into_iter()
        .map(|v| serde_json::from_value(v).expect("diagnostic contract"))
        .collect();
    let errors: Vec<_> = validation
        .iter()
        .filter(|d| d.severity == "error")
        .cloned()
        .collect();
    let warnings = validation
        .iter()
        .filter(|d| d.severity == "warning")
        .cloned()
        .collect();
    let marks = if manual {
        if manual_invalid {
            vec![]
        } else {
            simulation::manual_marks(sheet)
        }
    } else {
        run.as_ref().map(|r| r.marks.clone()).unwrap_or_default()
    };
    let output_status = if !forecast_validation.is_valid() {
        "INVALID_GRAPH"
    } else if manual && effective.is_none() {
        "INCOMPLETE_MANUAL_DATA"
    } else {
        "OK"
    };
    SheetAnalysisResult {
        is_valid: errors.is_empty(),
        validation,
        errors,
        warnings,
        normalized_graph: g.clone(),
        station_metrics,
        critical_path_lower_bound_sec: cp,
        critical_path_station_ids: cp_ids,
        simulated_vpp_sec: sim.and_then(|r| r.simulated_vpp_sec),
        simulated_valid_output,
        simulated_raw_output,
        effective_valid_output: effective,
        output_status: output_status.into(),
        simulation: run.map(|r| r.simulation),
        marks,
        nzp,
        finance,
        bottleneck,
        personnel,
        bzp,
        takt_status,
        calculation_metadata: CalculationMetadata {
            engine_version: CURRENT_ENGINE_VERSION.into(),
            schema_version: n(&sheet["schemaVersion"]) as u32,
            input_hash: hash::compute_input_hash_value(sheet, CURRENT_ENGINE_VERSION),
            calculated_at: calculated_at.into(),
            is_provisional: true,
        },
    }
}
