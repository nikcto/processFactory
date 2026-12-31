use super::*;
use crate::ProcessNode;

pub fn project_hierarchy(sheet: &ProcessSheet, focus: &HierarchyFocus) -> HierarchyProjection {
    project(sheet, Some(focus.clone()), validate_hierarchy(sheet), None)
}

/// Draft variant also diagnoses invalid focus, hierarchy and step dependency shapes.
pub fn project_hierarchy_value(raw: &Value, focus: &Value) -> HierarchyProjection {
    let (sheet, validation) = checked_draft(raw);
    project(
        &sheet,
        HierarchyFocus::deserialize(focus).ok(),
        validation,
        Some(raw),
    )
}

fn resolve_focus(
    sheet: &ProcessSheet,
    containers: &[ProcessContainer],
    requested: Option<HierarchyFocus>,
    diagnostics: &mut Vec<HierarchyDiagnostic>,
) -> HierarchyFocus {
    match requested {
        Some(HierarchyFocus::Sheet) => return HierarchyFocus::Sheet,
        Some(HierarchyFocus::Container { container_id }) if crate::has_text(&container_id) => {
            if containers.iter().any(|c| c.id == container_id) {
                return HierarchyFocus::Container { container_id };
            }
            add(
                diagnostics,
                "HIERARCHY_DANGLING_REFERENCE",
                "focus.containerId",
                "Выбранный контейнер не найден.",
                vec![container_id],
            );
        }
        Some(HierarchyFocus::Group { group_id }) if crate::has_text(&group_id) => {
            if sheet.groups.iter().any(|g| g.id == group_id) {
                return HierarchyFocus::Group { group_id };
            }
            add(
                diagnostics,
                "HIERARCHY_DANGLING_REFERENCE",
                "focus.groupId",
                "Выбранное рабочее место не найдено.",
                vec![group_id],
            );
        }
        _ => add(
            diagnostics,
            "HIERARCHY_INVALID_STRUCTURE",
            "focus",
            "Некорректный формат выбранного уровня иерархии.",
            vec![],
        ),
    }
    HierarchyFocus::Sheet
}

#[derive(Default)]
struct Scope<'a> {
    collapsed: BTreeMap<&'a str, &'a str>,
    direct: BTreeSet<&'a str>,
    boundary: Option<(&'static str, &'a str)>,
}

impl<'a> Scope<'a> {
    fn new(
        sheet: &'a ProcessSheet,
        containers: &'a [ProcessContainer],
        focus: &'a HierarchyFocus,
        entities: &mut Vec<HierarchyEntity>,
    ) -> Self {
        let mut entity = |id: &str, kind: &str| {
            entities.push(HierarchyEntity {
                id: id.into(),
                kind: kind.into(),
            })
        };
        let mut scope = Self::default();
        let parent = match focus {
            HierarchyFocus::Group { group_id } => {
                scope.boundary = Some(("group", group_id));
                scope.direct.insert(group_id);
                for node in sheet.nodes.iter().filter(|n| is_local_step(n, group_id)) {
                    entity(&node.id, "step");
                }
                return scope;
            }
            HierarchyFocus::Sheet => None,
            HierarchyFocus::Container { container_id } => {
                scope.boundary = Some(("container", container_id));
                Some(container_id.as_str())
            }
        };
        let by_id: BTreeMap<_, _> = containers.iter().map(|c| (c.id.as_str(), c)).collect();
        for c in containers {
            if c.parent_container_id.as_deref() == parent {
                entity(&c.id, "container");
            }
            if Some(c.id.as_str()) == parent {
                for id in &c.member_entity_ids {
                    scope.direct.insert(id);
                    entity(id, "entity");
                }
                continue;
            }
            // Walk only validated parent chains to the immediate visible child.
            let mut ancestor = c;
            while ancestor.parent_container_id.as_deref() != parent {
                let Some(id) = ancestor.parent_container_id.as_deref() else {
                    break;
                };
                ancestor = by_id[id];
            }
            if ancestor.parent_container_id.as_deref() == parent {
                for id in &c.member_entity_ids {
                    scope.collapsed.insert(id, &ancestor.id);
                }
            }
        }
        if parent.is_none() {
            for id in sheet.groups.iter().map(|g| &g.id).chain(
                sheet
                    .nodes
                    .iter()
                    .filter(|n| n.kind != "step")
                    .map(|n| &n.id),
            ) {
                if !scope.collapsed.contains_key(id.as_str()) {
                    entity(id, "entity");
                }
            }
        }
        scope
    }

