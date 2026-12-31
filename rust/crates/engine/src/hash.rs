use crate::*;
use sha2::{Digest, Sha256};

/// SHA-256 via the established RustCrypto implementation.
pub fn sha256(input: &str) -> String {
    format!("{:x}", Sha256::digest(input.as_bytes()))
}
pub(crate) fn js_number(v: f64) -> String {
    ryu_js::Buffer::new().format(v).to_owned()
}
pub(crate) fn canonical(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(number) => js_number(number.as_f64().unwrap_or(0.)),
        Value::String(_) => v.to_string(),
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        Value::Object(map) => {
            let mut keys: Vec<_> = map.keys().collect();
            keys.sort_by(|a, b| cmp_ids(a, b));
            format!(
                "{{{}}}",
                keys.into_iter()
                    .map(|k| format!("{}:{}", json!(k), canonical(&map[k])))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
    }
}
fn omit(v: &Value, excluded: &[&str]) -> Value {
    json!(
        v.as_object()
            .into_iter()
            .flatten()
            .filter(|(k, _)| !excluded.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<serde_json::Map<_, _>>()
    )
}
fn entities(v: &Value, excluded: &[&str]) -> Value {
    let mut projected: Vec<_> = arr(v)
        .iter()
        .map(|v| {
            let mut v = omit(v, excluded);
            for key in ["assignedStaffIds", "dependsOnStepIds"] {
                if let Some(a) = v.get_mut(key).and_then(Value::as_array_mut) {
                    a.sort_by(|a, b| cmp_ids(s(a), s(b)));
                }
            }
            v
        })
        .collect();
    projected.sort_by_cached_key(|v| canonical(v).encode_utf16().collect::<Vec<_>>());
    json!(projected)
}
/// Hashes semantic inputs independently of sheet layout and entity-array order.
pub fn compute_input_hash(sheet: &pf_domain::ProcessSheet, engine_version: Option<&str>) -> String {
    compute_input_hash_value(
        &sheet_value(sheet),
        engine_version.unwrap_or(pf_domain::CURRENT_ENGINE_VERSION),
    )
}
pub fn compute_input_hash_value(sheet: &Value, engine_version: &str) -> String {
    let mut safety = omit(&sheet["safety"], &["violations"]);
    if sheet["safety"].get("violations").is_some() {
        safety["violations"] = entities(&sheet["safety"]["violations"], &["title"]);
    }
    let mut projection = json!({
        "schemaVersion":sheet["schemaVersion"],
        "groups":entities(&sheet["groups"],&["x","y","w","h","collapsed","title","code"]),
        "nodes":entities(&sheet["nodes"],&["x","y","title"]),
        "edges":entities(&sheet["edges"],&[]),
        "shiftConfig":omit(&sheet["shiftConfig"],&["shiftLabel"]),
        "manualMarks":sheet["manualMarks"],
        "nzpItems":entities(&sheet["nzpItems"],&["name"]),
        "safety":safety,
        "personnel":sheet["personnel"],
        "finance":sheet["finance"]
    });
    if sheet.get("testDivZeroMode").is_some() {
        projection["testDivZeroMode"] = sheet["testDivZeroMode"].clone();
    }
    sha256(&canonical(
        &json!({"engineVersion":engine_version,"sheet":projection}),
    ))
}
