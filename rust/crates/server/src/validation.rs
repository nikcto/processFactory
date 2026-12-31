//! Strict HTTP boundary validation. Values are checked in place so omitted fields,
//! decimal strings and historical snapshots never pass through lossy domain DTOs.
use crate::error::ApiError;
use bigdecimal::{BigDecimal, Zero};
use regex::Regex;
use serde_json::{Map, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    str::FromStr,
    sync::LazyLock,
};

type Result<T = ()> = std::result::Result<T, ApiError>;
type Object = Map<String, Value>;
const BRANCHES: &[&str] = &[
    "Люди",
    "Оборудование",
    "Материалы",
    "Методы",
    "Среда",
    "Измерения",
];
const MODES: &[&str] = &["serial", "parallel_independent", "parallel_split"];
const CYCLE_SOURCES: &[&str] = &["steps_sum", "measured_elapsed", "parallel_split_confirmed"];
const MUDA: &[&str] = &[
    "Перепроизводство",
    "Избыточные запасы",
    "Излишняя транспортировка",
    "Лишние движения",
    "Избыточная обработка",
    "Брак и переделка",
    "Ожидание",
];
static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\w.+%-]+@[\w.-]+\.[A-Za-z]{2,}").expect("static email pattern"));
static PHONE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^\p{L}\p{N}_])(?:\+7|8)[ ()-]*\d{3}[ ()-]*\d{3}[ ()-]*\d{2}[ ()-]*\d{2}(?:$|[^\p{L}\p{N}_])").expect("static phone pattern")
});
const FORBIDDEN: &[&str] = &[
    "password",
    "password_hash",
    "pass",
    "pwd",
    "secret",
    "jwt_secret_key",
    "bootstrap_token",
    "x_bootstrap_token",
    "x-bootstrap-token",
    "token",
    "access_token",
    "refresh_token",
    "pf_refresh_token",
    "authorization",
    "cookie",
    "set-cookie",
    "invite_code",
    "code_hash",
    "token_hash",
    "fio",
    "full_name",
    "first_name",
    "last_name",
    "middle_name",
    "surname",
    "patronymic",
    "email",
    "e_mail",
    "e-mail",
    "phone",
    "telephone",
    "mobile",
    "passport",
    "telegram",
    "ip",
    "ip_address",
    "client_ip",
    "remote_addr",
    "x-forwarded-for",
    "x_forwarded_for",
    "x-real-ip",
    "x_real_ip",
];

fn path(parent: &str, key: impl std::fmt::Display) -> String {
    format!("{parent}.{key}")
}
fn invalid(field: &str, code: &str, message: &str) -> ApiError {
    let mut error = ApiError::validation(field, message);
    error.field_errors[0]["code"] = Value::String(code.into());
    error
}
fn object<'a>(
    value: &'a Value,
    field: &str,
    required: &[&str],
    optional: &[&str],
) -> Result<&'a Object> {
    let obj = value
        .as_object()
        .ok_or_else(|| invalid(field, "DICT_TYPE", "Ожидался JSON-объект."))?;
    for key in required {
        if !obj.contains_key(*key) {
            return Err(invalid(
                &path(field, key),
                "MISSING",
                "Обязательное поле не заполнено.",
            ));
        }
    }
    for key in obj.keys() {
        if !required.contains(&key.as_str()) && !optional.contains(&key.as_str()) {
            return Err(invalid(
                &path(field, key),
                "EXTRA_FORBIDDEN",
                "Передано недопустимое лишнее поле.",
            ));
        }
    }
    Ok(obj)
}
fn string<'a>(value: &'a Value, field: &str, min: usize, max: usize) -> Result<&'a str> {
    let text = value
        .as_str()
        .ok_or_else(|| invalid(field, "STRING_TYPE", "Ожидалась строка."))?;
    let size = text.chars().count();
    if size < min {
        return Err(invalid(
            field,
            "STRING_TOO_SHORT",
            "Значение слишком короткое.",
        ));
    }
    if size > max {
        return Err(invalid(
            field,
            "STRING_TOO_LONG",
            "Значение превышает допустимую длину.",
        ));
    }
    Ok(text)
}
fn text(obj: &Object, key: &str, parent: &str, min: usize, max: usize) -> Result {
    string(&obj[key], &path(parent, key), min, max).map(|_| ())
}
fn key(obj: &Object, name: &str, parent: &str) -> Result {
    text(obj, name, parent, 1, 64)
}
fn boolean(value: &Value, field: &str) -> Result {
    if !value.is_boolean() {
        return Err(invalid(
            field,
            "BOOL_PARSING",
            "Ожидалось логическое значение (да/нет).",
        ));
    }
    Ok(())
}
fn choice(value: &Value, field: &str, choices: &[&str]) -> Result {
    if value.as_str().is_none_or(|v| !choices.contains(&v)) {
        return Err(invalid(
            field,
            "LITERAL_ERROR",
            "Указано недопустимое значение из списка разрешённых.",
        ));
    }
    Ok(())
}
fn numeric(
    value: &Value,
    field: &str,
    min: f64,
    max: f64,
    integer: bool,
    exclusive_min: bool,
) -> Result<f64> {
    let number = value
        .as_f64()
        .filter(|v| v.is_finite())
        .ok_or_else(|| invalid(field, "FINITE_NUMBER", "Ожидалось конечное число."))?;
    if integer
        && (number.fract() != 0.0
            || (value.as_i64().is_none()
                && value.as_u64().is_none()
                && !precise_decimal(&value.to_string())
                    .is_some_and(|n| n.normalized().fractional_digit_count() <= 0)))
    {
        return Err(invalid(field, "INT_FROM_FLOAT", "Ожидалось целое число."));
    }
    if number < min || (exclusive_min && number == min) {
        return Err(invalid(
            field,
            if exclusive_min {
                "GREATER_THAN"
            } else {
                "GREATER_THAN_EQUAL"
            },
            "Значение меньше допустимого минимума.",
        ));
    }
    if number > max {
        return Err(invalid(
            field,
            "LESS_THAN_EQUAL",
            "Значение превышает допустимый максимум.",
        ));
    }
    Ok(number)
}
fn nonnegative(obj: &Object, name: &str, parent: &str, integer: bool) -> Result {
    numeric(
        &obj[name],
        &path(parent, name),
        0.0,
        f64::MAX,
        integer,
        false,
    )
    .map(|_| ())
}
fn array<'a>(value: &'a Value, field: &str, min: usize, max: usize) -> Result<&'a Vec<Value>> {
    let values = value
        .as_array()
        .ok_or_else(|| invalid(field, "LIST_TYPE", "Ожидался список значений."))?;
    if values.len() < min || values.len() > max {
        return Err(invalid(
            field,
            if values.len() < min {
                "TOO_SHORT"
            } else {
                "TOO_LONG"
            },
            "Количество элементов вне допустимого диапазона.",
        ));
    }
    Ok(values)
}
fn optional(
    obj: &Object,
    name: &str,
    parent: &str,
    check: impl FnOnce(&Value, &str) -> Result,
) -> Result {
    if let Some(value) = obj.get(name).filter(|v| !v.is_null()) {
        check(value, &path(parent, name))?;
    }
    Ok(())
}
fn string_list(value: &Value, field: &str) -> Result {
    for (i, v) in array(value, field, 0, usize::MAX)?.iter().enumerate() {
        string(v, &path(field, i), 0, usize::MAX)?;
    }
    Ok(())
}
fn uuid(value: &Value, field: &str) -> Result {
    if value
        .as_str()
        .and_then(|v| uuid::Uuid::parse_str(v).ok())
        .is_none()
    {
        return Err(invalid(
            field,
            "UUID_PARSING",
            "Ожидался корректный идентификатор UUID.",
        ));
    }
    Ok(())
}
fn privacy_walk(value: &Value, field: &str, depth: usize) -> Result<usize> {
    if depth > 40 {
        return Err(ApiError::validation(
            field,
            "Превышена допустимая вложенность документа.",
        ));
    }
    let mut spaces = 0;
    match value {
        Value::Object(obj) => {
            spaces += obj.len() + obj.len().saturating_sub(1);
            for (key, value) in obj {
                if key.contains('\0') || FORBIDDEN.contains(&key.to_lowercase().as_str()) {
                    return Err(ApiError::validation(
                        field,
                        "Персональные данные и секреты в документе запрещены.",
                    ));
                }
                spaces += privacy_walk(value, field, depth + 1)?;
            }
        }
        Value::Array(values) => {
            spaces += values.len().saturating_sub(1);
            for value in values {
                spaces += privacy_walk(value, field, depth + 1)?;
            }
        }
        Value::String(text) if text.contains('\0') => {
            return Err(ApiError::validation(
                field,
                "Строка содержит недопустимый символ.",
            ));
        }
        Value::String(text) if EMAIL.is_match(text) || PHONE.is_match(text) => {
            return Err(ApiError::validation(
                field,
                "Персональные данные в документе запрещены.",
            ));
        }
        Value::Number(n)
            if n.as_f64().is_none()
                || (n.as_str().len() > 1024 || n.as_str().contains(['e', 'E']))
                    && precise_decimal(n.as_str()).is_none() =>
        {
            return Err(invalid(field, "FINITE_NUMBER", "Ожидалось конечное число."));
        }
        _ => {}
    }
    Ok(spaces)
}
/// Document privacy, depth and serialized-size guard (Python json.dumps separators).
pub fn guard_json(value: &Value) -> Result {
    let spaces = privacy_walk(value, "body", 0)?;
    let bytes = serde_json::to_vec(value)
        .map_err(|_| ApiError::validation("body", "Некорректный JSON."))?
        .len();
    if bytes.saturating_add(spaces) > 2_000_000 {
        return Err(ApiError::validation(
            "body",
            "Документ превышает допустимый размер 2 МБ.",
        ));
    }
    Ok(())
}

