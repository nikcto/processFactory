use super::*;
use pf_domain::{HierarchyEndpoint as End, HierarchyProjection};
type Point = (f64, f64);
#[derive(Default)]
pub(super) struct Scene {
    pub nodes: Vec<(&'static str, Value)>,
    pub points: BTreeMap<String, (f64, f64)>,
    pub edges: Vec<(String, Point, Point)>,
    pub markers: Vec<(String, f64, f64)>,
}
impl App {
    fn selection_bounds(&self) -> Option<(Point, Point)> {
        if self.metrics || self.selected.is_empty() {
            return None;
        }
        let sheet = self.sheet()?;
        let projection = self.projection(sheet);
        let scene = self.scene(sheet, &projection);
        let mut ids: std::collections::BTreeSet<&str> =
            self.selected.iter().map(String::as_str).collect();
        let mut bounds = None;
        let mut include = |(x, y): Point| {
            let (min, max) = bounds.get_or_insert(((x, y), (x, y)));
            min.0 = min.0.min(x);
            min.1 = min.1.min(y);
            max.0 = max.0.max(x);
            max.1 = max.1.max(y);
        };
        // A projected edge may terminate at a boundary port instead of a node.
        // Its Bézier control points lie inside the rectangle between its ends.
        for (id, a, b) in &scene.edges {
            if !self.selected.contains(id) {
                continue;
            }
            include(*a);
            include(*b);
            if let Some(link) = projection.material_links.iter().find(|e| e.edge_id == *id) {
                for endpoint in [&link.from, &link.to] {
                    match endpoint {
                        End::Entity { entity_id } => {
                            ids.insert(entity_id);
                        }
                        End::Port { port_id } => {
                            if let Some(port) = projection.ports.iter().find(|p| p.id == *port_id) {
                                ids.insert(&port.owner_id);
                            }
                        }
                    }
                }
            }
        }
        for (kind, node) in &scene.nodes {
            if ids.contains(text(node, "id")) {
                let (x, y) = self.coords(node);
                let (w, h) = self.node_size(kind, node);
                include((x, y));
                include((x + w, y + h));
            }
        }
        bounds
    }

    pub(super) fn can_focus_selection(&self, scene: &Scene) -> bool {
        !self.metrics
            && self.selected.iter().any(|id| {
                scene.nodes.iter().any(|(_, n)| n["id"] == *id)
                    || scene.edges.iter().any(|(edge, _, _)| edge == id)
            })
    }

    pub(in crate::app) fn focus_selection(&mut self) {
        let Some(((left, top), (right, bottom))) = self.selection_bounds() else {
            return;
        };
        let Some((w, h)) = measured_canvas_size() else {
            return;
        };
        if w <= 0. || h <= 0. {
            return;
        }
        let padding = 32_f64.min(w.min(h) / 6.);
        let zoom = ((w - 2. * padding) / (right - left).max(1.))
            .min((h - 2. * padding) / (bottom - top).max(1.))
            .min(1.5);
        self.editor.fitted = None;
        self.zoom = zoom;
        self.pan = (
            (w - (left + right) * zoom) / 2.,
            (h - (top + bottom) * zoom) / 2.,
        );
    }

