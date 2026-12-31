//! Owner-partitioned browser storage. Raw IndexedDB records never pass through JSON.
use serde_json::{Value, json};

pub const DATABASE_NAME: &str = "process_factory_db";
pub const MAX_IMPORT_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_DOCUMENT_BYTES: usize = 2_000_000;

#[cfg(any(target_arch = "wasm32", test))]
fn recent_key(owner: &str) -> Option<String> {
    if owner != "guest" {
        let (team, user) = owner.strip_prefix("user:")?.split_once(':')?;
        owner_key(team, user).ok()?;
    }
    Some(format!("process-factory:v1:recent-project:{owner}"))
}

/// A navigation hint only: check membership in the current owner's project list.
#[cfg(target_arch = "wasm32")]
pub fn recent_project(owner: &str) -> Option<String> {
    let key = recent_key(owner)?;
    web_sys::window()?
        .local_storage()
        .ok()??
        .get_item(&key)
        .ok()?
        .filter(|id| !id.is_empty())
}

#[cfg(target_arch = "wasm32")]
pub fn remember_project(owner: &str, project_id: &str) {
    if !project_id.is_empty()
        && let Some(key) = recent_key(owner)
        && let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten())
    {
        // Private browsing or quota errors must never block opening a project.
        let _ = storage.set_item(&key, project_id);
    }
}

#[derive(Debug, Clone, Default)]
pub struct OwnerSnapshot {
    pub projects: Vec<Value>,
    pub outbox: Vec<Value>,
    /// (project ID, failure); an empty ID denotes a project-list request.
    pub sync_errors: Vec<(String, String)>,
    pub loss_generations: std::collections::BTreeMap<String, Value>,
}

pub fn owner_key(team_id: &str, user_id: &str) -> Result<String, String> {
    if team_id.is_empty() || user_id.is_empty() || team_id.contains(':') || user_id.contains(':') {
        return Err("Некорректный владелец.".into());
    }
    Ok(format!("user:{team_id}:{user_id}"))
}
pub fn assert_ownership(owner: &str, project: &Value) -> Result<(), String> {
    let team = project
        .get("teamId")
        .and_then(Value::as_str)
        .ok_or("Не указан владелец проекта.")?;
    let parts: Vec<_> = owner.split(':').collect();
    if if owner == "guest" {
        team != "guest"
    } else {
        parts.len() != 3
            || parts[0] != "user"
            || parts[1].is_empty()
            || parts[2].is_empty()
            || parts[1] != team
    } {
        return Err("Проект принадлежит другому владельцу.".into());
    }
    Ok(())
}
#[cfg(target_arch = "wasm32")]
pub fn server_version(project: &Value) -> Option<u64> {
    project
        .pointer("/syncMetadata/serverVersion")
        .and_then(Value::as_u64)
        .or_else(|| project["version"].as_u64())
        .filter(|v| (1..=i32::MAX as u64).contains(v))
}
pub fn local_revision(project: &Value) -> u64 {
    project
        .pointer("/syncMetadata/localRevision")
        .and_then(Value::as_f64)
        .filter(|n| *n >= 0.0 && n.fract() == 0.0 && *n <= 9_007_199_254_740_991.0)
        .map(|n| n as u64)
        .unwrap_or(0)
}

/// Same allowlist as the original offline hint; credentials never enter this record.
pub fn validated_offline_profile(profile: &Value) -> Option<Value> {
    let object = profile.as_object()?;
    let fields = ["id", "login", "team_id", "team_code", "team_title", "role"];
    for key in fields {
        let value = object.get(key)?.as_str()?;
        if value.is_empty() || value.encode_utf16().count() > 200 {
            return None;
        }
    }
    if !matches!(
        profile["role"].as_str(),
        Some("leader" | "analyst" | "developer" | "checker")
    ) || profile["id"].as_str()?.contains(':')
        || profile["team_id"].as_str()?.contains(':')
    {
        return None;
    }
    Some(Value::Object(
        fields
            .into_iter()
            .map(|key| (key.into(), object[key].clone()))
            .collect(),
    ))
}

/// Backend guard_json emits one space after each structural comma and colon.
pub fn canonical_json_bytes(value: &Value) -> Result<usize, String> {
    fn number_len(n: f64) -> usize {
        if n == 0. {
            return 1;
        }
        let abs = n.abs();
        if (1e-4..1e21).contains(&abs) {
            return n.to_string().len();
        }
        let scientific = format!("{n:e}");
        let (mantissa, exponent) = scientific
            .split_once('e')
            .expect("finite scientific notation");
        mantissa.len() + 2 + exponent.trim_start_matches('-').len().max(2)
    }
    match value {
        Value::Number(n) => n
            .as_f64()
            .filter(|n| n.is_finite())
            .map(number_len)
            .ok_or_else(|| "Некорректное числовое значение JSON.".into()),
        Value::Array(a) => a
            .iter()
            .try_fold(2 + a.len().saturating_sub(1) * 2, |size, v| {
                Ok(size + canonical_json_bytes(v)?)
            }),
        Value::Object(o) => o
            .iter()
            .try_fold(2 + o.len().saturating_sub(1) * 2, |size, (k, v)| {
                Ok(size
                    + serde_json::to_string(k).map_err(|e| e.to_string())?.len()
                    + 2
                    + canonical_json_bytes(v)?)
            }),
        _ => Ok(value.to_string().len()),
    }
}

