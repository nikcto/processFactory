use super::*;
use pf_domain::{LossCase8D, LossRoot, OptimizationProposal};
use serde::Deserialize;
use std::cell::Cell;

#[derive(Default)]
pub(super) struct LossCache {
    scope: (String, String),
    drafts: BTreeMap<String, Value>,
    views: BTreeMap<String, (String, Vec<String>)>,
    pending: BTreeMap<String, PendingLoss>,
    notice: Option<&'static str>,
    preview: Option<(Value, OptimizationProposal)>,
    focus: Cell<Option<&'static str>>,
    record_open: Cell<bool>,
    stage: Cell<u8>,
}
struct PendingLoss {
    // None: the transaction failed, but the next whole-project retry may
    // commit the same card. It must remain editable until that happens.
    revision: Option<u64>,
    card: Value,
    message: &'static str,
    edited: bool,
    deleting: bool,
}
const VIEW_FIELDS: [&str; 5] = [
    "lossStage",
    "lossMethod",
    "lossOpen",
    "lossAll",
    "lossSearch",
];

fn find<'a>(list: &'a [Value], id: &str) -> Option<&'a Value> {
    list.iter().find(|v| text(v, "id") == id)
}
fn title(sheet: &Value, id: &str) -> Option<String> {
    let (kind, _) = entity(sheet, id)?;
    if !matches!(kind, "nodes" | "edges" | "groups") {
        return None;
    }
    let title = editor::name(sheet, id);
    if title.chars().nth(200).is_some() {
        Some(format!("{}…", title.chars().take(199).collect::<String>()))
    } else {
        Some(title)
    }
}
fn blank(sheet: &Value, selected: &str) -> Value {
    let label = title(sheet, selected);
    let target = if label.is_some() { selected } else { "" };
    let mut loss = pf_web::empty_loss(
        &uid(),
        text(sheet, "id"),
        target,
        &label.unwrap_or_default(),
    );
    loss["whys"] = json!([]);
    loss["targetMetric"] = json!("vpp");
    loss["linkedOptimizationAction"] = json!("custom");
    loss
}
fn root_text(loss: &Value) -> Option<String> {
    let typed = LossCase8D::deserialize(loss).ok()?;
    match pf_domain::get_loss_root(&typed)? {
        LossRoot::Why { text, .. } => Some(text),
        LossRoot::Ishikawa { branch, text } => Some(format!("{branch}: {text}")),
    }
}
fn linked(loss: &Value) -> Option<&str> {
    loss["linkedOptimizationAction"]
        .as_str()
        .filter(|name| *name != "custom")
}
fn confirm(question: &str) -> bool {
    web_sys::window().is_some_and(|w| w.confirm_with_message(question).unwrap_or(false))
}
fn valid_sheet(sheet: &Value) -> bool {
    pf_domain::validate_hierarchy_value(sheet).is_valid
}

