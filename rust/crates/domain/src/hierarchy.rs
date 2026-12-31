mod commands;
mod projection;
pub use commands::*;
pub use projection::*;

use crate::ProcessSheet;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn compare_ids(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessContainer {
    pub id: String,
    pub title: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub parent_container_id: Option<String>,
    pub member_entity_ids: Vec<String>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ProcessHierarchy {
    pub containers: Vec<ProcessContainer>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchySheetInput {
    pub groups: Vec<crate::WorkstationGroup>,
    pub nodes: Vec<crate::ProcessNode>,
    pub edges: Vec<crate::ProcessEdge>,
    pub stickies: Vec<crate::StickyNote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "crate::types::present")]
    pub hierarchy: Option<ProcessHierarchy>,
}

/// Validate the detached input shape shared with hierarchy projection/commands.
pub fn validate_hierarchy_input(input: &HierarchySheetInput) -> HierarchyValidationResult {
    validate_hierarchy(&ProcessSheet {
        groups: input.groups.clone(),
        nodes: input.nodes.clone(),
        edges: input.edges.clone(),
        stickies: input.stickies.clone(),
        hierarchy: input.hierarchy.clone(),
        ..Default::default()
    })
}
pub type HierarchyDiagnosticCode = String;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyDiagnostic {
    pub code: HierarchyDiagnosticCode,
    pub message_ru: String,
    pub field_path: String,
    pub entity_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyValidationResult {
    pub is_valid: bool,
    pub diagnostics: Vec<HierarchyDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum HierarchyFocus {
    Sheet,
    Container { container_id: String },
    Group { group_id: String },
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoundaryPort {
    pub id: String,
    pub owner_kind: String,
    pub owner_id: String,
    pub direction: String,
    pub edge_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum HierarchyEndpoint {
    Entity { entity_id: String },
    Port { port_id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyMaterialLink {
    pub edge_id: String,
    pub from: HierarchyEndpoint,
    pub to: HierarchyEndpoint,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HierarchyEntity {
    pub id: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyStepDependency {
    pub id: String,
    pub from_step_id: String,
    pub to_step_id: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyEdgeCoverage {
    pub edge_id: String,
    pub visibility: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyProjection {
    pub is_valid: bool,
    pub focus: HierarchyFocus,
    pub entities: Vec<HierarchyEntity>,
    pub ports: Vec<BoundaryPort>,
    pub material_links: Vec<HierarchyMaterialLink>,
    pub step_dependencies: Vec<HierarchyStepDependency>,
    pub edge_coverage: Vec<HierarchyEdgeCoverage>,
    pub diagnostics: Vec<HierarchyDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[serde(deny_unknown_fields)]
pub enum HierarchyIntent {
    Create {
        id: String,
        title: String,
        #[serde(deserialize_with = "Option::deserialize")]
        parent_container_id: Option<String>,
        member_entity_ids: Vec<String>,
    },
    Rename {
        container_id: String,
        title: String,
    },
    ReplaceMembership {
        container_id: String,
        member_entity_ids: Vec<String>,
    },
    Reparent {
        container_id: String,
        #[serde(deserialize_with = "Option::deserialize")]
        parent_container_id: Option<String>,
    },
    Dissolve {
        container_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HierarchyPatch {
    Set { hierarchy: ProcessHierarchy },
    Remove,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyMembershipDelta {
    pub entity_id: String,
    pub from_container_id: Option<String>,
    pub to_container_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyPlan {
    pub patch: HierarchyPatch,
    pub dissolve_ids: Vec<String>,
    pub membership_delta: Vec<HierarchyMembershipDelta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HierarchyCommandResult {
    Rejected {
        reason: String,
        diagnostics: Vec<HierarchyDiagnostic>,
    },
    Noop,
    ConfirmationRequired {
        plan: HierarchyPlan,
    },
    Ready {
        plan: HierarchyPlan,
    },
}

fn add(
    diagnostics: &mut Vec<HierarchyDiagnostic>,
    code: &str,
    path: impl Into<String>,
    message: &str,
    ids: Vec<String>,
) {
    diagnostics.push(HierarchyDiagnostic {
        code: code.into(),
        message_ru: message.into(),
        field_path: path.into(),
        entity_ids: ids,
    });
}

fn result(diagnostics: Vec<HierarchyDiagnostic>) -> HierarchyValidationResult {
    HierarchyValidationResult {
        is_valid: diagnostics.is_empty(),
        diagnostics,
    }
}

fn sorted_keys(extra: &BTreeMap<String, Value>) -> Vec<&String> {
    let mut keys: Vec<_> = extra.keys().collect();
    keys.sort_by(|a, b| compare_ids(a, b));
    keys
}

fn within(value: &str, max: usize) -> bool {
    crate::has_text(value) && value.chars().nth(max).is_none()
}

/// Validates a detached hierarchy without mutating production data or graph topology.
pub fn validate_hierarchy(sheet: &ProcessSheet) -> HierarchyValidationResult {
    validate_candidate(sheet, sheet.hierarchy.as_ref())
}

fn validate_candidate(
    sheet: &ProcessSheet,
    hierarchy: Option<&ProcessHierarchy>,
) -> HierarchyValidationResult {
    let Some(hierarchy) = hierarchy else {
        return result(vec![]);
    };
    let mut diagnostics = Vec::new();
    for key in sorted_keys(&hierarchy.extra) {
        add(
            &mut diagnostics,
            "HIERARCHY_INVALID_STRUCTURE",
            format!("hierarchy.{key}"),
            "Поле не входит в формат иерархии.",
            vec![],
        );
    }
    let containers = &hierarchy.containers;
    if containers.is_empty() {
        add(
            &mut diagnostics,
            "HIERARCHY_EMPTY_CONTAINER",
            "hierarchy.containers",
            "Явная иерархия должна содержать хотя бы один контейнер.",
            vec![],
        );
        return result(diagnostics);
    }
    if containers.len() > 1000 {
        add(
            &mut diagnostics,
            "HIERARCHY_LIMIT_EXCEEDED",
            "hierarchy.containers",
            "Число контейнеров не должно превышать 1000.",
            vec![],
        );
        return result(diagnostics);
    }
    let mut members = 0;
    for (index, container) in containers.iter().enumerate() {
        let path = format!("hierarchy.containers[{index}]");
        for key in sorted_keys(&container.extra) {
            add(
                &mut diagnostics,
                "HIERARCHY_INVALID_STRUCTURE",
                format!("{path}.{key}"),
                "Поле не входит в формат иерархии.",
                vec![],
            );
        }
        for (key, valid, message) in [
            (
                "id",
                within(&container.id, 64),
                "Идентификатор контейнера должен содержать от 1 до 64 символов.",
            ),
            (
                "title",
                within(&container.title, 200),
                "Название контейнера должно содержать от 1 до 200 символов.",
            ),
            (
                "parentContainerId",
                container
                    .parent_container_id
                    .as_deref()
                    .is_none_or(|id| within(id, 64)),
                "Родитель должен быть идентификатором контейнера или null.",
            ),
        ] {
            if !valid {
                add(
                    &mut diagnostics,
                    "HIERARCHY_INVALID_STRUCTURE",
                    format!("{path}.{key}"),
                    message,
                    vec![],
                );
            }
        }
        members += container.member_entity_ids.len();
        if members > 6000 {
            add(
                &mut diagnostics,
                "HIERARCHY_LIMIT_EXCEEDED",
                "hierarchy.containers",
                "Суммарное число непосредственных участников не должно превышать 6000.",
                vec![],
            );
            return result(diagnostics);
        }
        for (member_index, id) in container.member_entity_ids.iter().enumerate() {
            if !within(id, 64) {
                add(
                    &mut diagnostics,
                    "HIERARCHY_INVALID_STRUCTURE",
                    format!("{path}.memberEntityIds[{member_index}]"),
                    "Идентификатор участника должен содержать от 1 до 64 символов.",
                    vec![],
                );
            }
        }
    }
    if !diagnostics.is_empty() {
        return result(diagnostics);
    }
    validate_contents(sheet, hierarchy)
}

fn validate_contents(
    sheet: &ProcessSheet,
    hierarchy: &ProcessHierarchy,
) -> HierarchyValidationResult {
    let mut diagnostics = vec![];
    let containers = &hierarchy.containers;
    if serde_json::to_vec(hierarchy).map_or(true, |json| json.len() > 2_000_000) {
        add(
            &mut diagnostics,
            "HIERARCHY_LIMIT_EXCEEDED",
            "hierarchy",
            "Размер секции иерархии превышает допустимый размер документа 2 МБ.",
            vec![],
        );
        return result(diagnostics);
    }
    validate_references(sheet, containers, &mut diagnostics);
    if diagnostics.is_empty() {
        validate_tree(containers, &mut diagnostics);
    }
    result(diagnostics)
}

fn validate_references(
    sheet: &ProcessSheet,
    containers: &[ProcessContainer],
    diagnostics: &mut Vec<HierarchyDiagnostic>,
) {
    let source_ids: BTreeSet<&str> = sheet
        .groups
        .iter()
        .map(|item| item.id.as_str())
        .chain(sheet.nodes.iter().map(|item| item.id.as_str()))
        .chain(sheet.edges.iter().map(|item| item.id.as_str()))
        .chain(sheet.stickies.iter().map(|item| item.id.as_str()))
        .collect();
    let eligible_ids: BTreeSet<&str> = sheet
        .groups
        .iter()
        .map(|item| item.id.as_str())
        .chain(
            sheet
                .nodes
                .iter()
                .filter(|node| {
                    matches!(
                        node.kind.as_str(),
                        "workstation" | "machine" | "assembly" | "otk" | "operation"
                    )
                })
                .map(|node| node.id.as_str()),
        )
        .collect();
    let mut container_ids = BTreeSet::new();
    for (index, container) in containers.iter().enumerate() {
        if source_ids.contains(container.id.as_str())
            || !container_ids.insert(container.id.as_str())
        {
            add(
                diagnostics,
                "HIERARCHY_DUPLICATE_ID",
                format!("hierarchy.containers[{index}].id"),
                "Идентификатор контейнера уже используется на листе.",
                vec![container.id.clone()],
            );
        }
    }
    if !diagnostics.is_empty() {
        return;
    }
    let mut assigned = BTreeSet::new();
    for (index, container) in containers.iter().enumerate() {
        let path = format!("hierarchy.containers[{index}]");
        if let Some(parent) = &container.parent_container_id
            && !container_ids.contains(parent.as_str())
        {
            add(
                diagnostics,
                "HIERARCHY_DANGLING_REFERENCE",
                format!("{path}.parentContainerId"),
                "Родительский контейнер не найден.",
                vec![container.id.clone(), parent.clone()],
            );
        }
        for (member_index, id) in container.member_entity_ids.iter().enumerate() {
            let member_path = format!("{path}.memberEntityIds[{member_index}]");
            if !eligible_ids.contains(id.as_str()) {
                let known = source_ids.contains(id.as_str()) || container_ids.contains(id.as_str());
                let (code, message) = if known {
                    (
                        "HIERARCHY_INVALID_STRUCTURE",
                        "Этот вид сущности не может входить в состав контейнера.",
                    )
                } else {
                    (
                        "HIERARCHY_DANGLING_REFERENCE",
                        "Участник контейнера не найден.",
                    )
                };
                add(
                    diagnostics,
                    code,
                    member_path,
                    message,
                    vec![container.id.clone(), id.clone()],
                );
            } else if assigned.contains(id.as_str()) {
                add(
                    diagnostics,
                    "HIERARCHY_DUPLICATE_MEMBERSHIP",
                    member_path,
                    "Сущность может входить непосредственно только в один контейнер.",
                    vec![container.id.clone(), id.clone()],
                );
            }
            assigned.insert(id.as_str());
        }
    }
}

fn validate_tree(containers: &[ProcessContainer], diagnostics: &mut Vec<HierarchyDiagnostic>) {
    let by_id: BTreeMap<&str, usize> = containers
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.as_str(), i))
        .collect();
    let mut completed = BTreeSet::new();
    let mut parent_first = Vec::new();
    for (start, _) in containers.iter().enumerate() {
        let mut path = Vec::new();
        let mut positions = BTreeMap::new();
        let mut current = Some(start);
        while let Some(index) = current {
            if completed.contains(&index) {
                break;
            }
            if let Some(&cycle_start) = positions.get(&index) {
                let mut cycle: Vec<usize> = path[cycle_start..].to_vec();
                cycle.sort_unstable();
                add(
                    diagnostics,
                    "HIERARCHY_PARENT_CYCLE",
                    format!("hierarchy.containers[{}].parentContainerId", cycle[0]),
                    "Родительские связи контейнеров образуют цикл.",
                    cycle.iter().map(|i| containers[*i].id.clone()).collect(),
                );
                break;
            }
            positions.insert(index, path.len());
            path.push(index);
            current = containers[index]
                .parent_container_id
                .as_deref()
                .and_then(|id| by_id.get(id).copied());
        }
        for index in path.into_iter().rev() {
            completed.insert(index);
            parent_first.push(index);
        }
    }
    if !diagnostics.is_empty() {
        return;
    }
    let mut depths = vec![0; containers.len()];
    let mut descendants: Vec<usize> = containers
        .iter()
        .map(|c| c.member_entity_ids.len())
        .collect();
    for &index in &parent_first {
        let parent = containers[index]
            .parent_container_id
            .as_deref()
            .and_then(|id| by_id.get(id).copied());
        depths[index] = parent.map_or(1, |p| depths[p] + 1);
        if depths[index] > 32 {
            add(
                diagnostics,
                "HIERARCHY_LIMIT_EXCEEDED",
                format!("hierarchy.containers[{index}].parentContainerId"),
                "Глубина иерархии не должна превышать 32 контейнера.",
                vec![containers[index].id.clone()],
            );
        }
    }
    for &index in parent_first.iter().rev() {
        if let Some(parent) = containers[index]
            .parent_container_id
            .as_deref()
            .and_then(|id| by_id.get(id).copied())
        {
            descendants[parent] += descendants[index];
        }
    }
    for (index, &count) in descendants.iter().enumerate() {
        if count == 0 {
            add(
                diagnostics,
                "HIERARCHY_EMPTY_CONTAINER",
                format!("hierarchy.containers[{index}]"),
                "Контейнер должен содержать производственную сущность непосредственно или через потомков.",
                vec![containers[index].id.clone()],
            );
        }
    }
}

/// Validate hierarchy on an editable JSON sheet, even when production inputs are incomplete.
pub fn validate_hierarchy_value(sheet: &Value) -> HierarchyValidationResult {
    if sheet.get("hierarchy").is_none() {
        return result(vec![]);
    }
    checked_draft(sheet).1
}

fn parse_hierarchy(raw: &Value) -> Result<ProcessHierarchy, HierarchyValidationResult> {
    let mut diagnostics = Vec::new();
    let Some(hierarchy) = raw.as_object() else {
        add(
            &mut diagnostics,
            "HIERARCHY_INVALID_STRUCTURE",
            "hierarchy",
            "Иерархия должна быть объектом.",
            vec![],
        );
        return Err(result(diagnostics));
    };
    let mut extra_keys: Vec<_> = hierarchy
        .keys()
        .filter(|key| key.as_str() != "containers")
        .collect();
    extra_keys.sort_by(|a, b| compare_ids(a, b));
    for key in extra_keys {
        add(
            &mut diagnostics,
            "HIERARCHY_INVALID_STRUCTURE",
            format!("hierarchy.{key}"),
            "Поле не входит в формат иерархии.",
            vec![],
        );
    }
    let Some(raw_containers) = hierarchy.get("containers").and_then(Value::as_array) else {
        add(
            &mut diagnostics,
            "HIERARCHY_INVALID_STRUCTURE",
            "hierarchy.containers",
            "Иерархия должна содержать массив контейнеров.",
            vec![],
        );
        return Err(result(diagnostics));
    };
    if raw_containers.is_empty() || raw_containers.len() > 1000 {
        let (code, message) = if raw_containers.is_empty() {
            (
                "HIERARCHY_EMPTY_CONTAINER",
                "Явная иерархия должна содержать хотя бы один контейнер.",
            )
        } else {
            (
                "HIERARCHY_LIMIT_EXCEEDED",
                "Число контейнеров не должно превышать 1000.",
            )
        };
        add(
            &mut diagnostics,
            code,
            "hierarchy.containers",
            message,
            vec![],
        );
        return Err(result(diagnostics));
    }
    let mut containers = Vec::new();
    let mut members = 0;
    for (index, raw_container) in raw_containers.iter().enumerate() {
        let path = format!("hierarchy.containers[{index}]");
        let Some(container) = raw_container.as_object() else {
            add(
                &mut diagnostics,
                "HIERARCHY_INVALID_STRUCTURE",
                path,
                "Контейнер должен быть объектом.",
                vec![],
            );
            continue;
        };
        let mut extra_keys: Vec<_> = container
            .keys()
            .filter(|key| {
                !matches!(
                    key.as_str(),
                    "id" | "title" | "parentContainerId" | "memberEntityIds"
                )
            })
            .collect();
        extra_keys.sort_by(|a, b| compare_ids(a, b));
        for key in extra_keys {
            add(
                &mut diagnostics,
                "HIERARCHY_INVALID_STRUCTURE",
                format!("{path}.{key}"),
                "Поле не входит в формат иерархии.",
                vec![],
            );
        }
        let id = container
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| within(id, 64));
        let title = container
            .get("title")
            .and_then(Value::as_str)
            .filter(|title| within(title, 200));
        let parent = container.get("parentContainerId");
        let valid_parent = parent.is_some_and(|parent| {
            parent.is_null() || parent.as_str().is_some_and(|id| within(id, 64))
        });
        for (key, valid, message) in [
            (
                "id",
                id.is_some(),
                "Идентификатор контейнера должен содержать от 1 до 64 символов.",
            ),
            (
                "title",
                title.is_some(),
                "Название контейнера должно содержать от 1 до 200 символов.",
            ),
            (
                "parentContainerId",
                valid_parent,
                "Родитель должен быть идентификатором контейнера или null.",
            ),
        ] {
            if !valid {
                add(
                    &mut diagnostics,
                    "HIERARCHY_INVALID_STRUCTURE",
                    format!("{path}.{key}"),
                    message,
                    vec![],
                );
            }
        }
        let Some(raw_members) = container.get("memberEntityIds").and_then(Value::as_array) else {
            add(
                &mut diagnostics,
                "HIERARCHY_INVALID_STRUCTURE",
                format!("{path}.memberEntityIds"),
                "Состав контейнера должен быть массивом идентификаторов.",
                vec![],
            );
            continue;
        };
        members += raw_members.len();
        if members > 6000 {
            add(
                &mut diagnostics,
                "HIERARCHY_LIMIT_EXCEEDED",
                "hierarchy.containers",
                "Суммарное число непосредственных участников не должно превышать 6000.",
                vec![],
            );
            return Err(result(diagnostics));
        }
        let mut member_ids = Vec::new();
        for (member_index, value) in raw_members.iter().enumerate() {
            if let Some(id) = value.as_str().filter(|id| within(id, 64)) {
                member_ids.push(id.to_owned());
            } else {
                add(
                    &mut diagnostics,
                    "HIERARCHY_INVALID_STRUCTURE",
                    format!("{path}.memberEntityIds[{member_index}]"),
                    "Идентификатор участника должен содержать от 1 до 64 символов.",
                    vec![],
                );
            }
        }
        if let (Some(id), Some(title), true) = (id, title, valid_parent) {
            containers.push(ProcessContainer {
                id: id.into(),
                title: title.into(),
                parent_container_id: parent.and_then(Value::as_str).map(str::to_owned),
                member_entity_ids: member_ids,
                ..Default::default()
            });
        }
    }
    if !diagnostics.is_empty() {
        return Err(result(diagnostics));
    }
    Ok(ProcessHierarchy {
        containers,
        ..Default::default()
    })
}

// Production parameters in an unfinished draft may not be deserializable yet.
fn draft_sources(sheet: &Value) -> ProcessSheet {
    let values = |key: &str| {
        sheet
            .get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    let id = |value: &Value| {
        value
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    ProcessSheet {
        groups: values("groups")
            .iter()
            .map(|value| crate::WorkstationGroup {
                id: id(value),
                ..Default::default()
            })
            .collect(),
        nodes: values("nodes")
            .iter()
            .map(|value| crate::ProcessNode {
                id: id(value),
                station_group_id: value["stationGroupId"].as_str().map(str::to_owned),
                step_no: value["stepNo"].as_f64(),
                kind: value
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
                ..Default::default()
            })
            .collect(),
        edges: values("edges")
            .iter()
            .map(|value| crate::ProcessEdge {
                from: value["from"].as_str().unwrap_or_default().into(),
                to: value["to"].as_str().unwrap_or_default().into(),
                id: id(value),
                ..Default::default()
            })
            .collect(),
        stickies: values("stickies")
            .iter()
            .map(|value| crate::StickyNote {
                id: id(value),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

fn checked_draft(raw: &Value) -> (ProcessSheet, HierarchyValidationResult) {
    let mut sheet = draft_sources(raw);
    let Some(raw) = raw.get("hierarchy") else {
        return (sheet, result(vec![]));
    };
    let hierarchy = match parse_hierarchy(raw) {
        Ok(h) => h,
        Err(validation) => return (sheet, validation),
    };
    let validation = validate_contents(&sheet, &hierarchy);
    if validation.is_valid {
        sheet.hierarchy = Some(hierarchy);
    }
    (sheet, validation)
}