#[cfg(any(test, target_arch = "wasm32"))]
fn verify_preview(
    operation: &Value,
    preview: Option<&Value>,
    remote: &Value,
) -> Result<(), String> {
    if operation["kind"] != "UPDATE_PROJECT" {
        let latest = remote["losses"]
            .as_array()
            .ok_or("Список карточек недоступен.")?
            .iter()
            .find(|l| l["id"] == operation["lossId"])
            .unwrap_or(&Value::Null);
        if preview != Some(latest) {
            return Err("Серверная карточка изменилась. Обновите её перед подтверждением.".into());
        }
    }
    Ok(())
}
pub fn import_project_json(text: &str, guest: bool) -> Result<Value, String> {
    if text.len() > MAX_IMPORT_BYTES {
        return Err("Файл JSON больше 10 МБ.".into());
    }
    let raw: Value = serde_json::from_str(text).map_err(|e| format!("Некорректный JSON: {e}"))?;
    // arbitrary_precision accepts exponents that JSON.parse turns into Infinity.
    // Check before migration or a browser JSON round trip could silently store null.
    fn finite(v: &Value) -> bool {
        match v {
            Value::Number(n) => n.as_f64().is_some_and(f64::is_finite),
            Value::Array(a) => a.iter().all(finite),
            Value::Object(o) => o.values().all(finite),
            _ => true,
        }
    }
    if !finite(&raw) {
        return Err("Некорректное числовое значение JSON.".into());
    }
    // Accept older files without a journal, but never discard a malformed journal.
    if raw.get("losses").is_some_and(|value| !value.is_array()) {
        return Err("Некорректный журнал потерь: ожидается список карточек.".into());
    }
    let mut document = pf_domain::migrate_project_document_value(&raw)
        .map_err(|e| format!("{}: {}", e.code, e))?
        .document;
    if document.get("losses").is_none() {
        document["losses"] = json!([]);
    }
    let sheets = document
        .get("sheets")
        .and_then(Value::as_array)
        .ok_or("Некорректные листы проекта.")?;
    if sheets.is_empty() || sheets.len() > 30 {
        return Err("Проект должен содержать от 1 до 30 листов.".into());
    }
    for sheet in sheets {
        let hierarchy = pf_domain::validate_hierarchy_value(sheet);
        if !hierarchy.is_valid {
            return Err(format!(
                "Некорректная иерархия листа «{}». {}",
                sheet["name"].as_str().unwrap_or("Без названия"),
                hierarchy
                    .diagnostics
                    .first()
                    .map(|d| d.message_ru.as_str())
                    .unwrap_or("Проверьте структуру.")
            ));
        }
    }
    if guest {
        document["id"] = json!(uuid::Uuid::new_v4().to_string());
        document["teamId"] = json!("guest");
        document["version"] = json!(1);
        document
            .as_object_mut()
            .expect("migrated object")
            .remove("syncMetadata");
        #[cfg(target_arch = "wasm32")]
        {
            document["updatedAt"] = json!(String::from(js_sys::Date::new_0().to_iso_string()));
        }
    }
    if canonical_json_bytes(&document)? > MAX_DOCUMENT_BYTES {
        return Err("Документ JSON превышает допустимый размер 2 000 000 байт.".into());
    }
    Ok(document)
}
pub fn export_project_json(project: &Value) -> Result<String, String> {
    let mut exported = project.clone();
    exported
        .as_object_mut()
        .ok_or("Некорректный документ проекта.")?
        .remove("syncMetadata");
    serde_json::to_string_pretty(&exported).map_err(|e| e.to_string())
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::queue::*;
    use super::*;
    use crate::api;
    use js_sys::{Array, Function, Object, Promise, Reflect};
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{
        Event, IdbDatabase, IdbObjectStoreParameters, IdbOpenDbRequest, IdbRequest, IdbTransaction,
        IdbTransactionMode,
    };

    fn error(value: JsValue) -> String {
        value
            .as_string()
            .or_else(|| Reflect::get(&value, &"message".into()).ok()?.as_string())
            .unwrap_or_else(|| "Не удалось выполнить операцию локального хранилища.".into())
    }
    fn get(value: &JsValue, key: &str) -> Result<JsValue, String> {
        Reflect::get(value, &JsValue::from_str(key)).map_err(error)
    }
    fn set(value: &JsValue, key: &str, next: &JsValue) -> Result<(), String> {
        if !Reflect::set(value, &JsValue::from_str(key), next).map_err(error)? {
            return Err("Локальная запись недоступна для изменения.".into());
        }
        Ok(())
    }
    fn pair(owner: &str, id: &str) -> JsValue {
        let key = Array::new();
        key.push(&owner.into());
        key.push(&id.into());
        key.into()
    }
    fn js(value: &Value) -> Result<JsValue, String> {
        // Only known finite JSON values use JSON conversion, never stored raw records.
        js_sys::JSON::parse(&serde_json::to_string(value).map_err(|e| e.to_string())?)
            .map_err(error)
    }
    // Structured clone preserves explicit undefined (e.g. on a duplicated node).
    // Only omit optional fields at their declared positions, never array elements,
    // required fields or unknown extensions. Do not mutate the IndexedDB record.
    #[derive(Clone, Copy)]
    enum RecordPart {
        Strict,
        Project,
        Metadata,
        Operation,
        Run,
        Analysis,
        Simulation,
        Sheets,
        Sheet,
        Shift,
        Nodes,
        Node,
        Groups,
        Group,
        Edges,
        Edge,
        Losses,
        Loss,
    }
    impl RecordPart {
        fn item(self) -> Self {
            match self {
                Self::Sheets => Self::Sheet,
                Self::Nodes => Self::Node,
                Self::Groups => Self::Group,
                Self::Edges => Self::Edge,
                Self::Losses => Self::Loss,
                _ => Self::Strict,
            }
        }
        fn field(self, key: &str) -> Self {
            match (self, key) {
                (Self::Project, "sheets") => Self::Sheets,
                (Self::Project, "losses") => Self::Losses,
                (Self::Project, "syncMetadata") => Self::Metadata,
                (Self::Operation, "loss") => Self::Loss,
                (Self::Run, "inputSnapshot") => Self::Sheet,
                (Self::Run, "analysis") => Self::Analysis,
                (Self::Analysis, "simulation") => Self::Simulation,
                (Self::Sheet, "shiftConfig") => Self::Shift,
                (Self::Sheet, "nodes") => Self::Nodes,
                (Self::Sheet, "groups") => Self::Groups,
                (Self::Sheet, "edges") => Self::Edges,
                _ => Self::Strict,
            }
        }
        fn optional(self, key: &str) -> bool {
            matches!(
                (self, key),
                (Self::Project, "syncMetadata")
                    | (
                        Self::Metadata,
                        "conflictServerVersion" | "conflictServerUpdatedAt"
                    )
                    | (
                        Self::Operation,
                        "submitted" | "serverVersion" | "serverUpdatedAt"
                    )
                    | (Self::Run, "analysis")
                    | (Self::Simulation, "edgeBufferHistory")
                    | (Self::Sheet, "hierarchy")
                    | (
                        Self::Shift,
                        "initialWipByEdge"
                            | "simulationSeed"
                            | "controlMarkMinutes"
                            | "planProfile"
                            | "customPlanByMinute"
                            | "defectSequence"
                            | "reworkSequence"
                    )
                    | (
                        Self::Node | Self::Group,
                        "executionMode"
                            | "elapsedCycleSec"
                            | "cycleTimeSource"
                            | "assignedStaffIds"
                    )
                    | (Self::Group, "collapsed")
                    | (
                        Self::Node,
                        "stationGroupId"
                            | "stepNo"
                            | "dependsOnStepIds"
                            | "qualityCriterion"
                            | "tooling"
                            | "requiredSkill"
                            | "stockQty"
                            | "capacityQty"
                            | "unitPriceRub"
                            | "targetRatePerShift"
                            | "storageRule"
                            | "refSheetId"
                    )
                    | (Self::Edge, "bufferCapacity")
                    | (
                        Self::Loss,
                        "rootIshikawaBranch" | "linkedOptimizationAction" | "version" | "updatedAt"
                    )
            )
        }
    }
    fn value(raw: &JsValue, part: RecordPart) -> Result<Value, String> {
        fn walk(
            raw: &JsValue,
            ancestors: &mut Vec<JsValue>,
            part: RecordPart,
        ) -> Result<Value, String> {
            if raw.is_null() {
                return Ok(Value::Null);
            }
            if let Some(v) = raw.as_bool() {
                return Ok(json!(v));
            }
            if let Some(v) = raw.as_string() {
                return Ok(json!(v));
            }
            if let Some(v) = raw.as_f64() {
                if !v.is_finite() {
                    return Err("Локальный документ содержит незавершённый числовой ввод. Исходные данные сохранены без изменений.".into());
                }
                if v.fract() == 0.
                    && v.abs() <= 9_007_199_254_740_991.
                    && !(v == 0. && v.is_sign_negative())
                {
                    return Ok(json!(v as i64));
                }
                return Ok(serde_json::Number::from_f64(v)
                    .map(Value::Number)
                    .ok_or("Некорректное число.")?);
            }
            if raw.is_undefined()
                || !raw.is_object()
                || ancestors.len() > 256
                || ancestors.iter().any(|v| Object::is(v, raw))
            {
                return Err("Локальный документ содержит значение, которое нельзя безопасно открыть. Исходные данные сохранены без изменений.".into());
            }
            ancestors.push(raw.clone());
            let result = if Array::is_array(raw) {
                let array = Array::from(raw);
                array
                    .iter()
                    .map(|item| walk(&item, ancestors, part.item()))
                    .collect::<Result<Vec<_>, _>>()
                    .map(Value::Array)
            } else {
                let object: &Object = raw.unchecked_ref();
                let prototype = Object::get_prototype_of(object);
                if !prototype.is_null()
                    && !Object::is(&prototype, &Object::get_prototype_of(&Object::new()))
                {
                    return Err("Локальный документ содержит неподдерживаемый тип данных. Исходная запись сохранена.".into());
                }
                let mut result = serde_json::Map::new();
                for key in Object::keys(object).iter() {
                    let key = key
                        .as_string()
                        .ok_or("Некорректное поле локального документа.")?;
                    let child = get(raw, &key)?;
                    if child.is_undefined() && part.optional(&key) {
                        continue;
                    }
                    let decoded = walk(&child, ancestors, part.field(&key))?;
                    result.insert(key, decoded);
                }
                Ok(Value::Object(result))
            };
            ancestors.pop();
            result
        }
        walk(raw, &mut Vec::new(), part)
    }
    async fn request(request: IdbRequest) -> Result<JsValue, String> {
        let mut success = None;
        let mut failure = None;
        let promise = Promise::new(&mut |resolve, reject| {
            let success_request = request.clone();
            let failure_request = request.clone();
            let fail = reject.clone();
            success = Some(Closure::<dyn FnMut(Event)>::new(
                move |_| match success_request.result() {
                    Ok(result) => {
                        let _ = resolve.call1(&JsValue::NULL, &result);
                    }
                    Err(e) => {
                        let _ = fail.call1(&JsValue::NULL, &e);
                    }
                },
            ));
            failure = Some(Closure::<dyn FnMut(Event)>::new(move |_| {
                let reason = failure_request
                    .error()
                    .ok()
                    .flatten()
                    .map(JsValue::from)
                    .unwrap_or_else(|| "Ошибка IndexedDB.".into());
                let _ = reject.call1(&JsValue::NULL, &reason);
            }));
        });
        request.set_onsuccess(
            success
                .as_ref()
                .map(|v| v.as_ref().unchecked_ref::<Function>()),
        );
        request.set_onerror(
            failure
                .as_ref()
                .map(|v| v.as_ref().unchecked_ref::<Function>()),
        );
        let result = JsFuture::from(promise).await.map_err(error);
        request.set_onsuccess(None);
        request.set_onerror(None);
        result
    }
    struct Completion {
        promise: Promise,
        tx: IdbTransaction,
        _success: Closure<dyn FnMut(Event)>,
        _failure: Closure<dyn FnMut(Event)>,
    }
    impl Completion {
        fn new(tx: &IdbTransaction) -> Self {
            let mut success = None;
            let mut failure = None;
            let promise = Promise::new(&mut |resolve, reject| {
                let failed_tx = tx.clone();
                success = Some(Closure::<dyn FnMut(Event)>::new(move |_| {
                    let _ = resolve.call0(&JsValue::NULL);
                }));
                failure = Some(Closure::<dyn FnMut(Event)>::new(move |_| {
                    let reason = failed_tx
                        .error()
                        .map(JsValue::from)
                        .unwrap_or_else(|| "Локальное сохранение отменено.".into());
                    let _ = reject.call1(&JsValue::NULL, &reason);
                }));
            });
            let success = success.expect("synchronous promise executor");
            let failure = failure.expect("synchronous promise executor");
            tx.set_oncomplete(Some(success.as_ref().unchecked_ref()));
            tx.set_onabort(Some(failure.as_ref().unchecked_ref()));
            tx.set_onerror(Some(failure.as_ref().unchecked_ref()));
            Self {
                promise,
                tx: tx.clone(),
                _success: success,
                _failure: failure,
            }
        }
        async fn finish(self) -> Result<(), String> {
            JsFuture::from(self.promise.clone())
                .await
                .map(|_| ())
                .map_err(error)
        }
    }
    impl Drop for Completion {
        fn drop(&mut self) {
            self.tx.set_oncomplete(None);
            self.tx.set_onabort(None);
            self.tx.set_onerror(None);
        }
    }
    async fn open_database(name: &str, identity: bool) -> Result<IdbDatabase, String> {
        let factory = web_sys::window()
            .ok_or("Окно браузера недоступно.")?
            .indexed_db()
            .map_err(error)?
            .ok_or("IndexedDB недоступна.")?;
        let opening = factory.open_with_u32(name, 1).map_err(error)?;
        let upgrade_request: IdbOpenDbRequest = opening.clone();
        let upgrade = Closure::<dyn FnMut(Event)>::new(move |_| {
            let outcome = (|| -> Result<(), JsValue> {
                let database: IdbDatabase = upgrade_request.result()?.dyn_into()?;
                if identity {
                    if !database.object_store_names().contains("identity") {
                        database.create_object_store("identity")?;
                    }
                } else {
                    for name in ["projects", "outbox", "draftRuns", "templates"] {
                        if database.object_store_names().contains(name) {
                            continue;
                        }
                        let parameters = IdbObjectStoreParameters::new();
                        let path = Array::new();
                        path.push(&"ownerKey".into());
                        path.push(&if name == "outbox" { "key" } else { "id" }.into());
                        parameters.set_key_path(&path.into());
                        let store = database
                            .create_object_store_with_optional_parameters(name, &parameters)?;
                        store.create_index_with_str("by-owner", "ownerKey")?;
                    }
                }
                Ok(())
            })();
            if outcome.is_err()
                && let Some(tx) = upgrade_request.transaction()
            {
                let _ = tx.abort();
            }
        });
        opening.set_onupgradeneeded(Some(upgrade.as_ref().unchecked_ref()));
        let result = request(opening.clone().unchecked_into()).await;
        opening.set_onupgradeneeded(None);
        result?.dyn_into::<IdbDatabase>().map_err(error)
    }
    fn transaction(
        db: &IdbDatabase,
        names: &[&str],
        write: bool,
    ) -> Result<IdbTransaction, String> {
        let names = names
            .iter()
            .map(|v| JsValue::from_str(v))
            .collect::<Array>();
        db.transaction_with_str_sequence_and_mode(
            &names.into(),
            if write {
                IdbTransactionMode::Readwrite
            } else {
                IdbTransactionMode::Readonly
            },
        )
        .map_err(error)
    }
    async fn owner_records(tx: &IdbTransaction, store: &str, owner: &str) -> Result<Array, String> {
        let index = tx
            .object_store(store)
            .map_err(error)?
            .index("by-owner")
            .map_err(error)?;
        Ok(Array::from(
            &request(index.get_all_with_key(&owner.into()).map_err(error)?).await?,
        ))
    }

    fn now() -> Value {
        json!(String::from(js_sys::Date::new_0().to_iso_string()))
    }
    fn check_hierarchy(doc: &Value) -> Result<(), String> {
        if doc["sheets"].as_array().is_none_or(|s| {
            s.iter()
                .any(|sheet| !pf_domain::validate_hierarchy_value(sheet).is_valid)
        }) {
            return Err("Некорректная иерархия. Экспортируйте документ для восстановления.".into());
        }
        Ok(())
    }
    pub async fn fetch_project(owner: &str, token: &str, id: &Value) -> Result<Value, String> {
        let remote = api::dto_project(
            api::request(
                "GET",
                &format!("/projects/{}", api::segment(id)?),
                None,
                Some(token),
            )
            .await?,
        )?;
        assert_ownership(owner, &remote)?;
        if &remote["id"] != id {
            return Err("Сервер вернул другой проект.".into());
        }
        Ok(remote)
    }
    async fn complete<T>(completion: Completion, outcome: Result<T, String>) -> Result<T, String> {
        match outcome {
            Err(e) => {
                let _ = completion.tx.abort();
                let _ = completion.finish().await;
                Err(e)
            }
            Ok(value) => {
                completion.finish().await?;
                Ok(value)
            }
        }
    }
    fn generations(record: &JsValue) -> Result<Value, String> {
        if !record.is_undefined() {
            let raw = get(record, "lossGenerations")?;
            if !raw.is_undefined() {
                let map = value(&raw, RecordPart::Strict)?;
                if map.as_object().is_some_and(|o| {
                    o.values()
                        .all(|v| matches!(v.as_u64(), Some(0..=9_007_199_254_740_991)))
                }) {
                    return Ok(map);
                }
            }
        }
        Ok(json!({}))
    }
    fn decode_document(record: &JsValue, owner: &str) -> Result<(Value, bool), String> {
        let raw = get(record, "document")?;
        let doc = value(&raw, RecordPart::Project)?;
        if doc.get("syncMetadata").is_some_and(|meta| {
            !meta.is_object()
                || !matches!(
                    meta["localRevision"].as_u64(),
                    Some(0..=9_007_199_254_740_991)
                )
        }) {
            return Err("Некорректная локальная ревизия проекта.".into());
        }
        assert_ownership(owner, &doc)?;
        if get(record, "id")?.as_string().as_deref() != doc["id"].as_str() {
            return Err(INVALID.into());
        }
        let migrated = pf_domain::migrate_project_document_value(&doc).map_err(|e| {
            format!(
                "{}: {} Локальные данные сохранены без изменений.",
                e.code, e
            )
        })?;
        if check_hierarchy(&migrated.document).is_err() {
            return Ok((doc, false));
        }
        Ok((migrated.document, migrated.migrated))
    }
    fn decode_operation(record: &JsValue, owner: &str) -> Result<Value, String> {
        let raw = get(record, "operation")?;
        let op = value(&raw, RecordPart::Operation)?;
        operation(owner, &op)?;
        if get(record, "key")?.as_string().as_deref() != op["key"].as_str() {
            return Err(INVALID.into());
        }
        Ok(op)
    }
    // Serialize flushes across cloned handles. A second save during a request
    // drains its own revision only after the previous response has rebased it.
    struct FlushGuard(Function);
    impl Drop for FlushGuard {
        fn drop(&mut self) {
            let _ = self.0.call0(&JsValue::NULL);
        }
    }
    #[derive(Clone)]
    pub struct Repository {
        db: IdbDatabase,
        flushing: std::rc::Rc<std::cell::RefCell<Option<Promise>>>,
        _version_listener: std::rc::Rc<gloo_events::EventListener>,
    }
    impl Repository {
        pub async fn open() -> Result<Self, String> {
            let db = open_database(DATABASE_NAME, false).await?;
            let closing = db.clone();
            let listener =
                gloo_events::EventListener::new(&db, "versionchange", move |_| closing.close());
            Ok(Self {
                db,
                flushing: Default::default(),
                _version_listener: std::rc::Rc::new(listener),
            })
        }
        pub async fn load_owner(&self, owner: &str) -> Result<OwnerSnapshot, String> {
            let tx = transaction(&self.db, &["projects", "outbox"], true)?;
            let completion = Completion::new(&tx);
            let result = async {
                let records = owner_records(&tx, "projects", owner).await?;
                let operations = owner_records(&tx, "outbox", owner).await?;
                let mut snapshot = OwnerSnapshot::default();
                let mut upgrades = Vec::new();
                for record in records.iter() {
                    let (doc, migrated) = decode_document(&record, owner)?;
                    let id = doc["id"].as_str().ok_or(INVALID)?;
                    snapshot
                        .loss_generations
                        .insert(id.into(), generations(&record)?);
                    if migrated {
                        set(&record, "document", &js(&doc)?)?;
                        upgrades.push(record);
                    }
                    snapshot.projects.push(doc);
                }
                for entry in operations.iter() {
                    snapshot.outbox.push(decode_operation(&entry, owner)?);
                }
                order_operations(&mut snapshot.outbox);
                let store = tx.object_store("projects").map_err(error)?;
                for r in upgrades {
                    store.put(&r).map_err(error)?;
                }
                Ok(snapshot)
            }
            .await;
            complete(completion, result).await
        }
        // The callback is synchronous: no network round-trip inside a live IDB transaction.
        async fn mutate(
            &self,
            owner: &str,
            id: &str,
            update: impl FnOnce(&mut State) -> Result<(), String>,
        ) -> Result<State, String> {
            let tx = transaction(&self.db, &["projects", "outbox"], true)?;
            let completion = Completion::new(&tx);
            let result = async {
                let projects = tx.object_store("projects").map_err(error)?;
                let queue = tx.object_store("outbox").map_err(error)?;
                let record = request(projects.get(&pair(owner, id)).map_err(error)?).await?;
                let (doc, migrated) = if record.is_undefined() {
                    (Value::Null, false)
                } else {
                    decode_document(&record, owner)?
                };
                let mut ops = vec![];
                for entry in owner_records(&tx, "outbox", owner).await?.iter() {
                    let op = decode_operation(&entry, owner)?;
                    if op["projectId"] == id {
                        ops.push(op)
                    }
                }
                let mut state = State {
                    doc,
                    ops,
                    generations: generations(&record)?,
                };
                let before = state.clone();
                update(&mut state)?;
                if state == before && !migrated {
                    return Ok(state);
                }
                assert_ownership(owner, &state.doc)?;
                pf_domain::assert_supported_document_versions(&state.doc)
                    .map_err(|e| e.to_string())?;
                if state.doc["id"] != id {
                    return Err(INVALID.into());
                }
                let record = if record.is_undefined() {
                    js(&json!({"ownerKey":owner,"id":id}))?
                } else {
                    record
                };
                set(&record, "document", &js(&state.doc)?)?;
                set(&record, "lossGenerations", &js(&state.generations)?)?;
                projects.put(&record).map_err(error)?;
                if state.ops != before.ops {
                    for op in before.ops {
                        queue
                            .delete(&pair(owner, op["key"].as_str().ok_or(INVALID)?))
                            .map_err(error)?;
                    }
                    for op in &state.ops {
                        operation(owner, op)?;
                        if op["projectId"] != id {
                            return Err(INVALID.into());
                        }
                        queue
                            .add(&js(
                                &json!({"ownerKey":owner,"key":op["key"],"operation":op}),
                            )?)
                            .map_err(error)?;
                    }
                }
                Ok(state)
            }
            .await;
            complete(completion, result).await
        }
        pub async fn create_project(
            &self,
            owner: &str,
            project: &Value,
            queue: bool,
        ) -> Result<(), String> {
            self.write_project(owner, project, queue, WriteMode::Create)
                .await
        }
        pub async fn save_project(
            &self,
            owner: &str,
            project: &Value,
            queue: bool,
        ) -> Result<(), String> {
            self.write_project(owner, project, queue, WriteMode::Update)
                .await
        }
        async fn write_project(
            &self,
            owner: &str,
            project: &Value,
            queue: bool,
            mode: WriteMode,
        ) -> Result<(), String> {
            assert_ownership(owner, project)?;
            let document = pf_domain::migrate_project_document_value(project)
                .map_err(|e| e.to_string())?
                .document;
            let id = project["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or(INVALID)?;
            self.mutate(owner, id, |state| {
                if !state.doc.is_null() {
                    check_hierarchy(&state.doc)?;
                }
                state.save(owner, document, queue, mode)
            })
            .await
            .map(|_| ())
        }
        pub async fn save_run(
            &self,
            owner: &str,
            run: &Value,
            expected_revision: u64,
        ) -> Result<(), String> {
            self.save_run_checked(owner, run, expected_revision, || true)
                .await
        }
        pub async fn sync_owner(
            &self,
            owner: &str,
            token: &str,
            is_current: impl Fn() -> bool,
        ) -> Result<OwnerSnapshot, String> {
            if owner == "guest" {
                return self.load_owner(owner).await;
            }
            let ensure = || {
                if is_current() && api::session_matches(owner, token) {
                    Ok(())
                } else {
                    Err("Сеанс изменился.")
                }
            };
            ensure()?;
            let mut release = None;
            let gate = Promise::new(&mut |resolve, _| {
                release = Some(resolve);
            });
            let _guard = FlushGuard(release.expect("synchronous promise executor"));
            let previous = self.flushing.replace(Some(gate));
            if let Some(wait) = previous {
                JsFuture::from(wait).await.map_err(error)?;
                ensure()?;
            }
            let snapshot = self.load_owner(owner).await?;
            let mut errors = Vec::new();
            for project in snapshot
                .outbox
                .chunk_by(|a, b| a["projectId"] == b["projectId"])
            {
                for queued in project.iter().filter(|o| o["status"] == "pending") {
                    ensure()?;
                    if let Err(e) = self.send_operation(owner, token, queued, &ensure).await {
                        ensure()?;
                        errors.push((queued["projectId"].as_str().ok_or(INVALID)?.to_owned(), e));
                        // Later operations may depend on this one. Other projects do not.
                        break;
                    }
                }
            }
            ensure()?;
            let mut result = self.load_owner(owner).await?;
            ensure()?;
            result.sync_errors = errors;
            Ok(result)
        }
        async fn send_operation(
            &self,
            owner: &str,
            token: &str,
            queued: &Value,
            ensure: impl Fn() -> Result<(), &'static str>,
        ) -> Result<(), String> {
            let id = queued["projectId"].as_str().ok_or(INVALID)?;
            let sent = self
                .mutate(owner, id, |s| {
                    ensure()?;
                    if s.doc.is_null() {
                        return Ok(());
                    }
                    check_hierarchy(&s.doc)?;
                    if let Some(i) = s.ready(queued)
                        && s.ops[i]["kind"] == "SAVE_LOSS"
                        && s.ops[i]["expectedServerVersion"].is_null()
                    {
                        s.ops[i]["submitted"] = json!(true);
                    }
                    Ok(())
                })
                .await?;
            ensure()?;
            if sent.doc.is_null() {
                return Ok(());
            }
            let Some(op) = sent.ready(queued).map(|i| &sent.ops[i]) else {
                return Ok(());
            };
            let path = format!("/projects/{}", api::segment(&op["projectId"])?);
            let base = &op["expectedServerVersion"];
            let (method, path, body) = match op["kind"].as_str() {
                Some("UPDATE_PROJECT") => (
                    "PUT",
                    path,
                    Some(api::project_update_body(
                        &sent.doc,
                        base.as_u64().ok_or("Сначала создайте проект на сервере.")?,
                    )?),
                ),
                Some("SAVE_LOSS") => {
                    let body = Some(api::loss_body(&op["loss"], base)?);
                    if base.is_null() {
                        ("POST", format!("{path}/losses"), body)
                    } else {
                        (
                            "PUT",
                            format!("{path}/losses/{}", api::segment(&op["lossId"])?),
                            body,
                        )
                    }
                }
                Some("DELETE_LOSS") => (
                    "DELETE",
                    format!("{path}/losses/{}", api::segment(&op["lossId"])?),
                    None,
                ),
                _ => return Err(INVALID.into()),
            };
            let response = api::request_detailed(
                method,
                &path,
                body,
                Some(token),
                op["idempotencyKey"].as_str(),
            )
            .await;
            ensure()?;
            let result = match response {
                Ok(v) if op["kind"] == "UPDATE_PROJECT" => Ok(api::dto_project(v)?),
                Ok(v) if op["kind"] == "SAVE_LOSS" => Ok(api::dto_loss(v)?),
                Err(e) if method == "DELETE" && e.status == 404 => Ok(Value::Null),
                other => other,
            };
            let failure = result
                .as_ref()
                .err()
                .filter(|e| {
                    e.status != 409
                        && !(e.status == 404 && op["kind"] == "SAVE_LOSS" && !base.is_null())
                })
                .map(ToString::to_string);
            let success = result.is_ok();
            self.mutate(owner, id, |current| {
                ensure()?;
                if current.doc.is_null() {
                    return Ok(());
                }
                let before = current.ops.clone();
                current.finish(&sent, op, result)?;
                if success && before != current.ops {
                    current.doc["syncMetadata"]["lastSyncedAt"] = now();
                }
                Ok(())
            })
            .await?;
            failure.map_or(Ok(()), Err)
        }
        pub async fn refresh_owner(
            &self,
            owner: &str,
            token: &str,
            is_current: impl Fn() -> bool,
        ) -> Result<OwnerSnapshot, String> {
            let initial = self.sync_owner(owner, token, &is_current).await?;
            if owner == "guest" {
                return Ok(initial);
            }
            let ensure = || {
                if is_current() && api::session_matches(owner, token) {
                    Ok(())
                } else {
                    Err("Сеанс изменился.")
                }
            };
            let mut errors = initial.sync_errors;
            let mut offset = 0;
            loop {
                ensure()?;
                let page = match api::request(
                    "GET",
                    &format!("/projects?limit=100&offset={offset}"),
                    None,
                    Some(token),
                )
                .await
                {
                    Ok(page) => page,
                    Err(error) => {
                        errors.push((String::new(), error));
                        break;
                    }
                };
                let (Some(rows), Some(total)) = (page["items"].as_array(), page["total"].as_u64())
                else {
                    errors.push((String::new(), "Некорректный список проектов.".into()));
                    break;
                };
                for row in rows {
                    ensure()?;
                    let Some(id) = row["id"].as_str() else {
                        errors.push((String::new(), INVALID.into()));
                        continue;
                    };
                    if initial.outbox.iter().any(|op| op["projectId"] == id) {
                        continue;
                    }
                    let original = initial.projects.iter().find(|p| p["id"] == id);
                    let mut remote = match fetch_project(owner, token, &row["id"]).await {
                        Ok(doc) => doc,
                        Err(error) => {
                            errors.push((id.to_owned(), error));
                            continue;
                        }
                    };
                    if let Err(error) = self.mutate(owner,id,|s|{
                        ensure()?;
                        if !s.ops.is_empty()||original!=(!s.doc.is_null()).then_some(&s.doc)||remote["version"].as_u64()<s.doc["version"].as_u64(){return Ok(())}
                        if !s.doc.is_null(){check_hierarchy(&s.doc)?;if matches!(s.doc["syncMetadata"]["syncState"].as_str(),Some("conflict"|"offline"|"pending")){return Ok(())}}
                        let changed=!s.doc.is_null()&&["name","activeSheetId","compareBaselineSheetId","sheets","losses","version"].iter().any(|k|!same_value(&s.doc[k],&remote[k]));
                        remote["syncMetadata"]=json!({"localRevision":local_revision(&s.doc)+u64::from(changed),"serverVersion":remote["version"],"syncState":"synced","lastSyncedAt":now()});
                        s.doc=remote;Ok(())
                    }).await {
                        errors.push((id.to_owned(), error));
                    }
                }
                offset += rows.len();
                if rows.is_empty() || offset >= total as usize {
                    break;
                }
            }
            ensure()?;
            let mut result = self.load_owner(owner).await?;
            ensure()?;
            result.sync_errors = errors;
            Ok(result)
        }
        pub async fn resolve_conflict(
            &self,
            owner: &str,
            token: &str,
            operation: &Value,
            strategy: &str,
            preview: Option<&Value>,
            is_current: impl Fn() -> bool,
        ) -> Result<OwnerSnapshot, String> {
            let ensure = || {
                if is_current()
                    && api::session_matches(owner, token)
                    && operation["ownerKey"] == owner
                {
                    Ok(())
                } else {
                    Err("Сеанс изменился.")
                }
            };
            ensure()?;
            let id = operation["projectId"].as_str().ok_or(INVALID)?;
            let before = self
                .mutate(owner, id, |s| {
                    if !s.ops.contains(operation) || operation["status"] != "conflict" {
                        return Err(STALE.into());
                    }
                    check_hierarchy(&s.doc)
                })
                .await?;
            ensure()?;
            let remote = fetch_project(owner, token, &operation["projectId"]).await?;
            check_hierarchy(&remote)?;
            verify_preview(operation, preview, &remote)?;
            self.mutate(owner, id, |s| {
                ensure()?;
                if &before != s {
                    return Err(STALE.into());
                }
                s.resolve(operation, strategy, &remote)?;
                s.doc["syncMetadata"]["lastSyncedAt"] = now();
                Ok(())
            })
            .await?;
            ensure()?;
            self.load_owner(owner).await
        }
        pub async fn put_template(
            &self,
            owner: &str,
            id: &str,
            document: &Value,
        ) -> Result<(), String> {
            let document = pf_domain::migrate_project_document_value(document)
                .map_err(|e| e.to_string())?
                .document;
            let tx = transaction(&self.db, &["templates"], true)?;
            let completion = Completion::new(&tx);
            let outcome = async {
                let store = tx.object_store("templates").map_err(error)?;
                let previous = request(store.get(&pair(owner, id)).map_err(error)?).await?;
                if !previous.is_undefined() {
                    pf_domain::assert_supported_document_versions(&value(
                        &get(&previous, "document")?,
                        RecordPart::Project,
                    )?)
                    .map_err(|e| e.to_string())?;
                }
                store
                    .put(&js(&json!({"ownerKey":owner,"id":id,"document":document}))?)
                    .map_err(error)?;
                Ok(())
            }
            .await;
            complete(completion, outcome).await
        }
        pub async fn get_template(&self, owner: &str, id: &str) -> Result<Option<Value>, String> {
            let tx = transaction(&self.db, &["templates"], false)?;
            let completion = Completion::new(&tx);
            let outcome = async {
                let store = tx.object_store("templates").map_err(error)?;
                let record = request(store.get(&pair(owner, id)).map_err(error)?).await?;
                if record.is_undefined() {
                    return Ok(None);
                }
                let doc = value(&get(&record, "document")?, RecordPart::Project)?;
                Ok(Some(
                    pf_domain::migrate_project_document_value(&doc)
                        .map_err(|e| e.to_string())?
                        .document,
                ))
            }
            .await;
            complete(completion, outcome).await
        }
        pub async fn delete_owner(&self, owner: &str) -> Result<(), String> {
            let names = ["projects", "outbox", "draftRuns", "templates"];
            let tx = transaction(&self.db, &names, true)?;
            let completion = Completion::new(&tx);
            let outcome = async {
                for name in names {
                    let store = tx.object_store(name).map_err(error)?;
                    let index = store.index("by-owner").map_err(error)?;
                    let keys =
                        request(index.get_all_keys_with_key(&owner.into()).map_err(error)?).await?;
                    for key in Array::from(&keys).iter() {
                        store.delete(&key).map_err(error)?;
                    }
                }
                Ok(())
            }
            .await;
            complete(completion, outcome).await
        }
        pub async fn delete_team_project(
            &self,
            owner: &str,
            id: &str,
            expected_revision: u64,
            expected_version: u64,
            token: &str,
        ) -> Result<(), String> {
            // Never hold an IndexedDB transaction across fetch. A racing local
            // edit after this preflight is retained by delete_project's final CAS.
            self.mutate(owner, id, |s| {
                if s.doc.is_null()
                    || local_revision(&s.doc) != expected_revision
                    || server_version(&s.doc) != Some(expected_version)
                {
                    return Err(STALE.into());
                }
                Ok(())
            })
            .await?;
            api::request_detailed(
                "DELETE",
                &format!("/projects/{id}?expected_version={expected_version}"),
                None, Some(token), None,
            ).await.map_err(|error| {
                if error.status == 409 {
                    "Проект изменился на сервере. Обновите список и проверьте изменения перед удалением.".to_owned()
                } else {
                    error.to_string()
                }
            })?;
            self.delete_project(owner, id, expected_revision).await.map_err(|error| {
                if error == STALE {
                    "Проект удалён на сервере. Более свежие локальные правки сохранены на этом устройстве. Экспортируйте их в файл.".to_owned()
                } else {
                    error
                }
            })
        }
        pub async fn delete_project(
            &self,
            owner: &str,
            id: &str,
            expected_revision: u64,
        ) -> Result<(), String> {
            let tx = transaction(&self.db, &["projects", "outbox", "draftRuns"], true)?;
            let completion = Completion::new(&tx);
            let outcome = async {
                let projects = tx.object_store("projects").map_err(error)?;
                let key = pair(owner, id);
                let record = request(projects.get(&key).map_err(error)?).await?;
                if record.is_undefined() {
                    return Err(STALE.into());
                }
                let (project, _) = decode_document(&record, owner)?;
                if local_revision(&project) != expected_revision {
                    return Err(STALE.into());
                }
                projects.delete(&key).map_err(error)?;
                for name in ["outbox", "draftRuns"] {
                    let store = tx.object_store(name).map_err(error)?;
                    for record in owner_records(&tx, name, owner).await?.iter() {
                        let payload =
                            get(&record, if name == "outbox" { "operation" } else { "run" })?;
                        if get(&payload, "projectId")?.as_string().as_deref() == Some(id) {
                            let key = get(&record, if name == "outbox" { "key" } else { "id" })?
                                .as_string()
                                .ok_or("Повреждена локальная запись.")?;
                            store.delete(&pair(owner, &key)).map_err(error)?;
                        }
                    }
                }
                Ok(())
            }
            .await;
            complete(completion, outcome).await
        }
        pub async fn save_run_checked(
            &self,
            owner: &str,
            run: &Value,
            expected_revision: u64,
            is_current: impl Fn() -> bool,
        ) -> Result<(), String> {
            let project_id = run["projectId"]
                .as_str()
                .ok_or("Не указан проект снимка.")?;
            let id = run["id"]
                .as_str()
                .ok_or("Не указан идентификатор снимка.")?;
            let tx = transaction(&self.db, &["projects", "draftRuns"], true)?;
            let completion = Completion::new(&tx);
            let result = async {
                let record = request(
                    tx.object_store("projects")
                        .map_err(error)?
                        .get(&pair(owner, project_id))
                        .map_err(error)?,
                )
                .await?;
                let (project, migrated) = decode_document(&record, owner)?;
                assert_ownership(owner, &project)?;
                pf_domain::assert_supported_document_versions(&project)
                    .map_err(|e| e.to_string())?;
                let sheet = project["sheets"]
                    .as_array()
                    .and_then(|s| s.iter().find(|s| s["id"] == run["sheetId"]));
                if !is_current()
                    || !run["sheetId"].is_string()
                    || project["id"] != project_id
                    || expected_revision > 9_007_199_254_740_991
                    || local_revision(&project) != expected_revision
                    || migrated
                    || project["schemaVersion"] != 3
                    || !sheet.is_some_and(|s| same_value(&run["inputSnapshot"], s))
                    || project["sheets"].as_array().is_none_or(|s| {
                        s.iter()
                            .any(|s| !pf_domain::validate_hierarchy_value(s).is_valid)
                    })
                {
                    return Err(
                        "Лист изменился перед сохранением снимка. Повторите сохранение.".into(),
                    );
                }
                let mut run = run.clone();
                if let Some(a) = run.get_mut("analysis") {
                    *a = crate::api::compact_analysis(a.take());
                }
                tx.object_store("draftRuns")
                    .map_err(error)?
                    .add(&js(&json!({"ownerKey":owner,"id":id,"run":run}))?)
                    .map_err(error)?;
                Ok(())
            }
            .await;
            if let Err(e) = result {
                let _ = tx.abort();
                let _ = completion.finish().await;
                return Err(e);
            }
            completion.finish().await
        }
        pub async fn list_runs(&self, owner: &str) -> Result<Vec<Value>, String> {
            let tx = transaction(&self.db, &["draftRuns"], false)?;
            let completion = Completion::new(&tx);
            let result = owner_records(&tx, "draftRuns", owner)
                .await?
                .iter()
                .map(|r| value(&get(&r, "run")?, RecordPart::Run))
                .collect();
            completion.finish().await?;
            result
        }
    }

    pub async fn read_offline_identity() -> Result<Option<Value>, String> {
        let db = open_database("process-factory-offline-identity", true).await?;
        let tx = transaction(&db, &["identity"], false)?;
        let completion = Completion::new(&tx);
        let raw = request(
            tx.object_store("identity")
                .map_err(error)?
                .get(&"current".into())
                .map_err(error)?,
        )
        .await?;
        completion.finish().await?;
        db.close();
        if raw.is_undefined() {
            return Ok(None);
        }
        let record = value(&raw, RecordPart::Strict).unwrap_or(Value::Null);
        let valid = record.as_object().is_some_and(|r| r.len() == 2)
            && record["schemaVersion"] == 1
            && record["profile"].as_object().is_some_and(|p| p.len() == 6);
        let profile = if valid {
            validated_offline_profile(&record["profile"])
        } else {
            None
        };
        if profile.is_none() {
            clear_offline_identity().await?;
        }
        Ok(profile)
    }
    pub async fn write_offline_identity(profile: &Value) -> Result<(), String> {
        let profile = validated_offline_profile(profile)
            .ok_or("Некорректный локальный профиль владельца.")?;
        let db = open_database("process-factory-offline-identity", true).await?;
        let tx = transaction(&db, &["identity"], true)?;
        let completion = Completion::new(&tx);
        tx.object_store("identity")
            .map_err(error)?
            .put_with_key(
                &js(&json!({"schemaVersion":1,"profile":profile}))?,
                &"current".into(),
            )
            .map_err(error)?;
        let result = completion.finish().await;
        db.close();
        result
    }
    pub async fn clear_offline_identity() -> Result<(), String> {
        let db = open_database("process-factory-offline-identity", true).await?;
        let tx = transaction(&db, &["identity"], true)?;
        let completion = Completion::new(&tx);
        tx.object_store("identity")
            .map_err(error)?
            .delete(&"current".into())
            .map_err(error)?;
        let result = completion.finish().await;
        db.close();
        result
    }
}
#[cfg(target_arch = "wasm32")]
pub use browser::*;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owners_are_scoped_by_team_and_user() {
        assert_eq!(owner_key("t", "u").unwrap(), "user:t:u");
        assert!(owner_key("t:other", "u").is_err());
        assert!(assert_ownership("user:t:u", &json!({"teamId":"t"})).is_ok());
        assert!(assert_ownership("guest", &json!({"teamId":"t"})).is_err());
        assert!(assert_ownership("user:t", &json!({"teamId":"t"})).is_err());
    }
    #[test]
    fn profile_storage_strips_credentials_and_rejects_invalid_roles() {
        let mut profile = json!({"id":"u","login":"l","team_id":"t","team_code":"c","team_title":"Team","role":"analyst","access_token":"secret"});
        assert!(
            validated_offline_profile(&profile)
                .unwrap()
                .get("access_token")
                .is_none()
        );
        profile["role"] = json!("admin");
        assert!(validated_offline_profile(&profile).is_none());
    }
    #[test]
    fn preview_distinguishes_unseen_deleted_and_changed_cards() {
        let op = json!({"kind":"SAVE_LOSS","lossId":"a"});
        let remote = json!({"losses":[{"id":"a","version":3},{"id":"b","version":7}]});
        assert!(verify_preview(&op, Some(&remote["losses"][0]), &remote).is_ok());
        assert!(verify_preview(&op, Some(&json!({"id":"a","version":2})), &remote).is_err());
        let deleted = json!({"losses":[]});
        assert!(verify_preview(&op, None, &deleted).is_err());
        assert!(verify_preview(&op, Some(&Value::Null), &deleted).is_ok());
        assert!(verify_preview(&op, Some(&Value::Null), &remote).is_err());
    }
    #[test]
    fn import_normalizes_an_absent_journal_but_never_drops_invalid_entries() {
        let mut v = json!(pf_domain::create_empty_project("p", "guest", "demo", "now"));
        v.as_object_mut().unwrap().remove("losses");
        for guest in [true, false] {
            let imported = import_project_json(&v.to_string(), guest).unwrap();
            assert_eq!(imported["losses"], json!([]));
        }
        v["losses"] = json!({"legacy": {"observation": "Сохранить"}});
        assert!(
            import_project_json(&v.to_string(), true)
                .unwrap_err()
                .contains("журнал")
        );
    }

    #[test]
    fn guest_import_checks_canonical_size_after_replacing_identity() {
        let mut v = json!(pf_domain::create_empty_project(
            "12345678-1234-1234-1234-123456789012",
            "guest",
            "демо",
            "2026-12-30T00:00:00.000Z"
        ));
        v["padding"] = json!("");
        let n = MAX_DOCUMENT_BYTES - canonical_json_bytes(&v).unwrap();
        v["padding"] = json!("x".repeat(n));
        assert!(import_project_json(&v.to_string(), false).is_ok());
        v["id"] = json!("p");
        v["teamId"] = json!("other-team");
        v["syncMetadata"] = json!({"localRevision": 7, "serverVersion": 1, "syncState":"synced", "lastSyncedAt":null});
        assert!(
            import_project_json(&v.to_string(), false)
                .unwrap_err()
                .contains("2 000 000")
        );
        let guest = import_project_json(&serde_json::to_string_pretty(&v).unwrap(), true).unwrap();
        assert_eq!(canonical_json_bytes(&guest).unwrap(), MAX_DOCUMENT_BYTES);
        assert!(guest.get("syncMetadata").is_none());
        v["padding"] = json!("x".repeat(n + 1));
        assert!(
            import_project_json(&v.to_string(), true)
                .unwrap_err()
                .contains("2 000 000")
        );
    }
    #[test]
    fn import_rejects_numeric_overflow() {
        assert!(
            import_project_json(r#"{"x":1e400}"#, true)
                .unwrap_err()
                .contains("JSON")
        );
    }
    #[test]
    fn byte_guard_counts_utf8_and_structural_spaces_only() {
        assert_eq!(
            canonical_json_bytes(&json!({"x":"а,:\"","y":[1,2]})).unwrap(),
            "{\"x\": \"а,:\\\"\", \"y\": [1, 2]}".len()
        );
    }
    #[test]
    fn export_removes_only_local_sync_sidecar() {
        let doc = json!({"custom":{"draft":null},"syncMetadata":{"localRevision":9}});
        let exported: Value = serde_json::from_str(&export_project_json(&doc).unwrap()).unwrap();
        assert_eq!(exported, json!({"custom":{"draft":null}}));
        assert!(doc.get("syncMetadata").is_some());
    }
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            a.as_f64().map(f64::to_bits) == b.as_f64().map(f64::to_bits)
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_value(x, y))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|b| same_value(v, b)))
        }
        _ => a == b,
    }
}

