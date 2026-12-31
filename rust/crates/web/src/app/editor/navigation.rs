use super::*;
use std::cell::Cell;
#[derive(Default)]
pub(in crate::app) struct EditorState {
    pub(in crate::app) scope: String,
    pub(in crate::app) mode: String,
    pub(super) flows: bool,
    pub(super) search: String,
    pub(in crate::app) dialog: bool,
    pub(in crate::app) draft: Value,
    pub(super) consent: bool,
    pub(super) flow: String,
    pub(super) focus: Cell<bool>,
    pub(super) stale: bool,
    pub(in crate::app) origin: Option<(String, String, String)>,
    scroll_y: f64,
    metrics_scroll_top: Option<i32>,
    return_focus: Cell<Option<String>>,
    pub(in crate::app) saving: bool,
    compact: Cell<Option<bool>>,
    pub(super) fitted: Option<FittedCanvas>,
    measured: Cell<bool>,
}
pub enum EditorMsg {
    Resize,
    Open(String),
    Action(&'static str),
    Search(String),
    Flow(String),
    Field(&'static str, Value),
    Member(String),
    Submit,
    Committed(u64, Value, String, Result<(), String>),
    Checked(u64, Result<OwnerSnapshot, String>, bool),
}
use EditorMsg::*;
pub(super) fn containers(s: &Value) -> &[Value] {
    items(&s["hierarchy"], "containers")
}
pub(super) fn container<'a>(s: &'a Value, id: &str) -> Option<&'a Value> {
    containers(s).iter().find(|c| c["id"] == id)
}
pub(super) fn title(s: &Value, id: &str) -> String {
    if id.is_empty() {
        text(s, "name").into()
    } else {
        container(s, id)
            .map(|v| text(v, "title").to_owned())
            .unwrap_or_else(|| name(s, id))
    }
}
pub(super) fn parent(s: &Value, id: &str) -> String {
    if let Some(c) = container(s, id) {
        return text(c, "parentContainerId").into();
    }
    if let Some((_, n)) = entity(s, id)
        && n["kind"] == "step"
    {
        return text(n, "stationGroupId").into();
    }
    containers(s)
        .iter()
        .find(|c| items(c, "memberEntityIds").iter().any(|x| x == id))
        .map(|c| text(c, "id").to_owned())
        .unwrap_or_default()
}
pub(super) fn focus(s: &Value, id: &str) -> Value {
    if container(s, id).is_some() {
        json!({"kind":"container","containerId":id})
    } else if matches!(entity(s, id), Some(("groups", _))) {
        json!({"kind":"group","groupId":id})
    } else {
        json!({"kind":"sheet"})
    }
}
fn history() -> web_sys::History {
    web_sys::window().unwrap().history().unwrap()
}
fn state() -> Value {
    history()
        .state()
        .ok()
        .and_then(|v| serde_wasm_bindgen::from_value::<Value>(v).ok())
        .filter(Value::is_object)
        .unwrap_or(json!({}))
}
impl App {
    pub(in crate::app) fn open_spotlight(&mut self, sheet: String, id: String, origin: String) {
        if !self.project.as_ref().is_some_and(|p| {
            items(p, "sheets")
                .iter()
                .any(|s| s["id"] == sheet && entity(s, &id).is_some())
        }) {
            self.error = "Объект больше не доступен.".into();
            return;
        }
        self.stash_loss();
        let window = web_sys::window().unwrap();
        self.editor.scroll_y = window.scroll_y().unwrap_or_default();
        self.editor.metrics_scroll_top = window
            .document()
            .and_then(|doc| doc.query_selector(".mx-view").ok().flatten())
            .map(|el| el.scroll_top());
        let Some(p) = self.project.as_mut() else {
            return;
        };
        self.editor.origin = Some((text(p, "activeSheetId").into(), self.tab.clone(), origin));
        let mut st = state();
        st["pfReturn"] = json!({"projectId":p["id"],"origin":self.editor.origin,"scrollY":self.editor.scroll_y,"metricsScrollTop":self.editor.metrics_scroll_top,"slice":self.form.get(&format!("slice/{}",text(p,"activeSheetId")))});
        if let Ok(v) = js_sys::JSON::parse(&st.to_string()) {
            let _ = history().replace_state(&v, "");
        }
        p["activeSheetId"] = json!(sheet);
        self.recalculate();
        self.hierarchy = false;
        self.focus_entity(id);
        self.vsm = false;
        self.status.clear();
    }
    pub(in crate::app) fn restore_editor(&mut self) {
        let st = state();
        let h = &st["pfHierarchy"];
        let e = &h["entry"];
        self.editor.scope.clear();
        self.editor.mode.clear();
        self.editor.origin = None;
        if self.metrics {
            let from = &st["pfReturn"];
            if let Some(p) = self.project.as_ref().filter(|p| {
                p["id"] == from["projectId"]
                    && p["activeSheetId"] == from["origin"][0]
                    && from["origin"][1] == self.tab
            }) {
                if let Some(k) = from["slice"].as_str() {
                    self.form
                        .insert(format!("slice/{}", text(p, "activeSheetId")), k.into());
                }
                self.editor.scroll_y = number(from, "scrollY");
                self.editor.metrics_scroll_top = from["metricsScrollTop"]
                    .as_i64()
                    .and_then(|y| y.try_into().ok());
                self.editor
                    .return_focus
                    .set(from["origin"][2].as_str().map(str::to_owned));
            }
            return;
        }
        let Some(s) = self.sheet() else { return };
        if h["sheetId"] != s["id"]
            || self
                .project
                .as_ref()
                .is_none_or(|p| p["id"] != h["projectId"])
        {
            return;
        }
        let f = &e["focus"];
        let id = f["containerId"]
            .as_str()
            .or_else(|| f["groupId"].as_str())
            .unwrap_or_default();
        let recovered = focus(s, id) != *f;
        let scope = if !recovered {
            id.into()
        } else {
            items(e, "ancestors")
                .iter()
                .filter_map(Value::as_str)
                .find(|a| container(s, a).is_some())
                .unwrap_or_default()
                .to_owned()
        };
        self.selected = items(e, "selection")
            .iter()
            .filter_map(Value::as_str)
            .filter(|k| entity(s, k).is_some() || container(s, k).is_some())
            .map(str::to_owned)
            .collect();
        if recovered {
            self.status = "Уровень удалён. Открыт ближайший доступный предок.".into();
        }
        self.editor.origin =
            serde_json::from_value::<(String, String, String)>(e["origin"].clone())
                .ok()
                .filter(|(sheet, _, _)| {
                    self.project
                        .as_ref()
                        .is_some_and(|p| items(p, "sheets").iter().any(|s| s["id"] == *sheet))
                });
        self.inspector = self.editor.origin.is_some() && !self.selected.is_empty();
        self.editor.scroll_y = number(e, "scrollY");
        self.editor.metrics_scroll_top = e["metricsScrollTop"]
            .as_i64()
            .and_then(|y| y.try_into().ok());
        if let Some((sheet, _, _)) = &self.editor.origin
            && let Some(k) = e["slice"].as_str()
        {
            self.form.insert(format!("slice/{sheet}"), k.into());
        }
        self.editor.mode = text(e, "mode").into();
        self.editor.scope = scope;
        self.editor.fitted = None;
        self.pan = (number(e, "x"), number(e, "y"));
        self.zoom = number(e, "zoom").clamp(0.1, 3.);
        self.hierarchy = e["navigator"] == true;
        self.editor.search = text(e, "search").into();
        self.editor.flows = e["flows"] == true;
    }
    pub(super) fn ancestors(&self, s: &Value) -> Vec<String> {
        let mut key = self.editor.scope.clone();
        let mut path = vec![];
        while !key.is_empty() && path.len() < 33 {
            key = parent(s, &key);
            path.push(key.clone())
        }
        path
    }
    fn save_history(&self, push: bool) {
        let Some(s) = self.sheet() else { return };
        if self.metrics {
            return;
        }
        let mut st = state();
        let next = json!({"projectId":self.project.as_ref().unwrap()["id"],"sheetId":s["id"],"entry":{"scrollY":self.editor.scroll_y,"metricsScrollTop":self.editor.metrics_scroll_top,"slice":self.editor.origin.as_ref().and_then(|(sheet,_,_)|self.form.get(&format!("slice/{sheet}"))),"mode":self.editor.mode,"origin":self.editor.origin,"focus":focus(s,&self.editor.scope),"selection":self.selected,"x":self.pan.0,"y":self.pan.1,"zoom":self.zoom,"navigator":self.hierarchy,"flows":self.editor.flows,"search":self.editor.search,"ancestors":self.ancestors(s)}});
        if !push && st["pfHierarchy"] == next {
            return;
        }
        st["pfHierarchy"] = next;
        st["pfNavigationIndex"] =
            json!(number(&st, "pfNavigationIndex") + if push { 1. } else { 0. });
        if let Ok(v) = js_sys::JSON::parse(&st.to_string()) {
            if push {
                let _ = history().push_state(&v, "");
            } else {
                let _ = history().replace_state(&v, "");
            }
        }
    }
    pub(in crate::app) fn render_editor(&self, ctx: &Context<Self>) {
        if let Some(id) = self.editor.return_focus.take()
            && let Ok(escaped) = js_sys::JSON::stringify(&id.into())
            && let Ok(Some(el)) = web_sys::window()
                .unwrap()
                .document()
                .unwrap()
                .query_selector(&format!(
                    "[data-spotlight-origin={}]",
                    String::from(escaped)
                ))
        {
            let _ = el.unchecked_ref::<web_sys::HtmlElement>().focus();
            // The focus operation can center the row. Restore the exact reading
            // position after focus, including on browser back/forward and reload.
            if let Some(y) = self.editor.metrics_scroll_top
                && let Ok(Some(view)) = el.closest(".mx-view")
            {
                view.set_scroll_top(y);
            }
            web_sys::window()
                .unwrap()
                .scroll_to_with_x_and_y(0., self.editor.scroll_y);
        }
        if self.metrics || self.project.is_none() {
            return;
        }
        self.editor.compact.set(Some(mobile()));
        let initial = !self.editor.measured.replace(true);
        if self.editor.origin.is_none() && !self.hierarchy && self.drag.is_none() {
            let needs_fit = match self.editor.fitted {
                Some(view) => {
                    // Never undo a manual pan or zoom when a panel changes size.
                    view.pan == self.pan
                        && view.zoom == self.zoom
                        && (view.vsm != self.vsm || view.size != canvas_size())
                }
                None => initial && mobile() && self.pan == (0., 0.) && self.zoom == 1.,
            };
            if needs_fit {
                ctx.link().send_message(Msg::Fit);
            }
        }
        self.save_history(false);
        let d = web_sys::window().unwrap().document().unwrap();
        for key in ["palette", "inspector"] {
            if let Ok(Some(el)) = d.query_selector(&format!("dialog[data-editor-drawer={key}]")) {
                let modal = el.unchecked_into::<web_sys::HtmlDialogElement>();
                let show = modal.get_attribute("data-show").as_deref() == Some("true");
                if !modal.open() && show {
                    let _ = modal.show_modal();
                } else if modal.open() && !show {
                    modal.close();
                }
            }
        }
        if let Some(el) = d.get_element_by_id("structure-modal") {
            let dlg = el.unchecked_into::<web_sys::HtmlDialogElement>();
            if !dlg.open() {
                let _ = dlg.show_modal();
                if let Some(input) = d.get_element_by_id("process-name") {
                    let _ = input.unchecked_into::<web_sys::HtmlElement>().focus();
                }
            }
        }
        if self.editor.focus.replace(false)
            && let Some(el) = d.get_element_by_id(if self.editor.flow.is_empty() {
                "editor-level"
            } else {
                "active-flow"
            })
        {
            let _ = el.unchecked_into::<web_sys::HtmlElement>().focus();
        }
    }
    pub(in crate::app) fn update_editor(&mut self, ctx: &Context<Self>, msg: EditorMsg) -> bool {
        match msg {
            Resize => {
                let compact = mobile();
                if self.editor.compact.replace(Some(compact)) == Some(compact) {
                    // Re-measure on rotation or resizing within a breakpoint, only
                    // while the user is still viewing a fitted diagram.
                    return self.editor.fitted.is_some_and(|view| {
                        view.pan == self.pan && view.zoom == self.zoom && view.size != canvas_size()
                    });
                }
                self.palette = !compact;
                self.inspector = !compact && !self.selected.is_empty();
                self.hierarchy = false;
            }
            Open(id) => {
                let Some(s) = self.sheet() else { return false };
                self.selected =
                    if parent(s, &self.editor.scope) == id && !self.editor.scope.is_empty() {
                        vec![self.editor.scope.clone()]
                    } else {
                        vec![]
                    };
                self.editor.mode.clear();
                self.editor.scope = id;
                self.editor.flow.clear();
                self.editor.search.clear();
                self.editor.focus.set(true);
                self.inspector = false;
                self.hierarchy = false;
                self.pan = (0., 0.);
                self.zoom = 1.;
                self.tool = "select".into();
                self.save_history(true);
                ctx.link().send_message(Msg::Fit);
            }
            Action(mode @ ("stations" | "steps" | "hierarchy")) => {
                if self.editor.origin.is_some() {
                    self.status = "Режим детализации временный до возврата из подсветки.".into();
                    return true;
                }
                if mode != "hierarchy"
                    && self.can_edit()
                    && self.sheet().is_some_and(|s| s["viewLevel"] != mode)
                    && !self.edit(
                        ctx,
                        Command::SetSheet {
                            path: "/viewLevel".into(),
                            value: json!(mode),
                        },
                    )
                {
                    return true;
                }
                self.editor.mode = if mode == "hierarchy" {
                    String::new()
                } else {
                    mode.into()
                };
                self.editor.scope.clear();
                self.selected.clear();
                self.inspector = false;
                self.editor.search.clear();
                self.editor.flow.clear();
                if mobile() {
                    self.palette = false;
                }
                self.save_history(true);
                ctx.link().send_message(Msg::Fit);
            }
            Search(v) => self.editor.search = v,
            Flow(id) => {
                self.editor.flow = id.clone();
                self.selected = vec![id];
                self.inspector = true;
                if mobile() {
                    self.hierarchy = false;
                }
            }
            Action("back-to-metrics") => {
                if let Some((sheet, tab, origin)) = self.editor.origin.take() {
                    if let Some(p) = self
                        .project
                        .as_mut()
                        .filter(|p| items(p, "sheets").iter().any(|s| s["id"] == sheet))
                    {
                        p["activeSheetId"] = json!(sheet);
                    }
                    self.recalculate();
                    self.tab = tab;
                    self.metrics = true;
                    self.editor.scope.clear();
                    self.selected.clear();
                    self.inspector = false;
                    self.status.clear();
                    self.editor.return_focus.set(Some(origin.clone()));
                    if let Some(p) = &self.project {
                        let next = json!({"pfNavigationIndex":number(&state(),"pfNavigationIndex"),"pfReturn":{
                            "projectId":p["id"],"origin":[sheet,self.tab,origin],"scrollY":self.editor.scroll_y,"metricsScrollTop":self.editor.metrics_scroll_top,
                            "slice":self.form.get(&format!("slice/{sheet}"))
                        }});
                        if let Ok(value) = js_sys::JSON::parse(&next.to_string()) {
                            let _ =
                                history().replace_state_with_url(&value, "", Some(&self.route()));
                        }
                    }
                    if self.tab == "losses" {
                        self.resume_loss();
                    }
                }
            }
            Action("return") => {
                self.inspector = false;
                self.hierarchy = true;
                self.editor.focus.set(true)
            }
            Action("flows") => self.editor.flows = true,
            Action("objects") => self.editor.flows = false,
            Action("delete") if !self.can_edit() || self.vsm || self.selected.is_empty() => return false,
            Action("delete") if self.sheet().is_some_and(|s| s["hierarchy"].is_null()) => {
                if web_sys::window().is_some_and(|w| w.confirm_with_message("Удалить выбранный объект и связанные с ним связи? Действие можно отменить.").unwrap_or(false))
                    && self.edit(ctx, Command::Delete(self.selected.clone()))
                {
                    self.selected.clear();
                    self.inspector = false;
                }
            }
            Action("delete") if self.selected.len()>1 && self.sheet().is_some_and(|s|self.selected.iter().any(|id|container(s,id).is_some())) => {
                self.error="Для расформирования выберите один контейнер.".into();
            }
            Action("navigator") => {
                self.hierarchy = !self.hierarchy;
                if mobile() {
                    self.palette = false;
                    self.inspector = false;
                }
            }
            Action("up") => {
                if let Some(s) = self.sheet() {
                    ctx.link()
                        .send_message(Msg::Editor(Open(parent(s, &self.editor.scope))));
                }
            }
            other => self.structure_update(ctx, other),
        }
        true
    }
    pub(super) fn pathbar(&self, ctx: &Context<Self>, s: &Value) -> Html {
        let l = ctx.link();
        let id = &self.editor.scope;
        let current = title(s, id);
        let selected = match self.selected.as_slice() {
            [key] if id.is_empty() && mobile() => Some(title(s, key)),
            _ => None,
        }
        .filter(|name| !name.trim().is_empty());
        let keys = Callback::from(|e: KeyboardEvent| {
            let Some(menu) = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                .and_then(|t| t.closest("details").ok().flatten())
            else {
                return;
            };
            let selector = match e.key().as_str() {
                "ArrowDown" if menu.has_attribute("open") => "button:not([disabled])",
                "Escape" => {
                    let _ = menu.remove_attribute("open");
                    "summary"
                }
                _ => return,
            };
            e.prevent_default();
            e.stop_propagation();
            if let Ok(Some(el)) = menu.query_selector(selector) {
                let _ = el.unchecked_into::<web_sys::HtmlElement>().focus();
            }
        });
        html! {<div class="hierarchy-pathbar">
        <button class="hierarchy-objects-toggle" aria-expanded={self.hierarchy.to_string()}
            aria-controls={self.hierarchy.then_some("editor-navigator")}
            aria-label="Найти объект или поток" onclick={l.callback(|_|Msg::Editor(Action("navigator")))}>
            {if mobile() && !id.is_empty() {"Найти"} else {"Найти объект"}}
        </button>{if !id.is_empty(){html!{<button aria-label="На уровень выше" onclick={l.callback(|_|Msg::Editor(Action("up")))}>{"↑"}</button>}}else{html!{}}}<nav class="hierarchy-path" aria-label="Путь процесса">{for self.ancestors(s).into_iter().rev().map(|k|{let t=title(s,&k);html!{<button class="ui-button--text hierarchy-crumb" onclick={l.callback(move|_|Msg::Editor(Open(k.clone())))}>{t}{" ›"}</button>}})}<h1 id="editor-level" tabindex="-1" aria-live="polite" aria-atomic="true">
            <span class="path-level-title">{&current}</span>
            {if let Some(label) = selected { html! {
                <span class="path-selection" title={label.clone()}>{"Выбрано: "}{&label}</span>
            }} else {html!{}}}
        </h1></nav>
        {if !id.is_empty(){html!{<details class="ui-menu hierarchy-full-path" onkeydown={keys.clone()}><summary class="ui-button" aria-label={format!("Весь путь: {current}")}>{"Путь"}</summary><div class="ui-menu__content">{for self.ancestors(s).into_iter().rev().chain(std::iter::once(id.clone())).map(|k|{let label=title(s,&k);html!{<button aria-current={(k==*id).then_some("page")} onclick={l.callback(move|e:MouseEvent|{if let Some(t)=e.current_target() && let Ok(Some(d))=t.unchecked_into::<web_sys::Element>().closest("details"){let _=d.remove_attribute("open");} Msg::Editor(Open(k.clone()))})}>{label}</button>}})}</div></details>}}else{html!{}}}
        <details class="ui-menu" id="structure-menu" onkeydown={keys}><summary class="ui-button" aria-label={format!("Структура текущего уровня: {current}")}>{"Структура"}</summary><div class="ui-menu__content">{for [("create","Создать контейнер процесса"),("rename","Переименовать"),("replace_membership","Изменить состав"),("reparent","Изменить родителя"),("dissolve","Расформировать"),("resume","Восстановить незавершённый ввод")].into_iter().filter(|(k,_)|match *k{"resume"=>self.editor.draft.is_object(),"create"=>true,_=>container(s,id).is_some()}).map(|(k,t)|html!{<button disabled={!self.can_edit()} onclick={l.callback(move|_|Msg::Editor(Action(k)))}>{t}</button>})}</div></details></div>}
    }
    pub(super) fn hierarchy_panel(&self, ctx: &Context<Self>, s: &Value) -> Html {
        let l = ctx.link();
        let flows = self.editor.flows;
        let search = self.editor.search.to_lowercase();
        let projection = self.projection(s);
        html! {<aside id="editor-navigator" class="hierarchy-panel" aria-label="Навигатор редактора"><div class="editor-panel-header"><h2>{"Навигатор"}</h2><button onclick={l.callback(|_|Msg::Editor(Action("navigator")))}>{"К карте"}</button></div><div class="ui-tabs" role="tablist" aria-label="Где искать">{for [("objects","Объекты"),("flows","Потоки")].into_iter().map(|(key,t)|html!{<button role="tab" aria-selected={(flows==(key=="flows")).to_string()} onclick={l.callback(move|_|Msg::Editor(Action(key)))}>{t}</button>})}</div><input type="search" aria-label="Поиск объектов" placeholder="Выбрать по имени" aria-controls="navigator-results" value={self.editor.search.clone()} oninput={l.callback(|e:InputEvent|Msg::Editor(Search(e.target_unchecked_into::<HtmlInputElement>().value())))}/><ul id="navigator-results" class="hierarchy-object-list" aria-label={if flows {"Потоки"} else {"Объекты"}}>{if flows{html!{<>{for projection.edge_coverage.iter().filter(|e|e.visibility!="outside").filter_map(|e|{let id=e.edge_id.clone();let title=name(s,&id);if !title.to_lowercase().contains(&search){return None}Some(html!{<li><button id={(self.editor.flow==id).then_some("active-flow")} data-hierarchy-flow={id.clone()} onclick={l.callback(move|_|Msg::Editor(Flow(id.clone())))}>{title}</button></li>})})}</>}}else{html!{<>{for projection.entities.iter().filter_map(|n|{let id=n.id.clone();let t=title(s,&id);let prefix=if n.kind=="container"{"Процесс"}else if matches!(entity(s,&id),Some(("groups",_))){"РМ"}else{""};let label=if prefix.is_empty(){t}else{format!("{prefix} · {t} · {id}")};if !label.to_lowercase().contains(&search){return None}let select=id.clone();Some(html!{<li><button aria-pressed={self.selected.contains(&id).to_string()} onclick={l.callback(move|e:MouseEvent|Msg::Select(select.clone(),e.shift_key()))}>{label}</button>{if !prefix.is_empty(){html!{<button data-hierarchy-trigger={format!("open:{id}")} onclick={l.callback(move|_|Msg::Editor(Open(id.clone())))}>{"Открыть"}</button>}}else{html!{}}}</li>})})}</>}}}</ul></aside>}
    }
}
