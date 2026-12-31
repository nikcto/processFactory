//! Browser API boundary. Session tokens are arguments and are never persisted.
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
    pub detail: String,
    pub field_errors: Value,
    pub meta: Option<Box<Value>>,
}
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({}; HTTP {})", self.detail, self.code, self.status)
    }
}
impl std::error::Error for ApiError {}

pub fn checked_path(path: &str) -> Result<String, String> {
    if !path.starts_with('/')
        || path.starts_with("//")
        || path.contains("://")
        || path.split('?').next().is_some_and(|p| {
            p.split('/').any(|segment| {
                matches!(
                    segment.to_ascii_lowercase().replace("%2e", ".").as_str(),
                    "." | ".."
                )
            })
        })
        || path.contains('\\')
        || path.chars().any(char::is_control)
    {
        return Err("Недопустимый путь API.".into());
    }
    Ok(format!("/api{path}"))
}

pub fn decode_error(status: u16, body: Value) -> ApiError {
    ApiError {
        status,
        code: body
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("HTTP_ERROR")
            .into(),
        detail: body
            .get("detail")
            .and_then(Value::as_str)
            .unwrap_or("Не удалось выполнить запрос. Повторите попытку.")
            .into(),
        field_errors: body
            .get("field_errors")
            .filter(|v| v.is_array())
            .cloned()
            .unwrap_or_else(|| json!([])),
        meta: body
            .get("meta")
            .filter(|v| v.is_object())
            .cloned()
            .map(Box::new),
    }
}

/// Decode the server snake_case envelope without coercing arbitrary sheet drafts.
pub fn dto_project(dto: Value) -> Result<Value, String> {
    let object = dto.as_object().ok_or("Некорректный ответ проекта.")?;
    for field in ["id", "team_id", "name", "updated_at", "active_sheet_id"] {
        if object.get(field).and_then(Value::as_str).is_none() {
            return Err(format!("Некорректное поле проекта: {field}."));
        }
    }
    if !object
        .get("version")
        .and_then(Value::as_f64)
        .is_some_and(|v| v >= 1.0 && v.fract() == 0.0)
        || !object.get("sheets").is_some_and(Value::is_array)
        || !object.get("losses").is_some_and(Value::is_array)
    {
        return Err("Некорректный ответ проекта.".into());
    }
    let active = object.get("active_sheet_id");
    if !object["sheets"]
        .as_array()
        .expect("checked array")
        .iter()
        .any(|s| s.get("id") == active)
    {
        return Err("Активный лист отсутствует в ответе проекта.".into());
    }
    let document = json!({
        "id":object["id"], "teamId":object["team_id"], "name":object["name"],
        "templateCode":object.get("template_code").cloned().unwrap_or(json!("custom")),
        "schemaVersion":object.get("schema_version").cloned().unwrap_or(Value::Null),
        "activeSheetId":object["active_sheet_id"],
        "compareBaselineSheetId":object.get("compare_baseline_sheet_id").cloned().unwrap_or(Value::Null),
        "version":object["version"], "updatedAt":object["updated_at"],
        "sheets":object["sheets"], "losses":object["losses"]
    });
    pf_domain::migrate_project_document_value(&document)
        .map(|result| result.document)
        .map_err(|e| format!("{}: {}", e.code, e))
}

pub fn project_update_body(project: &Value, expected_version: u64) -> Result<Value, String> {
    let migrated = pf_domain::migrate_project_document_value(project)
        .map_err(|e| e.to_string())?
        .document;
    Ok(
        json!({"expected_version":expected_version,"name":migrated["name"],
        "schema_version":migrated["schemaVersion"],"active_sheet_id":migrated["activeSheetId"],
        "compare_baseline_sheet_id":migrated["compareBaselineSheetId"],"sheets":migrated["sheets"]}),
    )
}

