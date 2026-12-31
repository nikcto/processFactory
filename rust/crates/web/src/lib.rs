//! Browser-independent editor commands. Every command validates its full candidate
//! before publishing it, so rejected edits never partially mutate a document.
use serde_json::{Value, json};
pub mod example;
mod history;
pub mod navigation;
pub mod numeric;
pub mod shift_csv;
pub use history::SheetHistory;

pub const NODE_KINDS: &[(&str, &str)] = &[
    ("warehouse", "Склад"),
    ("output", "Выпуск / Клиент"),
    ("workstation", "Рабочее место"),
    ("machine", "Станок"),
    ("assembly", "Сборка"),
    ("otk", "Контроль ОТК"),
    ("operation", "Операция"),
    ("group", "Группа (Стол)"),
    ("step", "Шаг"),
    ("text", "Текст"),
    ("sticky", "Стикер"),
    ("ref", "Ссылка на лист"),
];
pub const METHODS: &[&str] = &[
    "Вручную",
    "Тележка",
    "Машина",
    "Грузовик",
    "Последовательность",
    "Переход между столами",
];
pub const BRANCHES: &[&str] = &[
    "Люди",
    "Оборудование",
    "Материалы",
    "Методы",
    "Среда",
    "Измерения",
];
pub const MUDA: &[&str] = &[
    "Перепроизводство",
    "Избыточные запасы",
    "Излишняя транспортировка",
    "Лишние движения",
    "Избыточная обработка",
    "Брак и переделка",
    "Ожидание",
];
pub fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}
pub fn number(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(0.)
}
pub fn items<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
pub fn active_sheet(project: &Value) -> Option<&Value> {
    items(project, "sheets")
        .iter()
        .find(|s| text(s, "id") == text(project, "activeSheetId"))
}
pub fn active_sheet_mut(project: &mut Value) -> Result<&mut Value, String> {
    let id = text(project, "activeSheetId").to_owned();
    project
        .get_mut("sheets")
        .and_then(Value::as_array_mut)
        .and_then(|s| s.iter_mut().find(|s| text(s, "id") == id))
        .ok_or_else(|| "Активный лист не найден.".into())
}
pub fn entity<'a>(sheet: &'a Value, id: &str) -> Option<(&'static str, &'a Value)> {
    ["nodes", "groups", "edges", "stickies"]
        .into_iter()
        .find_map(|k| {
            items(sheet, k)
                .iter()
                .find(|n| text(n, "id") == id)
                .map(|n| (k, n))
        })
}
pub fn entity_mut<'a>(sheet: &'a mut Value, id: &str) -> Option<&'a mut Value> {
    let kind = ["nodes", "groups", "edges", "stickies"]
        .into_iter()
        .find(|k| items(sheet, k).iter().any(|n| text(n, "id") == id))?;
    sheet[kind]
        .as_array_mut()?
        .iter_mut()
        .find(|n| text(n, "id") == id)
}
pub fn label(kind: &str) -> &str {
    NODE_KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, v)| *v)
        .unwrap_or(kind)
}

