use super::*;
use serde_json::json;

const INVALID: &str = "HIERARCHY_INVALID_STRUCTURE";
const LIMIT: &str = "HIERARCHY_LIMIT_EXCEEDED";
const MISSING: &str = "HIERARCHY_DANGLING_REFERENCE";
const CYCLE: &str = "HIERARCHY_PARENT_CYCLE";

fn check_members(raw: &Value, d: &mut Vec<HierarchyDiagnostic>) {
    let path = "intent.memberEntityIds";
    let Some(members) = raw.as_array() else {
        add(
            d,
            INVALID,
            path,
            "Состав контейнера должен быть массивом идентификаторов.",
            vec![],
        );
        return;
    };
    if members.len() > 6000 {
        add(
            d,
            LIMIT,
            path,
            "Число непосредственных участников не должно превышать 6000.",
            vec![],
        );
        return;
    }
    let mut seen = BTreeSet::new();
    for (index, item) in members.iter().enumerate() {
        let Some(id) = item.as_str().filter(|id| within(id, 64)) else {
            add(
                d,
                INVALID,
                format!("{path}[{index}]"),
                "Идентификатор участника должен содержать от 1 до 64 значимых символов.",
                vec![],
            );
            continue;
        };
        if !seen.insert(id) {
            add(
                d,
                "HIERARCHY_DUPLICATE_MEMBERSHIP",
                format!("{path}[{index}]"),
                "Участник повторяется в составе контейнера.",
                vec![id.into()],
            );
        }
    }
}

fn check_intent(raw: &Value, d: &mut Vec<HierarchyDiagnostic>) {
    let Some(obj) = raw.as_object() else {
        add(
            d,
            INVALID,
            "intent",
            "Команда иерархии должна быть объектом.",
            vec![],
        );
        return;
    };
    let fields: &[&str] = match raw["kind"].as_str() {
        Some("create") => &["id", "title", "parentContainerId", "memberEntityIds"],
        Some("rename") => &["containerId", "title"],
        Some("replace_membership") => &["containerId", "memberEntityIds"],
        Some("reparent") => &["containerId", "parentContainerId"],
        Some("dissolve") => &["containerId"],
        _ => {
            add(
                d,
                INVALID,
                "intent.kind",
                "Неизвестный вид команды иерархии.",
                vec![],
            );
            return;
        }
    };
    let mut extra: Vec<_> = obj
        .keys()
        .filter(|key| *key != "kind" && !fields.contains(&key.as_str()))
        .collect();
    extra.sort_by(|a, b| compare_ids(a, b));
    for key in extra {
        add(
            d,
            INVALID,
            format!("intent.{key}"),
            "Поле не входит в формат этой команды.",
            vec![],
        );
    }
    for &key in fields {
        if key == "memberEntityIds" {
            check_members(&raw[key], d);
            continue;
        }
        if key == "parentContainerId" && obj.get(key) == Some(&Value::Null) {
            continue;
        }
        let max = if key == "title" { 200 } else { 64 };
        if !raw[key].as_str().is_some_and(|s| within(s, max)) {
            add(
                d,
                INVALID,
                format!("intent.{key}"),
                &format!("Поле должно содержать от 1 до {max} значимых символов."),
                vec![],
            );
        }
    }
}

