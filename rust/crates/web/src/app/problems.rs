use super::*;
use std::{cell::Cell, collections::BTreeSet};
use web_sys::{HtmlDialogElement, HtmlElement};

#[derive(Default)]
pub(super) struct ProblemState {
    draft: Option<Draft>,
    focus: Cell<Option<&'static str>>,
    detail: String,
    notice: Option<(String, String, String)>,
}
#[derive(Default)]
struct Draft {
    id: String,
    project: String,
    sheet: String,
    target: String,
    observation: String,
    muda: String,
    hypothesis: String,
    submitted: bool,
    confirming: bool,
    saving: bool,
    back: bool,
    history_state: wasm_bindgen::JsValue,
    error: String,
}
impl Draft {
    fn invalid_text(&self) -> bool {
        let n = self.observation.trim().encode_utf16().count();
        !(1..=10000).contains(&n)
    }
    fn invalid_muda(&self) -> bool {
        !MUDA.contains(&self.muda.as_str())
    }
    fn input_focus(&self) -> &'static str {
        if self.submitted && !self.invalid_text() && self.invalid_muda() {
            "map-problem-muda"
        } else {
            "map-problem-observation"
        }
    }
}
pub enum ProblemMsg {
    Open(String),
    Inspect(String),
    Detail(String),
    Text(String),
    Category(String),
    Hypothesis(String),
    Close,
    Continue,
    Discard,
    Save,
    Saved(u64, String, Result<Value, String>),
}
use ProblemMsg::*;
fn window() -> web_sys::Window {
    web_sys::window().expect("browser window")
}
fn object_title(sheet: &Value, id: &str) -> Option<String> {
    let label = |key: &str| {
        items(sheet, "nodes")
            .iter()
            .chain(items(sheet, "groups"))
            .find(|n| n["id"] == key)
            .map(|v| text(v, "title"))
    };
    if let Some(title) = label(id) {
        return Some(title.into());
    }
    let edge = items(sheet, "edges").iter().find(|e| e["id"] == id)?;
    let endpoint = |key: &str| label(text(edge, key)).unwrap_or("Объект удалён");
    Some(format!("{} → {}", endpoint("from"), endpoint("to")))
}
impl App {
    pub(super) fn problem_open(&self) -> bool {
        self.problem.draft.is_some()
    }
    pub(super) fn problem_dirty(&self) -> bool {
        self.problem.draft.as_ref().is_some_and(|d| {
            d.saving || !d.observation.is_empty() || !d.hypothesis.is_empty() || !d.muda.is_empty()
        })
    }
    pub(super) fn guard_problem_route(&mut self) -> bool {
        if !self.problem_dirty() {
            self.problem.draft = None;
            return false;
        }
        // Restore the current URL before asking. The previous entry remains the
        // requested destination, including hierarchy-only navigation with equal URLs.
        if let Ok(history) = window().history()
            && let Some(d) = &self.problem.draft
        {
            let _ = history.push_state_with_url(&d.history_state, "", Some(&self.route()));
        }
        if let Some(d) = self.problem.draft.as_mut()
            && !d.saving
        {
            d.back = true;
            d.confirming = true;
            self.problem.focus.set(Some("problem-continue"));
        }
        true
    }
    fn close_problem(&mut self) {
        let Some(d) = self.problem.draft.take() else {
            return;
        };
        if d.back {
            if let Ok(history) = window().history() {
                let _ = history.back();
            }
        } else {
            self.problem.focus.set(Some("map-problem-open"));
        }
    }
    pub(super) fn render_problem(&self) {
        let Some(doc) = window().document() else {
            return;
        };
        if let Some(el) = doc.get_element_by_id("problem-modal") {
            let dialog = el.unchecked_into::<HtmlDialogElement>();
            if !dialog.open() {
                let _ = dialog.show_modal();
            }
        }
        if let Some(id) = self.problem.focus.take()
            && let Some(el) = doc.get_element_by_id(id)
        {
            if let Ok(Some(list)) = el.closest("details.map-problem-list")
                && let Some(list) = list.dyn_ref::<web_sys::HtmlDetailsElement>()
            {
                list.set_open(true);
            }
            let _ = el.unchecked_into::<HtmlElement>().focus();
        }
    }
    fn problem_title(&self, d: &Draft) -> Option<String> {
        let p = self.project.as_ref().filter(|p| p["id"] == d.project)?;
        let s = items(p, "sheets").iter().find(|s| s["id"] == d.sheet)?;
        object_title(s, &d.target)
    }
    fn problem_candidate(&self, d: &Draft) -> Result<Value, String> {
        let p = self
            .project
            .as_ref()
            .filter(|p| p["id"] == d.project)
            .ok_or("Исходный проект недоступен. Ввод сохранён в форме.")?;
        let s = self
            .sheet()
            .filter(|s| s["id"] == d.sheet)
            .ok_or("Исходный лист недоступен. Новую проблему сохранить нельзя.")?;
        if !self.can_edit() || !pf_domain::validate_hierarchy_value(s).is_valid {
            return Err("Создание недоступно в режиме просмотра.".into());
        }
        let mut title = self
            .problem_title(d)
            .ok_or("Объект удалён. Новую проблему сохранить нельзя.")?;
        if title.chars().nth(200).is_some() {
            title = title.chars().take(199).chain(['…']).collect();
        }
        if items(p, "losses").iter().any(|l| l["id"] == d.id) {
            return Err("Карточка с этим идентификатором уже существует.".into());
        }
        let mut loss = pf_web::empty_loss(&d.id, &d.sheet, &d.target, &title);
        loss["mudaType"] = json!(d.muda);
        loss["observation"] = json!(d.observation.trim());
        let hypothesis = d.hypothesis.trim();
        loss["whys"] = if hypothesis.is_empty() {
            json!([])
        } else {
            json!([hypothesis])
        };
        loss["targetMetric"] = json!("vpp");
        loss["linkedOptimizationAction"] = json!("custom");
        loss.as_object_mut().unwrap().remove("rootIshikawaBranch");
        let mut candidate = apply(p, Command::SaveLoss(loss))?;
        initial_metadata(&mut candidate, self.guest());
        let latest = self
            .projects
            .iter()
            .find(|old| old["id"] == p["id"])
            .map(persistence::local_revision)
            .unwrap_or(0);
        candidate["syncMetadata"]["localRevision"] =
            json!(latest.max(persistence::local_revision(p)) + 1);
        candidate["syncMetadata"]["syncState"] =
            json!(if self.guest() { "synced" } else { "pending" });
        candidate["updatedAt"] = json!(now());
        Ok(candidate)
    }
    fn save_problem(&mut self, ctx: &Context<Self>) {
        let Some(d) = self.problem.draft.as_mut() else {
            return;
        };
        if self.browser.saving != 0 || self.browser.failed {
            d.error = "Сначала завершите сохранение проекта.".into();
            d.confirming = false;
            d.back = false;
            return;
        }
        d.submitted = true;
        if d.invalid_text() || d.invalid_muda() {
            d.confirming = false;
            d.back = false;
            self.problem.focus.set(Some(d.input_focus()));
            return;
        }
        let Some(repo) = self.repo.clone() else {
            d.error = "Хранилище недоступно.".into();
            d.confirming = false;
            d.back = false;
            return;
        };
        let candidate = self.problem_candidate(self.problem.draft.as_ref().unwrap());
        let d = self.problem.draft.as_mut().unwrap();
        let candidate = match candidate {
            Ok(p) => p,
            Err(e) => {
                d.error = e;
                d.confirming = false;
                d.back = false;
                return;
            }
        };
        d.saving = true;
        d.error.clear();
        self.browser.saving += 1;
        let id = d.id.clone();
        let generation = self.generation;
        let owner = self.owner.clone();
        let link = ctx.link().clone();
        spawn_local(async move {
            let result = repo
                .save_project(&owner, &candidate, owner != "guest")
                .await
                .map(|()| candidate);
            link.send_message(Msg::Problem(Saved(generation, id, result)));
        });
    }
    pub(super) fn update_problem(&mut self, ctx: &Context<Self>, msg: ProblemMsg) -> bool {
        if let Saved(g, id, result) = msg {
            if g != self.generation {
                return false;
            }
            self.browser.saving = self.browser.saving.saturating_sub(1);
            let Some(d) = self
                .problem
                .draft
                .as_mut()
                .filter(|d| d.id == id && d.saving)
            else {
                return false;
            };
            d.saving = false;
            let next = match result {
                Ok(next) => next,
                Err(e) => {
                    d.error = e;
                    d.confirming = false;
                    d.back = false;
                    self.problem.focus.set(Some(d.input_focus()));
                    return true;
                }
            };
            let project = d.project.clone();
            let sheet = d.sheet.clone();
            let revision = persistence::local_revision(&next);
            if let Some(p) = self
                .project
                .as_mut()
                .filter(|p| p["id"] == project && persistence::local_revision(p) < revision)
            {
                *p = next.clone();
                if let Some(saved) = self.projects.iter_mut().find(|v| v["id"] == project) {
                    *saved = next;
                }
                self.loss_saved(&project, revision);
                self.problem.notice = Some((
                    project,
                    sheet,
                    if self.guest() {
                        "Сохранено в этом браузере"
                    } else {
                        "Сохранено на устройстве · ожидает синхронизации"
                    }
                    .into(),
                ));
                self.status = self.problem.notice.as_ref().unwrap().2.clone();
            }
            self.close_problem();
            if !self.guest() {
                self.sync(ctx, false, None);
            }
            return true;
        }
        if self.problem.draft.as_ref().is_some_and(|d| d.saving) {
            return false;
        }
        let dirty = self.problem_dirty();
        match msg {
            Open(target) if !self.problem_open() => {
                let (Some(p), Some(s)) = (&self.project, self.sheet()) else {
                    return false;
                };
                if !self.can_edit()
                    || object_title(s, &target).is_none()
                    || !pf_domain::validate_hierarchy_value(s).is_valid
                {
                    return false;
                }
                let id = window()
                    .crypto()
                    .map(|c| c.random_uuid())
                    .unwrap_or_else(|_| uid());
                self.problem.draft = Some(Draft {
                    id,
                    target,
                    history_state: window()
                        .history()
                        .and_then(|h| h.state())
                        .unwrap_or_default(),
                    project: text(p, "id").into(),
                    sheet: text(s, "id").into(),
                    ..Default::default()
                });
                self.problem.notice = None;
                self.problem.focus.set(Some("map-problem-observation"));
            }
            Inspect(id) => {
                self.selected = vec![id];
                self.inspector = true;
                if editor::mobile() {
                    self.palette = false;
                }
                self.problem.detail.clear();
                self.problem.focus.set(Some("map-problem-list"));
            }
            Detail(id) => self.problem.detail = id,
            Save => self.save_problem(ctx),
            Discard => self.close_problem(),
            other => {
                let Some(d) = self.problem.draft.as_mut() else {
                    return false;
                };
                match other {
                    Text(value) => d.observation = value,
                    Category(value) => d.muda = value,
                    Hypothesis(value) => d.hypothesis = value,
                    Continue | Close if d.confirming => {
                        d.confirming = false;
                        d.back = false;
                        self.problem.focus.set(Some(d.input_focus()));
                    }
                    Close if dirty => {
                        d.confirming = true;
                        self.problem.focus.set(Some("problem-continue"));
                    }
                    Close => self.close_problem(),
                    _ => return false,
                }
            }
        }
        true
    }
}
impl App {
    fn problems_on<'a>(&'a self, sheet: &Value, id: &str) -> Vec<(usize, &'a Value)> {
        let Some(p) = self.project.as_ref() else {
            return vec![];
        };
        let mut seen = BTreeSet::new();
        let group = items(sheet, "groups").iter().any(|g| g["id"] == id);
        let hidden = group && self.presentation_mode(sheet) != "steps";
        items(p, "losses")
            .iter()
            .enumerate()
            .filter_map(|(i, loss)| {
                if !seen.insert(text(loss, "id")) || loss["sheetId"] != sheet["id"] {
                    return None;
                }
                let target = text(loss, "nodeOrEdgeId");
                if target == id
                    || (hidden
                        && items(sheet, "nodes").iter().any(|n| {
                            n["id"] == target && n["kind"] == "step" && n["stationGroupId"] == id
                        }))
                {
                    Some((i + 1, loss))
                } else {
                    None
                }
            })
            .collect()
    }
    pub(super) fn problem_marker(
        &self,
        ctx: &Context<Self>,
        sheet: &Value,
        id: &str,
        x: f64,
        y: f64,
    ) -> Html {
        let cards = self.problems_on(sheet, id);
        let Some((number, _)) = cards.first() else {
            return html! {};
        };
        let Some(title) = object_title(sheet, id) else {
            return html! {};
        };
        let count = cards.len();
        let id = id.to_owned();
        let (label, badge) = if count == 1 {
            (format!("Проблема №{number}, {title}"), number.to_string())
        } else {
            (format!("{count} проблемы, {title}"), format!("×{count}"))
        };
        html! {<button type="button" class="map-problem-marker" aria-label={label} style={format!("left:{}px;top:{}px",self.pan.0+x*self.zoom,self.pan.1+y*self.zoom)} onclick={ctx.link().callback(move |_|Msg::Problem(Inspect(id.clone())))}>
            <svg viewBox="0 0 28 28" aria-hidden="true"><rect x="1" y="1" width="26" height="26" rx="7"/><text x="14" y="18" text-anchor="middle">{badge}</text></svg>
        </button>}
    }
    pub(super) fn problem_panel(&self, ctx: &Context<Self>, s: &Value, id: &str) -> Html {
        if self.selected.len() > 1 {
            return html! {<p>{"Выберите один объект, чтобы зафиксировать проблему."}</p>};
        }
        if object_title(s, id).is_none() {
            return html! {};
        };
        let cards = self.problems_on(s, id);
        let current = cards
            .iter()
            .find(|(_, loss)| loss["id"] == self.problem.detail);
        let target = id.to_owned();
        let l = ctx.link();
        html! {<details key={id.to_owned()} class="map-problem-list" aria-label="Проблемы объекта">
            <summary>{format!("Проблемы · {}",cards.len())}</summary>
            <section id="map-problem-list" tabindex="-1" aria-label="Проблемы объекта">
            if self.can_edit()&&pf_domain::validate_hierarchy_value(s).is_valid{
                <button type="button" id="map-problem-open" onclick={l.callback(move |_|Msg::Problem(Open(target.clone())))}>{if current.is_some(){"Ещё проблема"}else{"Зафиксировать проблему"}}</button>
            }else{<p class="muted">{"Только просмотр"}</p>}
            if cards.is_empty(){<p class="muted">{"Проблем пока нет."}</p>}else{
                <ul>{for cards.iter().map(|(index,loss)|{
                    let key=text(loss,"id").to_owned();
                    html!{<li><button type="button" aria-pressed={(self.problem.detail==key).to_string()} onclick={l.callback(move |_|Msg::Problem(Detail(key.clone())))}>
                        <strong>{format!("Проблема №{index}")}</strong><span>{text(loss,"observation")}</span><small data-applied={(loss["status"]=="applied").to_string()}>{if loss["status"]=="applied"{"Действие зафиксировано"}else{"Черновик"}}</small>
                    </button></li>}
                })}</ul>
            }
            {current.map(|(index,loss)|{
                let key=text(loss,"id").to_owned();
                html!{<div class="map-problem-detail"><h3>{format!("Проблема №{index}")}</h3>
                    <p>{text(loss,"observation")}</p><strong>{"Вид потери"}</strong><p>{text(loss,"mudaType")}</p>
                    if let Some(why)=loss["whys"][0].as_str().filter(|s|!s.is_empty()){
                        <strong>{"Предполагаемая причина"}</strong><p>{why}</p><p class="muted">{"Гипотеза, не установленный корень."}</p>
                    }
                    <button type="button" onclick={l.callback(move |_|Msg::LossEdit(key.clone()))}>{"Открыть в журнале"}</button>
                </div>}
            }).unwrap_or_default()}
            </section>
        </details>}
    }
    pub(super) fn problem_view(&self, ctx: &Context<Self>) -> Html {
        let Some(d) = &self.problem.draft else {
            return if let Some((project, sheet, message)) = &self.problem.notice
                && !self.metrics
                && self
                    .project
                    .as_ref()
                    .is_some_and(|p| p["id"] == *project && p["activeSheetId"] == *sheet)
                && &self.status == message
            {
                html! {<p class="map-problem-save-notice" role="status">{message}</p>}
            } else {
                html! {}
            };
        };
        let title = self.problem_title(d);
        let invalid_observation = d.submitted && d.invalid_text();
        let invalid_muda = d.submitted && d.invalid_muda();
        let busy = d.saving;
        let link = ctx.link();
        let close = link.callback(|_| Msg::Problem(Close));
        html! {<dialog class="ui-dialog map-problem-dialog" id="problem-modal" aria-labelledby="map-problem-heading" aria-describedby="map-problem-object" aria-busy={busy.to_string()}
            onkeydown={link.batch_callback(|e:KeyboardEvent|{e.stop_propagation();if e.key()=="Escape"{e.prevent_default();Some(Msg::Problem(Close))}else{None}})}
            oncancel={link.callback(|e:Event|{e.prevent_default();Msg::Problem(Close)})}>
            <header class="ui-dialog__header"><h2 id="map-problem-heading">{"Зафиксировать проблему"}</h2><button type="button" aria-label="Закрыть диалог" disabled={busy} onclick={close.clone()}>{"×"}</button></header>
            <div class="ui-dialog__body map-problem-content"><p id="map-problem-object" class="map-problem-object">{title.as_deref().unwrap_or("Объект удалён")}</p>
            if d.confirming {
                <section aria-label="Несохранённая проблема"><h3>{"Сохранить введённую проблему?"}</h3><p>{"В форме есть несохранённый ввод."}</p>
                    <div class="map-problem-actions">
                        <button type="button" id="problem-continue" disabled={busy} onclick={link.callback(|_|Msg::Problem(Continue))}>{"Продолжить ввод"}</button>
                        <button type="button" disabled={busy} class="primary" onclick={link.callback(|_|Msg::Problem(Save))}>{if busy{"Сохраняем…"}else{"Сохранить и перейти"}}</button>
                        <button type="button" disabled={busy} class="ui-button--danger" onclick={link.callback(|_|Msg::Problem(Discard))}>{"Сбросить и перейти"}</button>
                    </div>
                </section>
            }else{
                <form novalidate={true} onsubmit={link.callback(|e:SubmitEvent|{e.prevent_default();Msg::Problem(Save)})}>
                    <fieldset class="map-problem-fields" disabled={busy||!self.can_edit()}><legend class="sr-only">{"Новая проблема"}</legend>
                        <label class="field" for="map-problem-muda">{"Вид потери (Muda)"}
                            <select required=true id="map-problem-muda" aria-invalid={invalid_muda.to_string()} aria-describedby={invalid_muda.then_some("map-problem-muda-error")} onchange={link.callback(|e|Msg::Problem(Category(input_value(e))))}>
                                <option value="" selected={d.muda.is_empty()}>{"Выберите вид потери"}</option>
                                {for MUDA.iter().copied().map(|m|html!{<option value={m} selected={d.muda==m}>{m}</option>})}
                            </select>
                        </label>
                        if invalid_muda{<p class="error-text" id="map-problem-muda-error">{"Выберите вид потери."}</p>}
                        <label class="field" for="map-problem-observation">{"Наблюдение"}
                            <textarea required=true placeholder="Например, оператор ждал детали 4 минуты" id="map-problem-observation" rows="4" maxlength="10000" value={d.observation.clone()} aria-invalid={invalid_observation.to_string()} aria-describedby={invalid_observation.then_some("map-problem-observation-error")} oninput={link.callback(|e:InputEvent|Msg::Problem(Text(e.target_unchecked_into::<HtmlTextAreaElement>().value())))}/>
                        </label>
                        if invalid_observation{<p class="error-text" id="map-problem-observation-error">{"Опишите наблюдение: от 1 до 10 000 символов."}</p>}
                        <label class="field">{"Предполагаемая причина (необязательно)"}<textarea rows="2" maxlength="10000" value={d.hypothesis.clone()} aria-describedby="map-problem-hypothesis-help" oninput={link.callback(|e:InputEvent|Msg::Problem(Hypothesis(e.target_unchecked_into::<HtmlTextAreaElement>().value())))}/></label>
                        <p id="map-problem-hypothesis-help" class="muted">{"Гипотеза, не установленный корень."}</p>
                    </fieldset>
                    if !d.error.is_empty(){<p role="alert" class="error-text">{&d.error}</p>}
                    if title.is_none(){<p role="status">{"Объект удалён. Ввод остаётся в форме, сохранить новую привязку нельзя."}</p>}
                    <div class="map-problem-actions"><button type="submit" class="primary" disabled={busy||!self.can_edit()||title.is_none()}>{if busy{"Сохраняем…"}else if d.error.is_empty(){"Сохранить черновик"}else{"Повторить"}}</button>
                    <button type="button" disabled={busy} onclick={close}>{"Отмена"}</button></div>
                </form>
            }
            </div>
        </dialog>}
    }
}
