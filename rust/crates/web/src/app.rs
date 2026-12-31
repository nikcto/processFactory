use session::download;
mod canvas_input;
mod dialogs;
mod editor;
mod entry;
use pf_web::navigation::{ProjectSort, sorted_projects};
mod losses;
mod metrics;
mod playback;
mod problems;
mod session;
mod workspace;
use crate::{
    api,
    persistence::{self, OwnerSnapshot, Repository},
};
use gloo_events::EventListener;
use pf_web::{
    BRANCHES, Command, METHODS, MUDA, NODE_KINDS, active_sheet, apply, entity, items, label,
    number, text,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlInputElement, HtmlSelectElement, HtmlTextAreaElement, PointerEvent};
use yew::prelude::*;

fn uid() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn now() -> String {
    js_sys::Date::new_0().to_iso_string().into()
}
fn fmt(v: &Value) -> String {
    if let Some(n) = v.as_f64() {
        if n.fract().abs() < 0.00001 {
            format!("{n:.0}")
        } else {
            format!("{n:.2}")
        }
    } else {
        "—".into()
    }
}
fn input_value(e: Event) -> String {
    let target = e.target().unwrap();
    if let Some(i) = target.dyn_ref::<HtmlInputElement>() {
        i.value()
    } else if let Some(i) = target.dyn_ref::<HtmlSelectElement>() {
        i.value()
    } else {
        target.unchecked_into::<HtmlTextAreaElement>().value()
    }
}
fn initial_metadata(project: &mut Value, guest: bool) {
    if !project["syncMetadata"].is_object() {
        project["syncMetadata"] = json!({"localRevision":0,"serverVersion":if guest{Value::Null}else{project["version"].clone()},"syncState":if guest{"synced"}else{"pending"},"lastSyncedAt":null});
    }
}

fn canvas_target(event: &Event) -> Option<web_sys::Element> {
    event
        .target()?
        .dyn_into::<web_sys::Element>()
        .ok()?
        .closest(".process-canvas")
        .ok()
        .flatten()
}