    fn inside(&self, id: &str) -> bool {
        self.boundary.is_none() || self.direct.contains(id) || self.collapsed.contains_key(id)
    }

    fn endpoint(
        &self,
        id: &str,
        from: bool,
        edge: &str,
        ports: &mut BTreeMap<String, BoundaryPort>,
    ) -> HierarchyEndpoint {
        let (kind, owner, direction) = if !self.inside(id) {
            let (kind, owner) = self.boundary.expect("outside endpoint has a boundary");
            (kind, owner, if from { "in" } else { "out" })
        } else if let Some(&owner) = self.collapsed.get(id) {
            ("container", owner, if from { "out" } else { "in" })
        } else {
            return HierarchyEndpoint::Entity {
                entity_id: id.into(),
            };
        };
        let port_id = format!(
            "hport:{}",
            serde_json::json!([kind, owner, direction, edge])
        );
        ports.insert(
            port_id.clone(),
            BoundaryPort {
                id: port_id.clone(),
                owner_kind: kind.into(),
                owner_id: owner.into(),
                direction: direction.into(),
                edge_id: edge.into(),
            },
        );
        HierarchyEndpoint::Port { port_id }
    }
}

fn project(
    sheet: &ProcessSheet,
    requested: Option<HierarchyFocus>,
    validation: HierarchyValidationResult,
    raw: Option<&Value>,
) -> HierarchyProjection {
    let mut diagnostics = validation.diagnostics;
    let containers = sheet
        .hierarchy
        .as_ref()
        .filter(|_| validation.is_valid)
        .map_or(&[][..], |h| h.containers.as_slice());
    let focus = if validation.is_valid {
        resolve_focus(sheet, containers, requested, &mut diagnostics)
    } else {
        HierarchyFocus::Sheet
    };
    let mut entities = vec![];
    let scope = Scope::new(sheet, containers, &focus, &mut entities);
    entities.sort_by(|a, b| compare_ids(&a.id, &b.id));
    let mut projection = HierarchyProjection {
        is_valid: false,
        focus: focus.clone(),
        entities,
        ports: vec![],
        material_links: vec![],
        step_dependencies: vec![],
        edge_coverage: vec![],
        diagnostics,
    };
    project_edges(sheet, &scope, &mut projection);
    if let HierarchyFocus::Group { group_id } = &focus {
        project_steps(sheet, group_id, raw, &mut projection);
    }
    projection.is_valid = projection.diagnostics.is_empty();
    projection
}

fn project_edges(sheet: &ProcessSheet, scope: &Scope<'_>, projection: &mut HierarchyProjection) {
    let kinds: BTreeMap<_, _> = sheet
        .groups
        .iter()
        .map(|g| (&g.id, "group"))
        .chain(sheet.nodes.iter().map(|n| (&n.id, n.kind.as_str())))
        .collect();
    let mut ports = BTreeMap::new();
    let mut edges: Vec<_> = sheet.edges.iter().enumerate().collect();
    edges.sort_by(|a, b| compare_ids(&a.1.id, &b.1.id));
    let group = matches!(projection.focus, HierarchyFocus::Group { .. });
    for (index, edge) in edges {
        let mut invalid = false;
        for (role, id) in [("from", &edge.from), ("to", &edge.to)] {
            let (code, message) = match kinds.get(id).copied() {
                None => (
                    "HIERARCHY_DANGLING_REFERENCE",
                    "Конец связи не найден на листе.",
                ),
                Some("step") => (
                    "HIERARCHY_INVALID_STRUCTURE",
                    "Материальная связь не может указывать на вложенное действие.",
                ),
                _ => continue,
            };
            invalid = true;
            add(
                &mut projection.diagnostics,
                code,
                format!("edges[{index}].{role}"),
                message,
                vec![edge.id.clone(), id.clone()],
            );
        }
        let from_inside = scope.inside(&edge.from);
        let to_inside = scope.inside(&edge.to);
        let same_block = scope
            .collapsed
            .get(edge.from.as_str())
            .is_some_and(|id| Some(id) == scope.collapsed.get(edge.to.as_str()));
        let visibility = if invalid {
            "invalid"
        } else if kinds[&edge.from] == "ref" || kinds[&edge.to] == "ref" {
            "navigation"
        } else if !from_inside && !to_inside {
            "outside"
        } else if from_inside && to_inside && (group || same_block) {
            "internal"
        } else {
            if group {
                // Only the outside endpoint yields a port. No action binding is known.
                scope.endpoint(
                    if from_inside { &edge.to } else { &edge.from },
                    !from_inside,
                    &edge.id,
                    &mut ports,
                );
            } else {
                projection.material_links.push(HierarchyMaterialLink {
                    edge_id: edge.id.clone(),
                    from: scope.endpoint(&edge.from, true, &edge.id, &mut ports),
                    to: scope.endpoint(&edge.to, false, &edge.id, &mut ports),
                });
            }
            "visible"
        };
        projection.edge_coverage.push(HierarchyEdgeCoverage {
            edge_id: edge.id.clone(),
            visibility: visibility.into(),
        });
    }
    projection.ports = ports.into_values().collect();
    projection.ports.sort_by(|a, b| compare_ids(&a.id, &b.id));
}