#[cfg(target_arch = "wasm32")]
async fn send(
    method: &str,
    path: &str,
    body: Option<Value>,
    token: Option<&str>,
    idempotency_key: Option<&str>,
) -> Result<Value, ApiError> {
    use gloo_net::http::Request;
    let invalid = |detail: String| ApiError {
        status: 0,
        code: "INVALID_REQUEST".into(),
        detail,
        field_errors: json!([]),
        meta: None,
    };
    let url = checked_path(path).map_err(invalid)?;
    let builder = match method {
        "GET" => Request::get(&url),
        "POST" => Request::post(&url),
        "PUT" => Request::put(&url),
        "PATCH" => Request::patch(&url),
        "DELETE" => Request::delete(&url),
        _ => return Err(invalid("Недопустимый метод API.".into())),
    };
    let mut builder = builder
        .credentials(web_sys::RequestCredentials::Include)
        .cache(web_sys::RequestCache::NoStore)
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Accept", "application/json");
    if let Some(token) = token {
        builder = builder.header("Authorization", &format!("Bearer {token}"));
    }
    if let Some(key) = idempotency_key {
        builder = builder.header("Idempotency-Key", key);
    }
    let request = if let Some(body) = body {
        builder
            .header("Content-Type", "application/json")
            .body(serde_json::to_string(&body).map_err(|e| invalid(e.to_string()))?)
    } else {
        builder.build()
    }
    .map_err(|e| invalid(e.to_string()))?;
    // Keep logout in flight if the user immediately navigates to a new page.
    // Neither gloo-net nor web-sys exposes RequestInit.keepalive directly.
    let request = if path == "/auth/logout" {
        let opts = web_sys::RequestInit::new();
        let original: web_sys::Request = request.into();
        let _ = js_sys::Reflect::set(&opts, &"keepalive".into(), &true.into());
        web_sys::Request::new_with_request_and_init(&original, &opts)
            .unwrap_or(original)
            .into()
    } else {
        request
    };
    let response = request.send().await.map_err(|_| ApiError {
        status: 0,
        code: "NETWORK_OFFLINE".into(),
        detail: "Нет связи с сервером. Изменения сохранены на устройстве.".into(),
        field_errors: json!([]),
        meta: None,
    })?;
    let status = response.status();
    if status == 204 {
        return Ok(Value::Null);
    }
    let text = response.text().await.unwrap_or_default();
    let decoded = serde_json::from_str::<Value>(&text);
    if !(200..300).contains(&status) {
        return Err(decode_error(status, decoded.unwrap_or(Value::Null)));
    }
    decoded.map_err(|_| ApiError {
        status,
        code: "INVALID_RESPONSE".into(),
        detail: "Сервер вернул некорректные данные.".into(),
        field_errors: json!([]),
        meta: None,
    })
}

#[cfg(target_arch = "wasm32")]
pub async fn request(
    method: &str,
    path: &str,
    body: Option<Value>,
    token: Option<&str>,
) -> Result<Value, String> {
    request_detailed(method, path, body, token, None)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn api_paths_are_same_origin_and_error_fields_stay_structured() {
        assert_eq!(
            checked_path("/projects?limit=3").unwrap(),
            "/api/projects?limit=3"
        );
        for bad in [
            "//other.test/x",
            "https://other.test",
            "/\\other.test",
            "/x\n",
        ] {
            assert!(checked_path(bad).is_err());
        }
        let error = decode_error(
            409,
            json!({"code":"VERSION_CONFLICT","detail":"stale","field_errors":[],"meta":{"server_version":7}}),
        );
        assert_eq!(error.status, 409);
        assert_eq!(error.meta.unwrap()["server_version"], 7);
        assert_eq!(decode_error(503, json!("<html>")).code, "HTTP_ERROR");
    }
    #[test]
    fn future_api_documents_do_not_get_relabelled() {
        let dto = json!({"id":"p","team_id":"t","name":"n","updated_at":"now","active_sheet_id":"s","version":1,"schema_version":4,"sheets":[{"id":"s","schemaVersion":4}],"losses":[]});
        assert!(
            dto_project(dto)
                .unwrap_err()
                .contains("UNSUPPORTED_SCHEMA_VERSION")
        );
    }
}

