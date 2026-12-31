//! Scoped data access and physical-document storage; every query uses parameters.
use crate::{
    auth::{CurrentUser, authorize},
    error::{ApiError, ApiResult},
};
use bigdecimal::BigDecimal;
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

pub async fn project(
    conn: &mut PgConnection,
    id: Uuid,
    user: &CurrentUser,
    permission: &str,
    lock: bool,
) -> ApiResult<PgRow> {
    let q = if lock {
        "SELECT * FROM projects WHERE id=$1 AND team_id=$2 FOR UPDATE"
    } else {
        "SELECT * FROM projects WHERE id=$1 AND team_id=$2"
    };
    let row = sqlx::query(q)
        .bind(id)
        .bind(user.team_id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(ApiError::not_found)?;
    authorize(user, permission)?;
    Ok(row)
}
pub fn conflict(row: &PgRow) -> ApiError {
    ApiError::conflict(
        row.get("version"),
        row.get::<chrono::DateTime<chrono::Utc>, _>("updated_at")
            .to_rfc3339(),
    )
}
pub async fn sheet(conn: &mut PgConnection, project: Uuid, key: &str) -> ApiResult<PgRow> {
    sqlx::query("SELECT * FROM project_sheets WHERE project_id=$1 AND sheet_key=$2")
        .bind(project)
        .bind(key)
        .fetch_optional(conn)
        .await?
        .ok_or_else(ApiError::not_found)
}
pub fn decimal(v: &Value) -> ApiResult<BigDecimal> {
    match v {
        Value::String(s) => s.parse(),
        Value::Number(n) => n.to_string().parse(),
        _ => return Err(ApiError::validation("body", "Ожидалось десятичное число.")),
    }
    .map(|n: BigDecimal| n.normalized())
    .map_err(|_| ApiError::validation("body", "Некорректное десятичное число."))
}
pub fn optional_decimal(v: &Value) -> ApiResult<Option<BigDecimal>> {
    if v.is_null() {
        Ok(None)
    } else {
        decimal(v).map(Some)
    }
}
pub async fn insert_sheet(
    conn: &mut PgConnection,
    project: Uuid,
    s: &Value,
    order: i32,
) -> ApiResult<()> {
    let mut shift = s["shiftConfig"].clone();
    shift["testDivZeroMode"] = s["testDivZeroMode"].clone();
    let mut graph = Map::new();
    for k in ["groups", "nodes", "edges", "stickies", "hierarchy"] {
        if let Some(v) = s.get(k) {
            graph.insert(k.into(), v.clone());
        }
    }
    sqlx::query("INSERT INTO project_sheets(id,project_id,sheet_key,name,sort_order,schema_version,view_level,shift_label,duration_min,takt_sec,target_output,vpp_limit_min,time_unit_confirmed,shift_config_jsonb,graph_jsonb,manual_marks_jsonb,nzp_jsonb,finance_jsonb,safety_personnel_jsonb) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)")
        .bind(Uuid::new_v4())
        .bind(project)
        .bind(s["id"].as_str().unwrap_or(""))
        .bind(s["name"].as_str().unwrap_or(""))
        .bind(order)
        .bind(s["schemaVersion"].as_f64().unwrap_or(0.0) as i32)
        .bind(s["viewLevel"].as_str().unwrap_or(""))
        .bind(shift["shiftLabel"].as_str().unwrap_or(""))
        .bind(shift["durationMin"].as_f64().unwrap_or(0.0) as i32)
        .bind(shift["taktSec"].as_f64().unwrap_or(0.0) as i32)
        .bind(shift["targetOutput"].as_f64().unwrap_or(0.0) as i32)
        .bind(decimal(&shift["vppLimitMin"])?)
        .bind(shift["timeUnitConfirmed"].as_bool().unwrap_or(false))
        .bind(&shift)
        .bind(Value::Object(graph))
        .bind(&s["manualMarks"])
        .bind(&s["nzpItems"])
        .bind(&s["finance"])
        .bind(json!({
            "safety":s["safety"],
            "personnel":s["personnel"]
        }))
        .execute(conn).await?;
    Ok(())
}
pub fn sheet_document(row: &PgRow) -> Value {
    let mut shift: Value = row.get("shift_config_jsonb");
    let test = shift
        .as_object_mut()
        .and_then(|o| o.remove("testDivZeroMode"))
        .unwrap_or(json!(false));
    let mut doc = json!({
        "id":row.get::<String,_>("sheet_key"),
        "name":row.get::<String,_>("name"),
        "schemaVersion":row.get::<i32,_>("schema_version"),
        "viewLevel":row.get::<String,_>("view_level"),
        "shiftConfig":shift,
        "manualMarks":row.get::<Value,_>("manual_marks_jsonb"),
        "nzpItems":row.get::<Value,_>("nzp_jsonb"),
        "finance":row.get::<Value,_>("finance_jsonb"),
        "testDivZeroMode":test
    });
    if let Some(m) = row.get::<Value, _>("graph_jsonb").as_object() {
        doc.as_object_mut().expect("object").extend(m.clone());
    }
    if let Some(m) = row.get::<Value, _>("safety_personnel_jsonb").as_object() {
        doc.as_object_mut().expect("object").extend(m.clone());
    }
    doc
}
pub const PROJECT_SUMMARY: &str = "SELECT to_jsonb(p)-'compare_baseline_sheet_id' || jsonb_build_object('sheets_count',(SELECT count(*) FROM project_sheets s WHERE s.project_id=p.id)) FROM projects p";
pub async fn detail(conn: &mut PgConnection, id: Uuid) -> ApiResult<Value> {
    let q = format!("{PROJECT_SUMMARY} WHERE p.id=$1");
    let mut p: Value = sqlx::query_scalar(sqlx::AssertSqlSafe(q))
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    let baseline: Option<String> =
        sqlx::query_scalar("SELECT compare_baseline_sheet_id FROM projects WHERE id=$1")
            .bind(id)
            .fetch_one(&mut *conn)
            .await?;
    p["compare_baseline_sheet_id"] = json!(baseline);
    let rows =
        sqlx::query("SELECT * FROM project_sheets WHERE project_id=$1 ORDER BY sort_order,id")
            .bind(id)
            .fetch_all(&mut *conn)
            .await?;
    p["sheets"] = json!(rows.iter().map(sheet_document).collect::<Vec<_>>());
    let losses=sqlx::query_scalar::<_,Value>("SELECT to_jsonb(l)-'analysis_jsonb' || jsonb_build_object('analysis',analysis_jsonb) FROM loss_cases l WHERE project_id=$1 ORDER BY created_at,id")
        .bind(id).fetch_all(conn).await?;
    p["losses"] = Value::Array(losses.iter().map(loss_document).collect());
    Ok(p)
}
pub fn loss_document(v: &Value) -> Value {
    let mut out = v["analysis"].as_object().cloned().unwrap_or_default();
    for (to, from) in [
        ("id", "id"),
        ("sheetId", "sheet_key"),
        ("nodeOrEdgeId", "node_or_edge_id"),
        ("nodeTitle", "node_title"),
        ("mudaType", "muda_type"),
        ("observation", "observation"),
        ("status", "status"),
        ("version", "version"),
        ("updatedAt", "updated_at"),
    ] {
        out.insert(to.into(), v[from].clone());
    }
    Value::Object(out)
}
// Standalone LossCaseResponse fills optional fields; project documents omit unset fields.
pub const LOSS_RESPONSE: &str = "to_jsonb(l)-'analysis_jsonb' || jsonb_build_object('analysis', jsonb_build_object('rootIshikawaBranch',null,'linkedOptimizationAction',null) || analysis_jsonb)";
pub const ACCEPTANCE_RESPONSE: &str =
    "to_jsonb(a)-'criteria_jsonb' || jsonb_build_object('criteria',criteria_jsonb)";
pub const RUN_RESPONSE: &str = "to_jsonb(r)-'input_snapshot_jsonb'-'marks_jsonb'-'summary_jsonb' || jsonb_build_object('input_snapshot',input_snapshot_jsonb,'marks',marks_jsonb,'summary',summary_jsonb,'valid_output',valid_output::text,'vpp_min',vpp_min::text,'bottleneck_load_pct',bottleneck_load_pct::text,'nzp_qty',nzp_qty::text,'nzp_rub',nzp_rub::text,'total_cost_rub',total_cost_rub::text,'revenue_rub',revenue_rub::text,'profit_rub',profit_rub::text,'unit_cost_rub',unit_cost_rub::text)";
pub const RUN_SUMMARY: &str = "jsonb_build_object('id',r.id,'project_id',project_id,'sheet_key',sheet_key,'project_version',project_version,'engine_version',engine_version,'schema_version',schema_version,'input_hash',input_hash,'valid_output',valid_output::text,'raw_output',raw_output,'vpp_min',vpp_min::text,'unit_cost_rub',unit_cost_rub::text,'division_by_zero',division_by_zero,'created_at',created_at)";

#[derive(serde::Deserialize, Default)]
pub struct Page {
    limit: Option<String>,
    offset: Option<String>,
    sort_by: Option<String>,
    sort_order: Option<String>,
    sheet_key: Option<String>,
    status: Option<String>,
}
#[derive(Clone, Copy)]
pub enum Collection {
    Projects,
    Invites,
    Runs,
    Losses,
    Checks,
}
pub async fn page(
    pool: &sqlx::PgPool,
    user: &CurrentUser,
    collection: Collection,
    id: Uuid,
    p: Page,
) -> ApiResult<Value> {
    use Collection::*;
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    match collection {
        Projects if id != user.team_id => return Err(ApiError::not_found()),
        Projects => authorize(user, "projects:read")?,
        Invites => crate::auth::check_team(user, id)?,
        _ => {
            project(&mut tx, id, user, "projects:read", false).await?;
        }
    }
    let limit = p
        .limit
        .as_deref()
        .unwrap_or("20")
        .parse::<i64>()
        .map_err(|_| ApiError::validation("query.limit", "Ожидалось целое число."))?;
    let offset = p
        .offset
        .as_deref()
        .unwrap_or("0")
        .parse::<i64>()
        .map_err(|_| ApiError::validation("query.offset", "Ожидалось целое число."))?;
    if !(1..=100).contains(&limit) {
        return Err(ApiError::validation(
            "query.limit",
            "Допустимо от 1 до 100 записей.",
        ));
    }
    if offset < 0 {
        return Err(ApiError::validation(
            "query.offset",
            "Смещение не может быть отрицательным.",
        ));
    }
    let (projection, from, allowed): (&str, &str, &[&str]) = match collection {
        Projects => (
            PROJECT_SUMMARY,
            "projects p WHERE team_id=$1",
            &["updated_at", "created_at", "name"],
        ),
        Invites => (
            "SELECT to_jsonb(i)-'code_hash'-'created_by_user_id' FROM invites i",
            "invites i WHERE team_id=$1",
            &["created_at", "expires_at"],
        ),
        Runs => (
            RUN_SUMMARY,
            "shift_runs r WHERE project_id=$1",
            &["created_at", "valid_output", "vpp_min"],
        ),
        Losses => (
            LOSS_RESPONSE,
            "loss_cases l WHERE project_id=$1",
            &["updated_at", "created_at"],
        ),
        Checks => (
            ACCEPTANCE_RESPONSE,
            "acceptance_checks a WHERE project_id=$1",
            &["created_at"],
        ),
    };
    let sort = allowed
        .iter()
        .find(|&&s| s == p.sort_by.as_deref().unwrap_or(allowed[0]))
        .ok_or_else(|| ApiError::validation("query.sort_by", "Недопустимое поле сортировки."))?;
    let direction = match p.sort_order.as_deref() {
        Some("asc") => "ASC",
        Some("desc") | None => "DESC",
        _ => {
            return Err(ApiError::validation(
                "query.sort_order",
                "Недопустимый порядок сортировки.",
            ));
        }
    };
    let status = if matches!(collection, Losses) {
        p.status
    } else {
        None
    };
    if !matches!(status.as_deref(), None | Some("draft" | "applied")) {
        return Err(ApiError::validation("query.status", "Недопустимый статус."));
    }
    let filters = match collection {
        Projects | Invites => " AND $2::text IS NULL AND $3::text IS NULL",
        Losses => " AND ($2::text IS NULL OR sheet_key=$2) AND ($3::text IS NULL OR status=$3)",
        _ => " AND ($2::text IS NULL OR sheet_key=$2) AND $3::text IS NULL",
    };
    let key = if matches!(collection, Projects | Invites) {
        None
    } else {
        p.sheet_key
    };
    // Only static projections, filters and allowlisted identifiers are interpolated.
    let query = match collection {
        Projects | Invites => format!("{projection} WHERE team_id=$1"),
        _ => format!("SELECT {projection} FROM {from}"),
    };
    let count = sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {from}{filters}"));
    let rows = sqlx::AssertSqlSafe(format!(
        "{query}{filters} ORDER BY {sort} {direction},id ASC LIMIT $4 OFFSET $5"
    ));
    let total: i64 = sqlx::query_scalar(count)
        .bind(id)
        .bind(&key)
        .bind(&status)
        .fetch_one(&mut *tx)
        .await?;
    let items: Vec<Value> = sqlx::query_scalar(rows)
        .bind(id)
        .bind(&key)
        .bind(&status)
        .bind(limit)
        .bind(offset)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(json!({"items":items,"total":total,"limit":limit,"offset":offset}))
}