#[derive(Default)]
struct FieldDraft {
    raw: String,
    pending: Option<(String, u64)>,
    error: Option<String>,
}
// A file read or team POST can complete after the user navigated elsewhere.
#[derive(PartialEq)]
pub struct CreationScope {
    generation: u64,
    request: u64,
    route: String,
    history_index: f64,
}
pub struct App {
    repo: Option<Repository>,
    projects: Vec<Value>,
    project: Option<Value>,
    owner: String,
    profile: Option<Value>,
    token: Option<String>,
    entered: bool,
    loading: bool,
    busy: bool,
    generation: u64,
    creation_request: u64,
    error: String,
    status: String,
    form: BTreeMap<String, String>,
    dialog: String,
    delete_target: Option<Value>,
    search: String,
    sort: ProjectSort,
    selected: Vec<String>,
    metrics: bool,
    tab: String,
    tool: String,
    palette: bool,
    inspector: bool,
    hierarchy: bool,
    vsm: bool,
    grid: bool,
    zoom: f64,
    pan: (f64, f64),
    drag: Option<(String, f64, f64, f64, f64)>,
    connect_from: Option<String>,
    history: pf_web::SheetHistory,
    recovery: Option<(String, String)>,
    loss: Option<Value>,
    snapshots: Vec<Value>,
    analysis: Value,
    browser: session::Browser,
    sheet_views: BTreeMap<(String, String), workspace::SheetView>,
    editor: editor::EditorState,
    problem: problems::ProblemState,
    playback_state: playback::PlaybackState,
    loss_cache: losses::LossCache,
    clipboard: Option<Value>,
    drafts: BTreeMap<String, FieldDraft>,
    partial_marks: BTreeMap<String, Value>,
    writes: VecDeque<Value>,
    // Only an explicit guest creation may insert a missing record, including on retry.
    pending_create: Option<String>,
    failed_saves: BTreeMap<String, u64>,
    _keys: EventListener,
    _wheel: EventListener,
    _network: EventListener,
}
impl App {
    fn guest(&self) -> bool {
        self.owner == "guest"
    }
    fn role(&self) -> &str {
        self.profile
            .as_ref()
            .map(|p| text(p, "role"))
            .unwrap_or("leader")
    }
    fn server_available(&self) -> bool {
        self.token.is_some() && web_sys::window().is_some_and(|w| w.navigator().on_line())
    }
    fn creation_scope(&self) -> CreationScope {
        let history_index = web_sys::window()
            .and_then(|w| w.history().ok())
            .and_then(|h| h.state().ok())
            .and_then(|s| js_sys::Reflect::get(&s, &"pfNavigationIndex".into()).ok())
            .and_then(|n| n.as_f64())
            .unwrap_or_default();
        CreationScope {
            generation: self.generation,
            request: self.creation_request,
            route: self.route(),
            history_index,
        }
    }
    fn begin_creation(&mut self) -> CreationScope {
        self.creation_request = self.creation_request.wrapping_add(1);
        self.creation_scope()
    }
    fn can_create_project(&self) -> bool {
        !self.busy && self.can_edit() && (self.guest() || self.server_available())
    }
    fn can_delete_project(&self) -> bool {
        !self.busy && (self.guest() || (self.role() == "leader" && self.server_available()))
    }
    fn project_connection_hint(&self) -> Html {
        if self.guest() || self.server_available() {
            return html! {};
        }
        html! {<p class="ui-help" role="status">{"Для создания, импорта и удаления командных проектов подключитесь к сети и восстановите сессию."}</p>}
    }
    fn can_edit(&self) -> bool {
        (self.guest() || self.role() != "checker")
            && self.recovery.is_none()
            && self.editor.origin.is_none()
    }
    fn can_paste(&self) -> bool {
        !self.vsm
            && self.can_edit()
            && self
                .clipboard
                .as_ref()
                .zip(self.sheet())
                .is_some_and(|(data, sheet)| {
                    data["sourceSheetId"].is_string() && data["sourceSheetId"] == sheet["id"]
                })
    }
    fn form(&self, key: &str) -> String {
        self.form.get(key).cloned().unwrap_or_default()
    }
    fn sheet(&self) -> Option<&Value> {
        self.project.as_ref().and_then(active_sheet)
    }
    fn load(&mut self, ctx: &Context<Self>) {
        if let Some(repo) = self.repo.clone() {
            self.loading = true;
            let owner = self.owner.clone();
            let g = self.generation;
            let link = ctx.link().clone();
            spawn_local(async move {
                link.send_message(Msg::LoadOwner(g, repo.load_owner(&owner).await));
            });
        }
    }
    fn has_inventory_input(&self) -> bool {
        self.form
            .iter()
            .any(|(k, v)| (k.starts_with("newNzp/") || k.starts_with("newFast/")) && !v.is_empty())
    }
    fn has_unsaved(&self) -> bool {
        self.browser.saving > 0
            || self.browser.failed
            || self.busy
            || self.browser.syncing
            || !self.drafts.is_empty()
            || self.has_inventory_input()
            || !self.partial_marks.is_empty()
            || self.has_loss_drafts()
            || self.problem_dirty()
            || self.editor.draft.is_object()
    }
    fn recalculate(&mut self) {
        self.recovery = self.project.as_ref().and_then(|p| {
            items(p, "sheets").iter().find_map(|s| {
                s.get("hierarchy")?;
                let check = pf_domain::validate_hierarchy_value(s);
                (!check.is_valid).then(|| {
                    (
                        text(s, "name").to_owned(),
                        check
                            .diagnostics
                            .into_iter()
                            .map(|v| v.message_ru)
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                })
            })
        });
        self.analysis=self.sheet().and_then(|s|serde_json::to_value(pf_engine::analyze_sheet_value(s,&now())).ok()).unwrap_or_else(||json!({"errors":[{"messageRu":"Не удалось прочитать модель листа. Экспортируйте проект для восстановления."}],"warnings":[]}));
        self.refresh_playback();
    }
    fn open_new(&mut self, ctx: &Context<Self>, mut p: Value) {
        initial_metadata(&mut p, self.guest());
        self.reset_project_view();
        persistence::remember_project(&self.owner, text(&p, "id"));
        self.pending_create = Some(text(&p, "id").to_owned());
        self.project = Some(p);
        self.persist(ctx);
        ctx.link().send_message(Msg::Fit);
        self.recalculate();
    }
    fn has_numeric_drafts(&self) -> bool {
        let scope = self.draft_key("");
        self.drafts
            .keys()
            .filter(|k| {
                !k.strip_prefix(&scope)
                    .is_some_and(|name| name.starts_with("text/"))
            })
            .chain(self.partial_marks.keys())
            .any(|k| k.starts_with(&scope))
    }
    fn partial_mark(&self, minute: f64) -> Value {
        self.partial_marks
            .get(&self.draft_key(&format!("mark/{minute}")))
            .cloned()
            .unwrap_or(Value::Null)
    }
    fn discard_inputs(&mut self) -> bool {
        if self.browser.saving != 0 || self.editor.saving {
            self.status = "Дождитесь окончания сохранения.".into();
            return false;
        }
        let unsaved = self.has_inventory_input()
            || self.has_loss_drafts()
            || self.problem_dirty()
            || self.editor.draft.is_object()
            || !self.partial_marks.is_empty()
            || self
                .drafts
                .values()
                .any(|d| d.pending.is_none() || d.error.is_some())
            || self.browser.failed;
        !unsaved
            || web_sys::window().is_some_and(|w| {
                w.confirm_with_message("Есть несохранённые изменения. Выйти и потерять их?")
                    .unwrap_or(false)
            })
    }
    fn edit(&mut self, ctx: &Context<Self>, command: Command) -> bool {
        if !self.can_edit() {
            self.error = "Изменения недоступны в режиме просмотра.".into();
            return false;
        }
        let Some(p) = self.project.as_ref() else {
            return false;
        };
        // A partially filled manual row is local UI state. A missing measurement
        // must not become zero or enter a strict, synchronized project document.
        let mut settled = None;
        let command = if let Command::Mark {
            minute,
            plan,
            field,
            value,
        } = command
        {
            let marks = self
                .sheet()
                .map(|s| items(s, "manualMarks"))
                .unwrap_or_default();
            let key = self.draft_key(&format!("mark/{minute}"));
            let current = marks.iter().find(|row| number(row, "minute") == minute);
            let mark = match pf_web::prepare_mark(
                current.or_else(|| self.partial_marks.get(&key)),
                minute,
                plan,
                field,
                value,
            ) {
                Ok(Some(mark)) => mark,
                Ok(None) => {
                    self.partial_marks.remove(&key);
                    if self.partial_marks.is_empty()
                        && self.status == "Черновик отметки · укажите факт"
                    {
                        self.status.clear();
                    }
                    return true;
                }
                Err(error) => {
                    self.error = error;
                    return false;
                }
            };
            if !mark["fact"].is_number() {
                self.partial_marks.insert(key, mark);
                self.status = "Черновик отметки · укажите факт".into();
                return true;
            }
            settled = Some(key);
            Command::CommitMark(mark)
        } else {
            command
        };
        match apply(p, command) {
            Ok(candidate) => {
                if let Some(key) = settled {
                    self.partial_marks.remove(&key);
                }
                self.history.record(p, &candidate);
                self.project = Some(candidate);
                self.prune_entity_drafts();
                self.error.clear();
                self.persist(ctx);
                self.recalculate();
                true
            }
            Err(e) => {
                self.error = e;
                false
            }
        }
    }
    fn persist(&mut self, ctx: &Context<Self>) {
        let guest = self.guest();
        let Some(p) = self.project.as_mut() else {
            return;
        };
        initial_metadata(p, guest);
        let revision = persistence::local_revision(p) + 1;
        let highest = self
            .projects
            .iter()
            .find(|old| old["id"] == p["id"])
            .map(persistence::local_revision)
            .unwrap_or(0);
        let revision = revision.max(highest + 1);
        p["syncMetadata"]["localRevision"] = json!(revision);
        p["syncMetadata"]["syncState"] = json!(if guest { "synced" } else { "pending" });
        p["updatedAt"] = json!(now());
        if let Some(old) = self.projects.iter_mut().find(|old| old["id"] == p["id"]) {
            *old = p.clone()
        } else {
            self.projects.push(p.clone())
        }
        self.status = "Сохраняем…".into();
        let start = self.writes.is_empty();
        self.writes.push_back(p.clone());
        self.browser.saving += 1;
        if start {
            self.start_write(ctx);
        }
    }
    fn start_write(&self, ctx: &Context<Self>) {
        let Some(copy) = self.writes.front().cloned() else {
            return;
        };
        let owner = self.owner.clone();
        let guest = self.guest();
        let g = self.generation;
        let link = ctx.link().clone();
        let repo = self.repo.clone();
        let creating = guest && self.pending_create.as_deref() == Some(text(&copy, "id"));
        spawn_local(async move {
            let result = match repo {
                Some(repo) if creating => repo.create_project(&owner, &copy, false).await,
                Some(repo) => repo.save_project(&owner, &copy, !guest).await,
                None => Err("Хранилище недоступно; экспортируйте проект.".into()),
            };
            link.send_message(Msg::WriteComplete(g, result));
        });
    }
    fn form_field(
        &self,
        ctx: &Context<Self>,
        key: &str,
        title: &str,
        typ: &str,
        required: bool,
    ) -> Html {
        let key = key.to_owned();
        let value = self.form(&key);
        html! {<label class="field">{title}<input type={typ.to_owned()} value={value} required={required} disabled={self.busy} autocomplete={if typ=="password"{"current-password"}else{"off"}} oninput={ctx.link().callback(move|e:InputEvent|Msg::Field(key.clone(),e.target_unchecked_into::<HtmlInputElement>().value()))}/></label>}
    }
    fn draft_key(&self, path: &str) -> String {
        // JSON tuple keeps slashes in external identifiers unambiguous.
        let scope = (
            self.generation,
            self.project.as_ref().map(|p| text(p, "id")),
            self.sheet().map(|s| text(s, "id")),
        );
        format!("{}:{path}", json!(scope))
    }
    fn entity_draft_path(id: &str, field: &str) -> String {
        // Entity IDs are opaque and may themselves contain slashes.
        format!("entity/{}/{field}", json!(id))
    }
    fn prune_entity_drafts(&mut self) {
        let scope = self.draft_key("");
        let sheet = self.project.as_ref().and_then(active_sheet);
        self.drafts.retain(|key, _| {
            let Some(path) = key.strip_prefix(&scope) else {
                return true;
            };
            let path = path.strip_prefix("text/").unwrap_or(path);
            if let Some(id) = path
                .strip_prefix("entity/")
                .and_then(|path| path.rsplit_once('/'))
                .and_then(|(id, _)| serde_json::from_str::<String>(id).ok())
            {
                return sheet.is_some_and(|sheet| entity(sheet, &id).is_some());
            }
            if let Some(id) = path.strip_prefix("wip/") {
                return sheet.is_some_and(|sheet| {
                    items(sheet, "edges")
                        .iter()
                        .any(|edge| text(edge, "id") == id)
                });
            }
            true
        });
    }
    fn field_keys(
        &self,
        ctx: &Context<Self>,
        cancel: String,
        saved: String,
    ) -> Callback<KeyboardEvent> {
        ctx.link().batch_callback(move |e: KeyboardEvent| {
            if e.is_composing() {
                return None;
            }
            let input = e.target_unchecked_into::<HtmlInputElement>();
            match e.key().as_str() {
                "Escape" => {
                    e.prevent_default();
                    e.stop_propagation();
                    input.set_value(&saved);
                    Some(Msg::CancelField(cancel.clone()))
                }
                "Enter" => {
                    e.prevent_default();
                    let _ = input.blur();
                    None
                }
                _ => None,
            }
        })
    }
    fn text_input(
        &self,
        ctx: &Context<Self>,
        title: &str,
        path: &str,
        saved: String,
        maxlength: Option<&'static str>,
        command: impl Fn(String) -> Command + 'static,
    ) -> Html {
        let key = self.draft_key(&format!("text/{path}"));
        let draft = self.drafts.get(&key);
        let value = draft.map_or_else(|| saved.clone(), |d| d.raw.clone());
        let typing = key.clone();
        let initial = saved.clone();
        let onkeydown = self.field_keys(ctx, key.clone(), saved);
        let onblur = ctx.link().callback(move |e: FocusEvent| {
            let raw = e.target_unchecked_into::<HtmlInputElement>().value();
            // HTML single-line inputs remove line breaks when assigning a value.
            // Focusing an imported property must not change its stored text.
            let change = (raw != initial.replace(['\r', '\n'], "")).then(|| command(raw.clone()));
            Msg::CommitField(key.clone(), raw, Ok(change))
        });
        html! {
            <input aria-label={title.to_owned()} {value} {maxlength} disabled={!self.can_edit()}
                aria-invalid={draft.is_some_and(|d| d.error.is_some()).to_string()}
                oninput={ctx.link().callback(move |e:InputEvent| Msg::DraftField(typing.clone(),e.target_unchecked_into::<HtmlInputElement>().value()))}
                {onkeydown} {onblur} />
        }
    }
    fn textarea_keys(
        &self,
        ctx: &Context<Self>,
        cancel: String,
        saved: String,
    ) -> Callback<KeyboardEvent> {
        ctx.link().batch_callback(move |e: KeyboardEvent| {
            if e.is_composing() {
                return None;
            }
            let area = e.target_unchecked_into::<HtmlTextAreaElement>();
            if e.key() == "Escape" {
                e.prevent_default();
                e.stop_propagation();
                area.set_value(&saved);
                return Some(Msg::CancelField(cancel.clone()));
            }
            if (e.ctrl_key() || e.meta_key())
                && (e.code() == "KeyS" || e.key().eq_ignore_ascii_case("s"))
            {
                e.prevent_default();
                e.stop_propagation();
                let _ = area.blur();
            }
            None
        })
    }
    fn text_area(
        &self,
        ctx: &Context<Self>,
        title: &str,
        path: &str,
        saved: String,
        command: impl Fn(String) -> Command + 'static,
    ) -> Html {
        let key = self.draft_key(&format!("text/{path}"));
        let draft = self.drafts.get(&key);
        let value = draft.map_or_else(|| saved.clone(), |d| d.raw.clone());
        let typing = key.clone();
        let onkeydown = self.textarea_keys(ctx, key.clone(), saved.clone());
        // Compare the DOM-normalized value without rewriting untouched imports.
        let saved = saved.replace("\r\n", "\n").replace('\r', "\n");
        let onblur = ctx.link().callback(move |e: FocusEvent| {
            let raw = e.target_unchecked_into::<HtmlTextAreaElement>().value();
            let change = (raw != saved).then(|| command(raw.clone()));
            Msg::CommitField(key.clone(), raw, Ok(change))
        });
        html! {
            <textarea rows="3" aria-label={title.to_owned()} {value} disabled={!self.can_edit()}
                aria-invalid={draft.is_some_and(|d| d.error.is_some()).to_string()}
                oninput={ctx.link().callback(move |e:InputEvent| Msg::DraftField(typing.clone(),e.target_unchecked_into::<HtmlTextAreaElement>().value()))}
                {onkeydown} {onblur} />
        }
    }
    fn sticky_text(&self, ctx: &Context<Self>, id: &str, saved: &str) -> Html {
        // The server counts Unicode scalar values, not the UTF-16 units of maxlength.
        const LIMIT: usize = 10_000;
        const TOO_LONG: &str = "Сократите текст до 10 000 символов. Изменения не сохранены.";
        let key = self.draft_key(&format!("text/{}", Self::entity_draft_path(id, "text")));
        let draft = self.drafts.get(&key);
        let value = draft.map_or(saved, |d| &d.raw).to_owned();
        let count = value.chars().count();
        let error = (count > LIMIT)
            .then_some(TOO_LONG)
            .or_else(|| draft.and_then(|d| d.error.as_deref()));
        let typing = key.clone();
        let onkeydown = self.textarea_keys(ctx, key.clone(), saved.to_owned());
        let id = id.to_owned();
        // Browsers expose CRLF and bare CR as LF in textarea.value.
        let saved = saved.replace("\r\n", "\n").replace('\r', "\n");
        let onblur = ctx.link().callback(move |e: FocusEvent| {
            let raw = e.target_unchecked_into::<HtmlTextAreaElement>().value();
            let change = if raw.chars().count() > LIMIT {
                Err(TOO_LONG.to_owned())
            } else {
                Ok((raw != saved).then(|| Command::SetEntity {
                    id: id.clone(),
                    field: "text".into(),
                    value: json!(raw),
                }))
            };
            Msg::CommitField(key.clone(), raw, change)
        });
        html! {
            <label class="field"><span>{"Текст"}</span>
                <textarea rows="6" aria-label="Текст" {value} disabled={!self.can_edit()}
                    aria-invalid={error.is_some().to_string()} aria-describedby="sticky-text-info"
                    oninput={ctx.link().callback(move |e:InputEvent| Msg::DraftField(typing.clone(),e.target_unchecked_into::<HtmlTextAreaElement>().value()))}
                    {onkeydown} {onblur} />
                if let Some(message) = error {
                    <span id="sticky-text-info" role="status" class="error-text">{message}</span>
                } else {
                    <small id="sticky-text-info" class="muted">{format!("{count} из 10 000 символов")}</small>
                }
            </label>
        }
    }
    fn number_field(
        &self,
        ctx: &Context<Self>,
        title: &str,
        key: &str,
        value: &Value,
        command: impl Fn(Value) -> Command + 'static,
    ) -> Html {
        let spec = pf_web::numeric::NumericSpec::for_field(key);
        let key = self.draft_key(key);
        let cancel = key.clone();
        let typing = key.clone();
        let draft = self.drafts.get(&key);
        let previous = value.as_f64();
        let saved = previous.map(|n| n.to_string()).unwrap_or_default();
        let raw = draft
            .map(|d| d.raw.clone())
            .unwrap_or_else(|| saved.clone());
        let error = draft.and_then(|d| d.error.as_ref());
        let error_id = format!(
            "numeric-error-{}",
            js_sys::encode_uri_component(&key)
                .as_string()
                .unwrap_or_default()
        );
        let onblur = ctx.link().callback(move |e: FocusEvent| {
            let raw = e.target_unchecked_into::<HtmlInputElement>().value();
            let parsed = spec
                .parse(&raw)
                .map(|n| (n != previous).then(|| command(json!(n))));
            Msg::CommitField(key.clone(), raw, parsed)
        });
        let onkeydown = self.field_keys(ctx, cancel, saved);
        html! {
            <label class="field"><span>{title}</span>
                <input type="text" inputmode={if spec.integer {"numeric"} else {"decimal"}}
                    aria-label={title.to_owned()} value={raw} aria-invalid={error.is_some().to_string()}
                    aria-describedby={error.map(|_|error_id.clone())} disabled={!self.can_edit()}
                    oninput={ctx.link().callback(move |e:InputEvent| Msg::DraftField(typing.clone(),e.target_unchecked_into::<HtmlInputElement>().value()))}
                    {onkeydown} {onblur} />
                if let Some(message) = error {
                    <span role="status" aria-live="polite" class="error-text" id={error_id}>{message}</span>
                } else if let Some(d) = draft {
                    <span class="ui-save-state" data-state="dirty">{if d.pending.is_some(){"Сохраняем…"}else{"Не применено"}}</span>
                }
            </label>
        }
    }
    fn sheet_number(&self, ctx: &Context<Self>, title: &str, path: &str) -> Html {
        let path = path.to_owned();
        let value = self
            .sheet()
            .and_then(|s| s.pointer(&path))
            .unwrap_or(&Value::Null)
            .clone();
        self.number_field(ctx, title, &path.clone(), &value, move |value| {
            Command::SetSheet {
                path: path.clone(),
                value,
            }
        })
    }
    fn entity_field(
        &self,
        ctx: &Context<Self>,
        id: &str,
        title: &str,
        field: &str,
        numeric: bool,
    ) -> Html {
        let Some((_, e)) = self.sheet().and_then(|s| entity(s, id)) else {
            return html! {};
        };
        let id = id.to_owned();
        let field = field.to_owned();
        let path = Self::entity_draft_path(&id, &field);
        if numeric {
            self.number_field(ctx, title, &path, &e[&field], move |value| {
                Command::SetEntity {
                    id: id.clone(),
                    field: field.clone(),
                    value,
                }
            })
        } else {
            let value = text(e, &field).to_owned();
            let multiline = matches!(
                field.as_str(),
                "qualityCriterion" | "storageRule" | "tooling" | "requiredSkill"
            );
            let command = move |value| Command::SetEntity {
                id: id.clone(),
                field: field.clone(),
                value: json!(value),
            };
            let input = if multiline {
                self.text_area(ctx, title, &path, value, command)
            } else {
                // SetEntity validates title lengths in Unicode scalar values.
                self.text_input(ctx, title, &path, value, None, command)
            };
            html! {<label class="field">{title}{input}</label>}
        }
    }
    fn sheet_bool(&self, ctx: &Context<Self>, title: &str, path: &str) -> Html {
        let path = path.to_owned();
        let checked = self
            .sheet()
            .and_then(|s| s.pointer(&path))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        html! {<label class="checkbox"><input type="checkbox" checked={checked} disabled={!self.can_edit()} onchange={ctx.link().callback(move|e:Event|Msg::Edit(Command::SetSheet{path:path.clone(),value:json!(e.target_unchecked_into::<HtmlInputElement>().checked())}))}/>{title}</label>}
    }
    fn error_view(&self) -> Html {
        if self.error.is_empty() {
            html! {}
        } else {
            html! {<p role="alert" class="ui-alert ui-alert--danger">{&self.error}</p>}
        }
    }
    fn import_button(&self, ctx: &Context<Self>) -> Html {
        html! {<label class="ui-button">{"Импортировать файл"}<input class="sr-only" type="file" aria-label="Импорт JSON" accept="application/json,.json" disabled={!self.can_create_project()} onchange={ctx.link().callback(Msg::Import)}/></label>}
    }
}
pub enum Msg {
    Ready(Result<Repository, String>),
    EnterGuest,
    LoadOwner(u64, Result<OwnerSnapshot, String>),
    Field(String, String),
    AuthMode(String),
    Authenticate,
    Authenticated(u64, Result<Value, String>),
    Logout,
    Cached(CreationScope, Value),
    Open(Value),
    Close,
    CreateDialog,
    Create,
    Example,
    Created(CreationScope, Result<Value, String>),
    Import(Event),
    Imported(CreationScope, Result<Value, String>),
    Export,
    ExportShiftCsv,
    FocusSelection,
    AskDelete(Value),
    Delete,
    Deleted(u64, String, Result<(), String>),
    Edit(Command),
    RetrySave,
    WriteComplete(u64, Result<(), String>),
    Saved(u64, String, u64, Result<(), String>),
    Error(String),
    Select(String, bool),
    Toggle(String),
    Tool(String),
    CanvasDown(PointerEvent),
    NodeDown(String, PointerEvent),
    CanvasMove(PointerEvent),
    CanvasUp,
    Zoom(f64),
    Wheel(WheelEvent),
    DropNode(String, f64, f64),
    Undo,
    Redo,
    Key(KeyboardEvent),
    Metrics(bool),
    Tab(String),
    Dialog(String),
    CloseDialog,
    SwitchSheet(String),
    AddSheet,
    DuplicateSheet,
    LossNew,
    LossApply,
    LossEdit(String),
    LossField(String, Value),
    LossSave,
    LossDelete(String),
    Snapshot,
    SnapshotSaved(u64, Result<(), String>),
    Snapshots(u64, Result<Vec<Value>, String>),
    Refresh,
    Route,
    Waiting,
    Later,
    Update,
    Resolve(Value, String),
    Synced(u64, Result<OwnerSnapshot, String>),
    Offline(u64, Option<Value>),
    Remote(String, Value),
    Response(u64, String, String, Result<Value, String>),
    ApplyOptimization(String),
    Network,
    Add(String),
    Focus(String),
    Editor(editor::EditorMsg),
    Playback(playback::PlaybackMsg),
    Problem(problems::ProblemMsg),
    Spotlight(String, String, String),
    Fit,
    Confirm(Command),
    Copy,
    Paste,
    Experiment,
    DraftField(String, String),
    CancelField(String),
    CommitField(String, String, Result<Option<Command>, String>),
}
impl Component for App {
    type Message = Msg;
    type Properties = ();
    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link().clone();
        spawn_local(async move {
            link.send_message(Msg::Ready(Repository::open().await));
        });
        let link = ctx.link().clone();
        let window = web_sys::window().unwrap();
        let keys = EventListener::new_with_options(
            &window,
            "keydown",
            gloo_events::EventListenerOptions::enable_prevent_default(),
            move |e| {
                if let Some(e) = e.dyn_ref::<KeyboardEvent>() {
                    link.send_message(Msg::Key(e.clone()));
                }
            },
        );
        let link = ctx.link().clone();
        let wheel = EventListener::new_with_options(
            &window,
            "wheel",
            gloo_events::EventListenerOptions::enable_prevent_default(),
            move |e| {
                if let Some(wheel) = e.dyn_ref::<WheelEvent>()
                    && canvas_target(e).is_some()
                {
                    e.prevent_default();
                    link.send_message(Msg::Wheel(wheel.clone()));
                }
            },
        );
        let link = ctx.link().clone();
        let network =
            EventListener::new(&window, "online", move |_| link.send_message(Msg::Network));
        let mut browser = session::Browser::default();
        let link = ctx.link().clone();
        browser
            .listeners
            .push(EventListener::new(&window, "offline", move |_| {
                link.send_message(Msg::Network)
            }));
        let link = ctx.link().clone();
        browser
            .listeners
            .push(EventListener::new(&window, "resize", move |_| {
                link.send_message(Msg::Editor(editor::EditorMsg::Resize))
            }));
        let link = ctx.link().clone();
        browser
            .listeners
            .push(EventListener::new(&window, "popstate", move |_| {
                link.send_message(Msg::Route)
            }));
        let link = ctx.link().clone();
        browser.listeners.push(EventListener::new(
            &window,
            "pf-update-available",
            move |_| link.send_message(Msg::Waiting),
        ));
        let link = ctx.link().clone();
        browser.listeners.push(EventListener::new(
            &window,
            "pf-update-activated",
            move |_| link.send_message(Msg::Update),
        ));
        let dirty = browser.dirty.clone();
        browser.listeners.push(EventListener::new_with_options(
            &window,
            "beforeunload",
            gloo_events::EventListenerOptions::enable_prevent_default(),
            move |e| {
                if dirty.get() {
                    e.prevent_default();
                    if let Some(event) = e.dyn_ref::<web_sys::BeforeUnloadEvent>() {
                        event.set_return_value("Есть несохранённые изменения");
                    }
                }
            },
        ));
        Self {
            repo: None,
            projects: vec![],
            project: None,
            owner: "guest".into(),
            profile: None,
            token: None,
            entered: false,
            loading: true,
            busy: false,
            generation: 0,
            creation_request: 0,
            error: String::new(),
            status: String::new(),
            form: BTreeMap::from([
                ("authMode".into(), "login".into()),
                ("projectName".into(), "Новый процесс".into()),
            ]),
            dialog: String::new(),
            delete_target: None,
            search: String::new(),
            sort: ProjectSort::default(),
            selected: vec![],
            metrics: false,
            tab: "summary".into(),
            tool: "select".into(),
            palette: !editor::mobile(),
            inspector: false,
            hierarchy: false,
            vsm: false,
            grid: true,
            zoom: 1.,
            pan: (0., 0.),
            drag: None,
            connect_from: None,
            history: Default::default(),
            recovery: None,
            loss: None,
            snapshots: vec![],
            analysis: Value::Null,
            browser,
            sheet_views: Default::default(),
            editor: Default::default(),
            problem: Default::default(),
            playback_state: Default::default(),
            loss_cache: Default::default(),
            clipboard: None,
            drafts: BTreeMap::new(),
            partial_marks: BTreeMap::new(),
            writes: VecDeque::new(),
            pending_create: None,
            failed_saves: BTreeMap::new(),
            _keys: keys,
            _wheel: wheel,
            _network: network,
        }
    }
    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.render_editor(ctx);
        self.render_problem();
        self.render_loss();
        self.render_playback();
        self.browser.dirty.set(self.has_unsaved());
        if let Some(d) = web_sys::window()
            .unwrap()
            .document()
            .unwrap()
            .get_element_by_id("pf-modal")
        {
            let modal = d.unchecked_into::<web_sys::HtmlDialogElement>();
            if !modal.open() {
                let _ = modal.show_modal();
            }
        }
    }
    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let previous = self.route();
        match msg {
            Msg::Ready(result) => {
                self.loading = false;
                match result {
                    Ok(repo) => {
                        self.repo = Some(repo);
                        self.boot(ctx);
                    }
                    Err(e) => self.error = e,
                }
            }
            Msg::EnterGuest => {
                if self.repo.is_none() {
                    self.error =
                        "Локальное хранилище недоступно. Обновите страницу и повторите вход."
                            .into();
                    return true;
                }
                self.generation += 1;
                self.browser.epoch.set(self.generation);
                session::guest_mode(true);
                self.owner = "guest".into();
                self.profile = None;
                self.token = None;
                self.entered = true;
                self.error.clear();
                self.load(ctx);
            }
            Msg::LoadOwner(g, result) => {
                if g != self.generation {
                    return false;
                }
                self.loading = false;
                match result {
                    Ok(snapshot) => {
                        self.projects = snapshot.projects;
                        self.browser.outbox = snapshot.outbox.clone();
                        self.restore_route();
                        if self.token.is_some() {
                            ctx.link().send_message(Msg::Refresh);
                        }
                        self.status = if snapshot.outbox.is_empty() {
                            "".into()
                        } else {
                            format!("Сохранена очередь изменений: {}.", snapshot.outbox.len())
                        };
                        self.restore_editor();
                    }
                    Err(e) => self.error = e,
                }
            }
            Msg::Field(key, value) => {
                if key == "search" {
                    self.search = value
                } else if key == "sort" {
                    self.sort = ProjectSort::from(value.as_str())
                } else {
                    self.form.insert(key, value);
                }
            }
            Msg::AuthMode(mode) => {
                self.form.insert("authMode".into(), mode);
                self.error.clear();
            }
            Msg::Authenticate => {
                if self.busy {
                    return false;
                }
                let mode = self.form("authMode");
                let login = self.form("login");
                let password = self.form("password");
                let (path, body) = match mode.as_str() {
                    "team" => (
                        "/teams",
                        json!({"team_code":self.form("teamCode"),"team_title":self.form("teamTitle"),"leader_login":login,"password":password}),
                    ),
                    "join" => (
                        "/auth/join",
                        json!({"invite_code":self.form("invite"),"login":login,"password":password}),
                    ),
                    _ => ("/auth/login", json!({"login":login,"password":password})),
                };
                self.busy = true;
                self.error.clear();
                let generation = self.generation;
                let link = ctx.link().clone();
                spawn_local(async move {
                    link.send_message(Msg::Authenticated(
                        generation,
                        api::request("POST", path, Some(body), None).await,
                    ));
                });
            }
            Msg::Authenticated(g, result) => {
                if g != self.generation {
                    return false;
                }
                self.busy = false;
                match result {
                    Ok(session) => {
                        let p = &session["user"];
                        let team = text(p, "team_id");
                        let user = text(p, "id");
                        if team.is_empty()
                            || user.is_empty()
                            || team.contains(':')
                            || user.contains(':')
                            || text(&session, "access_token").is_empty()
                        {
                            self.error = "Некорректный ответ входа.".into();
                            return true;
                        }
                        session::guest_mode(false);
                        session::signed_out(false);
                        api::set_session(&session);
                        let next_owner = format!("user:{team}:{user}");
                        let reconnect =
                            self.entered && self.token.is_none() && self.owner == next_owner;
                        self.owner = next_owner;
                        self.profile = Some(p.clone());
                        self.token = Some(text(&session, "access_token").into());
                        self.form.remove("password");
                        self.entered = true;
                        if reconnect {
                            self.sync(ctx, true, None);
                        } else {
                            self.generation += 1;
                            self.browser.epoch.set(self.generation);
                            self.load(ctx);
                        }
                        let profile = p.clone();
                        spawn_local(async move {
                            let _ = persistence::write_offline_identity(&profile).await;
                        });
                    }
                    Err(e) => self.error = e,
                }
            }
            Msg::Logout => {
                if !self.discard_inputs() {
                    return true;
                }
                self.loss_cache = Default::default();
                self.form.clear();
                self.loading = false;
                self.busy = false;
                self.form.insert("authMode".into(), "login".into());
                self.drafts.clear();
                self.partial_marks.clear();
                self.clipboard = None;
                self.snapshots.clear();
                self.delete_target = None;
                session::guest_mode(false);
                session::signed_out(true);
                api::clear_session();
                self.browser.data.clear();
                self.browser.outbox.clear();
                self.browser.syncing = false;
                self.browser.saving = 0;
                self.writes.clear();
                self.pending_create = None;
                self.failed_saves.clear();
                self.browser.failed = false;
                self.analysis = Value::Null;
                let token = self.token.take();
                spawn_local(async move {
                    let _ = persistence::clear_offline_identity().await;
                });
                spawn_local(async move {
                    if token.is_some() {
                        let _ = api::request("POST", "/auth/logout", None, token.as_deref()).await;
                    }
                });
                self.generation += 1;
                self.browser.epoch.set(self.generation);
                self.entered = false;
                self.projects.clear();
                self.search.clear();
                self.sort = ProjectSort::default();
                self.project = None;
                self.profile = None;
                self.owner = "guest".into();
                self.dialog.clear();
                self.loss = None;
                self.selected.clear();
                self.error.clear();
                self.status.clear();
                self.reset_project_view();
            }
            Msg::Open(mut p) => {
                if self.busy || self.loading || (self.project.is_some() && !self.discard_inputs()) {
                    return false;
                }
                if active_sheet(&p).is_none() {
                    self.error = "В проекте отсутствует активный лист.".into();
                    return true;
                }
                initial_metadata(&mut p, self.guest());
                self.reset_project_view();
                persistence::remember_project(&self.owner, text(&p, "id"));
                self.project = Some(p);
                self.recalculate();
                ctx.link().send_message(Msg::Fit);
            }
            Msg::Close => {
                if !self.discard_inputs() {
                    return true;
                }
                self.reset_project_view();
                self.project = None;
                self.load(ctx);
            }
            Msg::CreateDialog => {
                if !self.can_create_project() {
                    return false;
                }
                self.dialog = "create".into();
                self.form
                    .insert("projectName".into(), "Новый процесс".into());
                self.error.clear();
            }
            Msg::Example => {
                if !self.can_create_project() || self.loading {
                    return false;
                }
                let project =
                    pf_domain::create_empty_project(uid(), "guest", "Сборка насосов", now());
                let result = serde_json::to_value(project)
                    .map(pf_web::example::example_project)
                    .map_err(|_| "Не удалось подготовить учебный проект.".to_owned());
                ctx.link()
                    .send_message(Msg::Imported(self.begin_creation(), result));
                return false;
            }
            Msg::Create => {
                if !self.can_create_project() || self.loading || !self.discard_inputs() {
                    return false;
                }
                let name = self.form("projectName").trim().to_owned();
                if name.is_empty() {
                    self.error = "Введите название проекта.".into();
                    return true;
                }
                if self.guest() {
                    let p = serde_json::to_value(pf_domain::create_empty_project(
                        uid(),
                        "guest",
                        name,
                        now(),
                    ))
                    .unwrap();
                    self.open_new(ctx, p);
                } else {
                    self.busy = true;
                    let scope = self.begin_creation();
                    let token = self.token.clone();
                    let link = ctx.link().clone();
                    spawn_local(async move {
                        let result = api::request(
                            "POST",
                            "/projects",
                            Some(json!({"name":name,"source":"empty"})),
                            token.as_deref(),
                        )
                        .await
                        .and_then(api::dto_project);
                        link.send_message(Msg::Created(scope, result));
                    });
                }
            }
            Msg::Created(scope, result) => {
                if scope.generation != self.generation {
                    return false;
                }
                self.busy = false;
                if scope != self.creation_scope() {
                    // A completed server-side creation will be picked up by project sync.
                    if result.is_ok() && self.project.is_none() {
                        self.sync(ctx, true, None);
                    }
                    return true;
                }
                match result {
                    Ok(mut p) => {
                        p["syncMetadata"] = json!({"localRevision":0,"serverVersion":p["version"],"syncState":"synced","lastSyncedAt":now()});
                        if let Some(repo) = self.repo.clone() {
                            let owner = self.owner.clone();
                            let link = ctx.link().clone();
                            spawn_local(async move {
                                match repo.create_project(&owner, &p, false).await {
                                    Ok(()) => link.send_message(Msg::Cached(scope, p)),
                                    Err(e) => link.send_message(Msg::Created(scope, Err(e))),
                                }
                            });
                        }
                    }
                    Err(e) => self.error = e,
                }
            }
            Msg::Import(e) => {
                let input: HtmlInputElement = e.target_unchecked_into();
                let Some(file) = input.files().and_then(|f| f.get(0)) else {
                    return false;
                };
                input.set_value("");
                if !self.can_create_project() {
                    return false;
                }
                if file.size() > 10_485_760. {
                    self.error = "Файл JSON больше 10 МБ.".into();
                    return true;
                }
                let guest = self.guest();
                let scope = self.begin_creation();
                let link = ctx.link().clone();
                spawn_local(async move {
                    let result = wasm_bindgen_futures::JsFuture::from(file.text())
                        .await
                        .map_err(|_| "Не удалось прочитать файл.".to_owned())
                        .and_then(|s| {
                            persistence::import_project_json(
                                &s.as_string().unwrap_or_default(),
                                guest,
                            )
                        });
                    link.send_message(Msg::Imported(scope, result));
                });
            }
            Msg::Imported(scope, result) => {
                if scope != self.creation_scope()
                    || !self.can_create_project()
                    || self.loading
                    || (result.is_ok() && !self.discard_inputs())
                {
                    return false;
                }
                match result {
                    Ok(p) => {
                        if self.guest() {
                            self.open_new(ctx, p);
                        } else {
                            self.busy = true;
                            let name = p["name"].clone();
                            let token = self.token.clone();
                            let link = ctx.link().clone();
                            spawn_local(async move {
                                let result = api::request(
                                    "POST",
                                    "/projects",
                                    Some(
                                        json!({"name":name,"source":"import","initial_document":p}),
                                    ),
                                    token.as_deref(),
                                )
                                .await
                                .and_then(api::dto_project);
                                link.send_message(Msg::Created(scope, result));
                            });
                        }
                    }
                    Err(e) => self.error = e,
                }
            }
            Msg::Export => {
                if let Some(p) = &self.project {
                    match persistence::export_project_json(p)
                        .and_then(|s| download(&format!("{}.json", text(p, "name")), &s))
                    {
                        Ok(_) => self.status = "Файл проекта экспортирован.".into(),
                        Err(e) => self.error = e,
                    }
                }
            }
            Msg::AskDelete(p) => {
                if !self.can_delete_project() {
                    return false;
                }
                self.error.clear();
                self.delete_target = Some(p);
                self.dialog = "delete".into();
            }
            Msg::Delete => {
                let Some(p) = self.delete_target.as_ref() else {
                    return false;
                };
                if !self.can_delete_project() {
                    return false;
                }
                let Some(repo) = self.repo.clone() else {
                    return false;
                };
                self.busy = true;
                let id = text(p, "id").to_owned();
                let expected_revision = persistence::local_revision(p);
                let expected_version = persistence::server_version(p);
                let token = self.token.clone();
                let owner = self.owner.clone();
                let g = self.generation;
                let link = ctx.link().clone();
                spawn_local(async move {
                    let result = if owner == "guest" {
                        repo.delete_project(&owner, &id, expected_revision).await
                    } else if let (Some(version), Some(token)) = (expected_version, token) {
                        repo.delete_team_project(&owner, &id, expected_revision, version, &token)
                            .await
                    } else {
                        Err("Не удалось проверить версию проекта. Обновите список.".to_owned())
                    };
                    link.send_message(Msg::Deleted(g, id, result));
                });
            }
            Msg::Deleted(g, id, result) => {
                if g != self.generation {
                    return false;
                }
                self.busy = false;
                match result {
                    Ok(()) => {
                        self.projects.retain(|p| text(p, "id") != id);
                        self.dialog.clear();
                        self.delete_target = None;
                    }
                    Err(e) => self.error = e,
                }
            }
            Msg::Confirm(command) => {
                let removed = if let Command::RemoveSheet(id) = &command {
                    Some((id.clone(), self.draft_key("")))
                } else {
                    None
                };
                if self.edit(ctx, command) {
                    if let Some((id, prefix)) = removed {
                        self.drafts.retain(|key, _| !key.starts_with(&prefix));
                        self.partial_marks
                            .retain(|key, _| !key.starts_with(&prefix));
                        self.forget_sheet_losses(&id);
                        self.sheet_views.retain(|(_, sheet), _| sheet != &id);
                        self.reset_sheet_view();
                        if self.tab == "losses" {
                            self.resume_loss();
                        }
                        if !self.recall_sheet_view() {
                            ctx.link().send_message(Msg::Fit);
                        }
                    } else {
                        self.selected.clear();
                        self.inspector = false;
                    }
                    self.dialog.clear();
                }
            }
            Msg::Edit(command) => {
                self.edit(ctx, command);
            }
            Msg::RetrySave => {
                if self.browser.failed && self.browser.saving == 0 && self.can_edit() {
                    self.error.clear();
                    self.persist(ctx);
                }
            }
            Msg::WriteComplete(g, result) => {
                if g != self.generation {
                    return false;
                }
                let Some(written) = self.writes.pop_front() else {
                    return false;
                };
                let id = text(&written, "id").to_owned();
                let revision = persistence::local_revision(&written);
                if result.is_err() {
                    // Later snapshots depend on a revision that never committed. Keep
                    // their content in memory and retry from the same base. A stale
                    // tab must never advance past a failed CAS just by typing again.
                    let mut cancelled = Vec::new();
                    self.writes.retain(|queued| {
                        if queued["id"] != id {
                            return true;
                        }
                        cancelled.push(persistence::local_revision(queued));
                        false
                    });
                    for rev in cancelled {
                        self.browser.saving = self.browser.saving.saturating_sub(1);
                        self.loss_failed(&id, rev);
                    }
                    for d in self.drafts.values_mut() {
                        if let Some((project, rev)) = &mut d.pending
                            && project == &id
                            && *rev > revision
                        {
                            *rev = revision;
                        }
                    }
                    for p in self
                        .projects
                        .iter_mut()
                        .chain(self.project.iter_mut())
                        .filter(|p| p["id"] == id)
                    {
                        p["syncMetadata"]["localRevision"] = json!(revision - 1);
                    }
                }
                if result.is_ok() && self.pending_create.as_deref() == Some(id.as_str()) {
                    self.pending_create = None;
                }
                self.start_write(ctx);
                return Component::update(self, ctx, Msg::Saved(g, id, revision, result));
            }
            Msg::Saved(g, id, revision, result) => {
                if g != self.generation {
                    return false;
                }
                self.browser.saving = self.browser.saving.saturating_sub(1);
                if result.is_err() {
                    self.loss_failed(&id, revision);
                } else {
                    self.loss_saved(&id, revision);
                }
                let latest = self
                    .projects
                    .iter()
                    .find(|p| p["id"] == id)
                    .map(persistence::local_revision);
                if let Err(error) = &result {
                    if latest == revision.checked_sub(1) {
                        self.failed_saves.insert(id.clone(), revision);
                    }
                    for d in self.drafts.values_mut() {
                        if d.pending
                            .as_ref()
                            .is_some_and(|(project, rev)| project == &id && *rev <= revision)
                        {
                            d.error = Some(error.clone());
                        }
                    }
                } else {
                    if self
                        .failed_saves
                        .get(&id)
                        .is_some_and(|rev| *rev <= revision)
                    {
                        self.failed_saves.remove(&id);
                    }
                    // A later whole-project save contains all earlier submitted values.
                    // A fresh keystroke has no submitted revision and cannot be cleared here.
                    self.drafts.retain(|_, d| {
                        !d.pending
                            .as_ref()
                            .is_some_and(|(project, rev)| project == &id && *rev <= revision)
                    });
                }
                self.browser.failed = !self.failed_saves.is_empty();
                if result.is_ok() && !self.guest() {
                    self.sync(ctx, false, None);
                }
                if let Some(p) = &self.project
                    && (text(p, "id") != id
                        || p.pointer("/syncMetadata/localRevision")
                            .and_then(Value::as_u64)
                            != Some(if result.is_ok() {
                                revision
                            } else {
                                revision - 1
                            }))
                {
                    return true;
                }
                match result {
                    Ok(()) => {
                        self.status = if self.guest() {
                            "Сохранено в этом браузере".into()
                        } else {
                            "Сохранено на устройстве · ожидает синхронизации".into()
                        };
                    }
                    Err(e) => {
                        self.error = e;
                        self.status =
                            "Изменения не сохранены. Экспортируйте проект для резервной копии."
                                .into();
                    }
                }
            }
            Msg::Error(e) => self.error = e,
            Msg::Select(id, multi) => {
                if self.tool == "connect" && !self.vsm {
                    if !self
                        .sheet()
                        .and_then(|s| entity(s, &id))
                        .is_some_and(|(k, n)| {
                            k == "groups"
                                || (k == "nodes"
                                    && !matches!(text(n, "kind"), "ref" | "step" | "text"))
                        })
                    {
                        self.error = "Соединяйте исходные производственные объекты".into();
                        return true;
                    }
                    if let Some(from) = self.connect_from.take() {
                        self.edit(
                            ctx,
                            Command::Connect {
                                from,
                                to: id,
                                id: uid(),
                                method: self
                                    .form
                                    .get("transport")
                                    .cloned()
                                    .unwrap_or("Вручную".into()),
                            },
                        );
                        self.tool = "select".into();
                    } else {
                        self.connect_from = Some(id);
                        self.status = "Выберите второй объект для связи.".into();
                    }
                } else {
                    if multi {
                        if let Some(i) = self.selected.iter().position(|v| v == &id) {
                            self.selected.remove(i);
                        } else {
                            self.selected.push(id);
                        }
                    } else {
                        self.selected = vec![id];
                    }
                    self.inspector = !editor::mobile();
                    if editor::mobile() {
                        self.palette = false;
                    }
                }
            }
            Msg::Toggle(which) => match which.as_str() {
                "palette" => {
                    self.palette = !self.palette;
                    if editor::mobile() {
                        self.inspector = false;
                    }
                }
                "inspector" => {
                    self.inspector = !self.inspector;
                    if editor::mobile() {
                        self.hierarchy = false;
                        self.palette = false;
                    }
                }
                "hierarchy" => self.hierarchy = !self.hierarchy,
                "grid" => self.grid = !self.grid,
                "vsm" => {
                    self.metrics = false;
                    self.vsm = true;
                    self.tool = "select".into();
                    self.connect_from = None;
                    self.selected.clear();
                    ctx.link().send_message(Msg::Fit);
                }
                "zoom-reset" => {
                    self.pan = (0., 0.);
                    self.zoom = 1.;
                }
                "level" => self.toggle_level(ctx),
                "menu" => {
                    let v = if self.form("menu") == "open" {
                        ""
                    } else {
                        "open"
                    };
                    self.form.insert("menu".into(), v.into());
                }
                _ => {}
            },
            Msg::Tool(tool) => {
                if editor::mobile() {
                    self.palette = false;
                }
                self.tool = tool;
                canvas_input::focus_canvas();
                self.connect_from = None;
            }
            Msg::NodeDown(id, e) => {
                e.stop_propagation();
                if self.pointer_tool(ctx, &e) {
                    return true;
                }
                if self.tool == "pan" || e.button() == 1 {
                    self.drag = Some((
                        "__pan".into(),
                        e.client_x() as f64,
                        e.client_y() as f64,
                        self.pan.0,
                        self.pan.1,
                    ));
                } else {
                    ctx.link()
                        .send_message(Msg::Select(id.clone(), e.shift_key()));
                    if self.tool == "select"
                        && self.can_edit()
                        && !self.vsm
                        && let Some((_, n)) = self.sheet().and_then(|s| entity(s, &id))
                        && n["locked"] != true
                        && n.get("x").is_some()
                    {
                        self.drag = Some((
                            id,
                            e.client_x() as f64,
                            e.client_y() as f64,
                            number(n, "x"),
                            number(n, "y"),
                        ));
                    }
                }
                if let Some(target) = canvas_target(&e) {
                    let _ = target.set_pointer_capture(e.pointer_id());
                }
            }
            Msg::CanvasDown(e) => {
                if self.tool == "pan" || e.button() == 1 {
                    self.drag = Some((
                        "__pan".into(),
                        e.client_x() as f64,
                        e.client_y() as f64,
                        self.pan.0,
                        self.pan.1,
                    ));
                } else if self.pointer_tool(ctx, &e) {
                    return true;
                } else {
                    self.selected.clear();
                    self.inspector = false;
                }
                if let Some(target) = canvas_target(&e) {
                    let _ = target.set_pointer_capture(e.pointer_id());
                }
            }
            Msg::CanvasMove(e) => {
                if let Some((id, cx, cy, x, y)) = self.drag.clone() {
                    let (dx, dy) = (e.client_x() as f64 - cx, e.client_y() as f64 - cy);
                    if id == "__pan" {
                        self.pan = (x + dx, y + dy);
                    } else {
                        self.form
                            .insert("dragX".into(), (x + dx / self.zoom).to_string());
                        self.form
                            .insert("dragY".into(), (y + dy / self.zoom).to_string());
                    }
                } else {
                    return false;
                }
            }
            Msg::CanvasUp => {
                if let Some((id, _, _, _, _)) = self.drag.take()
                    && id != "__pan"
                    && let (Some(x), Some(y)) =
                        (self.form.remove("dragX"), self.form.remove("dragY"))
                {
                    self.edit(
                        ctx,
                        Command::Move {
                            id,
                            x: x.parse().unwrap_or(0.),
                            y: y.parse().unwrap_or(0.),
                        },
                    );
                }
            }
            Msg::Zoom(factor) => self.zoom_canvas(factor),
            Msg::Wheel(e) => self.wheel_canvas(&e),
            Msg::DropNode(kind, x, y) => self.place_node(ctx, kind, x, y),
            Msg::Undo | Msg::Redo => {
                if !self.can_edit() || self.vsm {
                    return false;
                }
                let Some(p) = self.project.as_ref() else {
                    return false;
                };
                let result = if matches!(msg, Msg::Undo) {
                    self.history.undo(p)
                } else {
                    self.history.redo(p)
                };
                match result {
                    Ok(next) => {
                        self.project = Some(next);
                        self.prune_entity_drafts();
                        self.selected.clear();
                        self.inspector = false;
                        self.error.clear();
                        self.persist(ctx);
                        self.recalculate();
                    }
                    Err(e) => self.status = e,
                }
            }
            Msg::Key(e) => {
                if self.problem_open()
                    || self.editor.dialog
                    || !self.dialog.is_empty()
                    || self.metrics
                    || self.project.is_none()
                {
                    return false;
                }
                let Some(target) = e
                    .target()
                    .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                else {
                    return false;
                };
                // Native dialogs own their shortcuts, including the first Escape.
                if target.closest("dialog[open], input, textarea, select, [contenteditable]:not([contenteditable=false])").ok().flatten().is_some() || e.is_composing() || e.default_prevented() { return false; }
                if self.canvas_key(ctx, &e, &target) {
                    return true;
                }
                match e.key().as_str() {
                    "c" | "C" if e.ctrl_key() || e.meta_key() => ctx.link().send_message(Msg::Copy),
                    "v" | "V" if e.ctrl_key() || e.meta_key() => {
                        ctx.link().send_message(Msg::Paste)
                    }
                    "Escape" => {
                        self.dialog.clear();
                        self.tool = "select".into();
                        self.connect_from = None;
                        self.selected.clear();
                        self.inspector = false;
                    }
                    "Delete" | "Backspace" if self.can_edit() && !self.selected.is_empty() => {
                        e.prevent_default();
                        ctx.link()
                            .send_message(Msg::Editor(editor::EditorMsg::Action("delete")));
                    }
                    "z" | "Z" if e.ctrl_key() || e.meta_key() => {
                        e.prevent_default();
                        ctx.link()
                            .send_message(if e.shift_key() { Msg::Redo } else { Msg::Undo });
                    }
                    "y" | "Y" if e.ctrl_key() || e.meta_key() => {
                        e.prevent_default();
                        ctx.link().send_message(Msg::Redo);
                    }
                    _ => return false,
                }
            }
            Msg::Metrics(true) if self.editor.origin.is_some() => {
                self.update_editor(ctx, editor::EditorMsg::Action("back-to-metrics"));
            }
            Msg::Metrics(show) => {
                self.metrics = show;
                self.vsm = false;
                self.form.remove("menu");
                self.dialog.clear();
            }
            Msg::Tab(tab) => {
                if tab == "losses" {
                    self.resume_loss();
                }
                self.tab = tab;
            }
            Msg::Dialog(dialog) => {
                self.dialog = dialog;
                self.form.remove("confirmed");
                self.error.clear();
                if self.dialog == "snapshots" {
                    self.browser.data.remove("history");
                    self.browser.data.remove("run");
                    self.remote(ctx, "history".into(), Value::Null);
                    if let Some(repo) = self.repo.clone() {
                        let owner = self.owner.clone();
                        let g = self.generation;
                        let link = ctx.link().clone();
                        spawn_local(async move {
                            link.send_message(Msg::Snapshots(g, repo.list_runs(&owner).await));
                        });
                    }
                }
            }
            Msg::CloseDialog => {
                self.form.remove("stepTarget");
                self.dialog.clear();
                self.error.clear();
            }
            Msg::SwitchSheet(id) => {
                if self.sheet().is_some_and(|s| s["id"] == id)
                    || self
                        .project
                        .as_ref()
                        .is_none_or(|p| !items(p, "sheets").iter().any(|s| s["id"] == id))
                {
                    return false;
                }
                self.stash_loss();
                self.remember_sheet_view();
                if self.can_edit() {
                    self.edit(
                        ctx,
                        Command::SetProject {
                            field: "activeSheetId".into(),
                            value: json!(id),
                        },
                    );
                } else if let Some(p) = self
                    .project
                    .as_mut()
                    .filter(|p| items(p, "sheets").iter().any(|s| s["id"] == id))
                {
                    p["activeSheetId"] = json!(id);
                    self.recalculate();
                }
                self.loss = None;
                if self.tab == "losses" {
                    self.resume_loss();
                }
                self.reset_sheet_view();
                if !self.recall_sheet_view() {
                    ctx.link().send_message(Msg::Fit);
                }
            }
            Msg::AddSheet => {
                let count = self
                    .project
                    .as_ref()
                    .map(|p| items(p, "sheets").len())
                    .unwrap_or(0);
                let name = format!("Лист {}", count + 1);
                let s = serde_json::to_value(pf_domain::create_empty_sheet(uid(), name)).unwrap();
                self.stash_loss();
                if self.edit(ctx, Command::AddSheet(s)) {
                    self.loss = None;
                    self.reset_sheet_view();
                    self.resume_loss();
                    ctx.link().send_message(Msg::Fit);
                }
                self.dialog.clear();
            }
            Msg::DuplicateSheet => {
                if let Some(s) = self.sheet() {
                    let s = pf_web::duplicate_sheet(s, uid());
                    self.stash_loss();
                    if self.edit(ctx, Command::AddSheet(s)) {
                        self.loss = None;
                        self.reset_sheet_view();
                        self.resume_loss();
                        ctx.link().send_message(Msg::Fit);
                    }
                    self.dialog.clear();
                }
            }
            Msg::LossNew => self.new_loss(),
            Msg::LossEdit(id) => self.select_loss(id),
            Msg::LossField(path, value) => self.change_loss(path, value),
            Msg::LossSave => self.save_loss(ctx),
            Msg::LossDelete(id) => self.delete_loss(ctx, id),
            Msg::LossApply => self.apply_loss(ctx),
            Msg::Snapshot => {
                if let (Some(repo), Some(p), Some(sheet)) =
                    (self.repo.clone(), self.project.as_ref(), self.sheet())
                {
                    let owner = self.owner.clone();
                    let run = json!({"id":uid(),"projectId":p["id"],"sheetId":sheet["id"],"inputSnapshot":sheet,"analysis":api::compact_analysis(self.analysis.clone())});
                    let epoch = self.browser.epoch.clone();
                    let revision = persistence::local_revision(p);
                    let g = self.generation;
                    let link = ctx.link().clone();
                    spawn_local(async move {
                        link.send_message(Msg::SnapshotSaved(
                            g,
                            repo.save_run_checked(&owner, &run, revision, || epoch.get() == g)
                                .await,
                        ));
                    });
                }
            }
            Msg::SnapshotSaved(g, result) => {
                if g != self.generation {
                    return false;
                }
                match result {
                    Ok(()) => self.status = "Снимок расчёта сохранён на устройстве.".into(),
                    Err(e) => self.error = e,
                }
            }
            Msg::Snapshots(g, r) => {
                if g == self.generation {
                    match r {
                        Ok(r) => self.snapshots = r,
                        Err(e) => self.error = e,
                    }
                }
            }
            Msg::Refresh => self.sync(ctx, true, None),
            Msg::Synced(g, result) => {
                if g == self.generation {
                    self.synced(ctx, result)
                }
            }
            Msg::Resolve(op, strategy) => self.sync(ctx, false, Some((op, strategy))),
            Msg::Route => {
                self.creation_request = self.creation_request.wrapping_add(1);
                if self.guard_problem_route() {
                    return true;
                }
                if self.leaving_project() {
                    if !self.discard_inputs() {
                        self.push_route();
                        return true;
                    }
                    let reload = self.browser.failed;
                    self.reset_project_view();
                    if reload {
                        self.load(ctx);
                    }
                }
                self.restore_route();
                self.restore_editor();
                return true;
            }
            Msg::Waiting => self.browser.waiting = true,
            Msg::Later => self.browser.waiting = false,
            Msg::Update => self.activate(),
            Msg::Cached(scope, p) => {
                if scope.generation == self.generation {
                    if !self.projects.iter().any(|project| project["id"] == p["id"]) {
                        self.projects.push(p.clone());
                    }
                    if scope == self.creation_scope() {
                        ctx.link().send_message(Msg::Open(p));
                    }
                }
            }
            Msg::Offline(g, profile) => {
                if g != self.generation {
                    return false;
                }
                self.loading = false;
                if let Some(p) = profile
                    && let Ok(owner) = persistence::owner_key(text(&p, "team_id"), text(&p, "id"))
                {
                    self.owner = owner;
                    self.profile = Some(p);
                    self.entered = true;
                    self.load(ctx);
                }
            }
            Msg::Remote(key, body) => self.remote(ctx, key, body),
            Msg::Response(g, scope, key, result) => {
                if self.generation == g && self.route() == scope {
                    match result {
                        Ok(v) => {
                            self.browser.data.insert(key.clone(), v);
                            if matches!(key.as_str(), "accept" | "submit" | "accept-submit") {
                                self.remote(ctx, "history".into(), Value::Null)
                            }
                        }
                        Err(e) => self.error = e,
                    }
                }
            }
            Msg::ApplyOptimization(kind) => self.optimize(ctx, kind),
            Msg::Add(kind) => self.add_node(ctx, kind),
            Msg::Focus(id) => self.focus_entity(id),
            Msg::Fit => self.fit(),
            Msg::FocusSelection => self.focus_selection(),
            Msg::ExportShiftCsv => self.download_shift_csv(),
            Msg::Editor(m) => {
                if !self.update_editor(ctx, m) {
                    return false;
                }
            }
            Msg::Playback(m) => {
                if !self.update_playback(ctx, m) {
                    return false;
                }
            }
            Msg::Problem(m) => {
                if !self.update_problem(ctx, m) {
                    return false;
                }
            }
            Msg::Spotlight(sheet, id, origin) => self.open_spotlight(sheet, id, origin),
            Msg::Copy => {
                if !self.selected.is_empty()
                    && let Some(sheet) = self.sheet()
                {
                    self.clipboard = Some(pf_web::copy_selection(sheet, &self.selected));
                    self.status = format!("Скопировано объектов: {}", self.selected.len());
                }
            }
            Msg::Paste => {
                if self.can_paste()
                    && let Some(data) = self.clipboard.clone()
                {
                    self.edit(ctx, Command::Paste(data));
                }
            }
            Msg::DraftField(key, raw) => {
                self.drafts.insert(
                    key,
                    FieldDraft {
                        raw,
                        ..Default::default()
                    },
                );
            }
            Msg::CancelField(key) => {
                self.drafts.remove(&key);
            }
            Msg::CommitField(key, raw, parsed) => {
                let Some(draft) = self.drafts.get(&key) else {
                    return false;
                };
                if draft.raw != raw
                    || (draft.pending.is_some() && draft.error.is_none())
                    || !key.starts_with(&self.draft_key(""))
                {
                    return false;
                }
                match parsed {
                    Err(error) => self.drafts.get_mut(&key).unwrap().error = Some(error),
                    Ok(command) => {
                        let retry = self
                            .project
                            .as_ref()
                            .is_some_and(|p| self.failed_saves.contains_key(text(p, "id")));
                        let before = self.project.as_ref().map(persistence::local_revision);
                        if let Some(cmd) = command {
                            if !self.edit(ctx, cmd) {
                                self.drafts.get_mut(&key).unwrap().error = Some(self.error.clone());
                                return true;
                            }
                        } else if retry {
                            self.error.clear();
                            self.persist(ctx);
                        } else {
                            self.drafts.remove(&key);
                            return true;
                        }
                        if before == self.project.as_ref().map(persistence::local_revision) {
                            self.drafts.remove(&key);
                            return true;
                        }
                        if let (Some(project), Some(draft)) =
                            (&self.project, self.drafts.get_mut(&key))
                        {
                            if self.repo.is_some() {
                                draft.pending = Some((
                                    text(project, "id").to_owned(),
                                    persistence::local_revision(project),
                                ));
                                draft.error = None;
                            } else {
                                draft.error = Some(self.error.clone());
                            }
                        }
                    }
                }
            }
            Msg::Experiment => self.experiment(ctx),
            Msg::Network => {
                if !web_sys::window().unwrap().navigator().on_line() {
                    self.status = "Нет соединения. Изменения сохраняются на устройстве.".into();
                    return true;
                }
                if self.token.is_some() {
                    self.sync(ctx, true, None);
                } else if !self.guest() {
                    self.boot(ctx);
                }
                self.status = "Соединение восстановлено. Локальная очередь сохранена.".into();
            }
        }
        if self.dialog.is_empty() {
            dialogs::close_modal();
        }
        if previous != self.route() {
            self.creation_request = self.creation_request.wrapping_add(1);
            self.push_route();
        }
        true
    }
    fn view(&self, ctx: &Context<Self>) -> Html {
        html! {<>
         <a class="ui-skip-link" href="#workspace-main" onclick={Callback::from(workspace::skip)}>{"К рабочей области"}</a>
         {if !self.entered{self.auth_view(ctx)}else if self.project.is_none(){self.projects_view(ctx)}else{self.workspace_view(ctx)}}
         {self.dialog_view(ctx)}{self.problem_view(ctx)}{if self.browser.waiting{html!{<aside class="pwa-update" role="status"><span>{"Доступна новая версия приложения."}</span>{if !self.update_available(){html!{<span>{"Завершите ввод и сохраните изменения перед обновлением."}</span>}}else{html!{}}}<button onclick={ctx.link().callback(|_|Msg::Later)}>{"Позже"}</button><button class="ui-button--primary" disabled={!self.update_available()} onclick={ctx.link().callback(|_|Msg::Update)}>{"Обновить"}</button></aside>}}else{html!{}}}
        </>}
    }
}
