use crate::{
    auth::{CurrentUser, fields, text},
    error::{ApiError, ApiResult},
    repository::{self as db, decimal, optional_decimal},
    validation,
};
use bigdecimal::BigDecimal;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgPool, Row};
use uuid::Uuid;

pub async fn create(pool: &PgPool, user: &CurrentUser, id: Uuid, v: Value) -> ApiResult<Value> {
    validation::run(&v)?;
    let mut tx = pool.begin().await?;
    let project = db::project(&mut tx, id, user, "runs:write", true).await?;
    let key = text(&v, "sheet_key", 1, 64)?;
    db::sheet(&mut tx, id, key).await?;
    let version = v["project_version"]
        .as_f64()
        .ok_or_else(|| ApiError::validation("body.project_version", "Требуется версия проекта."))?;
    if version > f64::from(project.get::<i32, _>("version")) {
        return Err(ApiError::new(
            400,
            "BAD_REQUEST",
            "Версия прогона превышает текущую версию проекта.",
        ));
    }
    let q = format!(
        "INSERT INTO shift_runs AS r (id,project_id,created_by_user_id,sheet_key,project_version,engine_version,schema_version,input_hash,input_snapshot_jsonb,valid_output,raw_output,vpp_min,bottleneck_node,bottleneck_load_pct,nzp_qty,nzp_rub,total_cost_rub,revenue_rub,profit_rub,unit_cost_rub,division_by_zero,marks_jsonb,summary_jsonb) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23) RETURNING {}",
        db::RUN_RESPONSE
    );
    let result = sqlx::query_scalar(AssertSqlSafe(q))
        .bind(Uuid::new_v4())
        .bind(id)
        .bind(user.user_id)
        .bind(key)
        .bind(version as i32)
        .bind(v["engine_version"].as_str())
        .bind(v["schema_version"].as_f64().map(|n| n as i32))
        .bind(v["input_hash"].as_str())
        .bind(&v["input_snapshot"])
        .bind(optional_decimal(&v["valid_output"])?)
        .bind(v["raw_output"].as_f64().map(|n| n as i32))
        .bind(optional_decimal(&v["vpp_min"])?)
        .bind(v["bottleneck_node"].as_str())
        .bind(optional_decimal(&v["bottleneck_load_pct"])?)
        .bind(decimal(&v["nzp_qty"])?)
        .bind(decimal(&v["nzp_rub"])?)
        .bind(decimal(&v["total_cost_rub"])?)
        .bind(decimal(&v["revenue_rub"])?)
        .bind(decimal(&v["profit_rub"])?)
        .bind(optional_decimal(&v["unit_cost_rub"])?)
        .bind(v["division_by_zero"].as_bool())
        .bind(&v["marks"])
        .bind(&v["summary"])
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(result)
}
pub async fn get(pool: &PgPool, user: &CurrentUser, id: Uuid, run: Uuid) -> ApiResult<Value> {
    let mut conn = pool.acquire().await?;
    db::project(&mut conn, id, user, "runs:read", false).await?;
    let sql = format!(
        "SELECT {} FROM shift_runs r WHERE project_id=$1 AND id=$2",
        db::RUN_RESPONSE
    );
    Ok(sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(id)
        .bind(run)
        .fetch_one(&mut *conn)
        .await?)
}
fn criteria(
    output: Option<BigDecimal>,
    target: i32,
    vpp: Option<BigDecimal>,
    limit: BigDecimal,
    confirmed: bool,
    div_zero: bool,
) -> (bool, Value) {
    // PostgreSQL encodes groups of four digits. Restore each column's declared scale.
    let output = output.map(|x| x.with_scale(18));
    let vpp = vpp.map(|x| x.with_scale(18));
    let limit = limit.with_scale(2);
    let output_ok = output
        .as_ref()
        .is_some_and(|x| x >= &BigDecimal::from(target));
    let vpp_ok = vpp.as_ref().is_some_and(|x| x <= &limit);
    // Exact subtraction of persisted NUMERIC(38,18) values, including the least significant digit.
    let details = json!({
        "output_ok":output_ok,
        "actual_output":output.as_ref().map(BigDecimal::to_plain_string),
        "target_output":target,
        "output_deviation":output.map(|x|(x-BigDecimal::from(target)).to_plain_string()),
        "vpp_ok":vpp_ok,
        "actual_vpp_min":vpp.as_ref().map(BigDecimal::to_plain_string),
        "vpp_limit_min":limit.to_plain_string(),
        "vpp_deviation_min":vpp.map(|x|(x-&limit).to_plain_string()),
        "time_unit_confirmed_ok":confirmed,
        "no_div_zero_ok":!div_zero
    });
    (output_ok && vpp_ok && confirmed && !div_zero, details)
}
pub async fn accept(pool: &PgPool, user: &CurrentUser, id: Uuid, v: Value) -> ApiResult<Value> {
    fields(&v, &["run_id", "sheet_key"])?;
    let key = text(&v, "sheet_key", 1, 64)?;
    let rid = Uuid::parse_str(text(&v, "run_id", 1, 64)?)
        .map_err(|_| ApiError::validation("body.run_id", "Некорректный UUID."))?;
    let mut tx = pool.begin().await?;
    let project = db::project(&mut tx, id, user, "acceptance:check", true).await?;
    let run=sqlx::query("SELECT sheet_key,valid_output,vpp_min,division_by_zero FROM shift_runs WHERE project_id=$1 AND id=$2")
        .bind(id)
        .bind(rid).fetch_one(&mut *tx).await?;
    if run.get::<String, _>("sheet_key") != key {
        return Err(ApiError::new(
            400,
            "BAD_REQUEST",
            "Лист не совпадает с листом сохранённого прогона.",
        ));
    }
    let s = db::sheet(&mut tx, id, key).await?;
    let (passed, details) = criteria(
        run.try_get("valid_output")?,
        s.get("target_output"),
        run.try_get("vpp_min")?,
        s.try_get("vpp_limit_min")?,
        s.get("time_unit_confirmed"),
        run.get("division_by_zero"),
    );
    let sql = format!(
        "INSERT INTO acceptance_checks AS a(id,project_id,run_id,sheet_key,document_version,passed,criteria_jsonb,checked_by_user_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING {}",
        db::ACCEPTANCE_RESPONSE
    );
    let result = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(Uuid::new_v4())
        .bind(id)
        .bind(rid)
        .bind(key)
        .bind(project.get::<i32, _>("version"))
        .bind(passed)
        .bind(details)
        .bind(user.user_id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_exact_deviations() {
        let (passed, d) = criteria(
            Some("99999999999999999999.123456789012345678".parse().unwrap()),
            10,
            Some("10.000000000000000001".parse().unwrap()),
            10.into(),
            true,
            false,
        );
        assert!(!passed);
        assert_eq!(
            d["output_deviation"],
            "99999999999999999989.123456789012345678"
        );
        assert_eq!(d["vpp_deviation_min"], "0.000000000000000001");
    }
    #[test]
    fn unknown_is_distinct_from_zero() {
        let (_, d) = criteria(None, 0, None, 10.into(), true, false);
        assert!(d["actual_output"].is_null());
        assert_eq!(d["output_ok"], false);
        let (pass, d) = criteria(Some(0.into()), 0, Some(0.into()), 10.into(), true, true);
        assert_eq!(d["output_ok"], true);
        assert!(!pass);
    }
}
