use pf_web::{Command, SheetHistory, apply, duplicate_sheet};
use serde_json::{Value, json};

fn project() -> Value {
    json!({"id":"p","activeSheetId":"s","sheets":[
        {"id":"s","name":"Source","nodes":[{"id":"n","kind":"step","stationGroupId":"g","x":-10,"y":30}, {"id":"r","kind":"ref","refSheetId":"t","x":10,"y":-30}],
        "groups":[{"id":"g","x":12,"y":-11,"locked":true}],"edges":[],"stickies":[{"id":"note","x":-31,"y":9}]},
        {"id":"t","name":"Other","nodes":[],"groups":[],"edges":[],"stickies":[]}],"losses":[]})
}
fn switch(id: &str) -> Command {
    Command::SetProject {
        field: "activeSheetId".into(),
        value: json!(id),
    }
}

#[test]
fn align_snaps_independently_and_undo_keeps_other_changes() {
    let p = project();
    let mut aligned = apply(&p, Command::Align).unwrap();
    let s = &aligned["sheets"][0];
    for (item, x, y) in [
        (&s["nodes"][0], 0., 40.),
        (&s["nodes"][1], 20., -20.),
        (&s["groups"][0], 20., -20.),
        (&s["stickies"][0], -40., 0.),
    ] {
        assert_eq!((item["x"].as_f64(), item["y"].as_f64()), (Some(x), Some(y)));
    }
    let mut history = SheetHistory::default();
    history.record(&p, &aligned);
    aligned["losses"] = json!([{"id":"loss","sheetId":"s","entityId":"n"}]);
    aligned["sheets"][1]["name"] = json!("Edited");
    let undone = history.undo(&aligned).unwrap();
    assert_eq!(undone["sheets"][0], p["sheets"][0]);
    assert_eq!(undone["sheets"][1], aligned["sheets"][1]);
    assert_eq!(undone["losses"], aligned["losses"]);
    assert_eq!(history.redo(&undone).unwrap(), aligned);
}

#[test]
fn duplicate_appends_activates_and_keeps_source_history() {
    let p = project();
    let mut h = SheetHistory::default();
    let edited = apply(&p, Command::Align).unwrap();
    h.record(&p, &edited);
    let copy = duplicate_sheet(&edited["sheets"][0], "u".into());
    let added = apply(&edited, Command::AddSheet(copy)).unwrap();
    h.record(&edited, &added);
    assert_eq!(added["activeSheetId"], "u");
    assert_eq!(added["sheets"][2]["id"], "u");
    assert_eq!(added["sheets"][2]["nodes"][1]["refSheetId"], "t");
    assert!(!h.can_undo(&added));
    let back = apply(&added, switch("s")).unwrap();
    h.record(&added, &back);
    let restored = h.undo(&back).unwrap();
    assert_eq!(restored["sheets"][0], p["sheets"][0]);
    assert_eq!(restored["sheets"][1], p["sheets"][1]);
    assert_eq!(restored["sheets"][2], added["sheets"][2]);
}

#[test]
fn stale_sheet_and_dangling_reference_cannot_consume_undo() {
    let p = project();
    let mut h = SheetHistory::default();
    let edited = apply(&p, Command::Delete(vec!["r".into()])).unwrap();
    h.record(&p, &edited);
    let mut stale = edited.clone();
    stale["sheets"][0]["name"] = json!("Remote");
    assert!(!h.can_undo(&stale));
    assert!(h.undo(&stale).is_err());
    let removed = apply(&edited, Command::RemoveSheet("t".into())).unwrap();
    assert!(h.undo(&removed).is_err());
    assert_eq!(h.undo(&edited).unwrap(), p);
}