fn shift(value: &Value, parent: &str) -> Result {
    let obj = object(
        value,
        parent,
        &[
            "shiftLabel",
            "durationMin",
            "taktSec",
            "targetOutput",
            "vppLimitMin",
            "timeUnitConfirmed",
            "qualityYieldPct",
            "reworkUnits",
            "defectUnits",
            "initialPipelineWip",
            "singleSharedLogist",
            "marksMode",
        ],
        &[
            "initialWipByEdge",
            "simulationSeed",
            "controlMarkMinutes",
            "planProfile",
            "customPlanByMinute",
            "defectSequence",
            "reworkSequence",
        ],
    )?;
    text(obj, "shiftLabel", parent, 1, 120)?;
    for name in ["durationMin", "taktSec"] {
        numeric(
            &obj[name],
            &path(parent, name),
            0.0,
            i32::MAX as f64,
            true,
            true,
        )?;
    }
    numeric(
        &obj["targetOutput"],
        &path(parent, "targetOutput"),
        0.0,
        i32::MAX as f64,
        true,
        false,
    )?;
    numeric(
        &obj["vppLimitMin"],
        &path(parent, "vppLimitMin"),
        0.0,
        99_999_999.99,
        false,
        true,
    )?;
    if !precise_decimal(&obj["vppLimitMin"].to_string())
        .is_some_and(|n| n.normalized().fractional_digit_count() <= 2)
    {
        return Err(invalid(
            &path(parent, "vppLimitMin"),
            "MULTIPLE_OF",
            "Значение должно быть кратно 0.01.",
        ));
    }
    numeric(
        &obj["qualityYieldPct"],
        &path(parent, "qualityYieldPct"),
        0.0,
        100.0,
        false,
        false,
    )?;
    for name in ["reworkUnits", "defectUnits"] {
        nonnegative(obj, name, parent, false)?;
    }
    for name in [
        "timeUnitConfirmed",
        "initialPipelineWip",
        "singleSharedLogist",
    ] {
        boolean(&obj[name], &path(parent, name))?;
    }
    choice(
        &obj["marksMode"],
        &path(parent, "marksMode"),
        &["auto", "manual"],
    )?;
    optional(obj, "simulationSeed", parent, |v, p| {
        numeric(v, p, -f64::MAX, f64::MAX, true, false).map(|_| ())
    })?;
    optional(obj, "planProfile", parent, |v, p| {
        choice(v, p, &["linear", "custom"])
    })?;
    for name in ["initialWipByEdge", "customPlanByMinute"] {
        optional(obj, name, parent, |v, p| {
            let map = v
                .as_object()
                .ok_or_else(|| invalid(p, "DICT_TYPE", "Ожидался JSON-объект."))?;
            for (k, v) in map {
                numeric(v, &path(p, k), 0.0, f64::MAX, true, false)?;
            }
            Ok(())
        })?;
    }
    optional(obj, "controlMarkMinutes", parent, |v, p| {
        for (i, v) in array(v, p, 0, usize::MAX)?.iter().enumerate() {
            numeric(v, &path(p, i), 0.0, f64::MAX, false, false)?;
        }
        Ok(())
    })?;
    for name in ["defectSequence", "reworkSequence"] {
        optional(obj, name, parent, |v, p| {
            for (i, v) in array(v, p, 0, usize::MAX)?.iter().enumerate() {
                boolean(v, &path(p, i))?;
            }
            Ok(())
        })?;
    }
    Ok(())
}
fn execution(obj: &Object, parent: &str) -> Result {
    optional(obj, "executionMode", parent, |v, p| choice(v, p, MODES))?;
    optional(obj, "cycleTimeSource", parent, |v, p| {
        choice(v, p, CYCLE_SOURCES)
    })?;
    optional(obj, "elapsedCycleSec", parent, |v, p| {
        numeric(v, p, 0.0, f64::MAX, false, false).map(|_| ())
    })?;
    optional(obj, "assignedStaffIds", parent, string_list)
}
fn group(value: &Value, parent: &str) -> Result {
    let obj = object(
        value,
        parent,
        &[
            "id",
            "code",
            "title",
            "kind",
            "x",
            "y",
            "w",
            "h",
            "staff",
            "tableCostRub",
            "equipmentCostRub",
            "areaSqm",
            "locked",
        ],
        &[
            "executionMode",
            "elapsedCycleSec",
            "cycleTimeSource",
            "assignedStaffIds",
            "collapsed",
        ],
    )?;
    key(obj, "id", parent)?;
    text(obj, "code", parent, 0, usize::MAX)?;
    text(obj, "title", parent, 0, 200)?;
    choice(
        &obj["kind"],
        &path(parent, "kind"),
        &["workstation", "assembly", "otk", "zone"],
    )?;
    for name in ["x", "y"] {
        numeric(
            &obj[name],
            &path(parent, name),
            -f64::MAX,
            f64::MAX,
            false,
            false,
        )?;
    }
    for name in ["w", "h"] {
        numeric(&obj[name], &path(parent, name), 0.0, f64::MAX, false, true)?;
    }
    numeric(
        &obj["staff"],
        &path(parent, "staff"),
        1.0,
        f64::MAX,
        true,
        false,
    )?;
    for name in ["tableCostRub", "equipmentCostRub", "areaSqm"] {
        nonnegative(obj, name, parent, false)?;
    }
    boolean(&obj["locked"], &path(parent, "locked"))?;
    optional(obj, "collapsed", parent, boolean)?;
    execution(obj, parent)
}
fn node(value: &Value, parent: &str) -> Result {
    let obj = object(
        value,
        parent,
        &[
            "id",
            "kind",
            "title",
            "x",
            "y",
            "timeValue",
            "timeUnit",
            "staff",
            "overheadRub",
            "locked",
        ],
        &[
            "executionMode",
            "elapsedCycleSec",
            "cycleTimeSource",
            "assignedStaffIds",
            "stationGroupId",
            "stepNo",
            "dependsOnStepIds",
            "qualityCriterion",
            "tooling",
            "requiredSkill",
            "stockQty",
            "capacityQty",
            "unitPriceRub",
            "targetRatePerShift",
            "storageRule",
            "refSheetId",
        ],
    )?;
    key(obj, "id", parent)?;
    text(obj, "title", parent, 0, 200)?;
    choice(
        &obj["kind"],
        &path(parent, "kind"),
        &[
            "warehouse",
            "output",
            "workstation",
            "machine",
            "assembly",
            "otk",
            "operation",
            "step",
            "ref",
        ],
    )?;
    for name in ["x", "y"] {
        numeric(
            &obj[name],
            &path(parent, name),
            -f64::MAX,
            f64::MAX,
            false,
            false,
        )?;
    }
    optional(obj, "timeValue", parent, |v, p| {
        numeric(v, p, 0.0, f64::MAX, false, false).map(|_| ())
    })?;
    optional(obj, "timeUnit", parent, |v, p| {
        choice(v, p, &["сек", "мин"])
    })?;
    nonnegative(obj, "staff", parent, true)?;
    nonnegative(obj, "overheadRub", parent, false)?;
    boolean(&obj["locked"], &path(parent, "locked"))?;
    execution(obj, parent)?;
    for name in ["stationGroupId", "refSheetId"] {
        optional(obj, name, parent, |v, p| string(v, p, 1, 64).map(|_| ()))?;
    }
    optional(obj, "stepNo", parent, |v, p| {
        numeric(v, p, 1.0, f64::MAX, true, false).map(|_| ())
    })?;
    optional(obj, "dependsOnStepIds", parent, string_list)?;
    for name in [
        "qualityCriterion",
        "tooling",
        "requiredSkill",
        "storageRule",
    ] {
        optional(obj, name, parent, |v, p| {
            string(v, p, 0, usize::MAX).map(|_| ())
        })?;
    }
    for name in ["stockQty", "capacityQty", "targetRatePerShift"] {
        optional(obj, name, parent, |v, p| {
            numeric(v, p, 0.0, f64::MAX, true, false).map(|_| ())
        })?;
    }
    optional(obj, "unitPriceRub", parent, |v, p| {
        numeric(v, p, 0.0, f64::MAX, false, false).map(|_| ())
    })
}
fn edge(value: &Value, parent: &str) -> Result {
    let obj = object(
        value,
        parent,
        &[
            "id",
            "from",
            "to",
            "method",
            "timeValue",
            "timeUnit",
            "batchSize",
            "costRub",
        ],
        &["bufferCapacity"],
    )?;
    for name in ["id", "to"] {
        key(obj, name, parent)?;
    }
    text(obj, "from", parent, 0, usize::MAX)?;
    choice(
        &obj["method"],
        &path(parent, "method"),
        &[
            "Вручную",
            "Тележка",
            "Машина",
            "Грузовик",
            "Последовательность",
            "Переход между столами",
        ],
    )?;
    optional(obj, "timeValue", parent, |v, p| {
        numeric(v, p, 0.0, f64::MAX, false, false).map(|_| ())
    })?;
    optional(obj, "timeUnit", parent, |v, p| {
        choice(v, p, &["сек", "мин"])
    })?;
    numeric(
        &obj["batchSize"],
        &path(parent, "batchSize"),
        1.0,
        f64::MAX,
        true,
        false,
    )?;
    optional(obj, "bufferCapacity", parent, |v, p| {
        numeric(v, p, 0.0, f64::MAX, true, false).map(|_| ())
    })?;
    nonnegative(obj, "costRub", parent, false)
}
fn sticky(value: &Value, parent: &str) -> Result {
    let obj = object(value, parent, &["id", "x", "y", "text"], &[])?;
    key(obj, "id", parent)?;
    text(obj, "text", parent, 0, 10000)?;
    for name in ["x", "y"] {
        numeric(
            &obj[name],
            &path(parent, name),
            -f64::MAX,
            f64::MAX,
            false,
            false,
        )?;
    }
    Ok(())
}
fn mark(value: &Value, parent: &str, computed: bool) -> Result {
    let required = if computed {
        &["minute", "plan", "fact", "reason", "deviation"][..]
    } else {
        &["minute", "plan", "fact", "reason"][..]
    };
    let obj = object(value, parent, required, &[])?;
    for name in ["minute", "plan", "fact"] {
        nonnegative(obj, name, parent, false)?;
    }
    text(obj, "reason", parent, 0, 2000)?;
    if computed {
        numeric(
            &obj["deviation"],
            &path(parent, "deviation"),
            -f64::MAX,
            f64::MAX,
            false,
            false,
        )?;
    }
    Ok(())
}
fn nzp(value: &Value, parent: &str) -> Result {
    let obj = object(
        value,
        parent,
        &["id", "name", "priceRub", "qtyStart", "qtyEnd", "isFastener"],
        &[],
    )?;
    key(obj, "id", parent)?;
    text(obj, "name", parent, 0, 200)?;
    for name in ["priceRub", "qtyStart", "qtyEnd"] {
        nonnegative(obj, name, parent, false)?;
    }
    boolean(&obj["isFastener"], &path(parent, "isFastener"))
}
fn safety(value: &Value, parent: &str) -> Result {
    let obj = object(
        value,
        parent,
        &["accidentsCount", "nearMissCount", "violations"],
        &[],
    )?;
    for name in ["accidentsCount", "nearMissCount"] {
        nonnegative(obj, name, parent, true)?;
    }
    for (i, value) in array(
        &obj["violations"],
        &path(parent, "violations"),
        0,
        usize::MAX,
    )?
    .iter()
    .enumerate()
    {
        let p = path(&path(parent, "violations"), i);
        let obj = object(value, &p, &["id", "title", "count"], &[])?;
        key(obj, "id", &p)?;
        text(obj, "title", &p, 0, usize::MAX)?;
        nonnegative(obj, "count", &p, true)?;
    }
    Ok(())
}
fn personnel(value: &Value, parent: &str) -> Result {
    let obj = object(
        value,
        parent,
        &["workScore", "teamScore", "leaderScore", "idleLimitPct"],
        &[],
    )?;
    for name in ["workScore", "teamScore", "leaderScore", "idleLimitPct"] {
        numeric(
            &obj[name],
            &path(parent, name),
            0.0,
            if name == "idleLimitPct" { 100.0 } else { 10.0 },
            false,
            false,
        )?;
    }
    Ok(())
}
fn finance(value: &Value, parent: &str) -> Result {
    let money = &[
        "operatorWageRub",
        "logistWageRub",
        "otkWageRub",
        "prodLeadWageRub",
        "laborManagerWageRub",
        "imprManagerWageRub",
        "areaRatePerSqmRub",
        "totalAreaSqm",
        "tableCostRub",
        "screwdriverCostRub",
        "materialCostPerUnitRub",
        "fixedOverheadOhrRub",
        "safetyFinePerViolationRub",
        "revenuePerUnitRub",
        "clientClaimsRub",
    ];
    let counts = &[
        "logistCount",
        "otkCount",
        "imprManagerCount",
        "screwdriversCount",
    ];
    let mut required = money.to_vec();
    required.extend(counts);
    required.extend([
        "costPeriod",
        "shiftCountPerPeriod",
        "workingDaysPerPeriod",
        "depreciationPeriodShifts",
        "depreciationMode",
        "costAccountingMode",
        "deriveCountsFromGraph",
        "fixedOverheadAllocationFactor",
    ]);
    let obj = object(value, parent, &required, &[])?;
    for name in money {
        nonnegative(obj, name, parent, false)?;
    }
    for name in counts {
        nonnegative(obj, name, parent, true)?;
    }
    for name in ["shiftCountPerPeriod", "workingDaysPerPeriod"] {
        numeric(&obj[name], &path(parent, name), 1.0, f64::MAX, true, false)?;
    }
    numeric(
        &obj["depreciationPeriodShifts"],
        &path(parent, "depreciationPeriodShifts"),
        1.0,
        f64::MAX,
        false,
        false,
    )?;
    numeric(
        &obj["fixedOverheadAllocationFactor"],
        &path(parent, "fixedOverheadAllocationFactor"),
        0.0,
        1.0,
        false,
        false,
    )?;
    choice(
        &obj["costPeriod"],
        &path(parent, "costPeriod"),
        &["shift", "month", "year"],
    )?;
    choice(
        &obj["depreciationMode"],
        &path(parent, "depreciationMode"),
        &[
            "per_period_allocated",
            "full_capex_shift_provisional",
            "excluded_from_unit_cost",
        ],
    )?;
    choice(
        &obj["costAccountingMode"],
        &path(parent, "costAccountingMode"),
        &["normalized_period", "rck_stand_provisional"],
    )?;
    boolean(
        &obj["deriveCountsFromGraph"],
        &path(parent, "deriveCountsFromGraph"),
    )
}

