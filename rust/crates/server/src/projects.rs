use crate::{
    auth::{CurrentUser, authorize, fields, text},
    error::{ApiError, ApiResult},
    repository as db, validation,
};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgConnection, PgPool, Row};
use uuid::Uuid;
fn validation_error(field: &str, code: &str, message: &str) -> ApiError {
    let mut e = ApiError::validation(field, message);
    e.detail = message.into();
    e.field_errors[0]["code"] = json!(code);
    e
}
fn imported_loss(v: &Value) -> Value {
    let mut analysis = json!({});
    for key in [
        "whys",
        "rootWhyIndex",
        "rootIshikawaBranch",
        "ishikawa6M",
        "d3Containment",
        "d5Action",
        "targetMetric",
        "d8Standardization",
        "linkedOptimizationAction",
    ] {
        if let Some(value) = v.get(key) {
            analysis[key] = value.clone();
        }
    }
    json!({
        "sheet_key":v["sheetId"],
        "node_or_edge_id":v["nodeOrEdgeId"],
        "node_title":v["nodeTitle"],
        "muda_type":v["mudaType"],
        "observation":v["observation"],
        "status":v["status"],
        "analysis":analysis
    })
}
async fn store_sheets(conn: &mut PgConnection, id: Uuid, sheets: &Value) -> ApiResult<()> {
    for (i, sheet) in sheets
        .as_array()
        .ok_or_else(|| ApiError::validation("body.sheets", "Требуется список листов."))?
        .iter()
        .enumerate()
    {
        db::insert_sheet(conn, id, sheet, i as i32).await?;
    }
    Ok(())
}
pub async fn create(pool: &PgPool, user: &CurrentUser, v: Value) -> ApiResult<Value> {
    authorize(user, "projects:write")?;
    fields(&v, &["name", "source", "initial_document", "template_code"])?;
    let name = text(&v, "name", 1, 200)?;
    validation::guard_json(&v["name"])?;
    if !v["initial_document"].is_null() {
        validation::document(&v["initial_document"]).map_err(|mut err| {
            for item in &mut err.field_errors {
                if let Some(path) = item["field"].as_str().and_then(|s| s.strip_prefix("body")) {
                    item["field"] = json!(format!("body.initial_document{path}"));
                }
            }
            err
        })?;
    }
    if !v["template_code"].is_null()
        && !matches!(
            v["template_code"].as_str(),
            Some("factory_processes" | "furniture_plant")
        )
    {
        return Err(ApiError::validation(
            "body.template_code",
            "Неизвестный шаблон.",
        ));
    }
    let doc = match v["source"].as_str() {
        Some("template") if v["template_code"].is_null() => {
            return Err(ApiError::validation(
                "body.template_code",
                "Для шаблона требуется template_code.",
            ));
        }
        Some("template") => {
            return Err(ApiError::new(
                400,
                "BAD_REQUEST",
                "Встроенные шаблоны пока недоступны. Создайте пустой проект.",
            ));
        }
        Some("import") if !v["initial_document"].is_null() => v["initial_document"].clone(),
        Some("import") => {
            return Err(ApiError::validation(
                "body.initial_document",
                "Для импорта требуется initial_document.",
            ));
        }
        Some("empty") => {
            let s: Value = serde_json::from_str(include_str!("../empty_sheet.json"))
                .expect("versioned empty sheet");
            json!({"templateCode":"empty","schemaVersion":3,"activeSheetId":s["id"],"sheets":[s]})
        }
        _ => {
            return Err(ApiError::validation(
                "body.source",
                "Неизвестный источник проекта.",
            ));
        }
    };
    let id = Uuid::new_v4();
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO projects (id,team_id,name,template_code,schema_version,active_sheet_id,compare_baseline_sheet_id) VALUES ($1,$2,$3,$4,$5,$6,$7)")
        .bind(id)
        .bind(user.team_id)
        .bind(name)
        .bind(doc["templateCode"].as_str())
        .bind(doc["schemaVersion"].as_f64().map(|n|n as i32))
        .bind(doc["activeSheetId"].as_str())
        .bind(doc["compareBaselineSheetId"].as_str()).execute(&mut *tx).await?;
    store_sheets(&mut tx, id, &doc["sheets"]).await?;
    if let Some(losses) = doc["losses"].as_array() {
        for loss in losses {
            let data = imported_loss(loss);
            validation::loss(&data, false)?;
            insert_loss(&mut tx, id, &data).await?;
        }
    }
    let detail = db::detail(&mut tx, id).await?;
    tx.commit().await?;
    Ok(detail)
}
pub async fn get(pool: &PgPool, user: &CurrentUser, id: Uuid) -> ApiResult<Value> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    db::project(&mut tx, id, user, "projects:read", false).await?;
    let result = db::detail(&mut tx, id).await?;
    tx.commit().await?;
    Ok(result)
}
pub async fn update(pool: &PgPool, user: &CurrentUser, id: Uuid, v: Value) -> ApiResult<Value> {
    validation::project_update(&v)?;
    let mut tx = pool.begin().await?;
    let row = db::project(&mut tx, id, user, "projects:write", true).await?;
    if v["expected_version"].as_f64() != Some(row.get::<i32, _>("version") as f64) {
        return Err(db::conflict(&row));
    }
    let schema = v["schema_version"].as_f64().unwrap_or(2.0) as i32;
    if schema < row.get::<i32, _>("schema_version") {
        let mut e = validation_error(
            "schema_version",
            "UNSUPPORTED_SCHEMA_VERSION",
            "Сохранённый проект новой версии нельзя заменить документом старой версии.",
        );
        e.code = "UNSUPPORTED_SCHEMA_VERSION".into();
        return Err(e);
    }
    let keys: Vec<&str> = v["sheets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["id"].as_str())
        .collect();
    let linked:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM loss_cases WHERE project_id=$1 AND sheet_key <> ALL($2::text[]))")
        .bind(id)
        .bind(&keys).fetch_one(&mut *tx).await?;
    if linked {
        return Err(validation_error(
            "sheets",
            "SHEET_HAS_LOSSES",
            "Сначала удалите карточки потерь удаляемого листа.",
        ));
    }
    sqlx::query("UPDATE projects SET name=$2,schema_version=$3,active_sheet_id=$4,compare_baseline_sheet_id=$5,version=version+1,updated_at=clock_timestamp() WHERE id=$1")
        .bind(id)
        .bind(v["name"].as_str())
        .bind(schema)
        .bind(v["active_sheet_id"].as_str())
        .bind(v["compare_baseline_sheet_id"].as_str()).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM project_sheets WHERE project_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    store_sheets(&mut tx, id, &v["sheets"]).await?;
    let result = db::detail(&mut tx, id).await?;
    tx.commit().await?;
    Ok(result)
}
pub async fn remove(
    pool: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    expected_version: Option<i32>,
) -> ApiResult<()> {
    let mut tx = pool.begin().await?;
    let row = db::project(&mut tx, id, user, "projects:delete", true).await?;
    if expected_version.is_some_and(|v| v != row.get::<i32, _>("version")) {
        return Err(db::conflict(&row));
    }
    sqlx::query("DELETE FROM acceptance_checks WHERE project_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM projects WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
fn analysis(v: &Value) -> Value {
    let mut a = v["analysis"].clone();
    if let Some(m) = a.as_object_mut() {
        m.retain(|_, v| !v.is_null());
    }
    a
}
async fn insert_loss(conn: &mut PgConnection, id: Uuid, v: &Value) -> ApiResult<Value> {
    let loss_id = match v["id"].as_str() {
        Some(s) => {
            Uuid::parse_str(s).map_err(|_| ApiError::validation("body.id", "Некорректный UUID."))?
        }
        None => Uuid::new_v4(),
    };
    let q = format!(
        "INSERT INTO loss_cases AS l(id,project_id,sheet_key,node_or_edge_id,node_title,muda_type,observation,analysis_jsonb,status) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING {}",
        db::LOSS_RESPONSE
    );
    Ok(sqlx::query_scalar(AssertSqlSafe(q))
        .bind(loss_id)
        .bind(id)
        .bind(v["sheet_key"].as_str())
        .bind(v["node_or_edge_id"].as_str())
        .bind(v["node_title"].as_str())
        .bind(v["muda_type"].as_str())
        .bind(v["observation"].as_str())
        .bind(analysis(v))
        .bind(v["status"].as_str().unwrap_or("draft"))
        .fetch_one(conn)
        .await?)
}
pub async fn save_loss(
    pool: &PgPool,
    user: &CurrentUser,
    id: Uuid,
    loss: Option<Uuid>,
    v: Value,
) -> ApiResult<Value> {
    validation::loss(&v, loss.is_some())?;
    let mut tx = pool.begin().await?;
    db::project(&mut tx, id, user, "losses:write", loss.is_none()).await?;
    let out = if let Some(lid) = loss {
        let row = sqlx::query("SELECT * FROM loss_cases WHERE id=$1 AND project_id=$2 FOR UPDATE")
            .bind(lid)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        if !row.get::<Value, _>("analysis_jsonb")["rootIshikawaBranch"].is_null()
            && v["analysis"].get("rootIshikawaBranch").is_none()
        {
            return Err(validation_error(
                "analysis.rootIshikawaBranch",
                "ROOT_SOURCE_REQUIRED",
                "Обновите приложение перед изменением карточки с корнем Исикавы.",
            ));
        }
        if v["expected_version"].as_f64() != Some(row.get::<i32, _>("version") as f64) {
            return Err(db::conflict(&row));
        }
        let q = format!(
            "UPDATE loss_cases AS l SET node_or_edge_id=$2,node_title=$3,muda_type=$4,observation=$5,analysis_jsonb=$6,status=$7,version=version+1,updated_at=clock_timestamp() WHERE id=$1 RETURNING {}",
            db::LOSS_RESPONSE
        );
        sqlx::query_scalar(AssertSqlSafe(q))
            .bind(lid)
            .bind(v["node_or_edge_id"].as_str())
            .bind(v["node_title"].as_str())
            .bind(v["muda_type"].as_str())
            .bind(v["observation"].as_str())
            .bind(analysis(&v))
            .bind(v["status"].as_str().unwrap_or("draft"))
            .fetch_one(&mut *tx)
            .await?
    } else {
        db::sheet(&mut tx, id, text(&v, "sheet_key", 1, 64)?).await?;
        insert_loss(&mut tx, id, &v).await?
    };
    tx.commit().await?;
    Ok(out)
}
pub async fn remove_loss(pool: &PgPool, user: &CurrentUser, id: Uuid, loss: Uuid) -> ApiResult<()> {
    let mut tx = pool.begin().await?;
    db::project(&mut tx, id, user, "losses:write", false).await?;
    sqlx::query("DELETE FROM loss_cases WHERE id=$1 AND project_id=$2 RETURNING id")
        .bind(loss)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
