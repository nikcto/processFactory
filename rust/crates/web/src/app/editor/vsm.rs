use super::*;
use pf_domain::{HierarchyEndpoint, HierarchyProjection};

fn endpoint(end: &HierarchyEndpoint) -> &str {
    match end {
        HierarchyEndpoint::Entity { entity_id } => entity_id,
        HierarchyEndpoint::Port { port_id } => port_id,
    }
}

// Iterative traversal keeps deeply nested imported flows off the WASM call stack.
fn visit(start: usize, graph: &[Vec<usize>], seen: &mut [bool], order: &mut Vec<usize>) {
    if seen[start] {
        return;
    }
    seen[start] = true;
    let mut stack = vec![(start, 0)];
    while let Some((node, next)) = stack.pop() {
        if let Some(&child) = graph[node].get(next) {
            stack.push((node, next + 1));
            if !seen[child] {
                seen[child] = true;
                stack.push((child, 0));
            }
        } else {
            order.push(node);
        }
    }
}

type Issue<'a> = (&'a str, &'static str);
fn issues<'a>(
    ids: Vec<&'a str>,
    links: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> Vec<Issue<'a>> {
    let n = ids.len();
    let mut result = vec![];
    let mut edges = vec![];
    let mut outgoing = vec![vec![]; n];
    let mut incoming = vec![vec![]; n];
    let mut weak = vec![vec![]; n];
    for (id, from, to) in links {
        let (Ok(a), Ok(b)) = (ids.binary_search(&from), ids.binary_search(&to)) else {
            result.push((id, "Связь с отсутствующим объектом"));
            continue;
        };
        outgoing[a].push(b);
        incoming[b].push(a);
        weak[a].push(b);
        weak[b].push(a);
        edges.push((id, a, b));
    }
    // Kosaraju separates true cycles from stations merely fed by a cycle.
    let mut seen = vec![false; n];
    let mut order = vec![];
    for node in 0..n {
        visit(node, &outgoing, &mut seen, &mut order);
    }
    seen.fill(false);
    let mut cycle = vec![None; n];
    let mut component = vec![];
    for root in order.into_iter().rev() {
        component.clear();
        visit(root, &incoming, &mut seen, &mut component);
        if component.len() > 1 || outgoing[root].contains(&root) {
            for &node in &component {
                cycle[node] = Some(root);
            }
        }
    }
    for (id, a, b) in &edges {
        if cycle[*a].is_some() && cycle[*a] == cycle[*b] {
            result.push((*id, "Связь в циклическом компоненте"));
        }
    }
    seen.fill(false);
    component.clear();
    for (i, c) in cycle.iter().enumerate() {
        if c.is_some() {
            result.push((ids[i], "Операция внутри цикла"));
            visit(i, &outgoing, &mut seen, &mut component);
        }
    }
    for i in 0..n {
        if seen[i] && cycle[i].is_none() {
            result.push((ids[i], "Операция зависит от циклического участка"));
        }
    }
    // IDs come from a sorted map; equal-size components keep the lowest ID.
    seen.fill(false);
    let mut main = vec![];
    if !edges.is_empty() {
        for i in 0..n {
            component.clear();
            visit(i, &weak, &mut seen, &mut component);
            if component.len() > main.len() {
                std::mem::swap(&mut main, &mut component);
            }
        }
    }
    seen.fill(false);
    for i in main {
        seen[i] = true;
    }
    for (i, id) in ids.into_iter().enumerate() {
        if !seen[i] {
            result.push((id, "Отдельный компонент потока"));
        }
    }
    result
}

impl App {
    pub(super) fn vsm_summary(
        &self,
        ctx: &Context<Self>,
        s: &Value,
        projection: &HierarchyProjection,
        scene: &scene::Scene,
    ) -> Html {
        let ids = scene.points.keys().map(String::as_str).collect();
        let problems = if self.editor.scope.is_empty() && self.presentation_mode(s) != "hierarchy" {
            // A dangling raw link has no SVG path but can still be inspected.
            issues(
                ids,
                items(s, "edges")
                    .iter()
                    .map(|e| (text(e, "id"), text(e, "from"), text(e, "to"))),
            )
        } else {
            issues(
                ids,
                projection
                    .material_links
                    .iter()
                    .map(|e| (e.edge_id.as_str(), endpoint(&e.from), endpoint(&e.to))),
            )
        };
        let simulation = &self.analysis["simulation"];
        html! {<div class="vsm-summary">
            if !problems.is_empty(){
                <div role="status" aria-label="КПСЦ показан частично" class="vsm-problems">
                    <p>{"КПСЦ показан частично — проверьте связи."}</p>
                    <details><summary>{format!("Найти источник · {}",problems.len())}</summary>
                    <div class="vsm-sources">{for problems.into_iter().map(|(id,reason)|{
                        let target=projection.ports.iter().find(|p|p.id==id).map_or(id,|p|p.edge_id.as_str());
                        let caption=format!("{reason}: {} · {id}",title(s,target));
                        let inspect=mobile() && !scene.points.contains_key(target) && !scene.edges.iter().any(|(edge,_,_)|edge==target);
                        let target=target.to_owned();
                        let pressed=self.selected.contains(&target);
                        html!{<button type="button" aria-pressed={pressed.to_string()} onclick={ctx.link().batch_callback(move|_|{
                            vec![Msg::Select(target.clone(),false),if inspect{Msg::Toggle("inspector".into())}else{Msg::FocusSelection}]
                        })}>{caption}</button>}
                    })}</div></details>
                </div>
            }
            <div class="vsm-time" role="group" aria-label="Временная лестница">
                <strong>{"Временная лестница"}</strong>
                <span>{format!("Обработка: {} компонент·с",fmt(&simulation["vaTimeSec"]))}</span>
                <span>{format!("Ожидание и транспорт: {} компонент·с",fmt(&simulation["nvaTimeSec"]))}</span>
                <small>{"Агрегатные компонент-секунды не являются разложением индивидуального ВПП."}</small>
            </div>
        </div>}
    }
}