#[cfg(target_arch = "wasm32")]
pub fn segment(id: &Value) -> Result<String, String> {
    let id = id
        .as_str()
        .filter(|s| !matches!(*s, "" | "." | ".."))
        .ok_or("Некорректный идентификатор.")?;
    Ok(js_sys::encode_uri_component(id).into())
}
#[cfg(target_arch = "wasm32")]
mod session {
    use super::*;
    use std::cell::RefCell;
    use wasm_bindgen_futures::{JsFuture, future_to_promise};
    #[derive(Default)]
    struct Session {
        initial: String,
        current: String,
        user: Value,
        refresh: Option<js_sys::Promise>,
        epoch: u64,
    }
    thread_local! {static SESSION:RefCell<Session>=RefCell::new(Session::default());}
    pub fn clear_session() {
        SESSION.with_borrow_mut(|s| {
            *s = Session {
                epoch: s.epoch + 1,
                ..Session::default()
            }
        });
    }
    pub fn set_session(session: &Value) {
        clear_session();
        if let (Some(token), Some(profile)) = (
            session["access_token"].as_str().filter(|s| !s.is_empty()),
            crate::persistence::validated_offline_profile(&session["user"]),
        ) {
            SESSION.with_borrow_mut(|s| {
                s.initial = token.into();
                s.current = token.into();
                s.user = profile;
            });
        }
    }
    pub fn session_matches(owner: &str, token: &str) -> bool {
        SESSION.with_borrow(|s| {
            !token.is_empty()
                && s.initial == token
                && crate::persistence::owner_key(
                    s.user["team_id"].as_str().unwrap_or_default(),
                    s.user["id"].as_str().unwrap_or_default(),
                )
                .as_deref()
                    == Ok(owner)
        })
    }
    fn expired() -> ApiError {
        decode_error(
            401,
            json!({"code":"SESSION_EXPIRED","detail":"Сеанс завершён. Войдите снова."}),
        )
    }
    async fn renew(epoch: u64) -> Result<(), ApiError> {
        let promise = SESSION.with_borrow_mut(|s| {
            s.refresh
                .get_or_insert_with(|| {
                    future_to_promise(async move {
                        let result = send("POST", "/auth/refresh", None, None, None).await;
                        SESSION.with_borrow_mut(|s| {
                            if epoch != s.epoch {
                                return Err(401.into());
                            }
                            s.refresh = None;
                            let session =
                                result.map_err(|e| wasm_bindgen::JsValue::from(e.status))?;
                            let profile =
                                crate::persistence::validated_offline_profile(&session["user"])
                                    .ok_or(401)?;
                            if profile["id"] != s.user["id"]
                                || profile["team_id"] != s.user["team_id"]
                                || session["token_type"] != "bearer"
                            {
                                return Err(401.into());
                            }
                            s.current = session["access_token"]
                                .as_str()
                                .filter(|v| !v.is_empty())
                                .ok_or(401)?
                                .into();
                            s.user = profile;
                            Ok(wasm_bindgen::JsValue::NULL)
                        })
                    })
                })
                .clone()
        });
        JsFuture::from(promise).await.map(|_| ()).map_err(|e| {
            match e.as_f64().unwrap_or(401.) as u16 {
                401 => expired(),
                status => decode_error(
                    status,
                    json!({"code":"REFRESH_FAILED","detail":"Не удалось обновить сеанс."}),
                ),
            }
        })
    }
    pub async fn request_detailed(
        method: &str,
        path: &str,
        body: Option<Value>,
        token: Option<&str>,
        key: Option<&str>,
    ) -> Result<Value, ApiError> {
        let Some(token) = token.filter(|_| path != "/auth/logout") else {
            return send(method, path, body, token, key).await;
        };
        let (epoch, current) = SESSION.with_borrow(|s| {
            (
                s.epoch,
                (s.initial == token && !token.is_empty()).then(|| s.current.clone()),
            )
        });
        let Some(current) = current else {
            return Err(expired());
        };
        let active = || SESSION.with_borrow(|s| s.epoch == epoch);
        let mut result = send(method, path, body.clone(), Some(&current), key).await;
        if !active() {
            return Err(expired());
        }
        if matches!(&result,Err(e) if e.status==401) {
            if SESSION.with_borrow(|s| s.current == current) {
                renew(epoch).await?;
            }
            if !active() {
                return Err(expired());
            }
            let next = SESSION.with_borrow(|s| s.current.clone());
            result = send(method, path, body, Some(&next), key).await;
        }
        if !active() {
            return Err(expired());
        }
        result
    }
}
#[cfg(target_arch = "wasm32")]
pub use session::*;