fn is_local_step(node: &ProcessNode, group: &str) -> bool {
    node.kind == "step" && node.station_group_id.as_deref() == Some(group)
}

fn project_steps(
    sheet: &ProcessSheet,
    group: &str,
    raw: Option<&Value>,
    p: &mut HierarchyProjection,
) {
    let mut steps: Vec<_> = sheet
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| is_local_step(n, group))
        .collect();
    steps.sort_by(|(_, a), (_, b)| {
        a.step_no
            .unwrap_or(f64::INFINITY)
            .partial_cmp(&b.step_no.unwrap_or(f64::INFINITY))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| compare_ids(&a.id, &b.id))
    });
    let local: BTreeSet<_> = steps.iter().map(|(_, n)| n.id.as_str()).collect();
    let mut links = BTreeMap::new();
    for (pos, &(index, node)) in steps.iter().enumerate() {
        let path = format!("nodes[{index}].dependsOnStepIds");
        let typed;
        let declared = if let Some(raw) = raw {
            &raw["nodes"][index]["dependsOnStepIds"]
        } else {
            typed = serde_json::json!(node.depends_on_step_ids);
            &typed
        };
        let implicit;
        let (source, deps) = if declared.is_null() {
            implicit = pos
                .checked_sub(1)
                .map(|i| Value::String(steps[i].1.id.clone()));
            ("implicit", implicit.as_slice())
        } else if let Some(items) = declared.as_array() {
            ("explicit", items.as_slice())
        } else {
            add(
                &mut p.diagnostics,
                "HIERARCHY_INVALID_STRUCTURE",
                path,
                "Зависимости действия должны быть массивом идентификаторов.",
                vec![node.id.clone(), group.into()],
            );
            continue;
        };
        for (i, dep) in deps.iter().enumerate() {
            let Some(from) = dep.as_str() else {
                add(
                    &mut p.diagnostics,
                    "HIERARCHY_INVALID_STRUCTURE",
                    format!("{path}[{i}]"),
                    "Идентификатор зависимости действия должен быть строкой.",
                    vec![node.id.clone(), group.into()],
                );
                continue;
            };
            if !local.contains(from) {
                add(
                    &mut p.diagnostics,
                    "HIERARCHY_DANGLING_REFERENCE",
                    format!("{path}[{i}]"),
                    "Зависимость должна ссылаться на действие внутри того же рабочего места.",
                    vec![node.id.clone(), from.into(), group.into()],
                );
                continue;
            }
            let id = format!("hdep:{}", serde_json::json!([group, from, node.id]));
            links.insert(
                id.clone(),
                HierarchyStepDependency {
                    id,
                    from_step_id: from.into(),
                    to_step_id: node.id.clone(),
                    source: source.into(),
                },
            );
        }
    }
    p.step_dependencies = links.into_values().collect();
    p.step_dependencies
        .sort_by(|a, b| compare_ids(&a.id, &b.id));
}
