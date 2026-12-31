use crate::*;
use pf_domain::{NormalizedEdge as Edge, NormalizedStation as Station};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type Graph = pf_domain::NormalizedGraph;
pub(crate) fn valid_topology(g: &Graph) -> bool {
    let ids: BTreeSet<_> = g.stations.iter().map(|s| &s.id).collect();
    let ranks: BTreeMap<_, _> = g
        .topological_order
        .iter()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    !ids.is_empty()
        && ids.len() == g.stations.len()
        && ranks.len() == ids.len()
        && g.topological_order.len() == ids.len()
        && ids.iter().all(|id| ranks.contains_key(id))
        && g.edges
            .iter()
            .all(|e| matches!((ranks.get(&e.from),ranks.get(&e.to)),(Some(a),Some(b))if a<b))
}
#[derive(Clone, Debug)]
pub(crate) struct Validation {
    pub graph: Graph,
    pub diagnostics: Vec<Value>,
}
impl Validation {
    pub fn is_valid(&self) -> bool {
        !self.diagnostics.iter().any(is_error)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetValidationResult {
    pub is_valid: bool,
    pub diagnostics: Vec<Value>,
    pub errors: Vec<Value>,
    pub warnings: Vec<Value>,
    pub normalized_graph: pf_domain::NormalizedGraph,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriticalPathResult {
    pub critical_path_lower_bound_sec: Option<f64>,
    pub critical_path_station_ids: Vec<String>,
    pub diagnostics: Vec<Value>,
}

/// Validates nested steps and normalizes calculation time to seconds.
pub fn validate_and_normalize_sheet(sheet: &pf_domain::ProcessSheet) -> SheetValidationResult {
    let v = validate(&sheet_value(sheet));
    SheetValidationResult {
        is_valid: v.is_valid(),
        errors: v
            .diagnostics
            .iter()
            .filter(|d| is_error(d))
            .cloned()
            .collect(),
        warnings: v
            .diagnostics
            .iter()
            .filter(|d| s(&d["severity"]) == "warning")
            .cloned()
            .collect(),
        diagnostics: v.diagnostics,
        normalized_graph: v.graph,
    }
}
/// Longest path including blocking accumulation of complete transfer batches.
pub fn compute_critical_path_lower_bound(graph: &pf_domain::NormalizedGraph) -> CriticalPathResult {
    let (duration, ids, ds) = critical_path(graph);
    CriticalPathResult {
        critical_path_lower_bound_sec: duration,
        critical_path_station_ids: ids,
        diagnostics: ds,
    }
}

pub(crate) fn topology(
    ids: &[String],
    links: &[(String, String)],
    rank: Option<&BTreeMap<String, usize>>,
) -> (Vec<String>, Vec<String>) {
    let mut indegree: BTreeMap<_, isize> = ids.iter().map(|id| (id.clone(), 0)).collect();
    let mut outgoing: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (from, to) in links {
        if indegree.contains_key(from) && indegree.contains_key(to) {
            *indegree.get_mut(to).unwrap() += 1;
            outgoing.entry(from.clone()).or_default().push(to.clone());
        }
    }
    let compare = |a: &String, b: &String| {
        rank.map_or(std::cmp::Ordering::Equal, |r| r.get(a).cmp(&r.get(b)))
            .then_with(|| cmp_ids(a, b))
    };
    let mut ready: Vec<_> = ids
        .iter()
        .filter(|id| indegree[*id] == 0)
        .cloned()
        .collect();
    ready.sort_by(compare);
    let mut order = vec![];
    while !ready.is_empty() {
        let id = ready.remove(0);
        order.push(id.clone());
        for next in outgoing.get(&id).into_iter().flatten() {
            let count = indegree.get_mut(next).unwrap();
            *count -= 1;
            if *count == 0 {
                ready.push(next.clone());
                ready.sort_by(compare);
            }
        }
    }
    let mut blocked: Vec<_> = ids.iter().filter(|id| indegree[*id] > 0).cloned().collect();
    blocked.sort_by(compare);
    (order, blocked)
}
pub(crate) fn reachable(starts: &[String], edges: &[Edge], reverse: bool) -> BTreeSet<String> {
    let mut adjacent: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in edges {
        let (a, z) = if reverse {
            (&e.to, &e.from)
        } else {
            (&e.from, &e.to)
        };
        adjacent.entry(a.clone()).or_default().push(z.clone());
    }
    let mut seen = BTreeSet::new();
    let mut pending = starts.to_vec();
    while let Some(id) = pending.pop() {
        if seen.insert(id.clone()) {
            pending.extend(adjacent.get(&id).into_iter().flatten().cloned());
        }
    }
    seen
}

#[derive(Default)]
struct Context {
    ds: Vec<Value>,
}
impl Context {
    fn add(&mut self, code: &str, message: &str, path: &str, ids: &[String]) {
        self.ds.push(error(code, message, path, ids));
    }
    fn number(
        &mut self,
        value: &Value,
        path: &str,
        ids: &[String],
        (min, max): (f64, f64),
        (integer, exclusive): (bool, bool),
        code: &str,
    ) -> bool {
        let valid = num(value).is_some_and(|v| {
            (if exclusive { v > min } else { v >= min })
                && v <= max
                && (!integer || v.fract() == 0.)
        });
        if !valid {
            let range = if max.is_finite() {
                format!("от {min} до {max}")
            } else {
                format!(
                    "{} {min}",
                    if exclusive {
                        "больше"
                    } else {
                        "не меньше"
                    }
                )
            };
            self.add(
                code,
                &format!(
                    "Укажите конечное {}число {range}.",
                    if integer { "целое " } else { "" }
                ),
                path,
                ids,
            );
        }
        valid
    }
    fn nonnegative(&mut self, value: &Value, path: &str, ids: &[String]) -> bool {
        self.number(
            value,
            path,
            ids,
            (0., f64::INFINITY),
            (false, false),
            "NEGATIVE_VALUE",
        )
    }
    fn time(&mut self, entity: &Value, path: &str, ids: &[String], optional: bool) -> Option<f64> {
        if entity["timeValue"].is_null() {
            if !optional {
                self.add(
                    "MISSING_TIME_VALUE",
                    "Укажите длительность операции или передачи.",
                    &format!("{path}.timeValue"),
                    ids,
                );
            }
            return if optional { Some(0.) } else { None };
        }
        let valid = self.nonnegative(&entity["timeValue"], &format!("{path}.timeValue"), ids);
        let unit = s(&entity["timeUnit"]);
        if !matches!(unit, "сек" | "мин") {
            self.add(
                "MISSING_TIME_UNIT",
                "Укажите единицу времени: секунды или минуты.",
                &format!("{path}.timeUnit"),
                ids,
            );
            return None;
        }
        if !valid {
            return None;
        }
        let seconds = n(&entity["timeValue"]) * if unit == "мин" { 60. } else { 1. };
        self.nonnegative(&json!(seconds), &format!("{path}.timeValue"), ids)
            .then_some(seconds)
    }
    fn elapsed(&mut self, v: &Value, path: &str, ids: &[String]) -> Option<f64> {
        if v.is_null() {
            None
        } else {
            self.number(
                v,
                path,
                ids,
                (0., f64::INFINITY),
                (false, true),
                "NEGATIVE_VALUE",
            )
            .then(|| n(v))
        }
    }
}
fn mode(v: &Value) -> String {
    v["executionMode"]
        .as_str()
        .unwrap_or(if n(&v["staff"]) > 1. {
            "parallel_independent"
        } else {
            "serial"
        })
        .to_owned()
}
fn cycle(v: &Value, elapsed: Option<f64>, path: &str, c: &mut Context) {
    if (s(&v["executionMode"]) == "parallel_split"
        || matches!(
            s(&v["cycleTimeSource"]),
            "measured_elapsed" | "parallel_split_confirmed"
        ))
        && elapsed.is_none()
    {
        c.add(
            "MISSING_TIME_VALUE",
            "Для совместной работы или замера требуется явно заданное положительное время цикла.",
            &format!("{path}.elapsedCycleSec"),
            &[s(&v["id"]).to_owned()],
        );
    }
}
pub(crate) fn control_minutes(sheet: &Value) -> Vec<f64> {
    sheet["shiftConfig"]["controlMarkMinutes"]
        .as_array()
        .map(|a| a.iter().map(n).collect())
        .unwrap_or_else(|| {
            (1..=10)
                .map(|i| i as f64 * 2.)
                .filter(|m| *m <= n(&sheet["shiftConfig"]["durationMin"]))
                .collect()
        })
}
pub(crate) fn validate(sheet: &Value) -> Validation {
    let mut c = Context::default();
    let mut seen = BTreeSet::new();
    for key in ["groups", "nodes", "edges"] {
        for (i, v) in arr(&sheet[key]).iter().enumerate() {
            if !seen.insert(s(&v["id"]).to_owned()) {
                c.add(
                    "DUPLICATE_ENTITY_ID",
                    "Идентификатор уже используется другой сущностью схемы.",
                    &format!("{key}[{i}].id"),
                    &[s(&v["id"]).to_owned()],
                );
            }
        }
    }
    validate_values(sheet, &mut c);
    let mut nodes = vec![];
    for (i, node) in arr(&sheet["nodes"]).iter().enumerate() {
        let path = format!("nodes[{i}]");
        let ids = vec![s(&node["id"]).to_owned()];
        let passive = matches!(s(&node["kind"]), "warehouse" | "output" | "ref");
        c.number(
            &node["staff"],
            &format!("{path}.staff"),
            &ids,
            (if passive { 0. } else { 1. }, f64::INFINITY),
            (true, false),
            "INVALID_STAFF_COUNT",
        );
        let overhead =
            match finance::kopecks(n(&node["overheadRub"]), &format!("{path}.overheadRub")) {
                Ok(v) => Some(v),
                Err(e) => {
                    c.add("NEGATIVE_VALUE", &e, &format!("{path}.overheadRub"), &ids);
                    None
                }
            };
        for key in [
            "stockQty",
            "capacityQty",
            "unitPriceRub",
            "targetRatePerShift",
        ] {
            if node.get(key).is_some() {
                c.nonnegative(&node[key], &format!("{path}.{key}"), &ids);
            }
        }
        let duration = c.time(node, &path, &ids, passive);
        let elapsed = c.elapsed(
            &node["elapsedCycleSec"],
            &format!("{path}.elapsedCycleSec"),
            &ids,
        );
        if !passive {
            cycle(node, elapsed, &path, &mut c);
        }
        nodes.push((node, i, duration, elapsed, overhead));
    }
    let group_ids: BTreeSet<_> = arr(&sheet["groups"]).iter().map(|g| s(&g["id"])).collect();
    for (node, i, _, _, _) in &nodes {
        if s(&node["kind"]) == "step" && !group_ids.contains(s(&node["stationGroupId"])) {
            let mut ids = vec![s(&node["id"]).to_owned()];
            if !s(&node["stationGroupId"]).is_empty() {
                ids.push(s(&node["stationGroupId"]).to_owned());
            }
            c.add(
                "ORPHAN_STEP_GROUP",
                "Укажите существующее рабочее место для вложенного шага.",
                &format!("nodes[{i}].stationGroupId"),
                &ids,
            );
        }
    }
    let mut stations = vec![];
    for (i, g) in arr(&sheet["groups"]).iter().enumerate() {
        let path = format!("groups[{i}]");
        let id = s(&g["id"]).to_owned();
        let ids = vec![id.clone()];
        c.number(
            &g["staff"],
            &format!("{path}.staff"),
            &ids,
            (1., f64::INFINITY),
            (true, false),
            "INVALID_STAFF_COUNT",
        );
        for key in ["tableCostRub", "equipmentCostRub", "areaSqm"] {
            c.nonnegative(&g[key], &format!("{path}.{key}"), &ids);
        }
        let explicit = c.elapsed(
            &g["elapsedCycleSec"],
            &format!("{path}.elapsedCycleSec"),
            &ids,
        );
        cycle(g, explicit, &path, &mut c);
        let mut children: Vec<_> = nodes
            .iter()
            .filter(|(node, _, _, _, _)| {
                s(&node["kind"]) == "step" && s(&node["stationGroupId"]) == id
            })
            .collect();
        children.sort_by(|a, b| {
            num(&a.0["stepNo"])
                .unwrap_or(f64::INFINITY)
                .total_cmp(&num(&b.0["stepNo"]).unwrap_or(f64::INFINITY))
                .then_with(|| cmp_ids(s(&a.0["id"]), s(&b.0["id"])))
        });
        let by_id: BTreeMap<_, _> = children
            .iter()
            .map(|ch| (s(&ch.0["id"]).to_owned(), *ch))
            .collect();
        let mut step_seen = Vec::new();
        let mut deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut links = vec![];
        let mut invalid = false;
        for (position, ch) in children.iter().enumerate() {
            let node = ch.0;
            let child_id = s(&node["id"]).to_owned();
            let ids = vec![child_id.clone(), id.clone()];
            let valid = c.number(
                &node["stepNo"],
                &format!("nodes[{}].stepNo", ch.1),
                &ids,
                (1., f64::INFINITY),
                (true, false),
                "DUPLICATE_STEP_NO",
            );
            if valid && step_seen.contains(&n(&node["stepNo"])) {
                c.add(
                    "DUPLICATE_STEP_NO",
                    "Номер шага повторяется внутри рабочего места.",
                    &format!("nodes[{}].stepNo", ch.1),
                    &ids,
                );
            }
            if valid {
                step_seen.push(n(&node["stepNo"]));
            }
            let effective = if node.get("dependsOnStepIds").is_some() {
                strings(&node["dependsOnStepIds"])
            } else if position > 0 {
                vec![s(&children[position - 1].0["id"]).to_owned()]
            } else {
                vec![]
            };
            for (j, dependency) in effective.iter().enumerate() {
                if !by_id.contains_key(dependency) {
                    invalid = true;
                    c.add(
                        "DANGLING_EDGE_REF",
                        "Зависимость должна ссылаться на шаг внутри того же рабочего места.",
                        &format!("nodes[{}].dependsOnStepIds[{j}]", ch.1),
                        &[child_id.clone(), dependency.clone(), id.clone()],
                    );
                } else {
                    links.push((dependency.clone(), child_id.clone()));
                }
            }
            deps.insert(child_id, effective);
        }
        let rank: BTreeMap<_, _> = children
            .iter()
            .enumerate()
            .map(|(i, ch)| (s(&ch.0["id"]).to_owned(), i))
            .collect();
        let child_ids: Vec<_> = children
            .iter()
            .map(|ch| s(&ch.0["id"]).to_owned())
            .collect();
        let (order, blocked) = topology(&child_ids, &links, Some(&rank));
        let order = if blocked.is_empty() {
            order
        } else {
            let index = by_id[&blocked[0]].1;
            let mut ids = vec![id.clone()];
            ids.extend(blocked);
            c.add(
                "CYCLE_DETECTED",
                "Обнаружен цикл в зависимостях шагов рабочего места.",
                &format!("nodes[{index}].dependsOnStepIds"),
                &ids,
            );
            invalid = true;
            child_ids
        };
        let mut longest = |use_elapsed: bool| -> Option<f64> {
            if invalid {
                return None;
            }
            let mut finishes: BTreeMap<String, f64> = BTreeMap::new();
            for cid in &order {
                let ch = by_id[cid];
                let duration = if use_elapsed { ch.3.or(ch.2) } else { ch.2 }?;
                let start = deps[cid].iter().map(|d| finishes[d]).fold(0., f64::max);
                finishes.insert(cid.clone(), start + duration);
            }
            let d = finishes.values().copied().fold(0., f64::max);
            c.nonnegative(&json!(d), &format!("{path}.elapsedCycleSec"), &ids)
                .then_some(d)
        };
        let duration = if children.is_empty() {
            None
        } else {
            longest(false)
        };
        let elapsed = if !children.iter().any(|ch| ch.3.is_some()) {
            duration
        } else {
            longest(true)
        };
        if children.is_empty() && explicit.is_none() {
            c.add(
                "MISSING_TIME_VALUE",
                "Добавьте шаги с длительностью или укажите явное время цикла рабочего места.",
                &format!("{path}.elapsedCycleSec"),
                &ids,
            );
        }
        let mut measured: Vec<_> = children
            .iter()
            .filter(|ch| {
                explicit.is_none()
                    && ch.3.is_some()
                    && s(&ch.0["cycleTimeSource"]) == "measured_elapsed"
            })
            .collect();
        measured.sort_by_key(|ch| ch.1);
        for ch in &measured {
            c.ds.push(warning("PROVISIONAL_ELAPSED_CYCLE_TIME","При расчёте цикла рабочего места использован заданный замер времени дочернего шага.",&format!("nodes[{}].elapsedCycleSec",ch.1),&[s(&ch.0["id"]).to_owned(),id.clone()]));
        }
        let overhead = if children.iter().any(|ch| ch.4.is_none()) {
            0.
        } else {
            let sum = children
                .iter()
                .map(|ch| ch.4.clone().unwrap_or_default())
                .sum();
            match finance::rubles(&sum, &format!("{path}.overheadRub")) {
                Ok(v) => v,
                Err(e) => {
                    c.add("NEGATIVE_VALUE", &e, &format!("{path}.overheadRub"), &ids);
                    0.
                }
            }
        };
        stations.push(Station {
            id,
            kind: s(&g["kind"]).to_owned(),
            title: s(&g["title"]).to_owned(),
            code: s(&g["code"]).to_owned(),
            is_group: true,
            is_otk: s(&g["kind"]) == "otk",
            locked: b(&g["locked"]),
            staff: n(&g["staff"]),
            execution_mode: mode(g),
            duration_sec: duration,
            elapsed_cycle_sec: explicit.or(elapsed),
            cycle_time_source: if !measured.is_empty() {
                "measured_elapsed".to_owned()
            } else {
                g["cycleTimeSource"]
                    .as_str()
                    .unwrap_or("steps_sum")
                    .to_owned()
            },
            step_ids: order,
            overhead_rub: overhead,
            table_cost_rub: n(&g["tableCostRub"]),
            equipment_cost_rub: n(&g["equipmentCostRub"]),
            area_sqm: n(&g["areaSqm"]),
        });
    }
    let mut refs = vec![];
    for (node, i, duration, elapsed, overhead) in &nodes {
        let id = s(&node["id"]).to_owned();
        if s(&node["kind"]) == "ref" {
            refs.push(id.clone());
            c.ds.push(diag(
                "REF_NODE_EXCLUDED_FROM_DAG",
                "Ссылка на другой лист служит для навигации и исключена из расчётного потока.",
                &format!("nodes[{i}]"),
                &[id],
                "info",
            ));
            continue;
        }
        if s(&node["kind"]) == "step" {
            continue;
        }
        stations.push(Station {
            id: id.clone(),
            kind: s(&node["kind"]).to_owned(),
            title: s(&node["title"]).to_owned(),
            code: s(&node["title"]).to_owned(),
            is_group: false,
            is_otk: s(&node["kind"]) == "otk",
            locked: b(&node["locked"]),
            staff: n(&node["staff"]),
            execution_mode: mode(node),
            duration_sec: *duration,
            elapsed_cycle_sec: elapsed.or(*duration),
            cycle_time_source: node["cycleTimeSource"]
                .as_str()
                .unwrap_or("steps_sum")
                .to_owned(),
            step_ids: vec![],
            overhead_rub: overhead
                .as_ref()
                .and_then(|v| finance::rubles(v, &format!("nodes.{id}.overheadRub")).ok())
                .unwrap_or(0.),
            table_cost_rub: 0.,
            equipment_cost_rub: 0.,
            area_sqm: 0.,
        });
    }
    stations.sort_by(|a, b| cmp_ids(&a.id, &b.id));
    refs.sort_by(|a, b| cmp_ids(a, b));
    refs.dedup();
    let station_ids: BTreeSet<_> = stations.iter().map(|st| st.id.clone()).collect();
    let mut edges = vec![];
    for (i, e) in arr(&sheet["edges"]).iter().enumerate() {
        let path = format!("edges[{i}]");
        let ids = vec![s(&e["id"]).to_owned()];
        if refs
            .iter()
            .any(|id| id == s(&e["from"]) || id == s(&e["to"]))
        {
            continue;
        }
        c.number(
            &e["batchSize"],
            &format!("{path}.batchSize"),
            &ids,
            (1., f64::INFINITY),
            (true, false),
            "INVALID_BATCH_SIZE",
        );
        c.nonnegative(&e["costRub"], &format!("{path}.costRub"), &ids);
        if !e["bufferCapacity"].is_null() {
            c.nonnegative(
                &e["bufferCapacity"],
                &format!("{path}.bufferCapacity"),
                &ids,
            );
        }
        let duration = c.time(e, &path, &ids, false);
        if e["from"] == e["to"] {
            c.add(
                "SELF_LOOP_EDGE",
                "Связь не может возвращаться в ту же сущность.",
                &format!("{path}.to"),
                &[s(&e["id"]).to_owned(), s(&e["from"]).to_owned()],
            );
        }
        let mut valid = true;
        for key in ["from", "to"] {
            if !station_ids.contains(s(&e[key])) {
                valid = false;
                c.add("DANGLING_EDGE_REF","Связь должна указывать на существующее рабочее место или самостоятельный узел, а не на вложенный шаг.",&format!("{path}.{key}"),&[s(&e["id"]).to_owned(),s(&e[key]).to_owned()]);
            }
        }
        if valid {
            edges.push(Edge {
                id: s(&e["id"]).to_owned(),
                from: s(&e["from"]).to_owned(),
                to: s(&e["to"]).to_owned(),
                method: s(&e["method"]).to_owned(),
                transport_time_sec: duration,
                batch_size: n(&e["batchSize"]),
                buffer_capacity: num(&e["bufferCapacity"]),
                requires_shared_logist: s(&e["method"]) == "Тележка"
                    && b(&sheet["shiftConfig"]["singleSharedLogist"]),
                cost_rub: n(&e["costRub"]),
            });
        }
    }
    edges.sort_by(|a, b| cmp_ids(&a.id, &b.id));
    let source_ids: Vec<_> = stations
        .iter()
        .filter(|st| st.kind == "warehouse")
        .map(|st| st.id.clone())
        .collect();
    let output_ids: Vec<_> = stations
        .iter()
        .filter(|st| st.kind == "output")
        .map(|st| st.id.clone())
        .collect();
    let ids: Vec<_> = stations.iter().map(|st| st.id.clone()).collect();
    let links: Vec<_> = edges
        .iter()
        .map(|e| (e.from.clone(), e.to.clone()))
        .collect();
    let (order, blocked) = topology(&ids, &links, None);
    if !blocked.is_empty() {
        c.add(
            "CYCLE_DETECTED",
            "Обнаружен цикл в производственном потоке.",
            "edges",
            &blocked,
        );
    }
    if source_ids.is_empty() {
        c.add(
            "MISSING_SOURCE_NODE",
            "Добавьте источник потока — склад.",
            "nodes",
            &[],
        );
    }
    if output_ids.is_empty() {
        c.add(
            "MISSING_OUTPUT_NODE",
            "Добавьте узел выпуска продукции.",
            "nodes",
            &[],
        );
    }
    let reached = reachable(&source_ids, &edges, false);
    let finishable = reachable(&output_ids, &edges, true);
    let paths: BTreeMap<_, _> = ["groups", "nodes"]
        .into_iter()
        .flat_map(|key| {
            arr(&sheet[key])
                .iter()
                .enumerate()
                .map(move |(i, v)| (s(&v["id"]).to_owned(), format!("{key}[{i}]")))
        })
        .collect();
    for st in &stations {
        if !matches!(st.kind.as_str(), "warehouse" | "output") {
            if !reached.contains(&st.id) {
                c.add(
                    "UNREACHABLE_FROM_SOURCE",
                    "Рабочее место недостижимо от источника потока.",
                    &paths[&st.id],
                    std::slice::from_ref(&st.id),
                );
            }
            if !finishable.contains(&st.id) {
                c.add(
                    "NO_PATH_TO_OUTPUT",
                    "От рабочего места нет пути к выпуску продукции.",
                    &paths[&st.id],
                    std::slice::from_ref(&st.id),
                );
            }
        }
    }
    for id in &output_ids {
        if !reached.contains(id) {
            c.add(
                "UNREACHABLE_FROM_SOURCE",
                "Узел выпуска недостижим от источника потока.",
                &paths[id],
                std::slice::from_ref(id),
            );
        }
    }
    for id in &source_ids {
        if !finishable.contains(id) {
            c.add(
                "NO_PATH_TO_OUTPUT",
                "От источника потока нет пути к выпуску продукции.",
                &paths[id],
                std::slice::from_ref(id),
            );
        }
    }
    let valid = !c.ds.iter().any(is_error);
    Validation {
        graph: Graph {
            stations,
            edges,
            source_ids,
            output_ids,
            excluded_ref_node_ids: refs,
            topological_order: if valid { order } else { vec![] },
        },
        diagnostics: c.ds,
    }
}

fn validate_values(sheet: &Value, c: &mut Context) {
    let config = &sheet["shiftConfig"];
    for key in ["durationMin", "taktSec", "vppLimitMin"] {
        c.number(
            &config[key],
            &format!("shiftConfig.{key}"),
            &[],
            (0., f64::INFINITY),
            (false, true),
            "NEGATIVE_VALUE",
        );
    }
    if num(&config["durationMin"]).is_some() && !(n(&config["durationMin"]) * 60.).is_finite() {
        c.add(
            "NEGATIVE_VALUE",
            "Длительность смены в секундах превышает числовой диапазон.",
            "shiftConfig.durationMin",
            &[],
        );
    }
    for key in ["targetOutput", "reworkUnits", "defectUnits"] {
        c.nonnegative(&config[key], &format!("shiftConfig.{key}"), &[]);
    }
    c.number(
        &config["qualityYieldPct"],
        "shiftConfig.qualityYieldPct",
        &[],
        (0., 100.),
        (false, false),
        "NEGATIVE_VALUE",
    );
    if config.get("simulationSeed").is_some() {
        c.number(
            &config["simulationSeed"],
            "shiftConfig.simulationSeed",
            &[],
            (0., f64::INFINITY),
            (true, false),
            "NEGATIVE_VALUE",
        );
    }
    for (i, minute) in arr(&config["controlMarkMinutes"]).iter().enumerate() {
        let path = format!("shiftConfig.controlMarkMinutes[{i}]");
        c.number(
            minute,
            &path,
            &[],
            (0., n(&config["durationMin"])),
            (false, true),
            "NEGATIVE_VALUE",
        );
        if i > 0 && n(minute) <= n(&config["controlMarkMinutes"][i - 1]) {
            c.add(
                "NON_MONOTONIC_MANUAL_MARKS",
                "Минуты контрольных отметок должны строго возрастать и не повторяться.",
                &path,
                &[],
            );
        }
    }
    if let Some(map) = config["customPlanByMinute"].as_object() {
        for (minute, plan) in map {
            let path = format!("shiftConfig.customPlanByMinute.{minute}");
            c.number(
                &json!(minute.parse::<f64>().unwrap_or(f64::NAN)),
                &path,
                &[],
                (0., n(&config["durationMin"])),
                (false, true),
                "NEGATIVE_VALUE",
            );
            c.nonnegative(plan, &path, &[]);
        }
    }
    if let Some(map) = config["initialWipByEdge"].as_object() {
        for (id, qty) in map {
            let path = format!("shiftConfig.initialWipByEdge.{id}");
            c.nonnegative(qty, &path, std::slice::from_ref(id));
            if !arr(&sheet["edges"]).iter().any(|e| s(&e["id"]) == id) {
                c.add(
                    "DANGLING_EDGE_REF",
                    "Начальный задел ссылается на отсутствующую связь.",
                    &path,
                    std::slice::from_ref(id),
                );
            }
        }
    }
    if !b(&config["timeUnitConfirmed"]) {
        c.ds.push(warning(
            "UNCONFIRMED_TIME_UNIT",
            "Единицы времени не подтверждены: сравнение с тактом недоступно.",
            "shiftConfig.timeUnitConfirmed",
            &[],
        ));
    }
    if b(&config["initialPipelineWip"])
        && config["initialWipByEdge"]
            .as_object()
            .is_none_or(|m| m.is_empty())
    {
        c.ds.push(warning("INITIAL_WIP_QUANTITIES_REQUIRED","Укажите начальное количество задела по связям; флаг начального задела не создаёт изделия.","shiftConfig.initialWipByEdge",&[]));
    }
    for key in [
        "operatorWageRub",
        "logistWageRub",
        "logistCount",
        "otkWageRub",
        "otkCount",
        "prodLeadWageRub",
        "laborManagerWageRub",
        "imprManagerWageRub",
        "imprManagerCount",
        "areaRatePerSqmRub",
        "totalAreaSqm",
        "tableCostRub",
        "screwdriverCostRub",
        "screwdriversCount",
        "materialCostPerUnitRub",
        "fixedOverheadOhrRub",
        "safetyFinePerViolationRub",
        "revenuePerUnitRub",
        "clientClaimsRub",
        "shiftCountPerPeriod",
        "workingDaysPerPeriod",
        "depreciationPeriodShifts",
        "fixedOverheadAllocationFactor",
    ] {
        let integer = matches!(
            key,
            "logistCount"
                | "otkCount"
                | "imprManagerCount"
                | "screwdriversCount"
                | "shiftCountPerPeriod"
                | "workingDaysPerPeriod"
        );
        let min = if matches!(
            key,
            "shiftCountPerPeriod" | "workingDaysPerPeriod" | "depreciationPeriodShifts"
        ) {
            1.
        } else {
            0.
        };
        c.number(
            &sheet["finance"][key],
            &format!("finance.{key}"),
            &[],
            (
                min,
                if key == "fixedOverheadAllocationFactor" {
                    1.
                } else {
                    f64::INFINITY
                },
            ),
            (integer, false),
            "NEGATIVE_VALUE",
        );
    }
    for key in ["accidentsCount", "nearMissCount"] {
        c.number(
            &sheet["safety"][key],
            &format!("safety.{key}"),
            &[],
            (0., f64::INFINITY),
            (true, false),
            "NEGATIVE_VALUE",
        );
    }
    for (i, v) in arr(&sheet["safety"]["violations"]).iter().enumerate() {
        c.number(
            &v["count"],
            &format!("safety.violations[{i}].count"),
            &[s(&v["id"]).to_owned()],
            (0., f64::INFINITY),
            (true, false),
            "NEGATIVE_VALUE",
        );
    }
    if let Some(map) = sheet["personnel"].as_object() {
        for (key, v) in map {
            c.number(
                v,
                &format!("personnel.{key}"),
                &[],
                (0., if key == "idleLimitPct" { 100. } else { 10. }),
                (false, false),
                "NEGATIVE_VALUE",
            );
        }
    }
    for (i, item) in arr(&sheet["nzpItems"]).iter().enumerate() {
        for key in ["priceRub", "qtyStart", "qtyEnd"] {
            c.nonnegative(
                &item[key],
                &format!("nzpItems[{i}].{key}"),
                &[s(&item["id"]).to_owned()],
            );
        }
    }
    if s(&config["marksMode"]) != "manual" {
        return;
    }
    let mut permitted = control_minutes(sheet);
    if !permitted.contains(&n(&config["durationMin"])) {
        permitted.push(n(&config["durationMin"]));
    }
    let mut seen = vec![];
    for (i, mark) in arr(&sheet["manualMarks"]).iter().enumerate() {
        let path = format!("manualMarks[{i}]");
        let minute = n(&mark["minute"]);
        let valid = c.number(
            &mark["minute"],
            &format!("{path}.minute"),
            &[],
            (0., n(&config["durationMin"])),
            (false, true),
            "NEGATIVE_VALUE",
        );
        if valid && !permitted.contains(&minute) {
            c.add(
                "INCOMPLETE_MANUAL_DATA",
                "Минута ручной отметки должна совпадать с контрольной отметкой или концом смены.",
                &format!("{path}.minute"),
                &[],
            );
        }
        for key in ["plan", "fact"] {
            c.nonnegative(&mark[key], &format!("{path}.{key}"), &[]);
        }
        if seen.contains(&minute) {
            c.add(
                "DUPLICATE_MANUAL_MARK_MINUTE",
                "Контрольная отметка на эту минуту уже задана.",
                &format!("{path}.minute"),
                &[],
            );
        }
        seen.push(minute);
        if i > 0 {
            let previous = &sheet["manualMarks"][i - 1];
            if minute.partial_cmp(&n(&previous["minute"])) != Some(std::cmp::Ordering::Greater)
                || n(&mark["fact"]) < n(&previous["fact"])
            {
                c.add(
                    "NON_MONOTONIC_MANUAL_MARKS",
                    "Минуты должны строго возрастать, а фактический выпуск не должен уменьшаться.",
                    &path,
                    &[],
                );
            }
        }
    }
    if permitted.iter().any(|m| !seen.contains(m)) {
        c.ds.push(warning("INCOMPLETE_MANUAL_DATA","Заполните контрольные отметки, включая отметку на конец смены; итоговый фактический выпуск пока не определён.","manualMarks",&[]));
    }
}

pub(crate) fn critical_path(g: &Graph) -> (Option<f64>, Vec<String>, Vec<Value>) {
    let mut c = Context::default();
    let ranks: BTreeMap<_, _> = g
        .topological_order
        .iter()
        .enumerate()
        .map(|(i, id)| (id.clone(), i))
        .collect();
    let ids: BTreeSet<_> = g.stations.iter().map(|st| st.id.clone()).collect();
    if ids.is_empty()
        || ids.len() != g.stations.len()
        || ranks.len() != ids.len()
        || g.topological_order.len() != ids.len()
        || ids.iter().any(|id| !ranks.contains_key(id))
    {
        c.add(
            "CYCLE_DETECTED",
            "Для нижней оценки требуется валидный граф с полным топологическим порядком.",
            "topologicalOrder",
            &[],
        );
    }
    if g.source_ids.is_empty() {
        c.add(
            "MISSING_SOURCE_NODE",
            "В расчётном графе отсутствует источник.",
            "sourceIds",
            &[],
        );
    }
    if g.output_ids.is_empty() {
        c.add(
            "MISSING_OUTPUT_NODE",
            "В расчётном графе отсутствует выпуск.",
            "outputIds",
            &[],
        );
    }
    for (key, list) in [("sourceIds", &g.source_ids), ("outputIds", &g.output_ids)] {
        for (i, id) in list.iter().enumerate() {
            if !ids.contains(id) {
                c.add(
                    "DANGLING_EDGE_REF",
                    "Источник или выпуск ссылается на отсутствующую станцию.",
                    &format!("{key}[{i}]"),
                    std::slice::from_ref(id),
                );
            }
        }
    }
    let mut durations = BTreeMap::new();
    for (i, st) in g.stations.iter().enumerate() {
        let path = format!("stations[{i}].elapsedCycleSec");
        if let Some(d) = st.elapsed_cycle_sec.or(st.duration_sec) {
            if c.nonnegative(&json!(d), &path, std::slice::from_ref(&st.id)) {
                durations.insert(st.id.clone(), d);
            }
        } else {
            c.add(
                "MISSING_TIME_VALUE",
                "Для станции не определена длительность.",
                &path,
                std::slice::from_ref(&st.id),
            );
        }
        if st.cycle_time_source == "measured_elapsed" {
            c.ds.push(warning(
                "PROVISIONAL_ELAPSED_CYCLE_TIME",
                "В нижней оценке использован заданный замер времени цикла.",
                &path,
                std::slice::from_ref(&st.id),
            ));
        }
    }
    for (i, e) in g.edges.iter().enumerate() {
        let path = format!("edges[{i}]");
        let edge_ids = vec![e.id.clone(), e.from.clone(), e.to.clone()];
        if !ids.contains(&e.from) || !ids.contains(&e.to) {
            c.add(
                "DANGLING_EDGE_REF",
                "В расчётном графе есть связь с отсутствующей станцией.",
                &path,
                &edge_ids,
            );
        } else if matches!((ranks.get(&e.from),ranks.get(&e.to)),(Some(a),Some(b))if a>=b) {
            c.add(
                "CYCLE_DETECTED",
                "Связь нарушает топологический порядок расчётного графа.",
                &path,
                &edge_ids,
            );
        }
        c.number(
            &json!(e.batch_size),
            &format!("{path}.batchSize"),
            std::slice::from_ref(&e.id),
            (1., f64::INFINITY),
            (true, false),
            "INVALID_BATCH_SIZE",
        );
        if let Some(d) = e.transport_time_sec {
            c.nonnegative(
                &json!(d),
                &format!("{path}.transportTimeSec"),
                std::slice::from_ref(&e.id),
            );
        } else {
            c.add(
                "MISSING_TIME_VALUE",
                "Не определена длительность передачи.",
                &format!("{path}.transportTimeSec"),
                std::slice::from_ref(&e.id),
            );
        }
    }
    let reached = reachable(&g.source_ids, &g.edges, false);
    let finishable = reachable(&g.output_ids, &g.edges, true);
    let mut seen = BTreeSet::new();
    for id in g
        .stations
        .iter()
        .map(|st| &st.id)
        .filter(|id| seen.insert(*id))
    {
        if !reached.contains(id) {
            c.add(
                "UNREACHABLE_FROM_SOURCE",
                "Станция недостижима от источника.",
                "stations",
                std::slice::from_ref(id),
            );
        }
        if !finishable.contains(id) {
            c.add(
                "NO_PATH_TO_OUTPUT",
                "От станции нет пути к выпуску.",
                "stations",
                std::slice::from_ref(id),
            );
        }
    }
    if c.ds.iter().any(is_error) {
        return (None, vec![], c.ds);
    }
    let mut finish = BTreeMap::new();
    let mut pred: BTreeMap<String, String> = BTreeMap::new();
    for id in &g.topological_order {
        let mut start = if g.source_ids.contains(id) {
            0.
        } else {
            f64::NEG_INFINITY
        };
        for e in g.edges.iter().filter(|e| e.to == *id) {
            let candidate = finish[&e.from]
                + (e.batch_size - 1.) * durations[&e.from]
                + e.transport_time_sec.unwrap_or(0.);
            if !c.nonnegative(&json!(candidate), "edges", std::slice::from_ref(&e.id)) {
                return (None, vec![], c.ds);
            }
            if candidate > start
                || (candidate == start && pred.get(id).is_some_and(|p| cmp_ids(&e.from, p).is_lt()))
            {
                start = candidate;
                pred.insert(id.clone(), e.from.clone());
            }
        }
        let end = start + durations[id];
        if !c.nonnegative(&json!(end), "stations", std::slice::from_ref(id)) {
            return (None, vec![], c.ds);
        }
        finish.insert(id.clone(), end);
    }
    let mut outputs = g.output_ids.clone();
    outputs.sort_by(|a, b| finish[b].total_cmp(&finish[a]).then_with(|| cmp_ids(a, b)));
    let Some(output) = outputs.first() else {
        return (None, vec![], c.ds);
    };
    let mut path = vec![output.clone()];
    while let Some(previous) = pred.get(path.last().unwrap()) {
        path.push(previous.clone());
    }
    path.reverse();
    (Some(finish[output]), path, c.ds)
}