const ANALYSIS_KEYS: [&str; 9] = [
    "whys",
    "rootWhyIndex",
    "rootIshikawaBranch",
    "ishikawa6M",
    "d3Containment",
    "d5Action",
    "targetMetric",
    "d8Standardization",
    "linkedOptimizationAction",
];
pub fn loss_body(loss: &Value, expected: &Value) -> Result<Value, String> {
    if !pf_domain::is_valid_loss_root_source(loss) {
        return Err("Некорректный источник причины потери.".into());
    }
    let mut analysis = json!({"rootIshikawaBranch":null});
    for key in ANALYSIS_KEYS {
        if let Some(v) = loss.get(key) {
            analysis[key] = v.clone();
        }
    }
    let mut body = json!({"node_or_edge_id":loss["nodeOrEdgeId"],"node_title":loss["nodeTitle"],"muda_type":loss["mudaType"],"observation":loss["observation"],"analysis":analysis,"status":loss["status"]});
    if expected.is_null() {
        body["id"] = loss["id"].clone();
        body["sheet_key"] = loss["sheetId"].clone();
    } else {
        body["expected_version"] = expected.clone();
    }
    Ok(body)
}

pub fn dto_loss(dto: Value) -> Result<Value, String> {
    let invalid = "Некорректный ответ карточки потерь.";
    let mut loss = json!({"id":dto["id"],"sheetId":dto["sheet_key"],"nodeOrEdgeId":dto["node_or_edge_id"],"nodeTitle":dto["node_title"],"mudaType":dto["muda_type"],"observation":dto["observation"],"status":dto["status"],"version":dto["version"],"updatedAt":dto["updated_at"]});
    for key in ANALYSIS_KEYS {
        // The wire DTO defaults an absent action to null. The document omits
        // that field, whereas an explicit null Ishikawa root is meaningful.
        if let Some(v) = dto["analysis"].get(key)
            && !(key == "linkedOptimizationAction" && v.is_null())
        {
            loss[key] = v.clone();
        }
    }
    if !pf_domain::is_valid_loss_root_source(&loss)
        || !matches!(
            loss["targetMetric"].as_str(),
            Some("output" | "vpp" | "nzp")
        )
        || !matches!(loss["status"].as_str(), Some("draft" | "applied"))
        || !loss["updatedAt"].is_string()
        || !matches!(loss["version"].as_u64(), Some(1..=9_007_199_254_740_991))
        || (!loss["linkedOptimizationAction"].is_null()
            && !matches!(
                loss["linkedOptimizationAction"].as_str(),
                Some("pei_batch_1" | "rebalance_bottleneck" | "custom")
            ))
    {
        return Err(invalid.into());
    }
    serde_json::from_value::<pf_domain::LossCase8D>(loss.clone()).map_err(|_| invalid)?;
    Ok(loss)
}

pub fn compact_analysis(mut analysis: Value) -> Value {
    if let Some(history) = analysis
        .pointer_mut("/simulation/edgeBufferHistory")
        .filter(|h| h.is_object())
    {
        *history = json!({"timelineVersion":history["timelineVersion"],"source":history["source"],"status":"not_recorded","final":history["final"]});
    }
    analysis
}

pub fn run_body(project: &Value, run: &Value) -> Result<Value, String> {
    let sheet = &run["inputSnapshot"];
    let a = &run["analysis"];
    let m = &a["calculationMetadata"];
    let stale = "Лист изменился после расчёта. Повторите расчёт.";
    if project["id"] != run["projectId"]
        || run["sheetId"] != sheet["id"]
        || !sheet["id"].is_string()
        || !project["sheets"]
            .as_array()
            .is_some_and(|s| s.contains(sheet))
        || sheet["schemaVersion"] != pf_domain::CURRENT_SCHEMA_VERSION
        || m["engineVersion"] != pf_domain::CURRENT_ENGINE_VERSION
        || m["schemaVersion"] != pf_domain::CURRENT_SCHEMA_VERSION
        || m["inputHash"]
            != pf_engine::compute_input_hash_value(sheet, pf_domain::CURRENT_ENGINE_VERSION)
    {
        return Err(stale.into());
    }
    if a["isValid"] != true
        || a["errors"] != json!([])
        || a["outputStatus"] != "OK"
        || !a["simulation"].is_object()
        || !a["effectiveValidOutput"].as_f64().is_some_and(|v| v >= 0.)
    {
        return Err("Прогон недоступен. Проверьте расчёт, подачу и отметки.".into());
    }
    let f = &a["finance"];
    Ok(
        json!({"sheet_key":sheet["id"],"project_version":project["version"],"engine_version":m["engineVersion"],"schema_version":m["schemaVersion"],"input_hash":m["inputHash"],"input_snapshot":sheet,"valid_output":a["effectiveValidOutput"],"raw_output":a["simulation"]["rawOutput"],"vpp_min":a["simulatedVppSec"].as_f64().map(|n|n/60.),"bottleneck_node":a["bottleneck"]["title"],"bottleneck_load_pct":a["bottleneck"]["loadPct"],"nzp_qty":a["nzp"]["totalQtyWithoutFasteners"],"nzp_rub":a["nzp"]["totalRubWithoutFasteners"],"total_cost_rub":f["totalPeriodCostRub"],"revenue_rub":f["revenueRub"],"profit_rub":f["profitRub"],"unit_cost_rub":f["unitCostRub"],"division_by_zero":f["divisionByZero"],"marks":a["marks"],"summary":compact_analysis(a.clone())}),
    )
}