fn graph(obj: &Object, parent: &str) -> Result {
    let groups = obj["groups"].as_array().expect("validated groups");
    let nodes = obj["nodes"].as_array().expect("validated nodes");
    let edges = obj["edges"].as_array().expect("validated edges");
    let mut ids = HashSet::new();
    let mut group_ids = HashSet::new();
    let mut kinds = HashMap::new();
    for group in groups {
        let id = group["id"].as_str().unwrap();
        if !ids.insert(id) {
            return Err(ApiError::validation(
                parent,
                "Идентификаторы элементов графа должны быть уникальны.",
            ));
        }
        group_ids.insert(id);
    }
    for node in nodes {
        let id = node["id"].as_str().unwrap();
        if !ids.insert(id) {
            return Err(ApiError::validation(
                parent,
                "Идентификаторы элементов графа должны быть уникальны.",
            ));
        }
        kinds.insert(id, node["kind"].as_str().unwrap());
        if node["kind"] == "step"
            && node
                .get("stationGroupId")
                .and_then(Value::as_str)
                .is_none_or(|id| !group_ids.contains(id))
        {
            return Err(ApiError::validation(
                parent,
                "Шаг должен ссылаться на существующую группу.",
            ));
        }
    }
    let mut edge_ids = HashSet::new();
    let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut indegree: HashMap<&str, usize> = ids.iter().map(|id| (*id, 0)).collect();
    for edge in edges {
        if !edge_ids.insert(edge["id"].as_str().unwrap()) {
            return Err(ApiError::validation(
                parent,
                "Идентификаторы элементов графа должны быть уникальны.",
            ));
        }
        let from = edge["from"].as_str().unwrap();
        let to = edge["to"].as_str().unwrap();
        if !ids.contains(from) || !ids.contains(to) {
            return Err(ApiError::validation(
                parent,
                "Ребро ссылается на отсутствующий узел.",
            ));
        }
        if kinds.get(from) == Some(&"ref") || kinds.get(to) == Some(&"ref") {
            return Err(ApiError::validation(
                parent,
                "Навигационные ссылки не участвуют в графе процесса.",
            ));
        }
        adjacency.entry(from).or_default().push(to);
        *indegree.get_mut(to).unwrap() += 1;
    }
    let mut pending: VecDeque<&str> = indegree
        .iter()
        .filter_map(|(id, count)| (*count == 0).then_some(*id))
        .collect();
    let mut visited = 0;
    while let Some(id) = pending.pop_front() {
        visited += 1;
        if let Some(children) = adjacency.get(id) {
            for child in children {
                let degree = indegree.get_mut(child).unwrap();
                *degree -= 1;
                if *degree == 0 {
                    pending.push_back(child);
                }
            }
        }
    }
    if visited != ids.len() {
        return Err(ApiError::validation(parent, "Граф процесса содержит цикл."));
    }
    Ok(())
}
fn js_whitespace(c: char) -> bool {
    matches!(c,'\u{0009}'..='\u{000D}'|'\u{0020}'|'\u{00A0}'|'\u{1680}'|'\u{2000}'..='\u{200A}'|'\u{2028}'|'\u{2029}'|'\u{202F}'|'\u{205F}'|'\u{3000}'|'\u{FEFF}')
}
fn hierarchy_key<'a>(value: &'a Value, field: &str, max: usize) -> Result<&'a str> {
    let text = string(value, field, 1, max)?;
    if text.trim_matches(js_whitespace).is_empty() {
        return Err(ApiError::validation(
            field,
            "Название и идентификаторы контейнера не могут быть пустыми.",
        ));
    }
    Ok(text)
}
fn hierarchy(value: &Value, sheet: &Object, parent: &str) -> Result {
    let obj = object(value, parent, &["containers"], &[])?;
    let containers = array(&obj["containers"], &path(parent, "containers"), 1, 1000)?;
    let mut source = HashSet::new();
    let mut eligible = HashSet::new();
    for name in ["groups", "nodes", "edges", "stickies"] {
        for item in sheet[name].as_array().unwrap() {
            let id = item["id"].as_str().unwrap();
            source.insert(id);
            if name == "groups"
                || (name == "nodes"
                    && ["workstation", "machine", "assembly", "otk", "operation"]
                        .contains(&item["kind"].as_str().unwrap()))
            {
                eligible.insert(id);
            }
        }
    }
    let mut indices = HashMap::new();
    let mut owners = HashSet::new();
    let mut member_count = 0usize;
    for (i, value) in containers.iter().enumerate() {
        let p = path(&path(parent, "containers"), i);
        let obj = object(
            value,
            &p,
            &["id", "title", "parentContainerId", "memberEntityIds"],
            &[],
        )?;
        let id = hierarchy_key(&obj["id"], &path(&p, "id"), 64)?;
        hierarchy_key(&obj["title"], &path(&p, "title"), 200)?;
        if !obj["parentContainerId"].is_null() {
            hierarchy_key(
                &obj["parentContainerId"],
                &path(&p, "parentContainerId"),
                64,
            )?;
        }
        if source.contains(id) || indices.insert(id, i).is_some() {
            return Err(ApiError::validation(
                &path(&p, "id"),
                "Идентификатор контейнера должен быть уникальным на листе.",
            ));
        }
        let members = array(
            &obj["memberEntityIds"],
            &path(&p, "memberEntityIds"),
            0,
            6000,
        )?;
        member_count += members.len();
        if member_count > 6000 {
            return Err(ApiError::validation(
                &path(&p, "memberEntityIds"),
                "Состав иерархии превышает 6000 участников.",
            ));
        }
        for (j, member) in members.iter().enumerate() {
            let mp = path(&path(&p, "memberEntityIds"), j);
            let member = hierarchy_key(member, &mp, 64)?;
            if !eligible.contains(member) {
                return Err(ApiError::validation(
                    &mp,
                    "Участник должен быть существующим РМ или производственным узлом.",
                ));
            }
            if !owners.insert(member) {
                return Err(ApiError::validation(
                    &mp,
                    "Производственная сущность входит только в один контейнер.",
                ));
            }
        }
    }
    let mut depths = vec![0usize; containers.len()];
    for (i, depth) in depths.iter_mut().enumerate() {
        let p = path(&path(&path(parent, "containers"), i), "parentContainerId");
        let mut seen = HashSet::new();
        let mut current = Some(i);
        while let Some(index) = current {
            if !seen.insert(index) {
                return Err(ApiError::validation(
                    &p,
                    "Иерархия контейнеров содержит цикл.",
                ));
            }
            if seen.len() > 32 {
                return Err(ApiError::validation(
                    &p,
                    "Глубина иерархии не должна превышать 32 уровня.",
                ));
            }
            current = match containers[index]["parentContainerId"].as_str() {
                Some(parent) => Some(*indices.get(parent).ok_or_else(|| {
                    ApiError::validation(&p, "Родительский контейнер отсутствует на листе.")
                })?),
                None => None,
            };
        }
        *depth = seen.len();
    }
    let mut counts: Vec<usize> = containers
        .iter()
        .map(|c| c["memberEntityIds"].as_array().unwrap().len())
        .collect();
    let mut order: Vec<usize> = (0..containers.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(depths[*i]));
    for i in order {
        if counts[i] == 0 {
            return Err(ApiError::validation(
                &path(&path(parent, "containers"), i),
                "Контейнер должен содержать производственную сущность прямо или через потомков.",
            ));
        }
        if let Some(parent) = containers[i]["parentContainerId"].as_str() {
            counts[indices[parent]] += counts[i];
        }
    }
    Ok(())
}
// Pydantic accepts integer-valued JSON numbers, including 2.0 and 3e0.
// Compare exactly so a fractional token cannot round to a supported version.
fn schema_integer(value: &Value) -> Option<u8> {
    let n = precise_decimal(value.as_number()?.as_str())?;
    [2u8, 3].into_iter().find(|v| n == *v)
}
fn sheet_at(value: &Value, parent: &str) -> Result {
    let required = &[
        "id",
        "name",
        "schemaVersion",
        "viewLevel",
        "shiftConfig",
        "groups",
        "nodes",
        "edges",
        "stickies",
        "manualMarks",
        "nzpItems",
        "safety",
        "personnel",
        "finance",
        "testDivZeroMode",
    ];
    let version = schema_integer(&value["schemaVersion"]);
    if version.is_none() {
        return Err(invalid(
            &path(parent, "schemaVersion"),
            "LITERAL_ERROR",
            "Поддерживаются только версии схемы 2 и 3.",
        ));
    }
    let obj = object(
        value,
        parent,
        required,
        if version == Some(3) {
            &["hierarchy"]
        } else {
            &[]
        },
    )?;
    key(obj, "id", parent)?;
    text(obj, "name", parent, 1, 200)?;
    choice(
        &obj["viewLevel"],
        &path(parent, "viewLevel"),
        &["stations", "steps"],
    )?;
    shift(&obj["shiftConfig"], &path(parent, "shiftConfig"))?;
    for (name, max, check) in [
        ("groups", 1000, group as fn(&Value, &str) -> Result),
        ("nodes", 5000, node),
        ("edges", 10000, edge),
        ("stickies", 1000, sticky),
        ("nzpItems", usize::MAX, nzp),
    ] {
        let p = path(parent, name);
        for (i, item) in array(&obj[name], &p, 0, max)?.iter().enumerate() {
            check(item, &path(&p, i))?;
        }
    }
    let p = path(parent, "manualMarks");
    for (i, item) in array(&obj["manualMarks"], &p, 0, usize::MAX)?
        .iter()
        .enumerate()
    {
        mark(item, &path(&p, i), false)?;
    }
    safety(&obj["safety"], &path(parent, "safety"))?;
    personnel(&obj["personnel"], &path(parent, "personnel"))?;
    finance(&obj["finance"], &path(parent, "finance"))?;
    boolean(&obj["testDivZeroMode"], &path(parent, "testDivZeroMode"))?;
    graph(obj, parent)?;
    if let Some(value) = obj.get("hierarchy") {
        hierarchy(value, obj, &path(parent, "hierarchy"))?;
    }
    Ok(())
}
pub fn sheet(value: &Value) -> Result {
    guard_json(value)?;
    sheet_at(value, "body")
}
fn sheets(
    value: &Value,
    parent: &str,
    version: &Value,
    active: &Value,
    baseline: Option<&Value>,
) -> Result {
    let version = schema_integer(version);
    if version.is_none() {
        return Err(invalid(
            parent,
            "LITERAL_ERROR",
            "Поддерживаются только версии схемы 2 и 3.",
        ));
    }
    let values = array(value, parent, 1, 30)?;
    let mut ids = HashSet::new();
    for (i, item) in values.iter().enumerate() {
        sheet_at(item, &path(parent, i))?;
        if schema_integer(&item["schemaVersion"]) != version {
            return Err(ApiError::validation(
                parent,
                "Версии документа и всех листов должны совпадать.",
            ));
        }
        if !ids.insert(item["id"].as_str().unwrap()) {
            return Err(ApiError::validation(
                parent,
                "Идентификаторы листов должны быть уникальны.",
            ));
        }
    }
    if !active.as_str().is_some_and(|id| ids.contains(id))
        || baseline.is_some_and(|v| !v.is_null() && !v.as_str().is_some_and(|id| ids.contains(id)))
    {
        return Err(ApiError::validation(
            parent,
            "Выбранный лист отсутствует в документе.",
        ));
    }
    for item in values {
        for node in item["nodes"].as_array().unwrap() {
            if node["kind"] == "ref"
                && node
                    .get("refSheetId")
                    .and_then(Value::as_str)
                    .is_some_and(|id| !ids.contains(id))
            {
                return Err(ApiError::validation(
                    parent,
                    "Сначала удалите или измените ссылки на удаляемый лист.",
                ));
            }
        }
    }
    Ok(())
}
pub fn document(value: &Value) -> Result {
    guard_json(value)?;
    let obj = object(
        value,
        "body",
        &[
            "id",
            "teamId",
            "name",
            "templateCode",
            "schemaVersion",
            "activeSheetId",
            "sheets",
            "version",
            "updatedAt",
        ],
        &["compareBaselineSheetId", "losses"],
    )?;
    for name in ["id", "teamId", "updatedAt"] {
        text(obj, name, "body", 0, usize::MAX)?;
    }
    text(obj, "name", "body", 1, 200)?;
    text(obj, "templateCode", "body", 0, 64)?;
    key(obj, "activeSheetId", "body")?;
    optional(obj, "compareBaselineSheetId", "body", |v, p| {
        string(v, p, 1, 64).map(|_| ())
    })?;
    numeric(&obj["version"], "body.version", 1.0, f64::MAX, true, false)?;
    sheets(
        &obj["sheets"],
        "body.sheets",
        &obj["schemaVersion"],
        &obj["activeSheetId"],
        obj.get("compareBaselineSheetId"),
    )?;
    if let Some(losses) = obj.get("losses") {
        let ids: HashSet<&str> = obj["sheets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_str().unwrap())
            .collect();
        for (i, value) in array(losses, "body.losses", 0, usize::MAX)?
            .iter()
            .enumerate()
        {
            let p = path("body.losses", i);
            loss_document(value, &p)?;
            if !ids.contains(value["sheetId"].as_str().unwrap()) {
                return Err(ApiError::validation(
                    &p,
                    "Карточка потерь ссылается на отсутствующий лист.",
                ));
            }
        }
    }
    Ok(())
}
pub fn project_update(value: &Value) -> Result {
    guard_json(value)?;
    let obj = object(
        value,
        "body",
        &["expected_version", "name", "active_sheet_id", "sheets"],
        &["schema_version", "compare_baseline_sheet_id"],
    )?;
    numeric(
        &obj["expected_version"],
        "body.expected_version",
        1.0,
        i32::MAX as f64,
        true,
        false,
    )?;
    text(obj, "name", "body", 1, 200)?;
    key(obj, "active_sheet_id", "body")?;
    optional(obj, "compare_baseline_sheet_id", "body", |v, p| {
        string(v, p, 1, 64).map(|_| ())
    })?;
    sheets(
        &obj["sheets"],
        "body.sheets",
        obj.get("schema_version").unwrap_or(&Value::from(2)),
        &obj["active_sheet_id"],
        obj.get("compare_baseline_sheet_id"),
    )
}
fn analysis(value: &Value, parent: &str, flattened: bool) -> Result {
    let required = &[
        "whys",
        "rootWhyIndex",
        "ishikawa6M",
        "d3Containment",
        "d5Action",
        "targetMetric",
        "d8Standardization",
    ];
    let obj = if flattened {
        value
            .as_object()
            .ok_or_else(|| ApiError::validation(parent, "Ожидался JSON-объект."))?
    } else {
        object(
            value,
            parent,
            required,
            &["rootIshikawaBranch", "linkedOptimizationAction"],
        )?
    };
    let whys = array(&obj["whys"], &path(parent, "whys"), 0, 5)?;
    for (i, value) in whys.iter().enumerate() {
        string(value, &path(&path(parent, "whys"), i), 0, usize::MAX)?;
    }
    let root = numeric(
        &obj["rootWhyIndex"],
        &path(parent, "rootWhyIndex"),
        -1.0,
        4.0,
        true,
        false,
    )? as i64;
    if root >= whys.len() as i64 {
        return Err(ApiError::validation(
            parent,
            "Индекс корневой причины вне списка причин.",
        ));
    }
    let branches = object(
        &obj["ishikawa6M"],
        &path(parent, "ishikawa6M"),
        BRANCHES,
        &[],
    )?;
    for name in BRANCHES {
        text(branches, name, &path(parent, "ishikawa6M"), 0, usize::MAX)?;
    }
    optional(obj, "rootIshikawaBranch", parent, |v, p| {
        choice(v, p, BRANCHES)
    })?;
    if let Some(branch) = obj.get("rootIshikawaBranch").and_then(Value::as_str) {
        if root != -1 {
            return Err(ApiError::validation(
                parent,
                "Выберите корень либо из 5 почему, либо из Исикавы.",
            ));
        }
        if branches[branch].as_str().unwrap().trim().is_empty() {
            return Err(ApiError::validation(
                parent,
                "Выбранная ветка Исикавы должна содержать текст.",
            ));
        }
    }
    for name in ["d3Containment", "d5Action", "d8Standardization"] {
        text(obj, name, parent, 0, usize::MAX)?;
    }
    choice(
        &obj["targetMetric"],
        &path(parent, "targetMetric"),
        &["vpp", "output", "nzp"],
    )?;
    optional(obj, "linkedOptimizationAction", parent, |v, p| {
        choice(v, p, &["pei_batch_1", "rebalance_bottleneck", "custom"])
    })
}
fn loss_document(value: &Value, parent: &str) -> Result {
    let obj = object(
        value,
        parent,
        &[
            "id",
            "sheetId",
            "nodeOrEdgeId",
            "nodeTitle",
            "mudaType",
            "observation",
            "status",
            "whys",
            "rootWhyIndex",
            "ishikawa6M",
            "d3Containment",
            "d5Action",
            "targetMetric",
            "d8Standardization",
        ],
        &[
            "rootIshikawaBranch",
            "linkedOptimizationAction",
            "version",
            "updatedAt",
        ],
    )?;
    uuid(&obj["id"], &path(parent, "id"))?;
    for name in ["sheetId", "nodeOrEdgeId"] {
        key(obj, name, parent)?;
    }
    text(obj, "nodeTitle", parent, 0, 200)?;
    text(obj, "mudaType", parent, 0, 64)?;
    text(obj, "observation", parent, 0, 10000)?;
    choice(
        &obj["status"],
        &path(parent, "status"),
        &["draft", "applied"],
    )?;
    optional(obj, "version", parent, |v, p| {
        numeric(v, p, 1.0, f64::MAX, true, false).map(|_| ())
    })?;
    optional(obj, "updatedAt", parent, |v, p| {
        string(v, p, 0, usize::MAX).map(|_| ())
    })?;
    analysis(value, parent, true)
}
pub fn loss(value: &Value, update: bool) -> Result {
    guard_json(value)?;
    let mut required = vec![
        "node_or_edge_id",
        "node_title",
        "muda_type",
        "observation",
        "analysis",
    ];
    required.push(if update {
        "expected_version"
    } else {
        "sheet_key"
    });
    let obj = object(
        value,
        "body",
        &required,
        if update {
            &["status"]
        } else {
            &["status", "id"]
        },
    )?;
    key(obj, "node_or_edge_id", "body")?;
    text(obj, "node_title", "body", 0, 200)?;
    text(obj, "observation", "body", 0, 10000)?;
    choice(&obj["muda_type"], "body.muda_type", MUDA)?;
    if let Some(value) = obj.get("status") {
        choice(value, "body.status", &["draft", "applied"])?;
    }
    if update {
        numeric(
            &obj["expected_version"],
            "body.expected_version",
            1.0,
            i32::MAX as f64,
            true,
            false,
        )?;
    } else {
        key(obj, "sheet_key", "body")?;
        optional(obj, "id", "body", uuid)?;
    }
    analysis(&obj["analysis"], "body.analysis", false)
}
// Bound scale before normalization or transfer to PostgreSQL. A short
// exponent can otherwise request more digits than the wire type can encode.
fn precise_decimal(text: &str) -> Option<BigDecimal> {
    if text.len() > 1024 {
        return None;
    }
    let number = BigDecimal::from_str(text).ok()?;
    (number.fractional_digit_count().unsigned_abs() <= 16383).then_some(number)
}
fn decimal(
    value: &Value,
    field: &str,
    digits: u64,
    places: i64,
    nonnegative: bool,
) -> Result<BigDecimal> {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => {
            return Err(invalid(
                field,
                "DECIMAL_PARSING",
                "Ожидалось десятичное число.",
            ));
        }
    };
    if text.len() > 1024 {
        return Err(invalid(
            field,
            "DECIMAL_MAX_DIGITS",
            "Превышена допустимая точность десятичного числа.",
        ));
    }
    let number = precise_decimal(&text).ok_or_else(|| {
        invalid(
            field,
            "DECIMAL_PARSING",
            "Ожидалось конечное десятичное число.",
        )
    })?;
    if nonnegative && number < BigDecimal::zero() {
        return Err(invalid(
            field,
            "GREATER_THAN_EQUAL",
            "Значение не может быть отрицательным.",
        ));
    }
    let normalized = number.normalized();
    let (coefficient, scale) = normalized.as_bigint_and_exponent();
    let count = coefficient.to_str_radix(10).trim_start_matches('-').len() as u64;
    let whole = if scale < 0 {
        count.saturating_add(scale.unsigned_abs())
    } else {
        count.saturating_sub(scale as u64)
    };
    let total = if scale > 0 {
        count.max(scale as u64)
    } else {
        whole
    };
    if total > digits {
        return Err(invalid(
            field,
            "DECIMAL_MAX_DIGITS",
            "Превышена допустимая точность десятичного числа.",
        ));
    }
    if scale > places {
        return Err(invalid(
            field,
            "DECIMAL_MAX_PLACES",
            "Слишком много знаков после десятичной точки.",
        ));
    }
    if whole > digits - places as u64 {
        return Err(invalid(
            field,
            "DECIMAL_WHOLE_DIGITS",
            "Слишком много цифр в целой части числа.",
        ));
    }
    Ok(number)
}
pub fn run(value: &Value) -> Result {
    let required = &[
        "sheet_key",
        "project_version",
        "engine_version",
        "schema_version",
        "input_hash",
        "input_snapshot",
        "valid_output",
        "raw_output",
        "vpp_min",
        "bottleneck_node",
        "bottleneck_load_pct",
        "nzp_qty",
        "nzp_rub",
        "total_cost_rub",
        "revenue_rub",
        "profit_rub",
        "unit_cost_rub",
        "division_by_zero",
        "marks",
        "summary",
    ];
    let obj = object(value, "body", required, &[])?;
    // Decimal strings are quantities rather than phone/contact text. All other
    // submitted text and nested JSON still receives the privacy guard.
    let mut scanned = value.clone();
    for name in [
        "valid_output",
        "vpp_min",
        "bottleneck_load_pct",
        "nzp_qty",
        "nzp_rub",
        "total_cost_rub",
        "revenue_rub",
        "profit_rub",
        "unit_cost_rub",
    ] {
        if let Some(text) = obj[name].as_str().filter(|s| precise_decimal(s).is_some()) {
            scanned[name] = Value::String("x".repeat(text.len()));
        }
    }
    guard_json(&scanned)?;
    key(obj, "sheet_key", "body")?;
    numeric(
        &obj["project_version"],
        "body.project_version",
        1.0,
        i32::MAX as f64,
        true,
        false,
    )?;
    text(obj, "engine_version", "body", 1, 32)?;
    let version = schema_integer(&obj["schema_version"]);
    if version.is_none() || schema_integer(&obj["input_snapshot"]["schemaVersion"]) != version {
        return Err(ApiError::validation(
            "body.schema_version",
            "schema_version должен совпадать с поддерживаемой input_snapshot.schemaVersion (2 или 3).",
        ));
    }
    let hash = string(&obj["input_hash"], "body.input_hash", 64, 64)?;
    if !hash
        .bytes()
        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err(invalid(
            "body.input_hash",
            "STRING_PATTERN_MISMATCH",
            "Значение не соответствует допустимому формату.",
        ));
    }
    sheet_at(&obj["input_snapshot"], "body.input_snapshot")?;
    let output = if obj["valid_output"].is_null() {
        None
    } else {
        Some(decimal(
            &obj["valid_output"],
            "body.valid_output",
            38,
            18,
            true,
        )?)
    };
    for name in ["vpp_min", "bottleneck_load_pct"] {
        if !obj[name].is_null() {
            decimal(&obj[name], &path("body", name), 38, 18, true)?;
        }
    }
    decimal(&obj["nzp_qty"], "body.nzp_qty", 38, 18, true)?;
    for name in ["nzp_rub", "total_cost_rub", "revenue_rub", "profit_rub"] {
        decimal(&obj[name], &path("body", name), 14, 2, name != "profit_rub")?;
    }
    if !obj["unit_cost_rub"].is_null() {
        decimal(&obj["unit_cost_rub"], "body.unit_cost_rub", 14, 2, true)?;
    }
    optional(obj, "raw_output", "body", |v, p| {
        numeric(v, p, 0.0, i32::MAX as f64, true, false).map(|_| ())
    })?;
    optional(obj, "bottleneck_node", "body", |v, p| {
        string(v, p, 0, 200).map(|_| ())
    })?;
    boolean(&obj["division_by_zero"], "body.division_by_zero")?;
    let div = obj["division_by_zero"].as_bool().unwrap();
    let unit_known = !obj["unit_cost_rub"].is_null();
    match output {
        None if unit_known => {
            return Err(ApiError::validation(
                "body",
                "При неизвестном выпуске себестоимость должна быть null.",
            ));
        }
        Some(ref output) if output.is_zero() && (!div || unit_known) => {
            return Err(ApiError::validation(
                "body",
                "При нулевом выпуске division_by_zero=true и unit_cost_rub=null обязательны.",
            ));
        }
        Some(ref output) if output > &BigDecimal::zero() && div => {
            return Err(ApiError::validation(
                "body",
                "При положительном выпуске division_by_zero должен быть false.",
            ));
        }
        _ => {}
    }
    for (i, value) in array(&obj["marks"], "body.marks", 0, usize::MAX)?
        .iter()
        .enumerate()
    {
        mark(value, &path("body.marks", i), true)?;
    }
    if !obj["summary"].is_object() {
        return Err(invalid(
            "body.summary",
            "DICT_TYPE",
            "Ожидался JSON-объект.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sample() -> Value {
        json!(pf_domain::create_empty_sheet("s", "Смена"))
    }
    #[test]
    fn version_numbers_are_compared_exactly() {
        let mut doc = json!(pf_domain::create_empty_project("p", "t", "Цех", "today"));
        for (root, raw) in [(3, "3e0"), (3, "3.0"), (2, "2.0"), (2, "2e0")] {
            doc["schemaVersion"] = json!(root);
            doc["sheets"][0]["schemaVersion"] = serde_json::from_str(raw).unwrap();
            document(&doc).unwrap();
            project_update(&json!({"name":"Цех","expected_version":1,"active_sheet_id":doc["activeSheetId"],"schema_version":doc["sheets"][0]["schemaVersion"],"sheets":doc["sheets"]})).unwrap();
        }
        for raw in ["2.00000000000000000001", "2.5", "null", "true", r#""2""#] {
            doc["sheets"][0]["schemaVersion"] = serde_json::from_str(raw).unwrap();
            assert!(document(&doc).is_err());
        }
    }
    #[test]
    fn versions_and_dag() {
        let mut doc = json!(pf_domain::create_empty_project("p", "t", "Цех", "today"));
        document(&doc).unwrap();
        doc["schemaVersion"] = json!(2);
        assert!(document(&doc).is_err());
        doc["sheets"][0]["schemaVersion"] = json!(2);
        document(&doc).unwrap();
        doc["sheets"][0]["hierarchy"] = Value::Null;
        assert!(document(&doc).is_err());
        let mut s = sample();
        s["edges"][1]["to"] = json!("s_wh");
        assert!(sheet(&s).is_err());
        s["edges"][1]["to"] = json!("s_out");
        s["nodes"][1]["kind"] = json!("ref");
        assert!(sheet(&s).is_err());
        s["nodes"][1]["kind"] = json!("operation");
        s["finance"]["extra"] = json!(false);
        assert!(sheet(&s).is_err());
    }
    #[test]
    fn hierarchy_membership_and_depth() {
        let mut s = sample();
        sheet(&s).unwrap();
        for bad in [Value::Null, json!({}), json!({"containers":[]})] {
            s["hierarchy"] = bad;
            assert!(sheet(&s).is_err());
        }
        let containers:Vec<_>=(0..32).map(|i|json!({"id":format!("c{i}"),"title":"🏭".repeat(200),"parentContainerId":(i>0).then(||format!("c{}",i-1)),"memberEntityIds":if i==31 {vec!["s_op_1"]} else {vec![]}})).collect();
        s["hierarchy"] = json!({"containers":containers});
        sheet(&s).unwrap();
        for (field, bad) in [
            ("title", json!("\u{feff}")),
            ("id", json!("s_edge_1")),
            ("memberEntityIds", json!(["s_op_1"])),
            ("parentContainerId", json!("c31")),
        ] {
            let mut other = s.clone();
            other["hierarchy"]["containers"][0][field] = bad;
            assert!(sheet(&other).is_err());
        }
        s["hierarchy"]["containers"][0]["title"] = json!("\u{85}");
        sheet(&s).unwrap();
        s["hierarchy"]["containers"][0]["parentContainerId"] = json!("root");
        s["hierarchy"]["containers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"root","title":"Цех","parentContainerId":null,"memberEntityIds":[]}));
        assert!(sheet(&s).is_err());
    }
    #[test]
    fn guard_bounds_and_contacts() {
        for item in [
            json!({"CoOkIe":"x"}),
            json!("+7 (123) 000-00-00"),
            json!("abc@example.org"),
            json!("x\0"),
        ] {
            assert!(guard_json(&json!([item])).is_err());
        }
        guard_json(&json!("A81234567890B")).unwrap();
        let mut nested = Value::Null;
        for _ in 0..40 {
            nested = Value::Array(vec![nested]);
        }
        guard_json(&nested).unwrap();
        assert!(guard_json(&json!([nested])).is_err());
        assert!(guard_json(&json!("я".repeat(1_000_000))).is_err());
    }
    #[test]
    fn exact_run_facts_and_raw_snapshots() {
        let mut request = json!({"sheet_key":"s","project_version":1,"engine_version":"2.2.0","schema_version":3,"input_hash":"a".repeat(64),"input_snapshot":sample(),"valid_output":"99999999999999999999.999999999999999999","raw_output":null,"vpp_min":"1e-18","bottleneck_node":null,"bottleneck_load_pct":null,"nzp_qty":"81234567890","nzp_rub":0,"total_cost_rub":0,"revenue_rub":0,"profit_rub":"-2.01","unit_cost_rub":null,"division_by_zero":false,"marks":[],"summary":{}});
        request["schema_version"] = serde_json::from_str("3e0").unwrap();
        let original = request.clone();
        run(&request).unwrap();
        assert_eq!(request, original);
        for invalid in ["1e20", "1e-19", "-1", "NaN", "0", "10e9223372036854775807"] {
            request["valid_output"] = json!(invalid);
            assert!(run(&request).is_err());
        }
        request["valid_output"] = Value::Null;
        run(&request).unwrap();
        request["unit_cost_rub"] = json!(1);
        assert!(run(&request).is_err());
        request["valid_output"] = json!(1);
        request["summary"] = json!({"note":"81234567890"});
        assert!(run(&request).is_err());
    }
    #[test]
    fn mutually_exclusive_root_causes() {
        let mut v = json!({"node_or_edge_id":"op","sheet_key":"s","node_title":"РМ","muda_type":"Ожидание","observation":"","analysis":{"whys":["Перерыв"],"rootWhyIndex":-1,"ishikawa6M":{"Люди":" ","Методы":"","Среда":"","Оборудование":"","Материалы":"","Измерения":""},"rootIshikawaBranch":"Люди","targetMetric":"output","d3Containment":"","d5Action":"","d8Standardization":""}});
        assert!(loss(&v, false).is_err());
        v["analysis"]["ishikawa6M"]["Люди"] = json!("Перерыв");
        loss(&v, false).unwrap();
        v["analysis"]["rootWhyIndex"] = json!(0);
        assert!(loss(&v, false).is_err());
    }
}