    pub(super) fn projection(&self, s: &Value) -> HierarchyProjection {
        let f = focus(s, &self.editor.scope);
        if !self.editor.mode.is_empty() && !containers(s).is_empty() {
            let mut flat = s.clone();
            flat.as_object_mut().unwrap().remove("hierarchy");
            pf_domain::project_hierarchy_value(&flat, &f)
        } else {
            pf_domain::project_hierarchy_value(s, &f)
        }
    }
    pub(super) fn scene(&self, s: &Value, h: &HierarchyProjection) -> Scene {
        let mut scene = Scene::default();
        let mut nodes = vec![];
        for item in &h.entities {
            if let Some(c) = container(s, &item.id) {
                let mut view = c.clone();
                view["kind"] = json!("container");
                nodes.push(("containers", view))
            } else if let Some((k, n)) = entity(s, &item.id) {
                nodes.push((k, n.clone()));
            }
        }
        if self.editor.scope.is_empty() {
            if !self.vsm {
                nodes.extend(items(s, "stickies").iter().map(|n| ("stickies", n.clone())));
            }
            if self.presentation_mode(s) == "steps" {
                nodes.extend(
                    items(s, "nodes")
                        .iter()
                        .filter(|n| n["kind"] == "step")
                        .map(|n| ("nodes", n.clone())),
                );
            }
        }
        let order = items(&self.analysis["normalizedGraph"], "topologicalOrder");
        let rank = |n: &Value| {
            order
                .iter()
                .position(|v| v == &n["id"])
                .unwrap_or(usize::MAX)
        };
        if self.vsm {
            nodes.sort_by_key(|(_, n)| {
                if n["kind"] == "container" {
                    items(n, "memberEntityIds")
                        .iter()
                        .filter_map(|id| order.iter().position(|v| v == id))
                        .min()
                        .unwrap_or(usize::MAX)
                } else {
                    rank(n)
                }
            });
        }
        let mut taken = vec![];
        for (k, n) in &nodes {
            if *k != "containers" {
                taken.push(self.coords(n));
            }
        }
        for (i, (k, mut n)) in nodes.into_iter().enumerate() {
            let id = text(&n, "id").to_owned();
            let (x, y) = if self.vsm {
                (56. + i as f64 * 268., 112.)
            } else if k == "containers" {
                let mut point = (320., 160.);
                while taken
                    .iter()
                    .any(|&(x, y)| (x - point.0).abs() < 195. && (y - point.1).abs() < 104.)
                {
                    point.1 += 120.
                }
                taken.push(point);
                point
            } else {
                self.coords(&n)
            };
            let width = if k == "groups" && !self.vsm {
                number(&n, "w").max(164.)
            } else {
                164.
            };
            n["x"] = json!(x);
            n["y"] = json!(y);
            n["w"] = json!(width);
            scene.points.insert(id.clone(), (x, y));
            if k != "containers" && k != "stickies" {
                scene.markers.push((id, x + width, y));
            }
            scene.nodes.push((k, n));
        }
        // Boundary ports belong to this projection, not the document origin.
        let (left, top, right) = scene
            .nodes
            .iter()
            .map(|(_, n)| {
                let x = number(n, "x");
                (x, number(n, "y"), x + number(n, "w"))
            })
            .reduce(|(l, t, r), (x, y, end)| (l.min(x), t.min(y), r.max(end)))
            .unwrap_or((88., 4., 88.));
        let mut ports = BTreeMap::new();
        for port in &h.ports {
            let incoming = port.direction == "in";
            let index = ports.entry((&port.owner_id, incoming)).or_insert(0);
            let pos = if let Some(&(x, y)) = scene.points.get(&port.owner_id) {
                (
                    x + if incoming { 0. } else { 164. },
                    y + 24. + *index as f64 * 14.,
                )
            } else {
                (
                    if incoming { left - 72. } else { right + 72. },
                    top + 38. + *index as f64 * 40.,
                )
            };
            *index += 1;
            scene.points.insert(port.id.clone(), pos);
        }
        let end = |e: &End, from: bool| -> Option<(f64, f64)> {
            match e {
                End::Port { port_id } => scene.points.get(port_id).copied(),
                End::Entity { entity_id } => {
                    let (_, n) = scene.nodes.iter().find(|(_, n)| n["id"] == *entity_id)?;
                    Some((
                        number(n, "x") + if from { number(n, "w") } else { 0. },
                        number(n, "y") + 38.,
                    ))
                }
            }
        };
        for edge in &h.material_links {
            if let (Some(a), Some(b)) = (end(&edge.from, true), end(&edge.to, false)) {
                // Keep the fixed-size star clear of the edge caption at any zoom.
                scene.markers.push((
                    edge.edge_id.clone(),
                    (a.0 + b.0) / 2.,
                    (a.1 + b.1) / 2. + 8. / self.zoom,
                ));
                scene.edges.push((edge.edge_id.clone(), a, b));
            }
        }
        scene
    }
    pub(super) fn port_view(
        &self,
        ctx: &Context<Self>,
        s: &Value,
        h: &HierarchyProjection,
        scene: &Scene,
    ) -> Html {
        html! {<>{for h.ports.iter().filter_map(|p|{let &(x,y)=scene.points.get(&p.id)?;let id=p.edge_id.clone();let label=format!("{} · {} · {}",title(s,&p.owner_id),if p.direction=="in"{"Вход"}else{"Выход"},name(s,&id));Some(html!{<circle class="hierarchy-port" cx={x.to_string()} cy={y.to_string()} r="7" role="button" data-port-edge-id={id.clone()} aria-label={label.clone()} onpointerdown={ctx.link().callback(move|e:PointerEvent|{e.stop_propagation();Msg::Editor(EditorMsg::Flow(id.clone()))})}><title>{label}</title></circle>})})}{for h.step_dependencies.iter().filter_map(|d|{let &(x,y)=scene.points.get(&d.from_step_id)?;let &(u,v)=scene.points.get(&d.to_step_id)?;Some(html!{<path data-dependency-id={d.id.clone()} d={format!("M{} {} L{u} {}",x+164.,y+40.,v+40.)} stroke="var(--diagram-dependency)" stroke-dasharray="5 3" marker-end="url(#arrow)"/>})})}</>}
    }
}
