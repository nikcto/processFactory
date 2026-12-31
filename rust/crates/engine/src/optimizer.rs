use crate::*;
use pf_domain::{
    MovedStepRecord, OptimizationDeltaSummary, OptimizationProposal,
    OptimizationSnapshotSummary as Summary, ProcessNode, ProcessSheet, SheetAnalysisResult,
    WorkstationGroup,
};
use std::cmp::Ordering;
fn summary(a: &SheetAnalysisResult) -> Summary {
    Summary {
        effective_valid_output: a.effective_valid_output,
        critical_path_lower_bound_sec: a.critical_path_lower_bound_sec,
        simulated_vpp_sec: a.simulated_vpp_sec,
        bottleneck_station_id: a.bottleneck.station_id.clone(),
        bottleneck_title: a.bottleneck.title.clone(),
        bottleneck_load_pct: a.bottleneck.load_pct,
        station_count: a.station_metrics.len() as f64,
        unit_cost_rub: a.finance.unit_cost_rub,
        profit_rub: a.finance.profit_rub,
    }
}
fn difference(after: Option<f64>, before: Option<f64>) -> Option<f64> {
    Some(after? - before?)
}
struct Candidate {
    sheet: ProcessSheet,
    moved: Vec<MovedStepRecord>,
    after: Summary,
}
fn proposal(
    batch: bool,
    sheet: &ProcessSheet,
    before: &SheetAnalysisResult,
    candidate: Option<Candidate>,
) -> OptimizationProposal {
    let candidate = candidate.filter(|_| before.is_valid && before.simulation.is_some());
    let applicable = candidate.is_some();
    let before = summary(before);
    let Candidate {
        sheet: proposed_sheet,
        moved: moved_steps,
        after,
    } = candidate.unwrap_or_else(|| Candidate {
        sheet: sheet.clone(),
        moved: vec![],
        after: before.clone(),
    });
    let (kind, title, description, precondition, warning) = if batch {
        (
            "pei_batch_1",
            "Поток единичных изделий",
            "Изменить передаточную партию на одну единицу и пересчитать тот же конечный поток.",
            "Передача единичного изделия технологически допустима; конечная подача задана явно.",
            "Предварительно: транспортные времена и ресурсы сохранены. Подтвердите возможность каждой передачи без партии.",
        )
    } else {
        (
            "rebalance_bottleneck",
            "Балансировка соседних рабочих мест",
            "Перенести граничный шаг перегруженного стола с сохранением последовательности процесса.",
            "Подтверждены секунды; шаги последовательны, столы и шаги не заблокированы, требования навыков, инструмента и контроля качества совместимы.",
            "Предварительно: перенос меняет распределение шагов, но не назначение персонала. Сравните прогноз и фактический процесс.",
        )
    };
    let mut warnings_ru = vec![warning.into()];
    if !applicable {
        warnings_ru.push("Применимого безопасного варианта с доступным прогнозом нет.".into())
    }
    let delta = OptimizationDeltaSummary {
        output_delta: difference(after.effective_valid_output, before.effective_valid_output),
        critical_path_delta_sec: difference(
            after.critical_path_lower_bound_sec,
            before.critical_path_lower_bound_sec,
        ),
        vpp_delta_sec: difference(after.simulated_vpp_sec, before.simulated_vpp_sec),
        bottleneck_load_delta_pct: difference(
            after.bottleneck_load_pct,
            before.bottleneck_load_pct,
        ),
        unit_cost_delta_rub: difference(after.unit_cost_rub, before.unit_cost_rub),
        profit_delta_rub: after.profit_rub - before.profit_rub,
    };
    OptimizationProposal {
        id: kind.into(),
        kind: kind.into(),
        title_ru: title.into(),
        description_ru: description.into(),
        applicable,
        preconditions_ru: vec![precondition.into()],
        warnings_ru,
        moved_steps,
        before,
        after,
        delta,
        proposed_sheet,
    }
}
fn simple_steps(sheet: &ProcessSheet, group: &WorkstationGroup) -> Option<Vec<usize>> {
    if group.locked
        || group.kind == "otk"
        || !group
            .execution_mode
            .as_deref()
            .map_or(group.staff == 1., |v| v == "serial")
        || group.elapsed_cycle_sec.as_ref().is_some()
        || group
            .cycle_time_source
            .as_deref()
            .is_some_and(|v| v != "steps_sum")
    {
        return None;
    }
    let mut steps: Vec<_> = sheet
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.kind == "step" && n.station_group_id.as_ref() == Some(&group.id))
        .map(|(i, _)| i)
        .collect();
    if steps.is_empty()
        || steps.iter().any(|&i| {
            let n = &sheet.nodes[i];
            n.locked
                || n.depends_on_step_ids.is_some()
                || n.elapsed_cycle_sec.as_ref().is_some()
                || n.cycle_time_source
                    .as_deref()
                    .is_some_and(|v| v != "steps_sum")
                || n.execution_mode.as_deref().is_some_and(|v| v != "serial")
                || sheet.edges.iter().any(|e| e.from == n.id || e.to == n.id)
        })
    {
        return None;
    }
    steps.sort_by(|&i, &j| {
        let (a, b) = (&sheet.nodes[i], &sheet.nodes[j]);
        a.step_no
            .unwrap_or_default()
            .total_cmp(&b.step_no.unwrap_or_default())
            .then_with(|| cmp_ids(&a.id, &b.id))
    });
    Some(steps)
}
fn compatible(step: &ProcessNode, sheet: &ProcessSheet, to: &[usize]) -> bool {
    let fields: [fn(&ProcessNode) -> &Option<String>; 3] = [
        |n| &n.tooling,
        |n| &n.required_skill,
        |n| &n.quality_criterion,
    ];
    fields.iter().all(|get| {
        get(step).as_ref().is_none_or(|req| {
            req.trim().is_empty() || to.iter().any(|&i| get(&sheet.nodes[i]) == get(step))
        })
    })
}
fn performance(a: &Summary, b: &Summary) -> Ordering {
    a.bottleneck_load_pct
        .unwrap_or(f64::INFINITY)
        .total_cmp(&b.bottleneck_load_pct.unwrap_or(f64::INFINITY))
        .then_with(|| {
            a.simulated_vpp_sec
                .unwrap_or(f64::INFINITY)
                .total_cmp(&b.simulated_vpp_sec.unwrap_or(f64::INFINITY))
        })
}
fn compare(a: &Candidate, b: &Candidate) -> Ordering {
    let (x, y) = (&a.moved[0], &b.moved[0]);
    performance(&a.after, &b.after)
        .then_with(|| cmp_ids(&x.step_id, &y.step_id))
        .then_with(|| cmp_ids(&x.from_station_id, &y.from_station_id))
        .then_with(|| cmp_ids(&x.to_station_id, &y.to_station_id))
}
fn evaluate(sheet: ProcessSheet, moved: Vec<MovedStepRecord>) -> Option<Candidate> {
    let a = analyze_sheet(&sheet, "");
    (a.is_valid && a.simulation.is_some()).then(|| Candidate {
        sheet,
        moved,
        after: summary(&a),
    })
}
fn rebalance(sheet: &ProcessSheet, before: &SheetAnalysisResult) -> Option<Candidate> {
    let source = sheet
        .groups
        .iter()
        .find(|g| Some(&g.id) == before.bottleneck.station_id.as_ref())?;
    let steps = simple_steps(sheet, source)?;
    if before.takt_status != "OVER_TAKT" || steps.len() < 2 || before.bottleneck.load_pct.is_none()
    {
        return None;
    }
    let baseline = summary(before);
    let mut best = None;
    let edges = &before.normalized_graph.edges;
    for edge in edges
        .iter()
        .filter(|e| e.from == source.id || e.to == source.id)
    {
        let down = edge.from == source.id;
        if edges.iter().filter(|e| e.from == edge.from).count() != 1
            || edges.iter().filter(|e| e.to == edge.to).count() != 1
        {
            continue;
        }
        let Some(dest) = sheet
            .groups
            .iter()
            .find(|g| g.id == if down { &edge.to } else { &edge.from }.as_str())
        else {
            continue;
        };
        let Some(mut receiving) = simple_steps(sheet, dest) else {
            continue;
        };
        let mut remaining = steps.clone();
        let index = remaining.remove(if down { steps.len() - 1 } else { 0 });
        let moved = &sheet.nodes[index];
        if !compatible(moved, sheet, &receiving) {
            continue;
        }
        receiving.insert(if down { 0 } else { receiving.len() }, index);
        let mut copy = sheet.clone();
        copy.nodes[index].station_group_id = Some(dest.id.clone());
        for list in [remaining, receiving] {
            for (j, i) in list.into_iter().enumerate() {
                copy.nodes[i].step_no = Some((j + 1) as f64)
            }
        }
        let record = MovedStepRecord {
            step_id: moved.id.clone(),
            step_title: moved.title.clone(),
            from_station_id: source.id.clone(),
            from_station_code: source.code.clone(),
            to_station_id: dest.id.clone(),
            to_station_code: dest.code.clone(),
            duration_sec: moved.time_value?
                * if moved.time_unit.as_deref() == Some("мин") {
                    60.
                } else {
                    1.
                },
        };
        if let Some(candidate) = evaluate(copy, vec![record]).filter(|c| {
            c.after.bottleneck_load_pct.is_some()
                && performance(&c.after, &baseline).is_lt()
                && best.as_ref().is_none_or(|old| compare(c, old).is_lt())
        }) {
            best = Some(candidate)
        }
    }
    best
}
pub fn propose_optimizations(sheet: &ProcessSheet) -> Vec<OptimizationProposal> {
    let before = analyze_sheet(sheet, "");
    let batches: BTreeSet<_> = before
        .normalized_graph
        .edges
        .iter()
        .filter(|e| e.batch_size > 1.)
        .map(|e| &e.id)
        .collect();
    let batch = if batches.is_empty() {
        None
    } else {
        let mut copy = sheet.clone();
        for e in &mut copy.edges {
            if batches.contains(&e.id) {
                e.batch_size = 1.
            }
        }
        evaluate(copy, vec![])
    };
    vec![
        proposal(true, sheet, &before, batch),
        proposal(false, sheet, &before, rebalance(sheet, &before)),
    ]
}
pub fn propose_optimizations_value(sheet: &Value) -> Result<Value, serde_json::Error> {
    Ok(json!(propose_optimizations(&serde_json::from_value(
        sheet.clone()
    )?)))
}
pub fn apply_optimization_proposal(
    sheet: &ProcessSheet,
    proposal_id: &str,
    new_sheet_id: &str,
    new_sheet_name: &str,
) -> Result<ProcessSheet, String> {
    if new_sheet_id.trim().is_empty()
        || new_sheet_name.trim().is_empty()
        || new_sheet_id == sheet.id
    {
        return Err("Нужны новое имя и отдельный идентификатор листа.".into());
    }
    let mut result = propose_optimizations(sheet)
        .into_iter()
        .find(|p| p.id == proposal_id && p.applicable)
        .ok_or("Безопасное предложение оптимизации недоступно. Проверьте данные и предусловия.")?
        .proposed_sheet;
    result.id = new_sheet_id.into();
    result.name = new_sheet_name.into();
    for node in &mut result.nodes {
        if node.ref_sheet_id.as_ref() == Some(&sheet.id) {
            node.ref_sheet_id = Some(result.id.clone())
        }
    }
    Ok(result)
}