impl App {
    pub(super) fn render_loss(&self) {
        if !self.metrics || self.tab != "losses" {
            self.loss_cache.record_open.set(false);
            self.loss_cache.stage.set(0);
            return;
        }
        let open = self.form("lossOpen") == "yes";
        let previous = self.loss_cache.record_open.replace(open);
        let stage = match self.form("lossStage").as_str() {
            "2" => 2,
            "3" => 3,
            _ => 1,
        };
        let previous_stage = self.loss_cache.stage.replace(stage);
        let selector = self
            .loss_cache
            .focus
            .take()
            .or_else(|| (previous && !open).then_some(".mx-loss-journal [aria-pressed=true]"))
            .or_else(|| {
                (previous_stage != 0 && previous_stage != stage)
                    .then_some(".mx-loss-steps [aria-pressed=true]")
            });
        if let Some(selector) = selector
            && let Some(doc) = web_sys::window().and_then(|w| w.document())
            && let Some(element) = doc
                .query_selector(selector)
                .ok()
                .flatten()
                .or_else(|| doc.query_selector(".mx-loss-journal h2").ok().flatten())
        {
            let _ = element.unchecked_into::<web_sys::HtmlElement>().focus();
        }
    }
    fn loss_scope(&mut self) {
        let scope = (
            self.owner.clone(),
            self.project
                .as_ref()
                .map(|p| text(p, "id").to_owned())
                .unwrap_or_default(),
        );
        if self.loss_cache.scope != scope {
            self.loss_cache = LossCache {
                scope,
                ..Default::default()
            };
            self.loss = None;
            for field in VIEW_FIELDS {
                self.form.remove(field);
            }
            self.form.remove("lossConfirmed");
            self.form.remove("lossInvalid");
        }
    }
    pub(super) fn has_loss_drafts(&self) -> bool {
        !self.loss_cache.drafts.is_empty() || !self.loss_cache.pending.is_empty()
    }
    pub(super) fn forget_sheet_losses(&mut self, sheet: &str) {
        self.loss_cache.views.remove(sheet);
        self.loss_cache
            .drafts
            .retain(|_, card| card["sheetId"] != sheet);
        self.loss_cache
            .pending
            .retain(|_, item| item.card["sheetId"] != sheet);
        self.loss_cache.notice = None;
        self.loss_cache.preview = None;
        self.loss = None;
    }
    pub(super) fn stash_loss(&mut self) {
        self.loss_scope();
        if let (Some(sheet), Some(loss)) = (self.sheet(), &self.loss) {
            let sheet_id = text(sheet, "id").to_owned();
            let view = VIEW_FIELDS.iter().map(|key| self.form(key)).collect();
            self.loss_cache
                .views
                .insert(sheet_id, (text(loss, "id").to_owned(), view));
        }
    }
    fn loss_by_id(&self, id: &str) -> Option<&Value> {
        self.loss_cache
            .drafts
            .get(id)
            .or_else(|| find(items(self.project.as_ref()?, "losses"), id))
    }
    pub(super) fn resume_loss(&mut self) {
        self.loss_scope();
        if let Some(draft) = &self.loss {
            let id = text(draft, "id");
            if let Some(current) = self.loss_by_id(id) {
                self.loss = Some(current.clone());
            }
        } else if let Some(sheet) = self.sheet() {
            let cached = self.loss_cache.views.get(text(sheet, "id")).cloned();
            let loss = cached
                .as_ref()
                .and_then(|(id, _)| self.loss_by_id(id))
                .cloned()
                .unwrap_or_else(|| blank(sheet, ""));
            for field in VIEW_FIELDS {
                self.form.remove(field);
            }
            if let Some((_, values)) = cached {
                for (key, value) in VIEW_FIELDS.into_iter().zip(values) {
                    self.form.insert(key.into(), value);
                }
            }
            self.loss = Some(loss);
            self.form.remove("lossInvalid");
            self.form.remove("lossConfirmed");
        }
        self.refresh_loss_preview();
    }
    fn open_loss_card(&mut self, loss: Value) {
        self.loss_cache.notice = None;
        self.loss_cache
            .focus
            .set(Some(".mx-loss-record-heading h2"));
        self.loss = Some(loss);
        self.metrics = true;
        self.tab = "losses".into();
        self.form.insert("lossOpen".into(), "yes".into());
        for key in ["lossStage", "lossMethod", "lossInvalid", "lossConfirmed"] {
            self.form.remove(key);
        }
        self.dialog.clear();
        self.refresh_loss_preview();
    }
    pub(super) fn new_loss(&mut self) {
        self.loss_scope();
        let Some(s) = self.sheet() else { return };
        if !self.can_edit() || !valid_sheet(s) {
            return;
        }
        let id = if self.metrics {
            ""
        } else {
            self.selected
                .first()
                .map(String::as_str)
                .unwrap_or_default()
        };
        let loss = blank(s, id);
        if !text(&loss, "nodeOrEdgeId").is_empty() {
            self.loss_cache
                .drafts
                .insert(text(&loss, "id").into(), loss.clone());
        }
        self.open_loss_card(loss);
    }
    pub(super) fn select_loss(&mut self, id: String) {
        self.loss_scope();
        if let Some(loss) = self.loss_by_id(&id).cloned() {
            self.open_loss_card(loss);
        }
    }
    fn refresh_loss_preview(&mut self) {
        let Some((s, kind)) = self.sheet().zip(self.loss.as_ref().and_then(linked)) else {
            self.loss_cache.preview = None;
            self.form.remove("lossConfirmed");
            return;
        };
        if self
            .loss_cache
            .preview
            .as_ref()
            .is_some_and(|(source, p)| source == s && p.id == kind)
        {
            return;
        }
        let proposal = pf_domain::ProcessSheet::deserialize(s)
            .ok()
            .and_then(|sheet| {
                pf_engine::propose_optimizations(&sheet)
                    .into_iter()
                    .find(|p| p.id == kind)
            });
        self.loss_cache.preview = proposal.map(|p| (s.clone(), p));
        self.form.remove("lossConfirmed");
    }
    fn proposal(&self) -> Option<&OptimizationProposal> {
        let (source, proposal) = self.loss_cache.preview.as_ref()?;
        (source == self.sheet()? && proposal.id == linked(self.loss.as_ref()?)?).then_some(proposal)
    }
    fn loss_can_write(&self, loss: &Value) -> bool {
        self.can_edit()
            && !self.busy
            && self.sheet().is_some_and(valid_sheet)
            && self
                .project
                .as_ref()
                .and_then(|p| find(items(p, "sheets"), text(loss, "sheetId")))
                .is_some_and(valid_sheet)
    }
    pub(super) fn change_loss(&mut self, path: String, value: Value) {
        let Some(mut loss) = self.loss.clone().filter(|l| self.loss_can_write(l)) else {
            return;
        };
        match path.as_str() {
            "/nodeOrEdgeId" => {
                let id = value.as_str().unwrap_or_default();
                let Some(s) = self
                    .project
                    .as_ref()
                    .and_then(|p| find(items(p, "sheets"), text(&loss, "sheetId")))
                else {
                    return;
                };
                let label = title(s, id);
                if !id.is_empty() && label.is_none() {
                    return;
                }
                loss["nodeTitle"] = json!(label.unwrap_or_default());
                loss["nodeOrEdgeId"] = value;
            }
            "/rootWhyIndex" => {
                loss["rootWhyIndex"] = value;
                loss["rootIshikawaBranch"] = Value::Null;
            }
            "/rootIshikawaBranch" => {
                loss["rootWhyIndex"] = json!(-1);
                loss["rootIshikawaBranch"] = value;
            }
            "/why/add" => {
                let Some(whys) = loss["whys"].as_array_mut() else {
                    return;
                };
                if whys.len() >= 5 {
                    return;
                }
                if whys.is_empty() {
                    whys.push(json!(""));
                }
                whys.push(json!(""));
            }
            key if key.starts_with("/whys/") => {
                let Ok(i) = key[6..].parse::<usize>() else {
                    return;
                };
                if i >= 5 {
                    return;
                }
                let Some(whys) = loss["whys"].as_array_mut() else {
                    return;
                };
                if i == 0 && whys.is_empty() {
                    whys.push(value);
                } else if let Some(why) = whys.get_mut(i) {
                    *why = value;
                } else {
                    return;
                }
                if loss["rootWhyIndex"].as_f64() == Some(i as f64) {
                    loss["rootWhyIndex"] = json!(-1);
                    loss["rootIshikawaBranch"] = Value::Null;
                }
            }
            key if key.starts_with("/ishikawa6M/") => {
                let branch = key.rsplit('/').next().unwrap_or_default();
                if !BRANCHES.contains(&branch) {
                    return;
                }
                loss["ishikawa6M"][branch] = value;
                if loss["rootIshikawaBranch"] == branch {
                    loss["rootIshikawaBranch"] = Value::Null;
                }
            }
            "/linkedOptimizationAction"
            | "/targetMetric"
            | "/mudaType"
            | "/observation"
            | "/d3Containment"
            | "/d5Action"
            | "/d8Standardization" => loss[&path[1..]] = value,
            _ => return,
        }
        if matches!(path.as_str(), "/nodeOrEdgeId" | "/observation") {
            self.form.remove("lossInvalid");
        }
        self.loss_cache.notice = None;
        // An edit followed by an exact textual revert still creates a new draft.
        for pending in self.loss_cache.pending.values_mut() {
            if pending.card["id"] == loss["id"] {
                pending.edited = true;
            }
        }
        self.loss_cache
            .drafts
            .insert(text(&loss, "id").into(), loss.clone());
        self.loss = Some(loss);
        if path == "/linkedOptimizationAction" {
            self.refresh_loss_preview();
        }
    }
}
impl App {
    fn stale_loss_preview(&self) -> bool {
        self.has_numeric_drafts() || self.form("zero") == "on"
    }
    fn can_apply_loss(&self, loss: &Value) -> bool {
        self.loss_can_write(loss)
            && !self.stale_loss_preview()
            && self.sheet().is_some_and(|s| s["id"] == loss["sheetId"])
            && (linked(loss).is_none()
                || self
                    .proposal()
                    .is_some_and(|p| p.applicable && self.form("lossConfirmed") == "yes"))
    }
    fn validated_loss(&mut self, applied: bool) -> Option<Value> {
        let mut loss = self.loss.clone()?;
        if !self.loss_can_write(&loss) {
            return None;
        }
        let project = self.project.as_ref()?;
        let sheet = find(items(project, "sheets"), text(&loss, "sheetId"))?;
        let target = text(&loss, "nodeOrEdgeId");
        let original = find(items(project, "losses"), text(&loss, "id"));
        if let Some(label) = title(sheet, target) {
            loss["nodeTitle"] = json!(label);
        } else if target.is_empty()
            || !original.is_some_and(|old| {
                old["nodeOrEdgeId"] == target && old["sheetId"] == loss["sheetId"]
            })
        {
            self.form.insert("lossInvalid".into(), "object".into());
            self.loss_cache
                .focus
                .set(Some(".mx-loss-fields select[aria-invalid=true]"));
            self.form.remove("lossStage");
            return None;
        }
        if text(&loss, "observation").trim().is_empty() {
            self.form.insert("lossInvalid".into(), "observation".into());
            self.loss_cache
                .focus
                .set(Some(".mx-loss-fields textarea[aria-invalid=true]"));
            self.form.remove("lossStage");
            return None;
        }
        if applied && !self.can_apply_loss(&loss) {
            self.error = "Проверьте лист и подтвердите условия действия.".into();
            return None;
        }
        if applied && (text(&loss, "d5Action").trim().is_empty() || root_text(&loss).is_none()) {
            self.error="Для действия нужны выбранная коренная причина и описание D5–D6. Черновик можно сохранить сейчас.".into();
            return None;
        }
        if !pf_domain::is_valid_loss_root_source(&loss) {
            self.error = "Проверьте источник коренной причины.".into();
            return None;
        }
        loss["status"] = json!(if applied { "applied" } else { "draft" });
        // A background acknowledgement may have advanced only the server metadata.
        if let Some(old) = original {
            for field in ["version", "updatedAt"] {
                if let Some(value) = old.get(field) {
                    loss[field] = value.clone();
                }
            }
        }
        Some(loss)
    }
    fn queue_loss(
        &mut self,
        ctx: &Context<Self>,
        command: Command,
        loss: Value,
        message: &'static str,
    ) -> bool {
        let deleting = matches!(&command, Command::DeleteLoss(_));
        if self.loss_saving(&loss) || !self.edit(ctx, command) {
            return false;
        }
        let revision = persistence::local_revision(self.project.as_ref().expect("edited project"));
        self.loss_cache.notice = None;
        self.loss_cache
            .drafts
            .insert(text(&loss, "id").into(), loss.clone());
        if self.repo.is_some() {
            self.loss_cache.pending.insert(
                text(&loss, "id").into(),
                PendingLoss {
                    revision: Some(revision),
                    card: loss.clone(),
                    message,
                    edited: false,
                    deleting,
                },
            );
        }
        self.loss = Some(loss);
        self.form.remove("lossConfirmed");
        true
    }
    fn loss_saving(&self, loss: &Value) -> bool {
        self.loss_cache
            .pending
            .get(text(loss, "id"))
            .is_some_and(|pending| pending.revision.is_some())
    }
    pub(super) fn loss_failed(&mut self, project_id: &str, revision: u64) {
        if self.loss_cache.scope.0 == self.owner && self.loss_cache.scope.1 == project_id {
            for submitted in self.loss_cache.pending.values_mut() {
                if submitted.revision == Some(revision) {
                    submitted.revision = None;
                }
            }
        }
    }
    pub(super) fn loss_saved(&mut self, project_id: &str, revision: u64) {
        if self.loss_cache.scope.0 != self.owner || self.loss_cache.scope.1 != project_id {
            return;
        }
        let Some(project) = &self.project else { return };
        let mut reopen_journal = false;
        // A later project save may include multiple submissions. Acknowledge only
        // cards still identical to the submitted revision, including inactive ones.
        for (key, pending) in std::mem::take(&mut self.loss_cache.pending) {
            if pending.revision.is_some_and(|r| r > revision) {
                self.loss_cache.pending.insert(key, pending);
                continue;
            }
            let PendingLoss {
                card: loss,
                message,
                edited,
                deleting,
                ..
            } = pending;
            let id = text(&loss, "id");
            let expected = (!deleting).then_some(&loss);
            if !edited
                && self.loss_cache.drafts.get(id) == Some(&loss)
                && find(items(project, "losses"), id) == expected
            {
                self.loss_cache.drafts.remove(id);
                if deleting {
                    self.loss_cache.views.retain(|_, (active, _)| active != id);
                    reopen_journal |= self.loss.as_ref().is_some_and(|active| active["id"] == id);
                }
                if self.loss.as_ref().is_none_or(|active| active["id"] == id) {
                    self.loss_cache.notice = Some(message);
                }
            }
        }
        if reopen_journal {
            self.loss = None;
            self.resume_loss();
            self.form.remove("lossOpen");
        }
    }
    pub(super) fn loss_notice(&self) -> Html {
        let cache = &self.loss_cache;
        if cache.scope.0 != self.owner
            || !self
                .project
                .as_ref()
                .is_some_and(|p| p["id"] == cache.scope.1)
        {
            return Html::default();
        }
        html! {if let Some(message) = cache.notice {
            <p class="mx-live-status" role="status" aria-live="polite">{message}</p>
        }}
    }
    pub(super) fn save_loss(&mut self, ctx: &Context<Self>) {
        if let Some(loss) = self.validated_loss(false) {
            self.queue_loss(
                ctx,
                Command::SaveLoss(loss.clone()),
                loss,
                "Черновик потери сохранён.",
            );
        }
    }
    pub(super) fn delete_loss(&mut self, ctx: &Context<Self>, id: String) {
        if !self
            .loss
            .as_ref()
            .is_some_and(|loss| loss["id"] == id && self.loss_can_write(loss))
            || !confirm("Удалить карточку потерь и анализ 8D?")
        {
            return;
        }
        if let Some(loss) = self.loss.clone() {
            self.queue_loss(ctx, Command::DeleteLoss(id), loss, "Карточка удалена.");
        }
    }
    pub(super) fn apply_loss(&mut self, ctx: &Context<Self>) {
        let Some(loss) = self.validated_loss(true) else {
            return;
        };
        let command = if linked(&loss).is_some() {
            if !confirm("Применить выбранную оптимизацию к текущему листу? Правку можно отменить.")
            {
                return;
            }
            let Some(p) = self.proposal() else { return };
            let Some(s) = self.sheet() else { return };
            let mut next = json!(p.proposed_sheet);
            next["id"] = s["id"].clone();
            next["name"] = s["name"].clone();
            Command::ApplyLoss(next, loss.clone())
        } else {
            Command::SaveLoss(loss.clone())
        };
        if self.queue_loss(ctx, command, loss, "Действие 8D зафиксировано.") {
            self.refresh_loss_preview();
        }
    }
    pub(super) fn experiment(&mut self, ctx: &Context<Self>) {
        let Some(loss) = self.validated_loss(true) else {
            return;
        };
        if self
            .project
            .as_ref()
            .is_some_and(|p| items(p, "sheets").len() >= 30)
        {
            self.error = "Достигнут предел 30 листов. Освободите место для эксперимента.".into();
            return;
        }
        let Some(s) = self.sheet() else { return };
        let id = uid();
        let mut next = if linked(&loss).is_some() {
            let Some(p) = self.proposal() else { return };
            json!(p.proposed_sheet)
        } else {
            s.clone()
        };
        next["id"] = json!(id);
        next["name"] = json!(format!("{} — эксперимент", text(s, "name")));
        if let Some(nodes) = next["nodes"].as_array_mut() {
            for n in nodes {
                if n["refSheetId"] == s["id"] {
                    n["refSheetId"] = json!(id);
                }
            }
        }
        self.stash_loss();
        if self.queue_loss(
            ctx,
            Command::Variant(next, Some(loss.clone())),
            loss,
            "Экспериментальный лист создан; исходный выбран базовым.",
        ) {
            self.selected.clear();
            self.loss = None;
            self.loss_cache.preview = None;
            self.form.remove("scope");
            self.tab = "summary".into();
        }
    }
}
fn set_view(ctx: &Context<App>, key: &'static str, value: &'static str) -> Callback<MouseEvent> {
    ctx.link()
        .callback(move |_| Msg::Field(key.into(), value.into()))
}
fn edit_text(ctx: &Context<App>, path: String) -> Callback<InputEvent> {
    ctx.link().callback(move |e: InputEvent| {
        Msg::LossField(
            path.clone(),
            json!(e.target_unchecked_into::<HtmlTextAreaElement>().value()),
        )
    })
}
fn choose(ctx: &Context<App>, path: &'static str) -> Callback<Event> {
    ctx.link()
        .callback(move |e| Msg::LossField(path.into(), json!(input_value(e))))
}
fn checkbox(ctx: &Context<App>, key: &'static str) -> Callback<Event> {
    ctx.link().callback(move |e: Event| {
        Msg::Field(
            key.into(),
            if e.target_unchecked_into::<HtmlInputElement>().checked() {
                "yes"
            } else {
                ""
            }
            .into(),
        )
    })
}
fn stage_button(
    ctx: &Context<App>,
    stage: &'static str,
    label: &'static str,
    selected: bool,
) -> Html {
    html! {<button type="button" aria-pressed={selected.to_string()} aria-current={selected.then_some("step")} aria-controls={format!("loss-stage-{stage}")} onclick={set_view(ctx,"lossStage",stage)}>{label}</button>}
}
fn fallback<'a>(value: &'a str, empty: &'a str) -> &'a str {
    if value.is_empty() { empty } else { value }
}
fn saved_state(loss: &Value, dirty: bool) -> &'static str {
    if dirty {
        "Есть несохранённый ввод"
    } else if loss["status"] == "applied" {
        "Действие зафиксировано"
    } else {
        "Черновик сохранён локально"
    }
}