#[derive(Clone, Debug)]
pub enum Command {
    CommitMark(Value),
    Mark {
        minute: f64,
        plan: f64,
        field: &'static str,
        value: Value,
    },
    Variant(Value, Option<Value>),
    ApplyLoss(Value, Value),
    Paste(Value),
    Hierarchy(Option<Value>),
    SetSheet {
        path: String,
        value: Value,
    },
    SetEntity {
        id: String,
        field: String,
        value: Value,
    },
    Align,
    Move {
        id: String,
        x: f64,
        y: f64,
    },
    Nudge {
        ids: Vec<String>,
        dx: f64,
        dy: f64,
    },
    Add {
        kind: String,
        id: String,
        group: Option<String>,
        x: f64,
        y: f64,
    },
    Connect {
        from: String,
        to: String,
        id: String,
        method: String,
    },
    Reconnect {
        id: String,
        from: String,
        to: String,
    },
    Delete(Vec<String>),
    Duplicate {
        id: String,
        next_id: String,
    },
    AddSheet(Value),
    RemoveSheet(String),
    AddNzp(Value),
    DeleteNzp(String),
    SaveLoss(Value),
    DeleteLoss(String),
    SetProject {
        field: String,
        value: Value,
    },
}
fn array_mut<'a>(v: &'a mut Value, k: &str) -> Result<&'a mut Vec<Value>, String> {
    v.get_mut(k)
        .and_then(Value::as_array_mut)
        .ok_or_else(|| format!("Отсутствует массив {k}"))
}
fn identifier_free(sheet: &Value, id: &str) -> bool {
    (1..=64).contains(&id.chars().count())
        && entity(sheet, id).is_none()
        && !items(&sheet["hierarchy"], "containers")
            .iter()
            .any(|c| text(c, "id") == id)
}
fn validate_connection(
    sheet: &Value,
    from: &str,
    to: &str,
    replacing: Option<&str>,
) -> Result<(), String> {
    let endpoint = |id: &str| {
        !id.is_empty()
            && entity(sheet, id).is_some_and(|(k, n)| {
                k == "groups"
                    || (k == "nodes"
                        && matches!(
                            text(n, "kind"),
                            "warehouse"
                                | "output"
                                | "workstation"
                                | "machine"
                                | "assembly"
                                | "otk"
                                | "operation"
                        ))
            })
    };
    if from == to || !endpoint(from) || !endpoint(to) {
        return Err("Выберите два разных производственных объекта.".into());
    }
    if items(sheet, "edges")
        .iter()
        .any(|e| Some(text(e, "id")) != replacing && text(e, "from") == from && text(e, "to") == to)
    {
        return Err("Такая связь уже существует.".into());
    }
    Ok(())
}
fn snapped(n: f64) -> f64 {
    (n / 20. + 0.5).floor() * 20.
}
fn set_coordinate(sheet: &mut Value, id: &str, axis: &str, value: Value) -> Result<(), String> {
    let (kind, object) = entity(sheet, id).ok_or("Объект не найден.")?;
    if !matches!(kind, "nodes" | "groups") {
        return Err("Координаты можно задать только узлу или группе.".into());
    }
    if object["locked"] == true {
        return Err("Объект заблокирован.".into());
    }
    let valid = |n: &f64| n.is_finite() && *n >= -10_000.;
    let target = value
        .as_f64()
        .filter(valid)
        .ok_or("Введите координату не меньше −10000.")?;
    let old = object[axis].as_f64().ok_or("Некорректные координаты.")?;
    if target == old {
        return Ok(());
    }
    if kind == "groups" {
        let delta = target - old;
        for step in array_mut(sheet, "nodes")?
            .iter_mut()
            .filter(|n| n["stationGroupId"] == id)
        {
            if step["locked"] == true {
                return Err("Шаг группы заблокирован.".into());
            }
            let start = step[axis].as_f64().ok_or("Некорректные координаты шага.")?;
            let end = start + delta;
            if !valid(&end) || end == start {
                return Err("Смещение шага выходит за допустимый диапазон координат.".into());
            }
            step[axis] = json!(end);
        }
    }
    // The absolute input can be more precise than old + (target - old).
    entity_mut(sheet, id).ok_or("Объект не найден.")?[axis] = value;
    Ok(())
}
/// Relative movement preserves off-grid offsets. Only mutate the unpublished
/// candidate from apply: one invalid or locked member rejects the whole edit.
fn nudge(sheet: &mut Value, ids: &[String], dx: f64, dy: f64) -> Result<(), String> {
    use std::collections::HashSet;
    if ids.is_empty() || ids.iter().any(String::is_empty) {
        return Err("Выберите объекты для перемещения.".into());
    }
    if !dx.is_finite() || !dy.is_finite() || (dx == 0. && dy == 0.) {
        return Err("Некорректное смещение.".into());
    }
    let mut pending: HashSet<_> = ids.iter().map(String::as_str).collect();
    let mut groups = HashSet::new();
    // Resolve groups first. Each step is visited once, even if selected directly too.
    for key in ["groups", "nodes", "stickies"] {
        for object in array_mut(sheet, key)? {
            if let Some(id) = pending.take(text(object, "id")) {
                if key == "groups" {
                    groups.insert(id);
                }
            } else if key != "nodes" || !groups.contains(text(object, "stationGroupId")) {
                continue;
            }
            if object["locked"] == true {
                return Err("Объект заблокирован.".into());
            }
            for (axis, delta) in [("x", dx), ("y", dy)] {
                let old = object[axis].as_f64().ok_or("Некорректные координаты.")?;
                if delta != 0. {
                    let new = old + delta;
                    if !new.is_finite() || new == old {
                        return Err("Смещение выходит за допустимый диапазон координат.".into());
                    }
                    object[axis] = json!(new);
                }
            }
        }
    }
    if !pending.is_empty() {
        return Err("Перемещать можно только узлы, группы и стикеры активного листа.".into());
    }
    Ok(())
}
fn copy_title(title: &str) -> String {
    let suffix = " (копия)";
    title
        .chars()
        .take(200 - suffix.chars().count())
        .chain(suffix.chars())
        .collect()
}
pub fn duplicate_sheet(source: &Value, new_id: String) -> Value {
    let mut copy = source.clone();
    copy["id"] = json!(new_id);
    copy["name"] = json!(copy_title(text(source, "name")));
    if let Some(nodes) = copy["nodes"].as_array_mut() {
        for node in nodes {
            if node["refSheetId"] == source["id"] {
                node["refSheetId"] = json!(new_id);
            }
        }
    }
    copy
}
fn valid_title(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 200)
}
/// Combine a single edit with the row the operator sees. A plan or reason
/// entered before the first measurement lives only in the editor. Clearing
/// both restores the generated row; zero is a real measurement.
pub fn prepare_mark(
    row: Option<&Value>,
    minute: f64,
    plan: f64,
    field: &str,
    value: Value,
) -> Result<Option<Value>, String> {
    if !matches!(field, "plan" | "fact" | "reason") || !minute.is_finite() || minute < 0. {
        return Err("Проверьте поле и минуту отметки.".into());
    }
    let mut mark = row
        .cloned()
        .unwrap_or_else(|| json!({"minute":minute,"plan":plan,"reason":""}));
    mark[field] = value;
    if mark["minute"].as_f64() != Some(minute)
        || !mark["plan"].as_f64().is_some_and(|v| v >= 0.)
        || !mark["reason"].is_string()
        || ((field == "fact" || mark.get("fact").is_some())
            && !mark["fact"].as_f64().is_some_and(|v| v >= 0.))
    {
        return Err("Проверьте отметку и укажите фактический выпуск.".into());
    }
    if !mark["fact"].is_number() && mark["reason"] == "" && number(&mark, "plan") == plan {
        return Ok(None);
    }
    Ok(Some(mark))
}
pub fn apply(project: &Value, command: Command) -> Result<Value, String> {
    let mut candidate = project.clone();
    match command {
        Command::SetProject { field, value } => {
            if !["name", "activeSheetId", "compareBaselineSheetId"].contains(&field.as_str()) {
                return Err("Поле проекта недоступно.".into());
            }
            if field == "name" && !valid_title(&value) {
                return Err("Введите название до 200 символов.".into());
            }
            if (field == "activeSheetId" || (field == "compareBaselineSheetId" && !value.is_null()))
                && !items(&candidate, "sheets").iter().any(|v| v["id"] == value)
            {
                return Err("Лист отсутствует.".into());
            }
            candidate[field] = value;
        }
        Command::ApplyLoss(sheet, loss) => {
            if sheet["id"] != candidate["activeSheetId"] || loss["sheetId"] != sheet["id"] {
                return Err("Лист наблюдения изменился.".into());
            }
            *active_sheet_mut(&mut candidate)? = sheet;
            candidate = apply(&candidate, Command::SaveLoss(loss))?;
        }
        Command::Variant(sheet, loss) => {
            let base = candidate["activeSheetId"].clone();
            candidate = apply(&candidate, Command::AddSheet(sheet))?;
            candidate["compareBaselineSheetId"] = base;
            if let Some(l) = loss {
                candidate = apply(&candidate, Command::SaveLoss(l))?;
            }
        }
        Command::AddSheet(sheet) => {
            if items(&candidate, "sheets").len() >= 30
                || !(1..=64).contains(&text(&sheet, "id").chars().count())
                || !valid_title(&sheet["name"])
            {
                return Err("Проверьте название и лимит в 30 листов.".into());
            }
            if items(&candidate, "sheets")
                .iter()
                .any(|s| s["id"] == sheet["id"])
            {
                return Err("Лист уже существует.".into());
            }
            candidate["activeSheetId"] = sheet["id"].clone();
            array_mut(&mut candidate, "sheets")?.push(sheet);
        }
        Command::RemoveSheet(id) => {
            if items(&candidate, "losses")
                .iter()
                .any(|l| l["sheetId"] == id)
                || items(&candidate, "sheets").iter().any(|s| {
                    s["id"] != id && items(s, "nodes").iter().any(|n| n["refSheetId"] == id)
                })
            {
                return Err("Сначала удалите карточки потерь и ссылки на этот лист.".into());
            }
            if items(&candidate, "sheets").len() < 2
                || !items(&candidate, "sheets").iter().any(|s| s["id"] == id)
            {
                return Err("В проекте должен остаться хотя бы один лист.".into());
            }
            array_mut(&mut candidate, "sheets")?.retain(|s| text(s, "id") != id);
            if text(&candidate, "activeSheetId") == id {
                candidate["activeSheetId"] = candidate["sheets"][0]["id"].clone();
            }

            if candidate["compareBaselineSheetId"] == id {
                candidate["compareBaselineSheetId"] = Value::Null;
            }
        }
        Command::SaveLoss(loss) => {
            validate_loss(&loss)?;
            let losses = array_mut(&mut candidate, "losses")?;
            if let Some(old) = losses.iter_mut().find(|l| l["id"] == loss["id"]) {
                *old = loss
            } else {
                losses.push(loss)
            }
        }
        Command::DeleteLoss(id) => {
            array_mut(&mut candidate, "losses")?.retain(|l| text(l, "id") != id)
        }
        other => {
            let sheet = active_sheet_mut(&mut candidate)?;
            match other {
                Command::CommitMark(mark) => {
                    if ["minute", "plan", "fact"]
                        .iter()
                        .any(|k| !mark[*k].as_f64().is_some_and(|n| n >= 0.))
                        || !mark["reason"].is_string()
                    {
                        return Err("Проверьте отметку и укажите фактический выпуск.".into());
                    }
                    let marks = array_mut(sheet, "manualMarks")?;
                    if let Some(old) = marks
                        .iter_mut()
                        .find(|m| number(m, "minute") == number(&mark, "minute"))
                    {
                        *old = mark;
                    } else {
                        marks.push(mark);
                        marks.sort_by(|a, b| number(a, "minute").total_cmp(&number(b, "minute")));
                    }
                }
                Command::Mark {
                    minute,
                    plan,
                    field,
                    value,
                } => {
                    let current = items(sheet, "manualMarks")
                        .iter()
                        .find(|m| number(m, "minute") == minute);
                    let Some(mark) = prepare_mark(current, minute, plan, field, value)? else {
                        return Ok(candidate);
                    };
                    return apply(project, Command::CommitMark(mark));
                }
                Command::Paste(data) => {
                    if data["sourceSheetId"] != sheet["id"] {
                        return Err("Вставка доступна только на исходном листе.".into());
                    }
                    let selected: Vec<String> = serde_json::from_value(data["selected"].clone())
                        .map_err(|_| "Выберите объекты для копирования.")?;
                    let current = copy_selection(sheet, &selected);
                    if let [id] = selected.as_slice() {
                        let next = uuid::Uuid::new_v4().to_string();
                        paste(sheet, current, Some((id, &next)))?;
                    } else {
                        paste(sheet, current, None)?;
                    }
                }
                Command::Hierarchy(h) => {
                    if let Some(h) = h {
                        sheet["hierarchy"] = h
                    } else {
                        sheet.as_object_mut().unwrap().remove("hierarchy");
                    }
                }
                Command::SetSheet { path, value } => {
                    if path == "/name" && !valid_title(&value) {
                        return Err("Введите название до 200 символов.".into());
                    }
                    let target = sheet.pointer_mut(&path).ok_or("Поле листа не найдено.")?;
                    *target = value;
                }
                Command::SetEntity { id, field, value } if matches!(field.as_str(), "x" | "y") => {
                    set_coordinate(sheet, &id, &field, value)?;
                }
                Command::SetEntity { id, field, value } => {
                    if field == "refSheetId"
                        && !entity(sheet, &id).is_some_and(|(_, e)| e["kind"] == "ref")
                    {
                        return Err("Выберите ссылку на лист.".into());
                    }
                    if field == "title" && !valid_title(&value) {
                        return Err("Введите название до 200 символов.".into());
                    }
                    if matches!(
                        field.as_str(),
                        "id" | "kind" | "from" | "to" | "stationGroupId"
                    ) {
                        return Err("Идентификатор и тип объекта неизменяемы.".into());
                    }
                    let e = entity_mut(sheet, &id).ok_or("Объект не найден.")?;
                    if (field == "refSheetId" && value == "")
                        || value.is_null()
                            && matches!(
                                field.as_str(),
                                "refSheetId"
                                    | "stockQty"
                                    | "capacityQty"
                                    | "unitPriceRub"
                                    | "targetRatePerShift"
                            )
                    {
                        e.as_object_mut().unwrap().remove(&field);
                    } else {
                        e[field] = value;
                    }
                }
                Command::Align => {
                    for key in ["nodes", "groups", "stickies"] {
                        for object in array_mut(sheet, key)? {
                            for axis in ["x", "y"] {
                                let value =
                                    object[axis].as_f64().ok_or("Некорректные координаты.")?;
                                object[axis] = json!(snapped(value));
                            }
                        }
                    }
                }
                Command::Nudge { ids, dx, dy } => nudge(sheet, &ids, dx, dy)?,
                Command::Move { id, x, y } => {
                    if !x.is_finite() || !y.is_finite() {
                        return Err("Некорректные координаты.".into());
                    }
                    if matches!(entity(sheet, &id), Some(("edges", _))) {
                        return Err("Связь не имеет координат.".into());
                    }
                    if let Some(("groups", group)) = entity(sheet, &id) {
                        let dx = snapped(x) - number(group, "x");
                        let dy = snapped(y) - number(group, "y");
                        for step in array_mut(sheet, "nodes")?
                            .iter_mut()
                            .filter(|n| n["stationGroupId"] == id)
                        {
                            step["x"] = json!(number(step, "x") + dx);
                            step["y"] = json!(number(step, "y") + dy);
                        }
                    }
                    let e = entity_mut(sheet, &id).ok_or("Объект не найден.")?;
                    if e["locked"] == true {
                        return Err("Объект заблокирован.".into());
                    }
                    e["x"] = json!(snapped(x));
                    e["y"] = json!(snapped(y));
                }
                Command::Add {
                    kind,
                    id,
                    group,
                    x,
                    y,
                } => {
                    if !identifier_free(sheet, &id) {
                        return Err("Идентификатор уже занят.".into());
                    }
                    if !x.is_finite() || !y.is_finite() {
                        return Err("Некорректные координаты.".into());
                    }
                    let (x, y) = (snapped(x), snapped(y));
                    if kind == "group" {
                        let code = format!("РМ {}", items(sheet, "groups").len() + 1);
                        array_mut(sheet,"groups")?.push(json!({"id":id,"code":code,"title":"Новый стол","kind":"workstation","x":x,"y":y,"w":240,"h":180,"staff":1,"executionMode":"serial","tableCostRub":0,"equipmentCostRub":0,"areaSqm":0,"locked":false}));
                    } else if kind == "sticky" || kind == "text" {
                        array_mut(sheet, "stickies")?
                            .push(json!({"id":id,"x":x,"y":y,"text":if kind=="text"{"Текст"}else{"Заметка"}}));
                    } else {
                        if !NODE_KINDS.iter().any(|(k, _)| *k == kind) {
                            return Err("Неизвестный тип объекта.".into());
                        }
                        let source = ["warehouse", "output", "ref"].contains(&kind.as_str());
                        let mut n = json!({"id":id,"kind":kind,"title":label(&kind),"x":x,"y":y,"timeValue":if source{json!(0)}else{Value::Null},"timeUnit":if source{json!("сек")}else{Value::Null},"staff":if source{0}else{1},"overheadRub":0,"locked":false});
                        if kind == "step" {
                            let group = group
                                .filter(|id| {
                                    items(sheet, "groups").iter().any(|g| text(g, "id") == id)
                                })
                                .ok_or("Выберите рабочее место для нового шага.")?;
                            let step = items(sheet, "nodes")
                                .iter()
                                .filter(|n| text(n, "stationGroupId") == group)
                                .map(|n| number(n, "stepNo") as u64)
                                .max()
                                .unwrap_or(0)
                                + 1;
                            n["stationGroupId"] = json!(group);
                            n["stepNo"] = json!(step);
                        }
                        array_mut(sheet, "nodes")?.push(n);
                    }
                }
                Command::Connect {
                    from,
                    to,
                    id,
                    method,
                } => {
                    validate_connection(sheet, &from, &to, None)?;
                    if !identifier_free(sheet, &id) || !METHODS.contains(&method.as_str()) {
                        return Err("Некорректная связь.".into());
                    }
                    array_mut(sheet,"edges")?.push(json!({"id":id,"from":from,"to":to,"method":method,"timeValue":2,"timeUnit":"сек","batchSize":1,"bufferCapacity":null,"costRub":0}));
                }
                Command::Reconnect { id, from, to } => {
                    validate_connection(sheet, &from, &to, Some(&id))?;
                    let edge = array_mut(sheet, "edges")?
                        .iter_mut()
                        .find(|e| e["id"] == id)
                        .ok_or("Связь не найдена.")?;
                    edge["from"] = json!(from);
                    edge["to"] = json!(to);
                }
                Command::Delete(ids) => {
                    let mut seen = std::collections::HashSet::new();
                    if ids.is_empty()
                        || ids
                            .iter()
                            .any(|id| !seen.insert(id) || entity(sheet, id).is_none())
                        || !pf_domain::validate_hierarchy_value(sheet).is_valid
                    {
                        return Err(
                            "Выберите физические объекты без повторений в корректной иерархии."
                                .into(),
                        );
                    }
                    let mut deleted = ids;
                    deleted.extend(
                        items(sheet, "nodes")
                            .iter()
                            .filter(|n| deleted_contains(&deleted, text(n, "stationGroupId")))
                            .map(|n| text(n, "id").to_owned())
                            .collect::<Vec<_>>(),
                    );
                    for key in ["nodes", "groups", "stickies"] {
                        array_mut(sheet, key)?
                            .retain(|n| !deleted_contains(&deleted, text(n, "id")));
                    }
                    array_mut(sheet, "edges")?.retain(|e| {
                        !["id", "from", "to"]
                            .iter()
                            .any(|k| deleted_contains(&deleted, text(e, k)))
                    });
                    for n in array_mut(sheet, "nodes")? {
                        if let Some(a) = n.get_mut("dependsOnStepIds").and_then(Value::as_array_mut)
                        {
                            a.retain(|d| !deleted_contains(&deleted, d.as_str().unwrap_or("")));
                        }
                    }
                    if let Some(containers) = sheet
                        .pointer_mut("/hierarchy/containers")
                        .and_then(Value::as_array_mut)
                    {
                        for c in containers.iter_mut() {
                            if let Some(m) = c["memberEntityIds"].as_array_mut() {
                                m.retain(|id| {
                                    !deleted_contains(&deleted, id.as_str().unwrap_or(""))
                                });
                            }
                        }
                        loop {
                            let empty: Vec<String> = containers
                                .iter()
                                .filter(|c| {
                                    items(c, "memberEntityIds").is_empty()
                                        && !containers
                                            .iter()
                                            .any(|child| child["parentContainerId"] == c["id"])
                                })
                                .map(|c| text(c, "id").to_owned())
                                .collect();
                            if empty.is_empty() {
                                break;
                            }
                            containers.retain(|c| !empty.iter().any(|id| id == text(c, "id")));
                        }
                    }
                    if sheet.get("hierarchy").is_some()
                        && items(&sheet["hierarchy"], "containers").is_empty()
                    {
                        sheet.as_object_mut().unwrap().remove("hierarchy");
                    }
                }
                Command::Duplicate { id, next_id } => {
                    if !identifier_free(sheet, &next_id) {
                        return Err("Идентификатор копии уже занят.".into());
                    }
                    let data = copy_selection(sheet, std::slice::from_ref(&id));
                    paste(sheet, data, Some((&id, &next_id)))?;
                }
                Command::AddNzp(item) => array_mut(sheet, "nzpItems")?.push(item),
                Command::DeleteNzp(id) => {
                    array_mut(sheet, "nzpItems")?.retain(|n| text(n, "id") != id)
                }
                _ => unreachable!(),
            }
        }
    }
    validate_active(&candidate)?;
    Ok(candidate)
}
fn validate_active(candidate: &Value) -> Result<(), String> {
    let current = active_sheet(candidate).ok_or("Лист отсутствует.")?;
    for (key, max) in [
        ("nodes", 5000),
        ("edges", 10000),
        ("groups", 1000),
        ("stickies", 1000),
    ] {
        if items(current, key).len() > max {
            return Err(format!("Превышен лимит объектов: {max}."));
        }
    }
    if !pf_domain::validate_hierarchy_value(current).is_valid {
        return Err("Некорректная иерархия.".into());
    }
    if items(current, "nodes").iter().any(|n| {
        n["kind"] == "ref"
            && !text(n, "refSheetId").is_empty()
            && !items(candidate, "sheets")
                .iter()
                .any(|s| s["id"] == n["refSheetId"])
    }) {
        return Err("Лист ссылки не найден.".into());
    }
    Ok(())
}
fn deleted_contains(ids: &[String], id: &str) -> bool {
    ids.iter().any(|v| v == id)
}
pub fn validate_loss(loss: &Value) -> Result<(), String> {
    let whys = items(loss, "whys");
    let root = loss["rootWhyIndex"]
        .as_f64()
        .filter(|n| n.fract() == 0.)
        .map(|n| n as i64)
        .ok_or("Не выбран источник корневой причины.")?;
    if whys.len() > 5
        || !whys.iter().all(Value::is_string)
        || root < -1
        || root >= whys.len() as i64
    {
        return Err("Некорректные пять почему.".into());
    }
    if let Some(branch) = loss["rootIshikawaBranch"].as_str()
        && (!BRANCHES.contains(&branch)
            || root != -1
            || text(&loss["ishikawa6M"], branch).trim().is_empty())
    {
        return Err("Выберите заполненную ветвь Исикавы как единственный источник причины.".into());
    }
    Ok(())
}
pub fn empty_loss(id: &str, sheet: &str, target: &str, title: &str) -> Value {
    json!({"id":id,"sheetId":sheet,"nodeOrEdgeId":target,"nodeTitle":title,"mudaType":"Ожидание","observation":"","whys":["","","","",""],"rootWhyIndex":-1,"rootIshikawaBranch":null,"ishikawa6M":{"Люди":"","Оборудование":"","Материалы":"","Методы":"","Среда":"","Измерения":""},"d3Containment":"","d5Action":"","targetMetric":"output","d8Standardization":"","status":"draft"})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Value {
        json!({"id":"p","activeSheetId":"s","sheets":[{"id":"s","nodes":[{"id":"a","kind":"warehouse","x":0,"y":0},{"id":"b","kind":"operation","x":100,"y":0}],"groups":[],"edges":[],"stickies":[],"nzpItems":[]}],"losses":[]})
    }
    #[test]
    fn draft_marks_require_measurement_and_revert_to_plan() {
        let row = prepare_mark(None, 30., 8., "plan", json!(9))
            .unwrap()
            .unwrap();
        assert!(row.get("fact").is_none());
        assert!(
            prepare_mark(Some(&row), 30., 8., "plan", json!(8))
                .unwrap()
                .is_none()
        );
        let note = prepare_mark(Some(&row), 30., 8., "reason", json!("Брак"))
            .unwrap()
            .unwrap();
        assert!(prepare_mark(Some(&note), 30., 8., "fact", Value::Null).is_err());
        let measured = prepare_mark(Some(&note), 30., 8., "fact", json!(0))
            .unwrap()
            .unwrap();
        let mut p = fixture();
        p["sheets"][0]["manualMarks"] = json!([]);
        assert!(apply(&p, Command::CommitMark(note)).is_err());
        let saved = apply(&p, Command::CommitMark(measured)).unwrap();
        assert_eq!(
            saved["sheets"][0]["manualMarks"],
            json!([{"minute":30., "fact":0,"plan":9,"reason":"Брак"}])
        );
    }
    #[test]
    fn invalid_connection_is_atomic() {
        let p = fixture();
        assert!(
            apply(
                &p,
                Command::Connect {
                    from: "a".into(),
                    to: "a".into(),
                    id: "e".into(),
                    method: "Вручную".into()
                }
            )
            .is_err()
        );
        assert!(items(active_sheet(&p).unwrap(), "edges").is_empty());
    }
    #[test]
    fn reconnect_repairs_broken_edge_and_preserves_settings_and_history() {
        let mut p = fixture();
        let sheet = active_sheet_mut(&mut p).unwrap();
        sheet["groups"] = json!([{"id":"g","kind":"workstation"}]);
        sheet["edges"] = json!([{"id":"e","from":"lost1","to":"lost2","method":"Тележка","batchSize":7,"timeValue":1.5,"timeUnit":"мин","bufferCapacity":14,"costRub":80}]);
        sheet["initialWipByEdge"] = json!({"e":3});
        let repair = || Command::Reconnect {
            id: "e".into(),
            from: "a".into(),
            to: "g".into(),
        };
        let next = apply(&p, repair()).unwrap();
        let mut expected = p.clone();
        expected["sheets"][0]["edges"][0]["from"] = json!("a");
        expected["sheets"][0]["edges"][0]["to"] = json!("g");
        assert_eq!(next, expected);
        let mut history = SheetHistory::default();
        history.record(&p, &next);
        history.record(&next, &apply(&next, repair()).unwrap());
        assert_eq!(history.undo(&next).unwrap(), p);
        assert_eq!(history.redo(&p).unwrap(), next);
    }

    #[test]
    fn connect_and_reconnect_reject_duplicates_and_invalid_endpoints() {
        let mut p = fixture();
        let sheet = active_sheet_mut(&mut p).unwrap();
        sheet["edges"] = json!([{"id":"e","from":"b","to":"a"},{"id":"other","from":"a","to":"b"}]);
        sheet["stickies"] = json!([{"id":"note"}]);
        for kind in ["step", "text", "ref"] {
            sheet["nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":kind,"kind":kind}));
        }
        for to in ["a", "b", "step", "text", "ref", "note", "other", "missing"] {
            for command in [
                Command::Connect {
                    id: "new".into(),
                    from: "a".into(),
                    to: to.into(),
                    method: "Вручную".into(),
                },
                Command::Reconnect {
                    id: "e".into(),
                    from: "a".into(),
                    to: to.into(),
                },
            ] {
                assert!(apply(&p, command).is_err(), "{to}");
            }
        }
        assert!(
            apply(
                &fixture(),
                Command::Reconnect {
                    id: "a".into(),
                    from: "a".into(),
                    to: "b".into()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn unbound_reference_omits_target_on_creation_and_clear() {
        let mut p = fixture();
        p["sheets"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"target"}));
        let unbound = apply(
            &p,
            Command::Add {
                kind: "ref".into(),
                id: "r".into(),
                group: None,
                x: 0.,
                y: 0.,
            },
        )
        .unwrap();
        assert!(unbound["sheets"][0]["nodes"][2].get("refSheetId").is_none());
        let set = |value| Command::SetEntity {
            id: "r".into(),
            field: "refSheetId".into(),
            value,
        };
        let bound = apply(&unbound, set(json!("target"))).unwrap();
        assert_eq!(bound["sheets"][0]["nodes"][2]["refSheetId"], "target");
        for value in [Value::Null, json!("")] {
            assert_eq!(apply(&bound, set(value)).unwrap(), unbound);
        }
    }

    #[test]
    fn delete_cascades_edges_and_group_children() {
        let p = apply(
            &fixture(),
            Command::Connect {
                from: "a".into(),
                to: "b".into(),
                id: "e".into(),
                method: "Вручную".into(),
            },
        )
        .unwrap();
        let p = apply(&p, Command::Delete(vec!["a".into()])).unwrap();
        let s = active_sheet(&p).unwrap();
        assert_eq!(items(s, "nodes").len(), 1);
        assert!(items(s, "edges").is_empty());
    }
    #[test]
    fn movement_snaps_and_respects_lock() {
        let p = apply(
            &fixture(),
            Command::Move {
                id: "a".into(),
                x: 33.,
                y: 51.,
            },
        )
        .unwrap();
        assert_eq!(active_sheet(&p).unwrap()["nodes"][0]["x"], 40.);
        let p = apply(
            &p,
            Command::SetEntity {
                id: "a".into(),
                field: "locked".into(),
                value: json!(true),
            },
        )
        .unwrap();
        assert!(
            apply(
                &p,
                Command::Move {
                    id: "a".into(),
                    x: 0.,
                    y: 0.
                }
            )
            .is_err()
        );
    }
    fn coordinate(id: &str, field: &str, value: Value) -> Command {
        Command::SetEntity {
            id: id.into(),
            field: field.into(),
            value,
        }
    }

    #[test]
    fn exact_position_preserves_group_input_and_moves_only_its_steps() {
        let mut p = fixture();
        let sheet = active_sheet_mut(&mut p).unwrap();
        sheet["groups"] = json!([{"id":"g","x":120,"y":4}]);
        sheet["nodes"][1] = json!({"id":"b","kind":"step","stationGroupId":"g","x":145,"y":9});
        let next = apply(&p, coordinate("g", "x", json!(0.1))).unwrap();
        let mut expected = p.clone();
        expected["sheets"][0]["groups"][0]["x"] = json!(0.1);
        expected["sheets"][0]["nodes"][1]["x"] = json!(145. + (0.1 - 120.));
        assert_eq!(next, expected);
        let mut history = SheetHistory::default();
        history.record(&p, &next);
        assert_eq!(history.undo(&next).unwrap(), p);
        let node = apply(&next, coordinate("a", "y", json!(-10_000))).unwrap();
        assert_eq!(node["sheets"][0]["nodes"][0]["y"], -10_000);
        assert_eq!(
            apply(&node, coordinate("a", "y", json!(-10_000.))).unwrap(),
            node
        );
    }

    #[test]
    fn exact_position_rejects_invalid_targets_locked_members_and_out_of_range_steps() {
        let mut p = fixture();
        let sheet = active_sheet_mut(&mut p).unwrap();
        sheet["groups"] = json!([{"id":"g","x":0,"y":2},{"id":"locked","x":0,"y":0,"locked":true}]);
        sheet["nodes"][1] =
            json!({"id":"b","kind":"step","stationGroupId":"g","x":1,"y":1,"locked":true});
        sheet["stickies"] = json!([{"id":"note","x":0,"y":0}]);
        sheet["edges"] = json!([{"id":"e","from":"a","to":"g"}]);
        for id in ["locked", "b", "g", "note", "e", "missing"] {
            assert!(apply(&p, coordinate(id, "x", json!(1.2))).is_err(), "{id}");
        }
        for value in [json!(-10000.01), json!("2"), json!(false), Value::Null] {
            assert!(apply(&p, coordinate("a", "y", value)).is_err());
        }
        p["sheets"][0]["nodes"][1]["locked"] = json!(false);
        assert!(apply(&p, coordinate("g", "y", json!(-10_000))).is_err());
        p["sheets"][0]["nodes"][1]["x"] = json!(f64::MAX);
        assert!(apply(&p, coordinate("g", "x", json!(f64::MAX))).is_err());
    }

    #[test]
    fn nudge_moves_a_mixed_selection_once_and_undo_restores_all_offsets() {
        let mut p = fixture();
        let sheet = active_sheet_mut(&mut p).unwrap();
        sheet["groups"] = json!([{"id":"g","x":13,"y":17}]);
        sheet["stickies"] = json!([{"id":"note","x":-7,"y":3}]);
        for id in ["first", "second"] {
            array_mut(sheet, "nodes").unwrap().push(json!({
                "id":id,"kind":"step","stationGroupId":"g","x":25.5,"y":32
            }));
        }
        let next = apply(
            &p,
            Command::Nudge {
                ids: ["first", "a", "g", "note", "g"].map(String::from).into(),
                dx: -20.,
                dy: 100.,
            },
        )
        .unwrap();
        let sheet = active_sheet(&next).unwrap();
        for (id, x, y) in [
            ("a", -20., 100.),
            ("b", 100., 0.),
            ("g", -7., 117.),
            ("first", 5.5, 132.),
            ("second", 5.5, 132.),
            ("note", -27., 103.),
        ] {
            let (_, object) = entity(sheet, id).unwrap();
            assert_eq!(
                (object["x"].as_f64(), object["y"].as_f64()),
                (Some(x), Some(y)),
                "{id}"
            );
        }
        let mut history = SheetHistory::default();
        history.record(&p, &next);
        let restored = history.undo(&next).unwrap();
        assert_eq!(restored, p);
        assert!(!history.can_undo(&restored));
    }

    #[test]
    fn nudge_rejects_locked_members_unsupported_ids_and_invalid_coordinates() {
        let mut p = fixture();
        let sheet = active_sheet_mut(&mut p).unwrap();
        sheet["groups"] = json!([{"id":"g","x":0,"y":0}]);
        sheet["nodes"][1] =
            json!({"id":"b","kind":"step","stationGroupId":"g","x":0,"y":0,"locked":true});
        sheet["edges"] = json!([{"id":"edge","from":"a","to":"g"}]);
        sheet["stickies"] = json!([{"id":"bad","x":null,"y":0},{"id":"huge","x":f64::MAX,"y":0}]);
        let original = p.clone();
        for (ids, dx, dy) in [
            (vec!["a", "g"], 20., 0.),
            (vec!["a", "b"], 0., -100.),
            (vec!["a", "edge"], 20., 0.),
            (vec!["a", "missing"], 20., 0.),
            (vec![], 20., 0.),
            (vec!["a"], 0., 0.),
            (vec!["a"], f64::NAN, 0.),
            (vec!["a"], 0., f64::INFINITY),
            (vec!["bad"], 0., 20.),
            (vec!["huge"], f64::MAX, 0.),
            (vec!["huge"], 20., 0.),
        ] {
            let command = Command::Nudge {
                ids: ids.iter().copied().map(String::from).collect(),
                dx,
                dy,
            };
            assert!(apply(&p, command).is_err(), "{ids:?}: ({dx}, {dy})");
            assert_eq!(p, original);
        }
    }

    #[test]
    fn step_requires_parent_group() {
        assert!(
            apply(
                &fixture(),
                Command::Add {
                    kind: "step".into(),
                    id: "step".into(),
                    group: None,
                    x: 0.,
                    y: 0.
                }
            )
            .is_err()
        );
    }
    #[test]
    fn ishikawa_root_must_be_filled_and_exclusive() {
        let mut l = empty_loss("l", "s", "a", "A");
        l["rootIshikawaBranch"] = json!("Люди");
        assert!(validate_loss(&l).is_err());
        l["ishikawa6M"]["Люди"] = json!("Нет стандарта обучения");
        assert!(validate_loss(&l).is_ok());
        l["rootWhyIndex"] = json!(0);
        assert!(validate_loss(&l).is_err());
    }
    #[test]
    fn cannot_delete_last_sheet() {
        assert!(apply(&fixture(), Command::RemoveSheet("s".into())).is_err());
    }
}
pub fn copy_selection(sheet: &Value, selected: &[String]) -> Value {
    if selected.iter().any(|id| entity(sheet, id).is_none())
        || selected
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            != selected.len()
    {
        return Value::Null;
    }
    let mut result = json!({"sourceSheetId":sheet["id"],"selected":selected});
    let mut ids: std::collections::BTreeSet<String> = selected.iter().cloned().collect();
    ids.extend(
        items(sheet, "nodes")
            .iter()
            .filter(|n| selected.iter().any(|s| s == text(n, "stationGroupId")))
            .map(|n| text(n, "id").to_owned()),
    );
    for key in ["nodes", "groups", "stickies", "edges"] {
        result[key] = Value::Array(
            items(sheet, key)
                .iter()
                .filter(|e| {
                    if key == "edges" {
                        ids.contains(text(e, "from")) && ids.contains(text(e, "to"))
                    } else {
                        ids.contains(text(e, "id"))
                    }
                })
                .cloned()
                .collect(),
        );
    }
    result
}
fn paste(sheet: &mut Value, data: Value, duplicate: Option<(&str, &str)>) -> Result<(), String> {
    let mut mapping = std::collections::BTreeMap::new();
    for key in ["nodes", "groups", "stickies", "edges"] {
        for e in items(&data, key) {
            let id = text(e, "id");
            if id.is_empty() || mapping.contains_key(id) {
                return Err("Повторяющийся объект в буфере.".into());
            }
            let target = duplicate.filter(|(old, _)| *old == id).map_or_else(
                || uuid::Uuid::new_v4().to_string(),
                |(_, new)| new.to_owned(),
            );
            mapping.insert(id, target);
        }
    }
    if mapping.is_empty() {
        return Err("Выберите объекты для копирования.".into());
    }
    for key in ["groups", "nodes", "stickies", "edges"] {
        for source in items(&data, key) {
            let mut e = source.clone();
            if duplicate.is_some_and(|(id, _)| id == text(source, "id")) && key != "stickies" {
                e["title"] = json!(copy_title(text(source, "title")));
            }
            if key == "edges"
                && ["from", "to"]
                    .iter()
                    .any(|k| !mapping.contains_key(text(source, k)))
            {
                return Err("Связь вне выделения.".into());
            }
            for field in ["id", "stationGroupId", "from", "to"] {
                if let Some(id) = mapping.get(text(source, field)) {
                    e[field] = json!(id);
                }
            }
            if key != "edges" {
                for field in ["x", "y"] {
                    e[field] = json!(number(source, field) + 40.);
                }
            }
            if e["kind"] == "step" {
                if !matches!(
                    entity(sheet, text(&e, "stationGroupId")),
                    Some(("groups", _))
                ) {
                    return Err("Сначала скопируйте рабочее место шага.".into());
                }
                if source["stationGroupId"] == e["stationGroupId"] {
                    e["stepNo"] = json!(
                        items(sheet, "nodes")
                            .iter()
                            .filter(|n| n["stationGroupId"] == e["stationGroupId"])
                            .map(|n| number(n, "stepNo"))
                            .fold(0., f64::max)
                            + 1.
                    );
                }
                if duplicate.is_some() && e["stationGroupId"] == source["stationGroupId"] {
                    e.as_object_mut().unwrap().remove("dependsOnStepIds");
                } else if source.get("dependsOnStepIds").is_some() {
                    e["dependsOnStepIds"] = json!(
                        items(source, "dependsOnStepIds")
                            .iter()
                            .filter_map(|id| mapping.get(id.as_str()?))
                            .collect::<Vec<_>>()
                    );
                }
            }
            if data["sourceSheetId"] == sheet["id"]
                && (key == "groups" || (key == "nodes" && e["kind"] != "step"))
                && let Some(owner) = sheet
                    .pointer_mut("/hierarchy/containers")
                    .and_then(Value::as_array_mut)
                    .and_then(|list| {
                        list.iter_mut()
                            .find(|c| items(c, "memberEntityIds").contains(&source["id"]))
                    })
            {
                array_mut(owner, "memberEntityIds")?.push(e["id"].clone());
            }
            array_mut(sheet, key)?.push(e);
        }
    }
    Ok(())
}
#[cfg(test)]
mod clipboard_tests {
    use super::*;
    #[test]
    fn pasted_flow_is_independent() {
        let p = serde_json::to_value(pf_domain::create_empty_project("p", "guest", "n", "now"))
            .unwrap();
        let s = active_sheet(&p).unwrap();
        let data = copy_selection(s, &["sheet_1_wh".into(), "sheet_1_op_1".into()]);
        let copy = apply(&p, Command::Paste(data)).unwrap();
        let sheet = active_sheet(&copy).unwrap();
        assert_eq!(items(sheet, "nodes").len(), 5);
        assert_eq!(sheet["edges"][2]["from"], sheet["nodes"][3]["id"]);
        assert_ne!(sheet["edges"][2]["to"], sheet["edges"][0]["to"]);
    }
}