fn check_references(
    sheet: &ProcessSheet,
    original: &[ProcessContainer],
    intent: &HierarchyIntent,
    d: &mut Vec<HierarchyDiagnostic>,
) {
    let by_id: BTreeMap<_, _> = original.iter().map(|c| (&c.id, c)).collect();
    let target = match intent {
        HierarchyIntent::Create {
            id,
            member_entity_ids,
            ..
        } => {
            if by_id.contains_key(id)
                || sheet.groups.iter().any(|g| g.id == *id)
                || sheet.nodes.iter().any(|n| n.id == *id)
                || sheet.edges.iter().any(|e| e.id == *id)
                || sheet.stickies.iter().any(|s| s.id == *id)
            {
                add(
                    d,
                    "HIERARCHY_DUPLICATE_ID",
                    "intent.id",
                    "Идентификатор уже используется на листе.",
                    vec![id.clone()],
                );
            }
            if member_entity_ids.is_empty() {
                add(
                    d,
                    "HIERARCHY_EMPTY_CONTAINER",
                    "intent.memberEntityIds",
                    "Новый контейнер должен быть непустым до каскадного расформирования.",
                    vec![id.clone()],
                );
            }
            id
        }
        HierarchyIntent::Reparent { container_id, .. }
        | HierarchyIntent::Rename { container_id, .. }
        | HierarchyIntent::Dissolve { container_id }
        | HierarchyIntent::ReplaceMembership { container_id, .. } => {
            if !by_id.contains_key(container_id) {
                add(
                    d,
                    MISSING,
                    "intent.containerId",
                    "Выбранный контейнер не найден.",
                    vec![container_id.clone()],
                );
            }
            container_id
        }
    };
    let parent = match intent {
        HierarchyIntent::Create {
            parent_container_id: Some(id),
            ..
        }
        | HierarchyIntent::Reparent {
            parent_container_id: Some(id),
            ..
        } => id,
        _ => return,
    };
    let path = "intent.parentContainerId";
    if parent == target {
        add(
            d,
            CYCLE,
            path,
            "Контейнер не может быть собственным родителем.",
            vec![target.clone()],
        );
    } else if !by_id.contains_key(parent) {
        add(
            d,
            MISSING,
            path,
            "Родительский контейнер не найден.",
            vec![parent.clone()],
        );
    } else if matches!(intent, HierarchyIntent::Reparent { .. }) {
        let mut ancestor = Some(parent);
        while let Some(id) = ancestor {
            if id == target {
                add(
                    d,
                    CYCLE,
                    path,
                    "Перемещение создаёт цикл родительских связей.",
                    vec![target.clone(), parent.clone()],
                );
                break;
            }
            ancestor = by_id[id].parent_container_id.as_ref();
        }
    }
}

fn check_confirmation(raw: Option<&Value>, required: &[String]) -> Vec<HierarchyDiagnostic> {
    let mut d = vec![];
    let Some(raw) = raw else {
        return d;
    };
    let path = "confirmedDissolveIds";
    let Some(items) = raw.as_array() else {
        add(
            &mut d,
            INVALID,
            path,
            "Подтверждение расформирования должно быть массивом идентификаторов.",
            vec![],
        );
        return d;
    };
    if items.len() > 1000 {
        add(
            &mut d,
            LIMIT,
            path,
            "Число подтверждаемых контейнеров не должно превышать 1000.",
            vec![],
        );
        return d;
    }
    let mut seen = BTreeSet::new();
    for (i, item) in items.iter().enumerate() {
        match item.as_str() {
            None => add(
                &mut d,
                INVALID,
                format!("{path}[{i}]"),
                "Идентификатор подтверждаемого контейнера должен быть строкой.",
                vec![],
            ),
            Some(id) if !seen.insert(id) => add(
                &mut d,
                INVALID,
                format!("{path}[{i}]"),
                "Идентификатор подтверждения повторяется.",
                vec![id.into()],
            ),
            _ => {}
        }
    }
    if d.is_empty()
        && (seen.len() != required.len() || required.iter().any(|id| !seen.contains(id.as_str())))
    {
        add(
            &mut d,
            INVALID,
            path,
            "Подтвердите точный полный набор расформировываемых контейнеров.",
            required.to_vec(),
        );
    }
    d
}
fn replace_members(containers: &mut [ProcessContainer], target: &str, members: &[String]) {
    let mut selected: BTreeSet<_> = members.iter().collect();
    for c in containers.iter_mut().filter(|c| c.id != target) {
        c.member_entity_ids.retain(|id| !selected.contains(id));
    }
    let c = containers
        .iter_mut()
        .find(|c| c.id == target)
        .expect("validated target");
    c.member_entity_ids.retain(|id| selected.remove(id));
    let mut additions: Vec<_> = selected.into_iter().cloned().collect();
    additions.sort_by(|a, b| compare_ids(a, b));
    c.member_entity_ids.extend(additions);
}