#[cfg(any(test, target_arch = "wasm32"))]
mod queue {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    const LIMIT: u64 = 9_007_199_254_740_991;
    pub const STALE: &str = "Проект изменился. Откройте актуальную локальную версию.";
    pub const INVALID: &str = "Повреждена очередь синхронизации.";
    pub enum WriteMode {
        Create,
        Update,
    }
    #[derive(Debug, Clone, PartialEq)]
    pub struct State {
        pub doc: Value,
        pub ops: Vec<Value>,
        pub generations: Value,
    }
    // Coalescing can make a graph update newer than a card on a new sheet.
    // Delete obsolete cards before removing their sheets.
    pub fn order_operations(ops: &mut [Value]) {
        let phase = |op: &Value| match op["kind"].as_str() {
            Some("DELETE_LOSS") => 0,
            Some("UPDATE_PROJECT") => 1,
            _ => 2,
        };
        ops.sort_by(|a, b| {
            a["projectId"]
                .as_str()
                .cmp(&b["projectId"].as_str())
                .then_with(|| phase(a).cmp(&phase(b)))
                .then_with(|| {
                    a["localRevision"]
                        .as_u64()
                        .cmp(&b["localRevision"].as_u64())
                })
                .then_with(|| a["key"].as_str().cmp(&b["key"].as_str()))
        });
    }
    const GRAPH_FIELDS: [&str; 5] = [
        "name",
        "schemaVersion",
        "activeSheetId",
        "compareBaselineSheetId",
        "sheets",
    ];
    fn same_loss(a: &Value, b: &Value) -> bool {
        let (Some(left), Some(right)) = (a.as_object(), b.as_object()) else {
            return false;
        };
        left.keys()
            .chain(right.keys())
            .filter(|k| !matches!(k.as_str(), "version" | "updatedAt"))
            .all(|k| match (left.get(k), right.get(k)) {
                (Some(x), Some(y)) => same_value(x, y),
                _ => false,
            })
    }
    fn same_cards(a: &Value, b: &Value) -> Result<bool, String> {
        let left = losses(a)?;
        let right = losses(b)?;
        Ok(left.len() == right.len()
            && left
                .iter()
                .all(|(id, l)| right.get(id).is_some_and(|r| same_loss(l, r))))
    }
    pub fn losses(doc: &Value) -> Result<BTreeMap<&str, &Value>, String> {
        let mut map = BTreeMap::new();
        for l in doc["losses"].as_array().ok_or("Не найден журнал потерь.")? {
            if map.insert(l["id"].as_str().ok_or(INVALID)?, l).is_some() {
                return Err(INVALID.into());
            }
        }
        Ok(map)
    }
    pub fn operation(owner: &str, op: &Value) -> Result<(), String> {
        if op["ownerKey"] != owner
            || ["projectId", "key", "idempotencyKey"]
                .iter()
                .any(|k| op[k].as_str().is_none_or(str::is_empty))
            || !matches!(op["status"].as_str(), Some("pending" | "conflict"))
            || !matches!(op["localRevision"].as_u64(), Some(0..=LIMIT))
            || !op
                .get("expectedServerVersion")
                .is_some_and(|v| v.is_null() || matches!(v.as_u64(), Some(1..=LIMIT)))
        {
            return Err(INVALID.into());
        }
        match op["kind"].as_str() {
            Some("UPDATE_PROJECT") => Ok(()),
            Some("SAVE_LOSS" | "DELETE_LOSS")
                if op["lossId"].is_string()
                    && (op["kind"] == "DELETE_LOSS" || op["loss"]["id"] == op["lossId"]) =>
            {
                Ok(())
            }
            _ => Err(INVALID.into()),
        }
    }
    impl State {
        // Recheck after every await: another save may have changed the dependencies.
        pub fn ready(&self, queued: &Value) -> Option<usize> {
            let i = self.ops.iter().position(|op| {
                op["key"] == queued["key"]
                    && op["kind"] == queued["kind"]
                    && op["status"] == "pending"
            })?;
            let op = &self.ops[i];
            if (op["kind"] == "UPDATE_PROJECT"
                && self.ops.iter().any(|o| o["kind"] == "DELETE_LOSS"))
                || (op["kind"] == "SAVE_LOSS"
                    && op["expectedServerVersion"].is_null()
                    && self.ops.iter().any(|o| o["kind"] == "UPDATE_PROJECT"))
            {
                return None;
            }
            Some(i)
        }

