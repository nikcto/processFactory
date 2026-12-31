use super::{Value, active_sheet, active_sheet_mut, items, text, validate_active};
use std::collections::HashMap;

#[derive(Default)]
struct Chain {
    expected: Value,
    undo: Vec<Value>,
    redo: Vec<Value>,
}

/// Only sheet snapshots participate in undo. Project metadata and loss cards
/// have independent revisions and must always come from the current project.
#[derive(Default)]
pub struct SheetHistory {
    sheets: HashMap<(String, String), Chain>,
}

fn key(project: &Value) -> (String, String) {
    (
        text(project, "id").into(),
        text(project, "activeSheetId").into(),
    )
}

impl SheetHistory {
    pub fn clear(&mut self) {
        self.sheets.clear();
    }

    pub fn record(&mut self, before: &Value, after: &Value) {
        if before["id"] != after["id"] {
            return;
        }
        self.sheets.retain(|(project, sheet), _| {
            project != text(after, "id")
                || items(after, "sheets")
                    .iter()
                    .any(|s| text(s, "id") == sheet)
        });
        let (Some(old), Some(new)) = (active_sheet(before), active_sheet(after)) else {
            return;
        };
        if old["id"] != new["id"] || old == new {
            return;
        }
        let chain = self.sheets.entry(key(after)).or_default();
        if chain.expected != *old {
            chain.undo.clear();
        }
        chain.undo.push(old.clone());
        if chain.undo.len() > 100 {
            chain.undo.remove(0);
        }
        chain.redo.clear();
        chain.expected = new.clone();
    }

    pub fn can_undo(&self, project: &Value) -> bool {
        self.sheets
            .get(&key(project))
            .is_some_and(|c| !c.undo.is_empty() && Some(&c.expected) == active_sheet(project))
    }
    pub fn can_redo(&self, project: &Value) -> bool {
        self.sheets
            .get(&key(project))
            .is_some_and(|c| !c.redo.is_empty() && Some(&c.expected) == active_sheet(project))
    }
    pub fn undo(&mut self, project: &Value) -> Result<Value, String> {
        self.replay(project, false)
    }
    pub fn redo(&mut self, project: &Value) -> Result<Value, String> {
        self.replay(project, true)
    }

    fn replay(&mut self, project: &Value, redo: bool) -> Result<Value, String> {
        let chain = self.sheets.get_mut(&key(project)).ok_or("История пуста.")?;
        if Some(&chain.expected) != active_sheet(project) {
            return Err("Лист изменился после локальной правки. История недоступна.".into());
        }
        let (from, to) = if redo {
            (&mut chain.redo, &mut chain.undo)
        } else {
            (&mut chain.undo, &mut chain.redo)
        };
        let mut next = project.clone();
        *active_sheet_mut(&mut next)? = from.last().ok_or("История пуста.")?.clone();
        validate_active(&next)?;
        to.push(std::mem::replace(&mut chain.expected, from.pop().unwrap()));
        Ok(next)
    }
}