fn apply(containers: &mut Vec<ProcessContainer>, intent: HierarchyIntent) -> Option<String> {
    match intent {
        HierarchyIntent::Create {
            id,
            title,
            parent_container_id,
            member_entity_ids,
        } => {
            containers.push(ProcessContainer {
                id: id.clone(),
                title,
                parent_container_id,
                ..Default::default()
            });
            replace_members(containers, &id, &member_entity_ids);
        }
        HierarchyIntent::ReplaceMembership {
            container_id,
            member_entity_ids,
        } => replace_members(containers, &container_id, &member_entity_ids),
        HierarchyIntent::Rename {
            container_id,
            title,
        } => {
            containers
                .iter_mut()
                .find(|c| c.id == container_id)
                .expect("validated target")
                .title = title
        }
        HierarchyIntent::Reparent {
            container_id,
            parent_container_id,
        } => {
            containers
                .iter_mut()
                .find(|c| c.id == container_id)
                .expect("validated target")
                .parent_container_id = parent_container_id
        }
        HierarchyIntent::Dissolve { container_id } => {
            let index = containers
                .iter()
                .position(|c| c.id == container_id)
                .expect("validated target");
            let mut removed = containers.remove(index);
            if let Some(parent) = &removed.parent_container_id {
                removed.member_entity_ids.sort_by(|a, b| compare_ids(a, b));
                containers
                    .iter_mut()
                    .find(|c| c.id == *parent)
                    .expect("validated parent")
                    .member_entity_ids
                    .extend(removed.member_entity_ids);
            }
            for c in containers
                .iter_mut()
                .filter(|c| c.parent_container_id.as_ref() == Some(&container_id))
            {
                c.parent_container_id
                    .clone_from(&removed.parent_container_id);
            }
            return Some(container_id);
        }
    }
    None
}

// A validated tree plus a single cycle-checked change has bounded parent paths.
// Mark each populated path once, then drop entire empty subtrees together.
fn remove_empty(containers: &mut Vec<ProcessContainer>) -> Vec<String> {
    let by_id: BTreeMap<_, _> = containers.iter().map(|c| (&c.id, c)).collect();
    let mut populated = BTreeSet::new();
    for c in containers
        .iter()
        .filter(|c| !c.member_entity_ids.is_empty())
    {
        let mut current = Some(&c.id);
        while let Some(id) = current {
            if !populated.insert(id) {
                break;
            }
            current = by_id[id].parent_container_id.as_ref();
        }
    }
    let mut empty: Vec<_> = containers
        .iter()
        .filter(|c| !populated.contains(&c.id))
        .map(|c| {
            let depth =
                std::iter::successors(Some(&c.id), |id| by_id[*id].parent_container_id.as_ref())
                    .count();
            (depth, c.id.clone())
        })
        .collect();
    empty.sort_by(|(da, a), (db, b)| db.cmp(da).then_with(|| compare_ids(a, b)));
    let ids: BTreeSet<_> = empty.iter().map(|(_, id)| id).collect();
    containers.retain(|c| !ids.contains(&c.id));
    empty.into_iter().map(|(_, id)| id).collect()
}

