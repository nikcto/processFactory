use pf_web::{Command, apply, copy_selection, duplicate_sheet};
use serde_json::{Value, json};
fn project() -> Value {
    json!({"activeSheetId":"s","sheets":[{"id":"s","name":"S","nodes":[{"id":"a","kind":"step","stepNo":1,"stationGroupId":"g"},{"id":"b","kind":"step","stepNo":2,"stationGroupId":"g","dependsOnStepIds":["a"]},{"id":"r","kind":"ref","refSheetId":"s"}],"groups":[{"id":"g","title":"Стол"}],"edges":[],"stickies":[],"hierarchy":{"containers":[{"id":"outer","title":"O","parentContainerId":null,"memberEntityIds":[]},{"id":"inner","title":"I","parentContainerId":"outer","memberEntityIds":["g"]}]}}],"losses":[]})
}
fn duplicate(id: &str) -> Command {
    Command::Duplicate {
        id: id.into(),
        next_id: "new".into(),
    }
}
#[test]
fn group_copy_preserves_membership_and_internal_links() {
    let p = project();
    for cmd in [
        duplicate("g"),
        Command::Paste(copy_selection(&p["sheets"][0], &["g".into()])),
    ] {
        let q = apply(&p, cmd).unwrap();
        let s = &q["sheets"][0];
        assert_eq!(s["nodes"][4]["dependsOnStepIds"][0], s["nodes"][3]["id"]);
        assert_eq!(s["nodes"][4]["stationGroupId"], s["groups"][1]["id"]);
        assert_eq!(
            s["hierarchy"]["containers"][1]["memberEntityIds"][1],
            s["groups"][1]["id"]
        );
        assert_ne!(s["nodes"][3]["id"], "a");
    }
}
#[test]
fn step_and_deletion_are_atomic() {
    let p = project();
    let q = apply(&p, duplicate("b")).unwrap();
    let n = &q["sheets"][0]["nodes"][3];
    assert_eq!(n["stepNo"].as_f64(), Some(3.));
    assert!(n.get("dependsOnStepIds").is_none());
    assert!(apply(&p, Command::Delete(vec!["g".into(), "inner".into()])).is_err());
    let q = apply(&p, Command::Delete(vec!["a".into()])).unwrap();
    assert_eq!(q["sheets"][0]["nodes"][0]["dependsOnStepIds"], json!([]));
    let q = apply(&p, Command::Delete(vec!["g".into()])).unwrap();
    assert!(q["sheets"][0].get("hierarchy").is_none());
    assert_eq!(q["sheets"][0]["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(p, project());
}
#[test]
fn references_and_losses_block_sheet_removal() {
    let p = project();
    let copy = duplicate_sheet(&p["sheets"][0], "t".into());
    assert_eq!(copy["nodes"][2]["refSheetId"], "t");
    let mut q = apply(&p, Command::AddSheet(copy)).unwrap();
    q["sheets"][1]["nodes"][2]["refSheetId"] = json!("s");
    assert!(apply(&q, Command::RemoveSheet("s".into())).is_err());
    q["losses"] = json!([{"sheetId":"t"}]);
    assert!(apply(&q, Command::RemoveSheet("t".into())).is_err());
}
#[test]
fn clipboard_is_scoped_and_reference_is_navigation_only() {
    let p = project();
    let data = copy_selection(&p["sheets"][0], &["g".into()]);
    let q = apply(
        &p,
        Command::AddSheet(duplicate_sheet(&p["sheets"][0], "t".into())),
    )
    .unwrap();
    assert!(apply(&q, Command::Paste(data)).is_err());
    assert!(
        apply(
            &p,
            Command::Connect {
                from: "r".into(),
                to: "g".into(),
                method: "Вручную".into(),
                id: "e".into()
            }
        )
        .is_err()
    );
    let q = apply(
        &p,
        Command::Add {
            kind: "text".into(),
            id: "note".into(),
            group: None,
            x: -10.,
            y: 10.,
        },
    )
    .unwrap();
    assert_eq!(q["sheets"][0]["stickies"][0]["text"], "Текст");
}
