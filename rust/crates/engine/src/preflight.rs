use crate::{
    graph::{Graph, Validation},
    simulation::FiniteSimulationOptions,
    *,
};
use std::collections::BTreeMap;
pub(crate) type SimResult<T> = Result<T, Vec<Value>>;
pub(crate) const COMPONENTS: usize = 100_000;
pub(crate) const EVENTS: usize = 1_000_000;
pub(crate) struct Settings {
    pub horizon: f64,
    pub logistics: usize,
    pub sources: BTreeMap<String, usize>,
    pub wip: Vec<(String, usize)>,
    pub diagnostics: Vec<Value>,
}
pub(crate) fn limit(message: &str, path: &str) -> Vec<Value> {
    vec![error("SIMULATION_LIMIT_EXCEEDED", message, path, &[])]
}
pub(crate) fn invalid(message: &str, path: &str, id: Option<&String>) -> Vec<Value> {
    vec![error(
        "SIMULATION_INPUT_UNSUPPORTED",
        message,
        path,
        id.map_or(&[], std::slice::from_ref),
    )]
}
fn discrete(v: f64, min: f64, path: &str) -> SimResult<usize> {
    if !(min..=MAX_SAFE).contains(&v) || v.fract() != 0. {
        return Err(invalid(
            "Для дискретной симуляции требуется безопасное целое количество.",
            path,
            None,
        ));
    }
    Ok(v as usize)
}
fn time(v: Option<f64>, path: &str) -> SimResult<()> {
    if !v.is_some_and(|t| t.is_finite() && t >= 0.) {
        return Err(invalid(
            "Требуется конечное неотрицательное время.",
            path,
            None,
        ));
    }
    Ok(())
}
fn check_ids<'a>(
    ids: impl Iterator<Item = &'a String>,
    path: &str,
) -> SimResult<BTreeSet<&'a String>> {
    let mut seen = BTreeSet::new();
    let mut valid = true;
    for (i, id) in ids.enumerate() {
        if i >= COMPONENTS {
            return Err(limit("Превышен лимит сущностей модели.", path));
        }
        valid &= !id.is_empty() && seen.insert(id);
    }
    if !valid {
        return Err(invalid(
            "Идентификаторы должны быть непустыми и уникальными.",
            path,
            None,
        ));
    }
    Ok(seen)
}
fn verify(g: &Graph) -> SimResult<()> {
    check_ids(
        g.stations
            .iter()
            .map(|st| &st.id)
            .chain(g.edges.iter().map(|e| &e.id)),
        "graph",
    )?;
    let stations: BTreeMap<_, _> = g
        .stations
        .iter()
        .map(|st| (&st.id, st.kind.as_str()))
        .collect();
    for (ids, kind, path) in [
        (&g.source_ids, "warehouse", "graph.sourceIds"),
        (&g.output_ids, "output", "graph.outputIds"),
    ] {
        let set = check_ids(ids.iter(), path)?;
        if set.is_empty()
            || set
                != g.stations
                    .iter()
                    .filter(|st| st.kind == kind)
                    .map(|st| &st.id)
                    .collect()
        {
            return Err(invalid(
                "Нужны корректные источники и узлы выпуска.",
                "graph",
                None,
            ));
        }
    }
    for st in &g.stations {
        if matches!(st.kind.as_str(), "ref" | "step") {
            return Err(invalid(
                "Навигация и вложенные шаги не являются станциями DES.",
                "graph.stations",
                Some(&st.id),
            ));
        }
        if active(&st.kind) {
            time(
                st.elapsed_cycle_sec.or(st.duration_sec),
                "graph.stations.durationSec",
            )?;
            discrete(st.staff, 1., "graph.stations.staff")?;
            if !matches!(
                st.execution_mode.as_str(),
                "serial" | "parallel_independent" | "parallel_split"
            ) {
                return Err(invalid("Неизвестный режим исполнения.", "", None));
            }
        }
    }
    for e in &g.edges {
        if matches!(stations.get(&e.from), None | Some(&"output"))
            || matches!(stations.get(&e.to), None | Some(&"warehouse"))
        {
            return Err(invalid(
                "Недопустимое направление связи DES.",
                "graph.edges",
                Some(&e.id),
            ));
        }
        time(e.transport_time_sec, "graph.edges.transportTimeSec")?;
        discrete(e.batch_size, 1., "graph.edges.batchSize")?;
        if let Some(cap) = e.buffer_capacity {
            discrete(cap, 1., "graph.edges.bufferCapacity")?;
        }
    }
    check_ids(g.topological_order.iter(), "graph.topologicalOrder")?;
    if !graph::valid_topology(g) {
        return Err(invalid(
            "Требуется полная топологическая последовательность DAG.",
            "graph.topologicalOrder",
            None,
        ));
    }
    let reached = graph::reachable(&g.source_ids, &g.edges, false);
    let finishable = graph::reachable(&g.output_ids, &g.edges, true);
    if g.stations
        .iter()
        .any(|st| !reached.contains(&st.id) || !finishable.contains(&st.id))
    {
        return Err(invalid(
            "Все станции должны находиться на пути источник → выпуск.",
            "graph",
            None,
        ));
    }
    Ok(())
}
fn corresponds(g: &Graph, canonical: &Graph) -> bool {
    let stations = |graph: &Graph| {
        graph
            .stations
            .iter()
            .map(|st| {
                (
                    st.id.clone(),
                    (
                        st.kind.clone(),
                        st.staff,
                        st.execution_mode.clone(),
                        st.duration_sec,
                        st.elapsed_cycle_sec,
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    let edges = |graph: &Graph| {
        graph
            .edges
            .iter()
            .map(|e| {
                (
                    e.id.clone(),
                    (
                        e.from.clone(),
                        e.to.clone(),
                        e.transport_time_sec,
                        e.batch_size,
                        e.buffer_capacity,
                        e.requires_shared_logist,
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    stations(g) == stations(canonical) && edges(g) == edges(canonical)
}
pub(crate) fn prepare(
    g: &Graph,
    sheet: &Value,
    validation: &Validation,
    opts: &FiniteSimulationOptions,
) -> SimResult<Settings> {
    verify(g)?;
    if !validation.is_valid() {
        return Err(validation
            .diagnostics
            .iter()
            .filter(|d| is_error(d))
            .cloned()
            .collect());
    }
    if !std::ptr::eq(g, &validation.graph) && !corresponds(g, &validation.graph) {
        return Err(invalid(
            "Граф не соответствует исходному листу.",
            "graph",
            None,
        ));
    }
    let entities: BTreeMap<_, _> = arr(&sheet["nodes"])
        .iter()
        .chain(arr(&sheet["groups"]))
        .map(|v| (s(&v["id"]), v))
        .collect();
    let mut staff = BTreeSet::new();
    for st in g.stations.iter().filter(|st| active(&st.kind)) {
        let item = entities[st.id.as_str()];
        if st.execution_mode == "parallel_split"
            && !num(&item["elapsedCycleSec"]).is_some_and(|v| v > 0.)
        {
            return Err(invalid(
                "Совместная операция требует явного elapsedCycleSec.",
                "elapsedCycleSec",
                Some(&st.id),
            ));
        }
        if let Some(ids) = item.get("assignedStaffIds") {
            let ids = strings(ids);
            check_ids(ids.iter(), "assignedStaffIds")?;
            if ids.len() != st.staff as usize {
                return Err(invalid(
                    "Число ID операторов должно совпадать со staff.",
                    "assignedStaffIds",
                    Some(&st.id),
                ));
            }
            if ids.into_iter().any(|id| !staff.insert(id)) {
                return Err(invalid(
                    "Совмещение оператора между станциями пока не поддержано.",
                    "assignedStaffIds",
                    Some(&st.id),
                ));
            }
        }
    }
    let cfg = &sheet["shiftConfig"];
    for key in ["defectSequence", "reworkSequence"] {
        if let Some(seq) = cfg.get(key) {
            if !seq.is_array() {
                return Err(invalid(
                    "Последовательность качества должна содержать boolean.",
                    "shiftConfig",
                    None,
                ));
            }
            if arr(seq).len() > EVENTS {
                return Err(limit(
                    "Превышен лимит последовательности качества.",
                    "shiftConfig",
                ));
            }
            if arr(seq).iter().any(|v| !v.is_boolean()) {
                return Err(invalid(
                    "Последовательность качества должна содержать boolean без пропусков.",
                    "shiftConfig",
                    None,
                ));
            }
        }
    }
    if arr(&cfg["defectSequence"])
        .iter()
        .zip(arr(&cfg["reworkSequence"]))
        .any(|(d, r)| b(d) && b(r))
    {
        return Err(invalid(
            "Изделие не может одновременно быть браком и доработкой.",
            "shiftConfig",
            None,
        ));
    }
    let horizon = opts
        .horizon_sec
        .unwrap_or_else(|| n(&cfg["durationMin"]) * 60.);
    if !horizon.is_finite() || horizon <= 0. {
        return Err(invalid(
            "Горизонт должен быть положительным конечным временем.",
            "horizonSec",
            None,
        ));
    }
    if opts
        .source_units_by_id
        .as_ref()
        .is_some_and(|m| m.keys().any(|id| !g.source_ids.contains(id)))
    {
        return Err(invalid(
            "Подача задана для неизвестного склада.",
            "sourceUnitsById",
            None,
        ));
    }
    let mut sources = BTreeMap::new();
    let mut ids = g.source_ids.clone();
    ids.sort_by(|a, b| cmp_ids(a, b));
    for id in ids {
        let qty = match &opts.source_units_by_id {
            Some(m) => m.get(&id).copied().unwrap_or(f64::NAN),
            None => n(&entities[id.as_str()]["stockQty"]),
        };
        sources.insert(
            id.clone(),
            discrete(qty, 0., &format!("sourceUnitsById.{id}"))?,
        );
    }
    let edges: BTreeMap<_, _> = g.edges.iter().map(|e| (&e.id, e)).collect();
    let mut initial: Vec<_> = cfg["initialWipByEdge"]
        .as_object()
        .into_iter()
        .flatten()
        .collect();
    initial.sort_by(|a, b| cmp_ids(a.0, b.0));
    let mut wip = vec![];
    for (id, v) in initial {
        let path = "shiftConfig.initialWipByEdge";
        let e = edges.get(id).ok_or_else(|| {
            invalid(
                "Начальный НЗП ссылается на отсутствующее расчётное ребро.",
                path,
                Some(id),
            )
        })?;
        let qty = discrete(n(v), 0., &format!("{path}.{id}"))?;
        if e.buffer_capacity.is_some_and(|cap| n(v) > cap) {
            return Err(invalid(
                "Начальный НЗП превышает ёмкость буфера.",
                path,
                Some(id),
            ));
        }
        wip.push((id.clone(), qty));
    }
    if sources
        .values()
        .chain(wip.iter().map(|x| &x.1))
        .fold(0usize, |a, &b| a.saturating_add(b))
        > COMPONENTS
    {
        return Err(limit("Превышен лимит создаваемых компонентов.", ""));
    }
    let mut count = n(&sheet["finance"]["logistCount"]);
    if g.edges.iter().any(|e| e.requires_shared_logist) {
        count = count.max(1.)
    }
    let logistics = discrete(count, 0., "finance.logistCount")?;
    let people = g
        .stations
        .iter()
        .filter(|st| active(&st.kind))
        .fold(count + n(&sheet["finance"]["otkCount"]), |a, st| {
            a + st.staff
        });
    if people.fract() != 0.
        || people > COMPONENTS as f64
        || !(horizon * (people + COMPONENTS as f64)).is_finite()
    {
        return Err(limit(
            "Превышен числовой или ресурсный предел симуляции.",
            "",
        ));
    }
    let mut diagnostics = validation.diagnostics.clone();
    let policy = "PROVISIONAL_SIMULATION_POLICY";
    diagnostics.push(warning(policy,"Предварительная модель: конечная подача в t=0, полные партии, AND-комплектация и время НЗП только с начала смены.","",&[]));
    if wip.iter().any(|v| v.1 > 0) {
        diagnostics.push(warning(
            policy,
            "Возраст начального НЗП до начала смены неизвестен.",
            "shiftConfig.initialWipByEdge",
            &[],
        ))
    }
    let quality = n(&cfg["qualityYieldPct"]);
    if cfg.get("defectSequence").is_none() && quality > 0. && quality < 100. {
        diagnostics.push(warning(
            "PROVISIONAL_QUALITY_APPROXIMATION",
            "Качество распределено детерминированным накопителем.",
            "shiftConfig.qualityYieldPct",
            &[],
        ))
    }
    if n(&cfg["defectUnits"]) != 0. || n(&cfg["reworkUnits"]) != 0. {
        diagnostics.push(warning(
            policy,
            "Ручные скаляры брака и доработок не задают хронологию DES.",
            "shiftConfig",
            &[],
        ))
    }
    Ok(Settings {
        sources,
        wip,
        horizon,
        logistics,
        diagnostics,
    })
}