fn owners(containers: &[ProcessContainer]) -> BTreeMap<&String, &String> {
    containers
        .iter()
        .flat_map(|c| c.member_entity_ids.iter().map(|id| (id, &c.id)))
        .collect()
}
fn delta(before: &[ProcessContainer], after: &[ProcessContainer]) -> Vec<HierarchyMembershipDelta> {
    let (before, after) = (owners(before), owners(after));
    let ids: BTreeSet<_> = before.keys().chain(after.keys()).copied().collect();
    let mut changes: Vec<_> = ids
        .into_iter()
        .filter_map(|id| {
            let from = before.get(id).copied();
            let to = after.get(id).copied();
            (from != to).then(|| HierarchyMembershipDelta {
                entity_id: id.clone(),
                from_container_id: from.cloned(),
                to_container_id: to.cloned(),
            })
        })
        .collect();
    changes.sort_by(|a, b| compare_ids(&a.entity_id, &b.entity_id));
    changes
}

fn rejected(reason: &str, diagnostics: Vec<HierarchyDiagnostic>) -> HierarchyCommandResult {
    HierarchyCommandResult::Rejected {
        reason: reason.into(),
        diagnostics,
    }
}

fn prepare(sheet: &ProcessSheet, raw: &Value, confirmed: Option<&Value>) -> HierarchyCommandResult {
    let mut diagnostics = vec![];
    check_intent(raw, &mut diagnostics);
    if !diagnostics.is_empty() {
        return rejected("intent", diagnostics);
    }
    let intent = HierarchyIntent::deserialize(raw).expect("validated intent");
    let original = sheet
        .hierarchy
        .as_ref()
        .map_or(&[][..], |h| h.containers.as_slice());
    check_references(sheet, original, &intent, &mut diagnostics);
    if !diagnostics.is_empty() {
        return rejected("intent", diagnostics);
    }
    let mut candidate = original.to_vec();
    let explicit = apply(&mut candidate, intent);
    if candidate == original {
        let errors = check_confirmation(confirmed, &[]);
        return if errors.is_empty() {
            HierarchyCommandResult::Noop
        } else {
            rejected("confirmation", errors)
        };
    }
    // Explicit dissolution lifts all descendants, so it cannot empty an ancestor.
    let dissolve_ids = explicit.map_or_else(|| remove_empty(&mut candidate), |id| vec![id]);
    let hierarchy = (!candidate.is_empty()).then_some(ProcessHierarchy {
        containers: candidate,
        ..Default::default()
    });
    let validation = validate_candidate(sheet, hierarchy.as_ref());
    if !validation.is_valid {
        return rejected("intent", validation.diagnostics);
    }
    let errors = check_confirmation(confirmed, &dissolve_ids);
    if !errors.is_empty() {
        return rejected("confirmation", errors);
    }
    let membership_delta = delta(
        original,
        hierarchy
            .as_ref()
            .map_or(&[][..], |h| h.containers.as_slice()),
    );
    let patch = hierarchy.map_or(HierarchyPatch::Remove, |hierarchy| HierarchyPatch::Set {
        hierarchy,
    });
    let preview = confirmed.is_none() && !dissolve_ids.is_empty();
    let plan = HierarchyPlan {
        patch,
        dissolve_ids,
        membership_delta,
    };
    if preview {
        HierarchyCommandResult::ConfirmationRequired { plan }
    } else {
        HierarchyCommandResult::Ready { plan }
    }
}

/// Produce a hierarchy-only patch without changing the input or authorizing a write.
pub fn prepare_hierarchy_command(
    sheet: &ProcessSheet,
    intent: &HierarchyIntent,
    confirmed: Option<&[String]>,
) -> HierarchyCommandResult {
    let validation = validate_hierarchy(sheet);
    if !validation.is_valid {
        return rejected("input", validation.diagnostics);
    }
    prepare(
        sheet,
        &json!(intent),
        confirmed.map(|ids| json!(ids)).as_ref(),
    )
}

pub fn prepare_hierarchy_command_value(
    raw: &Value,
    intent: &Value,
    confirmed: Option<&Value>,
) -> HierarchyCommandResult {
    let (sheet, validation) = checked_draft(raw);
    if !validation.is_valid {
        return rejected("input", validation.diagnostics);
    }
    prepare(&sheet, intent, confirmed)
}