fn record_state(loss: &Value, dirty: bool) -> &'static str {
    if !dirty
        && loss["status"] != "applied"
        && (text(loss, "nodeOrEdgeId").is_empty() || text(loss, "observation").trim().is_empty())
    {
        "Новое наблюдение"
    } else {
        saved_state(loss, dirty)
    }
}

impl App {
    fn journal(&self, ctx: &Context<Self>, project: &Value, s: &Value, loss: &Value) -> Html {
        let all = self.form("lossAll") == "yes";
        let search = self.form("lossSearch");
        let query = search.trim().to_lowercase();
        let saved = items(project, "losses");
        let unsaved = self
            .loss_cache
            .drafts
            .values()
            .filter(|v| find(saved, text(v, "id")).is_none());
        let visible: Vec<_> = saved
            .iter()
            .chain(unsaved)
            .filter(|v| {
                (all || v["sheetId"] == s["id"])
                    && (query.is_empty()
                        || format!("{} {}", text(v, "nodeTitle"), text(v, "observation"))
                            .to_lowercase()
                            .contains(&query))
            })
            .collect();
        let link = ctx.link();
        html! {<aside class="mx-loss-journal" aria-label="Журнал наблюдений">
            <h2 tabindex="-1">{"Журнал потерь"}</h2>
            <div class="mx-journal-controls">
                <label class="checkbox"><input type="checkbox" checked={all} onchange={checkbox(ctx,"lossAll")}/>{" Все листы"}</label>
                <span class="ui-help">{if all{"Все листы проекта"}else{"Этот лист"}}</span>
                <button type="button" class="ui-button--primary" disabled={!self.can_edit()||!valid_sheet(s)||self.busy} onclick={link.callback(|_|Msg::LossNew)}>{"+ Новое наблюдение"}</button>
            </div>
            if saved.len()>6||!search.is_empty(){
                <label class="ui-field">{"Поиск наблюдений"}<input type="search" value={search.clone()} oninput={link.callback(|e:InputEvent|Msg::Field("lossSearch".into(),e.target_unchecked_into::<HtmlInputElement>().value()))}/></label>
            }
            <ul>{for visible.iter().map(|v|{
                let id=text(v,"id").to_owned();
                let click=id.clone();
                let dirty=self.loss_cache.drafts.contains_key(&id);
                let sheet=find(items(project,"sheets"),text(v,"sheetId"));
                html!{<li key={id.clone()}><button type="button" class="ui-list-row" data-loss-id={id.clone()} aria-pressed={(loss["id"]==id).to_string()} onclick={link.callback(move|_|Msg::LossEdit(click.clone()))}>
                    <strong>{fallback(text(v,"nodeTitle"),"Объект")}</strong><span>{text(v,"observation")}</span>
                    <small>{saved_state(v,dirty)}if all{<span>{format!(" · {}",sheet.map(|s|text(s,"name")).unwrap_or("Лист недоступен"))}</span>}</small>
                </button></li>}
            })}</ul>
            if visible.is_empty(){<p>{if search.is_empty()&&!self.can_edit(){"Наблюдений пока нет."}else if search.is_empty(){"Наблюдений пока нет. Выберите объект и запишите потерю."}else{"По этому запросу наблюдений нет. Измените поиск или область листов."}}</p>}
        </aside>}
    }
    fn loss_focus(&self, ctx: &Context<Self>, loss: &Value, readonly: bool) -> Html {
        let loss_id = text(loss, "id").to_owned();
        let sheet = text(loss, "sheetId").to_owned();
        let target = text(loss, "nodeOrEdgeId").to_owned();
        let missing = !self
            .project
            .as_ref()
            .and_then(|p| find(items(p, "sheets"), &sheet))
            .is_some_and(|s| title(s, &target).is_some());
        let origin = if readonly { "loss-readonly" } else { "loss" };
        html! {<button type="button" class="ui-button--text" data-spotlight-origin={format!("{origin}-{}",text(loss,"id"))} disabled={missing}
        onclick={ctx.link().callback(move |_|Msg::Spotlight(sheet.clone(),target.clone(),format!("{origin}-{loss_id}")))}>{if readonly{"Показать выбранный объект на схеме"}else{"Показать на схеме"}}</button>}
    }
    fn observation(
        &self,
        ctx: &Context<Self>,
        sheet: &Value,
        loss: &Value,
        readonly: bool,
    ) -> Html {
        let target = text(loss, "nodeOrEdgeId");
        let invalid = self.form("lossInvalid");
        html! {<>
            <h3>{"Наблюдение"}</h3>
            <label class="ui-field">{"Объект схемы"}<select aria-label="Объект схемы" aria-invalid={(invalid=="object").to_string()} aria-describedby={(invalid=="object").then_some("mx-loss-object-error")} onchange={choose(ctx,"/nodeOrEdgeId")}>
                <option value="" selected={target.is_empty()||title(sheet,target).is_none()}>{"Выберите объект"}</option>
                {for items(sheet,"nodes").iter().chain(items(sheet,"groups")).map(|n|html!{<option value={text(n,"id").to_owned()} selected={n["id"]==target}>{text(n,"title")}</option>})}
                {for items(sheet,"edges").iter().map(|e|html!{<option value={text(e,"id").to_owned()} selected={e["id"]==target}>{format!("Связь: {} · {}",text(e,"method"),text(e,"id"))}</option>})}
            </select></label>
            if invalid=="object"{<span role="alert" id="mx-loss-object-error" class="ui-error">{"Выберите объект наблюдения."}</span>}
            if !readonly{{self.loss_focus(ctx,loss,false)}}
            <fieldset><legend>{"Вид потери"}</legend><div class="mx-muda">{for MUDA.iter().copied().map(|muda|html!{
                <label><input type="radio" name={format!("muda-{}",text(loss,"id"))} checked={loss["mudaType"]==muda} onchange={ctx.link().callback(move |_|Msg::LossField("/mudaType".into(),json!(muda)))}/>{muda}</label>
            })}</div></fieldset>
            <label class="ui-field">{"Наблюдение"}<textarea rows="4" maxlength="10000" aria-invalid={(invalid=="observation").to_string()} aria-describedby={(invalid=="observation").then_some("mx-loss-observation-error")} value={text(loss,"observation").to_owned()} oninput={edit_text(ctx,"/observation".into())}/></label>
            if invalid=="observation"{<span role="alert" id="mx-loss-observation-error" class="ui-error">{"Опишите наблюдение."}</span>}
        </>}
    }
    fn causes(&self, ctx: &Context<Self>, loss: &Value, readonly: bool) -> Html {
        let whys = items(loss, "whys");
        let ishikawa = self.form("lossMethod") == "ishikawa";
        let l = ctx.link();
        html! {<>
            <h3>{"Коренная причина"}</h3>
            <div class="mx-toolbar" role="group" aria-label="Метод анализа причин">
                <button type="button" aria-pressed={(!ishikawa).to_string()} onclick={set_view(ctx,"lossMethod","whys")}>{"5 почему"}</button>
                <button type="button" aria-pressed={ishikawa.to_string()} onclick={set_view(ctx,"lossMethod","ishikawa")}>{"Исикава (6М)"}</button>
            </div>
            <div hidden={ishikawa}>
                <p class="ui-help">{"Отметьте ответ, который объясняет потерю. Он станет коренной причиной в D4."}</p>
                {for (0..whys.len().clamp(1,5)).map(|i|{
                    let value=whys.get(i).and_then(Value::as_str).unwrap_or_default();
                    html!{<div class="mx-why" key={i}>
                        <label class="ui-field"><span id={format!("loss-why-{i}")}>{format!("Почему {}?",i+1)}</span><textarea rows="2" disabled={readonly} value={value.to_owned()} oninput={edit_text(ctx,format!("/whys/{i}"))}/></label>
                        <label class="checkbox"><input type="radio" name={format!("root-{}",text(loss,"id"))} aria-describedby={format!("loss-why-{i}")} checked={loss["rootWhyIndex"].as_f64()==Some(i as f64)} disabled={readonly||value.trim().is_empty()} onchange={l.callback(move |_|Msg::LossField("/rootWhyIndex".into(),json!(i)))}/>{" Это корень"}</label>
                    </div>}
                })}
                <button type="button" disabled={readonly||whys.len()>=5} onclick={l.callback(|_|Msg::LossField("/why/add".into(),Value::Null))}>{"+ Ещё почему"}</button>
            </div>
            <div hidden={!ishikawa}>
                <p>{"Запишите причины по шести категориям и явно выберите корень для D4."}</p>
                <div class="mx-ishikawa">{for BRANCHES.iter().copied().map(|branch|{
                    let value=text(&loss["ishikawa6M"],branch);
                    html!{<div class="ui-field" key={branch}><label>{branch}
                        <textarea rows="2" aria-label={branch} disabled={readonly} value={value.to_owned()} oninput={edit_text(ctx,format!("/ishikawa6M/{branch}"))}/>
                        </label><label class="checkbox"><input type="radio" name={format!("ishikawa-root-{}",text(loss,"id"))} aria-label={format!("Это корень: {branch}")} checked={loss["rootIshikawaBranch"]==branch} disabled={readonly||value.trim().is_empty()} onchange={l.callback(move |_|Msg::LossField("/rootIshikawaBranch".into(),json!(branch)))}/>{"Коренная причина"}</label>
                    </div>}
                })}</div>
            </div>
        </>}
    }
}
fn option_list(
    ctx: &Context<App>,
    loss: &Value,
    field: &'static str,
    label: &str,
    options: &[(&'static str, &'static str)],
) -> Html {
    let value = text(loss, &field[1..]);
    html! {<label class="ui-field">{label}<select onchange={choose(ctx,field)}>{for options.iter().map(|&(key,name)|html!{<option value={key} selected={key==value}>{name}</option>})}</select></label>}
}
fn action_field(
    ctx: &Context<App>,
    loss: &Value,
    field: &str,
    label: &str,
    rows: &'static str,
) -> Html {
    html! {<label class="ui-field">{label}<textarea rows={rows} value={text(loss,field).to_owned()} oninput={edit_text(ctx,format!("/{field}"))}/></label>}
}
fn prediction(label: &str, before: Option<f64>, after: Option<f64>, delta: Option<f64>) -> Html {
    html! {<tr><th scope="row">{label}</th>{for [before,after,delta].into_iter().map(|v|html!{<td>{fmt(&json!(v)).replace('.',",")}</td>})}</tr>}
}
impl App {
    fn optimization_preview(&self, ctx: &Context<Self>) -> Html {
        if self.stale_loss_preview() {
            return html! {<p class="ui-alert ui-alert--warning">{"Предпросмотр неактуален. Завершите числовой ввод или отключите тестовый режим."}</p>};
        }
        let Some(p) = self.proposal() else {
            return html! {<p class="ui-alert ui-alert--warning">{"Предложение недоступно для текущего листа."}</p>};
        };
        html! {<>
            <ul>{for p.preconditions_ru.iter().chain(&p.warnings_ru).map(|message|html!{<li>{message}</li>})}</ul>
            <div class="mx-table-region" role="region" aria-label="Изменения связанной оптимизации" tabindex="0">
                <table><caption>{"Прогноз модели до и после связанного действия"}</caption>
                    <thead><tr><th scope="col">{"Показатель"}</th><th scope="col">{"До"}</th><th scope="col">{"После"}</th><th scope="col">{"Изменение"}</th></tr></thead>
                    <tbody>
                        {prediction("Годный выпуск, шт",p.before.effective_valid_output,p.after.effective_valid_output,p.delta.output_delta)}
                        {prediction("ВПП, с",p.before.simulated_vpp_sec,p.after.simulated_vpp_sec,p.delta.vpp_delta_sec)}
                    </tbody>
                </table>
            </div>
            if !p.moved_steps.is_empty(){<ul>{for p.moved_steps.iter().map(|m|html!{<li>{format!("{}: {} → {}",m.step_title,m.from_station_code,m.to_station_code)}</li>})}</ul>}
            else if p.applicable {<p>{"Передаточные партии исходных переходов будут изменены по выбранному предложению."}</p>}
            <label class="checkbox"><input type="checkbox" checked={self.form("lossConfirmed")=="yes"} disabled={!p.applicable} onchange={checkbox(ctx,"lossConfirmed")}/>{" Подтверждаю технологическую выполнимость связанной оптимизации"}</label>
            if !p.applicable{<p class="ui-alert ui-alert--warning">{"Безопасное применение недоступно. Проверьте условия предложения."}</p>}
        </>}
    }
    fn actions_8d(&self, ctx: &Context<Self>, sheet: &Value, loss: &Value) -> Html {
        let name = text(sheet, "name");
        html! {<>
            <h3>{"Действие на смену"}</h3>
            <div class="mx-inherited">
                <h3>{"D1–D2. Проблема из наблюдения"}</h3><p>{fallback(text(loss,"observation"),"Заполните наблюдение на шаге 1.")}</p>
                <h3>{"D4. Коренная причина из анализа"}</h3><p>{root_text(loss).unwrap_or_else(||"Отметьте коренную причину на шаге 2.".into())}</p>
            </div>
            {action_field(ctx,loss,"d5Action","D5–D6. Одно действие на смену","3")}
            {option_list(ctx,loss,"/targetMetric","Целевой показатель",&[("vpp","ВПП"),("output","Выпуск годных"),("nzp","НЗП")])}
            {option_list(ctx,loss,"/linkedOptimizationAction","Связанная оптимизация",&[("custom","Собственное действие"),("pei_batch_1","Поток единичных изделий"),("rebalance_bottleneck","Балансировка рабочих мест")])}
            <details class="ui-disclosure" open={!text(loss,"d3Containment").is_empty()||!text(loss,"d8Standardization").is_empty()}><summary>{"D3 и D7–D8 · Дополнительные действия"}</summary>
                {action_field(ctx,loss,"d3Containment","D3. Сдерживающее действие","2")}
                {action_field(ctx,loss,"d8Standardization","D7–D8. Стандартизация и закрепление","2")}
            </details>
            <div class="mx-action-preview"><h3>{"Цель и эффект действия"}</h3>
                <p>{format!("Текущий лист «{name}». Для эксперимента будет создан лист «{name} — эксперимент». Исходный лист останется базовым.")}</p>
                if linked(loss).is_some(){
                    <p>{"Связанная оптимизация изменяет модель. Проверьте условия и состав изменений перед записью."}</p>
                    {self.optimization_preview(ctx)}
                    <button type="button" onclick={ctx.link().callback(|_|Msg::Dialog("optimizer".into()))}>{"Предпросмотр оптимизатора"}</button>
                }else{<p>{"Собственное действие фиксирует план 8D. Граф модели остаётся прежним. Результат проверяется по факту смены."}</p>}
            </div>
        </>}
    }
    pub(super) fn losses(&self, ctx: &Context<Self>, s: &Value) -> Html {
        let (Some(project), Some(loss)) = (&self.project, &self.loss) else {
            return html! {<button onclick={ctx.link().callback(|_|Msg::Tab("losses".into()))}>{"Открыть журнал потерь"}</button>};
        };
        let sheet_id = text(loss, "sheetId").to_owned();
        let sheet = find(items(project, "sheets"), &sheet_id).unwrap_or(&Value::Null);
        let foreign = s["id"] != sheet_id;
        let readonly = !self.loss_can_write(loss);
        let dirty = self.loss_cache.drafts.contains_key(text(loss, "id"));
        let saved = find(items(project, "losses"), text(loss, "id")).is_some();
        let missing = !text(loss, "nodeOrEdgeId").is_empty()
            && title(sheet, text(loss, "nodeOrEdgeId")).is_none();
        let saving = self.loss_saving(loss);
        let state = if saving {
            "saving"
        } else if dirty {
            "dirty"
        } else if saved {
            "saved"
        } else {
            "empty"
        };
        let status = if saving {
            "Сохраняем…"
        } else {
            record_state(loss, dirty)
        };
        let can_apply = !saving && self.can_apply_loss(loss);
        let limit = items(project, "sheets").len() >= 30;
        let stage = self.form("lossStage");
        let first = !matches!(stage.as_str(), "2" | "3");
        let id = text(loss, "id").to_owned();
        let delete = id.clone();
        let l = ctx.link();
        html! {<div class="mx-loss-layout" data-record-open={(self.form("lossOpen")=="yes").to_string()}>
            {self.journal(ctx,project,s,loss)}
            <section class="mx-loss-master" aria-label="Мастер 8D" aria-busy={(saving||self.busy).to_string()} key={id}>
                <div class="mx-loss-record-heading">
                    <button type="button" class="ui-button--text mx-journal-back" onclick={set_view(ctx,"lossOpen","")}>{"К журналу"}</button>
                    <div><h2 tabindex="-1">{fallback(text(loss,"nodeTitle"),"Новое наблюдение")}</h2>
                    <p class="ui-help" role="status" aria-atomic="true" data-state={state}>{format!("{} · {}",fallback(text(sheet,"name"),"Лист недоступен"),status)}</p></div>
                    <details class="ui-menu"><summary class="ui-button">{"Действия записи"}</summary><div class="ui-menu__content">
                        <button type="button" class="ui-button--danger" disabled={!saved||readonly||saving} onclick={l.callback(move |_|Msg::LossDelete(delete.clone()))}>{"Удалить карточку"}</button>
                    </div></details>
                </div>
                <div class="mx-loss-steps" role="group" aria-label="Шаги анализа 8D">
                    {stage_button(ctx,"1","1. Потеря",first)}
                    {stage_button(ctx,"2","2. Причина",stage=="2")}
                    {stage_button(ctx,"3","3. Действие 8D",stage=="3")}
                </div>
                if readonly {<p class="ui-help">{"Только просмотр. "}{self.loss_focus(ctx,loss,true)}</p>}
                if missing {<p class="ui-alert ui-alert--warning">{"Объект удалён. Карточка и анализ остаются в журнале."}</p>}
                if foreign {<p class="ui-alert ui-alert--warning">{format!("Карточка относится к листу «{}». Применение доступно на её листе. ",fallback(text(sheet,"name"),&sheet_id))}
                    <button type="button" disabled={sheet.is_null()} onclick={l.batch_callback({let id=text(loss,"id").to_owned();move |_|vec![Msg::SwitchSheet(sheet_id.clone()),Msg::LossEdit(id.clone())]})}>{"Перейти к листу карточки"}</button></p>}
                <fieldset disabled={readonly&&stage!="2"} class="mx-loss-fields"><legend class="mx-visually-hidden">{"Данные карточки потерь"}</legend>
                    <section id="loss-stage-1" hidden={!first}>{self.observation(ctx,sheet,loss,readonly)}</section>
                    <section id="loss-stage-2" hidden={stage!="2"}>{self.causes(ctx,loss,readonly)}</section>
                    <section id="loss-stage-3" hidden={stage!="3"}>{self.actions_8d(ctx,s,loss)}</section>
                </fieldset>
                <div class="mx-loss-actions">
                    if first{<button type="button" class="ui-button--primary" onclick={set_view(ctx,"lossStage","2")}>{"К анализу причины"}</button>}
                    else if stage=="2"{<button type="button" class="ui-button--primary" onclick={set_view(ctx,"lossStage","3")}>{"К действию 8D"}</button>}
                    else{
                        <button type="button" class="ui-button--primary" disabled={!can_apply||limit} onclick={l.callback(|_|Msg::Experiment)}>{"Создать новый лист (эксперимент)"}</button>
                        <button type="button" disabled={!can_apply} onclick={l.callback(|_|Msg::LossApply)}>{"Применить к этой схеме"}</button>
                    }
                    <button type="button" disabled={readonly||saving} onclick={l.callback(|_|Msg::LossSave)}>{if saving{"Сохраняем…"}else{"Сохранить черновик"}}</button>
                </div>
                if limit&&stage=="3"{<p class="ui-help">{"Достигнут предел 30 листов. Создание эксперимента недоступно."}</p>}
            </section>
        </div>}
    }
}