#[cfg(target_arch = "wasm32")]
pub async fn submit_run(project: &Value, run: &Value, token: &str) -> Result<Value, String> {
    if project["syncMetadata"]["syncState"] != "synced" {
        return Err("Сначала синхронизируйте проект.".into());
    }
    let id = segment(&project["id"])?;
    request(
        "POST",
        &format!("/projects/{id}/runs"),
        Some(run_body(project, run)?),
        Some(token),
    )
    .await
}

#[cfg(test)]
mod adapter_tests {
    use super::*;
    #[test]
    fn run_hash_keeps_explicit_null_input() {
        let mut project = json!(pf_domain::create_empty_project("p", "t", "demo", "now"));
        project["sheets"][0]["shiftConfig"]["initialWipByEdge"] = Value::Null;
        let sheet = &project["sheets"][0];
        let hash = pf_engine::compute_input_hash_value(sheet, pf_domain::CURRENT_ENGINE_VERSION);
        let mut run = json!({"projectId":"p","sheetId":sheet["id"],"inputSnapshot":sheet,"analysis":{"calculationMetadata":{"inputHash":hash,"schemaVersion":3,"engineVersion":pf_domain::CURRENT_ENGINE_VERSION},"isValid":true,"errors":[],"outputStatus":"OK","simulation":{},"effectiveValidOutput":0}});
        assert_eq!(run_body(&project, &run).unwrap()["input_snapshot"], *sheet);
        run["analysis"]["calculationMetadata"]["inputHash"] = json!("stale");
        assert!(run_body(&project, &run).is_err());
    }
    #[test]
    fn loss_wire_roundtrip_preserves_ishikawa_and_update_identity() {
        let loss = json!({"id":"l","sheetId":"s","nodeOrEdgeId":"n","nodeTitle":"N","mudaType":"Ожидание","observation":"x","whys":[""],"rootWhyIndex":-1,"rootIshikawaBranch":"Люди","ishikawa6M":{"Люди":"root","Оборудование":"","Материалы":"","Методы":"","Среда":"","Измерения":""},"d3Containment":"","d5Action":"","targetMetric":"output","d8Standardization":"","status":"draft"});
        let mut created = loss_body(&loss, &Value::Null).unwrap();
        created["version"] = json!(2);
        created["updated_at"] = json!("now");
        created["analysis"]["linkedOptimizationAction"] = Value::Null;
        let decoded = dto_loss(created.clone()).unwrap();
        assert!(decoded.get("linkedOptimizationAction").is_none());
        assert_eq!(decoded["rootIshikawaBranch"], "Люди");
        created["analysis"]["rootIshikawaBranch"] = Value::Null;
        assert_eq!(
            dto_loss(created).unwrap().get("rootIshikawaBranch"),
            Some(&Value::Null)
        );
        let body = loss_body(&decoded, &json!(2)).unwrap();
        assert!(body.get("id").is_none());
        assert_eq!(body["expected_version"], 2);
    }
    #[test]
    fn run_compaction_keeps_final_and_drops_timeline() {
        let history = json!({"simulation":{"edgeBufferHistory":{"timelineVersion":1,"source":"simulation","timeline":[1,2],"final":[2]}}});
        let compact = compact_analysis(history);
        let h = &compact["simulation"]["edgeBufferHistory"];
        assert_eq!(h["final"], json!([2]));
        assert!(h.get("timeline").is_none());
        assert_eq!(h["status"], "not_recorded");
    }
}