        pub fn bump(&mut self, id: &str) -> Result<(), String> {
            let n = self.generations[id].as_u64().unwrap_or(0);
            if n >= LIMIT {
                return Err(INVALID.into());
            }
            self.generations[id] = json!(n + 1);
            Ok(())
        }
        pub fn status(&mut self) {
            self.doc["syncMetadata"]["syncState"] =
                json!(if self.ops.iter().any(|op| op["status"] == "conflict") {
                    "conflict"
                } else if self.ops.is_empty() {
                    "synced"
                } else {
                    "pending"
                });
        }
        fn upsert(
            &mut self,
            owner: &str,
            key: String,
            kind: &str,
            base: &Value,
            loss: Option<(&str, Option<&Value>)>,
        ) {
            let old = self
                .ops
                .iter()
                .position(|o| o["key"] == key)
                .map(|i| self.ops.remove(i));
            if kind == "DELETE_LOSS"
                && base.is_null()
                && old.as_ref().is_none_or(|o| {
                    o["kind"] == "SAVE_LOSS"
                        && o["expectedServerVersion"].is_null()
                        && o["submitted"] == false
                })
            {
                return;
            }
            let mut op=old.unwrap_or_else(||json!({"key":key,"ownerKey":owner,"projectId":self.doc["id"],"status":"pending","expectedServerVersion":base,"submitted":false}));
            op["kind"] = json!(kind);
            op["localRevision"] = json!(local_revision(&self.doc));
            op["idempotencyKey"] = json!(uuid::Uuid::new_v4());
            if let Some((id, next)) = loss {
                op["lossId"] = json!(id);
                if let Some(l) = next {
                    op["loss"] = l.clone()
                } else {
                    op.as_object_mut().unwrap().remove("loss");
                    op["status"] = json!("pending");
                }
            }
            self.ops.push(op);
        }
        pub fn save(
            &mut self,
            owner: &str,
            mut next: Value,
            queue: bool,
            mode: WriteMode,
        ) -> Result<(), String> {
            let id = next["id"].as_str().ok_or(INVALID)?.to_owned();
            let revision = local_revision(&next);
            if !matches!(
                next["syncMetadata"]["localRevision"].as_u64(),
                Some(0..=LIMIT)
            ) {
                return Err(STALE.into());
            }
            match mode {
                WriteMode::Create if !self.doc.is_null() || !self.ops.is_empty() => {
                    return Err(STALE.into());
                }
                WriteMode::Update if self.doc.is_null() => return Err(STALE.into()),
                _ => {}
            }
            if !self.doc.is_null() {
                if !queue && owner != "guest" {
                    return Err(STALE.into());
                }
                if revision != local_revision(&self.doc) + 1 {
                    return Err(STALE.into());
                }
                if owner != "guest" {
                    // The UI can still hold the pre-ack version of a just-saved card.
                    // Preserve its confirmed version even when the next edit is a graph edit.
                    let previous = losses(&self.doc)?;
                    for loss in next["losses"].as_array_mut().ok_or(INVALID)? {
                        if let Some(old) = previous.get(loss["id"].as_str().ok_or(INVALID)?) {
                            for key in ["version", "updatedAt"] {
                                if let Some(v) = old.get(key) {
                                    loss[key] = v.clone();
                                }
                            }
                        }
                    }
                    next["version"] = self.doc["version"].clone();
                    next["syncMetadata"]["serverVersion"] = self.doc["syncMetadata"]
                        .get("serverVersion")
                        .unwrap_or(&self.doc["version"])
                        .clone();
                }
            }
            let old = std::mem::replace(&mut self.doc, next);
            let old_losses = if old.is_null() {
                BTreeMap::new()
            } else {
                losses(&old)?
            };
            let new_doc = self.doc.clone();
            let new_losses = losses(&new_doc)?;
            if queue
                && owner != "guest"
                && (old.is_null()
                    || GRAPH_FIELDS
                        .iter()
                        .any(|k| !same_value(&old[k], &new_doc[k])))
            {
                self.upsert(
                    owner,
                    format!("project:{id}"),
                    "UPDATE_PROJECT",
                    &new_doc["syncMetadata"]["serverVersion"],
                    None,
                );
            }
            if !old.is_null() {
                for loss_id in old_losses
                    .keys()
                    .chain(new_losses.keys())
                    .copied()
                    .collect::<BTreeSet<_>>()
                {
                    let before = old_losses.get(loss_id).copied();
                    let after = new_losses.get(loss_id).copied();
                    if matches!((before,after),(Some(a),Some(b)) if same_value(a,b)) {
                        continue;
                    }
                    self.bump(loss_id)?;
                    if queue && owner != "guest" {
                        self.upsert(
                            owner,
                            format!("loss:{id}:{loss_id}"),
                            if after.is_some() {
                                "SAVE_LOSS"
                            } else {
                                "DELETE_LOSS"
                            },
                            before.map(|l| &l["version"]).unwrap_or(&Value::Null),
                            Some((loss_id, after)),
                        );
                    }
                }
            }
            if owner != "guest" {
                self.status();
            }
            Ok(())
        }
        pub fn reconcile(&mut self, server: &Value, sent: &Self) -> Result<(), String> {
            let local = losses(&self.doc)?;
            let initial = losses(&sent.doc)?;
            let remote = losses(server)?;
            let mut merged = Vec::new();
            for id in remote
                .keys()
                .chain(local.keys())
                .copied()
                .chain(self.ops.iter().filter_map(|o| o["lossId"].as_str()))
                .collect::<BTreeSet<_>>()
            {
                let current = local.get(id);
                let incoming = remote.get(id);
                let pending = self.ops.iter().find(|o| o["lossId"] == id);
                if pending.is_some_and(|o| o["kind"] == "DELETE_LOSS") {
                    continue;
                }
                let protected = pending.is_some()
                    || sent.ops.iter().any(|o| o["lossId"] == id)
                    || self.generations[id] != sent.generations[id]
                    || current != initial.get(id)
                    || matches!((current,incoming),(Some(a),Some(b)) if a["version"].as_u64().is_some()&&a["version"].as_u64()>=b["version"].as_u64());
                if let Some(op) = pending.filter(|o| o["kind"] == "SAVE_LOSS") {
                    merged.push(op["loss"].clone());
                } else if let Some(loss) = if protected { current } else { incoming } {
                    merged.push((*loss).clone())
                }
            }
            self.doc["losses"] = Value::Array(merged);
            Ok(())
        }
        pub fn finish(
            &mut self,
            sent: &Self,
            op: &Value,
            response: Result<Value, crate::api::ApiError>,
        ) -> Result<(), String> {
            let Some(i) = self
                .ops
                .iter()
                .position(|o| o["key"] == op["key"] && o["status"] == "pending")
            else {
                return Ok(());
            };
            let current = &self.ops[i];
            let exact = current == op;
            let rebase = !exact
                && current["localRevision"].as_u64() > op["localRevision"].as_u64()
                && current["expectedServerVersion"] == op["expectedServerVersion"];
            if !exact && !rebase {
                return Ok(());
            }
            let server = match response {
                Ok(v) => v,
                Err(e) => {
                    if rebase && current["kind"] != op["kind"] {
                        return Ok(());
                    }
                    if e.status == 409
                        || (e.status == 404
                            && op["kind"] == "SAVE_LOSS"
                            && !op["expectedServerVersion"].is_null())
                    {
                        self.ops[i]["status"] = json!("conflict");
                        if let Some(meta) = e.meta {
                            self.ops[i]["serverVersion"] = meta["server_version"].clone();
                            self.ops[i]["serverUpdatedAt"] = meta["server_updated_at"].clone();
                            if op["kind"] == "UPDATE_PROJECT" {
                                self.doc["syncMetadata"]["conflictServerVersion"] =
                                    meta["server_version"].clone();
                                self.doc["syncMetadata"]["conflictServerUpdatedAt"] =
                                    meta["server_updated_at"].clone();
                            }
                        }
                        self.status();
                    } else if e.status == 0 && !self.ops.iter().any(|o| o["status"] == "conflict") {
                        self.doc["syncMetadata"]["syncState"] = json!("offline");
                    }
                    return Ok(());
                }
            };
            let mut content_changed = false;
            if op["kind"] == "UPDATE_PROJECT" {
                if server["id"] != self.doc["id"]
                    || server["teamId"] != self.doc["teamId"]
                    || server["version"].as_u64() < self.doc["version"].as_u64()
                    || server["version"].as_u64()
                        < self.doc["syncMetadata"]["serverVersion"].as_u64()
                {
                    return Err(STALE.into());
                }
                let previous = json!({"losses":self.doc["losses"]});
                self.reconcile(&server, sent)?;
                content_changed = !same_cards(&previous, &self.doc)?;
                if exact && local_revision(&self.doc) == local_revision(&sent.doc) {
                    content_changed |= GRAPH_FIELDS
                        .iter()
                        .any(|k| !same_value(&self.doc[k], &server[k]));
                    let mut next = server.clone();
                    next["losses"] = self.doc["losses"].take();
                    next["syncMetadata"] = self.doc["syncMetadata"].take();
                    self.doc = next;
                }
                self.doc["version"] = server["version"].clone();
                self.doc["updatedAt"] = server["updatedAt"].clone();
                self.doc["syncMetadata"]["serverVersion"] = server["version"].clone();
            } else if op["kind"] == "SAVE_LOSS" {
                if server["id"] != op["lossId"]
                    || server["sheetId"] != op["loss"]["sheetId"]
                    || server["version"].as_u64() < op["expectedServerVersion"].as_u64()
                {
                    return Err(INVALID.into());
                }
                if exact {
                    let id = op["lossId"].as_str().ok_or(INVALID)?;
                    if self.generations[id] != sent.generations[id] {
                        return Err(STALE.into());
                    }
                    content_changed = !same_loss(&op["loss"], &server);
                    self.replace_loss(id, Some(server.clone()))?;
                }
            }
            if content_changed {
                let revision = local_revision(&self.doc);
                if revision >= LIMIT {
                    return Err(STALE.into());
                }
                self.doc["syncMetadata"]["localRevision"] = json!(revision + 1);
            }
            if exact {
                self.ops.remove(i);
            } else if op["kind"] == "DELETE_LOSS" {
                if self.ops[i]["kind"] == "SAVE_LOSS" {
                    self.ops[i]["expectedServerVersion"] = Value::Null;
                    self.ops[i]["submitted"] = json!(false);
                }
            } else {
                self.ops[i]["expectedServerVersion"] = server["version"].clone();
            }
            self.status();
            Ok(())
        }
        pub fn resolve(
            &mut self,
            op: &Value,
            strategy: &str,
            server: &Value,
        ) -> Result<(), String> {
            if op["status"] != "conflict"
                || !self.ops.contains(op)
                || self.doc["id"] != server["id"]
                || self.doc["teamId"] != server["teamId"]
                || local_revision(&self.doc) >= LIMIT
            {
                return Err(STALE.into());
            }
            let sent = self.clone();
            let revision = local_revision(&self.doc) + 1;
            let mut pending = op.clone();
            let fields = pending.as_object_mut().ok_or(INVALID)?;
            fields.remove("serverVersion");
            fields.remove("serverUpdatedAt");
            pending["status"] = json!("pending");
            pending["localRevision"] = json!(revision);
            pending["idempotencyKey"] = json!(uuid::Uuid::new_v4());
            if op["kind"] == "UPDATE_PROJECT" {
                let mut next = server.clone();
                match strategy {
                    "server" => {}
                    "overwrite" => {
                        next = self.doc.clone();
                        next["version"] = server["version"].clone();
                        next["updatedAt"] = server["updatedAt"].clone();
                    }
                    "copy" => {
                        let mut sheet = self.doc["sheets"]
                            .as_array()
                            .and_then(|a| a.iter().find(|v| v["id"] == self.doc["activeSheetId"]))
                            .ok_or(STALE)?
                            .clone();
                        let source = sheet["id"].clone();
                        let id = json!(uuid::Uuid::new_v4());
                        sheet["id"] = id.clone();
                        sheet["name"] = json!(format!(
                            "{} (локальная копия)",
                            sheet["name"].as_str().ok_or(STALE)?
                        ));
                        for node in sheet["nodes"].as_array_mut().ok_or(STALE)? {
                            if node["refSheetId"] == source {
                                node["refSheetId"] = id.clone();
                            }
                        }
                        let sheets = next["sheets"].as_array_mut().ok_or(STALE)?;
                        if sheets.len() >= 30 {
                            return Err("В проекте уже 30 листов.".into());
                        }
                        sheets.push(sheet);
                        next["activeSheetId"] = id;
                    }
                    _ => return Err(INVALID.into()),
                }
                // Plan every move before touching the outbox. A queued creation with
                // an uncertain POST may already exist, so never change its target.
                let remote = losses(server)?;
                let sheets = next["sheets"].as_array().ok_or(INVALID)?;
                let mut moves = Vec::new();
                for (index, card) in self
                    .ops
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| o["kind"] == "SAVE_LOSS")
                {
                    let id = card["lossId"].as_str().ok_or(INVALID)?;
                    let source = &card["loss"]["sheetId"];
                    if strategy == "copy"
                        && source == &self.doc["activeSheetId"]
                        && card["expectedServerVersion"].is_null()
                        && card["submitted"] == false
                        && !remote.contains_key(id)
                    {
                        moves.push((index, id.to_owned()));
                    } else if !sheets.iter().any(|sheet| &sheet["id"] == source) {
                        return Err("После этого выбора карточка из очереди останется без листа. Сохраните лист с карточкой в проекте.".into());
                    }
                }
                for (index, id) in moves {
                    self.bump(&id)?;
                    let card = &mut self.ops[index];
                    card["loss"]["sheetId"] = next["activeSheetId"].clone();
                    card["localRevision"] = json!(revision);
                    card["idempotencyKey"] = json!(uuid::Uuid::new_v4());
                }
                self.reconcile(server, &sent)?;
                for id in losses(&sent.doc)?
                    .keys()
                    .chain(losses(server)?.keys())
                    .copied()
                    .chain(
                        sent.generations
                            .as_object()
                            .ok_or(INVALID)?
                            .keys()
                            .map(String::as_str),
                    )
                    .collect::<BTreeSet<_>>()
                {
                    if !self.ops.iter().any(|o| o["lossId"] == id) {
                        self.bump(id)?;
                    }
                }
                next["losses"] = self.doc["losses"].take();
                next["syncMetadata"] = json!({"serverVersion":server["version"]});
                self.doc = next;
                pending["expectedServerVersion"] = server["version"].clone();
            } else {
                let id = op["lossId"].as_str().ok_or(INVALID)?;
                let remote = losses(server)?.get(id).copied();
                let mut loss = op["loss"].clone();
                match strategy {
                    "server" => self.replace_loss(id, remote.cloned())?,
                    "overwrite" if remote.is_some_and(|l| l["sheetId"] == loss["sheetId"]) => {
                        let existing = remote.ok_or(STALE)?;
                        loss["version"] = existing["version"].clone();
                        loss["updatedAt"] = existing["updatedAt"].clone();
                        pending["expectedServerVersion"] = existing["version"].clone();
                    }
                    "recreate"
                        if remote.is_none()
                            && server["sheets"]
                                .as_array()
                                .is_some_and(|s| s.iter().any(|v| v["id"] == loss["sheetId"])) =>
                    {
                        let fields = loss.as_object_mut().ok_or(STALE)?;
                        fields.remove("version");
                        fields.remove("updatedAt");
                        pending["submitted"] = json!(false);
                        pending["expectedServerVersion"] = Value::Null;
                    }
                    _ => return Err(
                        "Проверьте лист и наличие карточки на сервере перед разрешением конфликта."
                            .into(),
                    ),
                }
                if strategy != "server" {
                    pending["loss"] = loss.clone();
                    self.replace_loss(id, Some(loss))?;
                }
                self.bump(id)?;
            }
            self.ops.retain(|o| o != op);
            if strategy != "server" {
                self.ops.push(pending)
            }
            self.doc["syncMetadata"]["localRevision"] = json!(revision);
            self.status();
            Ok(())
        }
        fn replace_loss(&mut self, id: &str, loss: Option<Value>) -> Result<(), String> {
            let entries = self.doc["losses"].as_array_mut().ok_or(INVALID)?;
            entries.retain(|l| l["id"] != id);
            if let Some(l) = loss {
                entries.push(l)
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod sync_tests {
    use super::{queue::*, *};
    #[test]
    fn recent_projects_are_isolated_by_team_user_and_guest() {
        let keys =
            ["guest", "user:a:u", "user:b:u", "user:a:v"].map(|owner| recent_key(owner).unwrap());
        assert_eq!(std::collections::BTreeSet::from(keys).len(), 4);
        for invalid in ["", "guest:a", "user::u", "user:a:", "user:a:u:x"] {
            assert!(recent_key(invalid).is_none());
        }
    }
    const OWNER: &str = "user:t:u";
    fn state() -> State {
        State {
            doc: json!({"id":"p","teamId":"t","name":"A","version":1,"sheets":[{"id":"s","name":"Start","nodes":[{"refSheetId":"s"}]}],"activeSheetId":"s","losses":[],"syncMetadata":{"localRevision":0,"serverVersion":1,"syncState":"synced"}}),
            ops: vec![],
            generations: json!({}),
        }
    }
    fn edit(s: &mut State, key: &str, v: Value) {
        let mut doc = s.doc.clone();
        doc[key] = v;
        doc["syncMetadata"]["localRevision"] = json!(local_revision(&s.doc) + 1);
        s.save(OWNER, doc, true, WriteMode::Update).unwrap();
        for op in &s.ops {
            operation(OWNER, op).unwrap();
            assert!(operation("user:t:other", op).is_err())
        }
    }
    #[test]
    fn size_guard_counts_python_exponents_on_javascript_wire() {
        for (n, size) in [
            (-0., 1),
            (1e20, 21),
            (1e-7, 5),
            (1e-6, 5),
            (1e-5, 5),
            (1e-4, 6),
            (1.23e-6, 8),
            (-1.25e-7, 9),
            (1e21, 5),
            (1.23e21, 8),
            (f64::MAX, 23),
            (f64::from_bits(1), 6),
        ] {
            assert_eq!(canonical_json_bytes(&json!(n)).unwrap(), size, "{n}");
        }
    }
    #[test]
    fn stale_guest_tab_cannot_recreate_deleted_project_or_overwrite_by_create() {
        let mut s = state();
        let mut project = s.doc.take();
        project["teamId"] = Value::Null;
        let empty = s.clone();
        s.save("guest", project.clone(), false, WriteMode::Create)
            .unwrap();
        let created = s.clone();
        project["syncMetadata"]["localRevision"] = json!(1);
        assert_eq!(
            s.save("guest", project.clone(), false, WriteMode::Create)
                .unwrap_err(),
            STALE
        );
        assert_eq!(s, created);
        s.doc = Value::Null;
        assert_eq!(
            s.save("guest", project, false, WriteMode::Update)
                .unwrap_err(),
            STALE
        );
        assert_eq!(s, empty);
    }
    #[test]
    fn uncertain_create_keeps_compensating_delete() {
        for submitted in [Some(false), Some(true), None] {
            let mut s = state();
            edit(&mut s, "losses", json!([{"id":"l"}]));
            assert_eq!(s.ops.len(), 1);
            assert_eq!(s.ops[0]["kind"], "SAVE_LOSS");
            if let Some(v) = submitted {
                s.ops[0]["submitted"] = json!(v)
            } else {
                s.ops[0].as_object_mut().unwrap().remove("submitted");
            }
            edit(&mut s, "losses", json!([]));
            assert_eq!(s.generations["l"], 2);
            if submitted == Some(false) {
                assert!(s.ops.is_empty())
            } else {
                assert_eq!(s.ops[0]["kind"], "DELETE_LOSS");
            }
        }
    }
    #[test]
    fn coalesced_graph_goes_after_deletes_and_before_new_cards() {
        let mut s = state();
        s.doc["losses"] = json!([{"id":"previous","sheetId":"s","version":1}]);
        edit(&mut s, "sheets", json!([{"id":"s"},{"id":"new"}]));
        edit(
            &mut s,
            "losses",
            json!([{"id":"previous","sheetId":"s","version":1},{"id":"new-card","sheetId":"new"}]),
        );
        edit(&mut s, "name", json!("Edited again"));
        edit(&mut s, "losses", json!([{"id":"new-card","sheetId":"new"}]));
        let mut ordered = s.ops.clone();
        let mut other = ordered[0].clone();
        other["projectId"] = json!("z");
        ordered.insert(0, other);
        order_operations(&mut ordered);
        assert_eq!(ordered[3]["projectId"], "z");
        assert_eq!(ordered[0]["kind"], "DELETE_LOSS");
        assert_eq!(ordered[1]["kind"], "UPDATE_PROJECT");
        assert_eq!(ordered[2]["kind"], "SAVE_LOSS");
        assert_eq!(s.ready(&ordered[1]), None);
        assert_eq!(s.ready(&ordered[2]), None);
        for op in &ordered[..3] {
            let i = s.ready(op).unwrap();
            s.ops.remove(i);
        }
    }
    #[test]
    fn remote_card_changes_invalidate_stale_graph_edits() {
        for incoming in [
            json!([{"id":"l","version":2,"note":"theirs"}]),
            json!([]),
            json!([{"id":"l","version":1},{"id":"new","version":1}]),
        ] {
            let mut s = state();
            s.doc["losses"] = json!([{"id":"l","version":1}]);
            edit(&mut s, "name", json!("B"));
            let sent = s.clone();
            let mut server = sent.doc.clone();
            server["version"] = json!(2);
            server["losses"] = incoming.clone();
            s.finish(&sent, &sent.ops[0], Ok(server)).unwrap();
            assert_eq!(local_revision(&s.doc), 2);
            let mut stale = sent.doc;
            stale["name"] = json!("C");
            stale["syncMetadata"]["localRevision"] = json!(2);
            assert_eq!(
                s.save(OWNER, stale, true, WriteMode::Update).unwrap_err(),
                STALE
            );
            assert_eq!(s.doc["losses"], incoming);
            assert!(s.ops.is_empty());
        }
    }
    #[test]
    fn ack_metadata_alone_preserves_revision_and_prevents_duplicate_posts() {
        let mut s = state();
        edit(&mut s, "losses", json!([{"id":"l","sheetId":"s"}]));
        let sent = s.clone();
        let remote = json!({"id":"l","sheetId":"s","version":1,"updatedAt":"now"});
        s.finish(&sent, &sent.ops[0], Ok(remote.clone())).unwrap();
        assert_eq!(local_revision(&s.doc), 1);
        let mut next = sent.doc;
        next["name"] = json!("B");
        next["syncMetadata"]["localRevision"] = json!(2);
        s.save(OWNER, next, true, WriteMode::Update).unwrap();
        assert_eq!(s.doc["losses"][0], remote);
        assert_eq!(s.ops.len(), 1);
        assert_eq!(s.ops[0]["kind"], "UPDATE_PROJECT");
    }
    #[test]
    fn late_project_ack_rebases_without_dropping_local_changes() {
        let mut s = state();
        edit(&mut s, "name", json!("B"));
        let request = s.clone();
        edit(&mut s, "name", json!("C"));
        let mut remote = request.doc.clone();
        remote["version"] = json!(2);
        s.finish(&request, &request.ops[0], Ok(remote)).unwrap();
        assert_eq!(s.doc["name"], "C");
        assert_eq!(s.ops.len(), 1);
        assert_eq!(s.ops[0]["expectedServerVersion"], 2);
        let mut stale = request.doc;
        stale["name"] = json!("D");
        assert!(s.save(OWNER, stale, true, WriteMode::Update).is_err());
    }
    #[test]
    fn generation_protects_deletions_after_outbox_drains() {
        let mut s = state();
        s.doc["losses"] = json!([{"id":"l","version":1}]);
        edit(&mut s, "name", json!("B"));
        let sent = s.clone();
        edit(&mut s, "losses", json!([]));
        let deletion = s.clone();
        s.finish(&deletion, &deletion.ops[1], Ok(Value::Null))
            .unwrap();
        s.finish(&sent, &sent.ops[0], Ok(sent.doc.clone())).unwrap();
        assert_eq!(s.doc["losses"], json!([]));
        assert!(s.ops.is_empty());
    }
    #[test]
    fn conflict_retains_base_and_copies_local_sheet_with_new_reference() {
        let mut s = state();
        edit(&mut s, "name", json!("B"));
        let sent = s.clone();
        edit(&mut s, "name", json!("C"));
        s.finish(
            &sent,
            &sent.ops[0],
            Err(crate::api::decode_error(
                409,
                json!({"meta":{"server_version":3}}),
            )),
        )
        .unwrap();
        assert_eq!(s.ops[0]["expectedServerVersion"], 1);
        assert_eq!(s.ops[0]["serverVersion"], 3);
        assert_eq!(s.doc["syncMetadata"]["syncState"], "conflict");
        let mut remote = state().doc;
        remote["version"] = json!(3);
        let op = s.ops[0].clone();
        s.resolve(&op, "copy", &remote).unwrap();
        assert_ne!(s.doc["activeSheetId"], "s");
        assert_eq!(
            s.doc["sheets"][1]["nodes"][0]["refSheetId"],
            s.doc["activeSheetId"]
        );
        assert_eq!(s.ops[0]["expectedServerVersion"], 3);
        assert!(s.resolve(&op, "server", &remote).is_err());
    }
    #[test]
    fn graph_resolution_retargets_only_known_unsent_creations_atomically() {
        let mut s = state();
        let server = s.doc.clone();
        edit(
            &mut s,
            "sheets",
            json!([{"id":"s"},{"id":"local","name":"New","nodes":[]}]),
        );
        edit(&mut s, "activeSheetId", json!("local"));
        edit(&mut s, "losses", json!([{"id":"l","sheetId":"local"}]));
        s.ops[0]["status"] = json!("conflict");
        let graph = s.ops[0].clone();
        let original = s.clone();
        assert!(s.resolve(&graph, "server", &server).is_err());
        assert_eq!(s, original);
        for submitted in [json!(true), Value::Null] {
            let mut uncertain = s.clone();
            uncertain.ops[1]["submitted"] = submitted;
            assert!(uncertain.resolve(&graph, "copy", &server).is_err());
        }
        let mut other = s.clone();
        other.doc["activeSheetId"] = json!("s");
        assert!(other.resolve(&graph, "copy", &server).is_err());
        s.resolve(&graph, "copy", &server).unwrap();
        assert_ne!(s.doc["activeSheetId"], "local");
        assert_eq!(s.doc["losses"][0]["sheetId"], s.doc["activeSheetId"]);
        assert_eq!(s.ops[0]["loss"], s.doc["losses"][0]);
        assert_ne!(
            s.ops[0]["idempotencyKey"],
            original.ops[1]["idempotencyKey"]
        );
        assert_eq!(s.generations["l"], 2);
        assert!(s.ready(&s.ops[0]).is_none());
    }
    #[test]
    fn lost_update_cannot_recreate_without_explicit_strategy() {
        let mut s = state();
        s.doc["losses"] = json!([{"id":"l","sheetId":"s","version":1}]);
        edit(
            &mut s,
            "losses",
            json!([{"id":"l","sheetId":"s","version":1,"note":"changed"}]),
        );
        let sent = s.clone();
        s.finish(
            &sent,
            &sent.ops[0],
            Err(crate::api::decode_error(404, json!({}))),
        )
        .unwrap();
        let op = s.ops[0].clone();
        let remote = state().doc;
        assert!(s.clone().resolve(&op, "overwrite", &remote).is_err());
        s.resolve(&op, "recreate", &remote).unwrap();
        assert!(s.ops[0]["expectedServerVersion"].is_null());
        assert_eq!(s.ops[0]["submitted"], false);
    }
    #[test]
    fn snapshot_uses_javascript_number_semantics_and_checks_hierarchy() {
        assert!(same_value(&json!(1), &json!(1.0)));
        assert!(!same_value(&json!(0), &json!(-0.0)));
        assert!(!same_value(
            &json!({"id":"s"}),
            &json!({"id":"s","hierarchy":null})
        ));
    }
}
