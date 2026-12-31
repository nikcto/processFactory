use super::*;
use web_sys::{Element, HtmlElement};

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}
fn icon(path: &'static str) -> Html {
    html! {<svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d={path}/></svg>}
}
fn focus(element: Option<Element>) {
    if let Some(el) = element.and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
        let _ = el.focus();
    }
}
pub(super) fn skip(e: MouseEvent) {
    e.prevent_default();
    focus(document().get_element_by_id("workspace-main"));
}
fn menu_key(e: KeyboardEvent) {
    let Some(menu) = e
        .current_target()
        .and_then(|t| t.dyn_into::<Element>().ok())
    else {
        return;
    };
    let key = e.key();
    if key == "Escape" {
        e.prevent_default();
        e.stop_propagation();
        let _ = menu.remove_attribute("open");
        focus(menu.query_selector("summary").ok().flatten());
        return;
    }
    if !matches!(key.as_str(), "ArrowUp" | "ArrowDown" | "Home" | "End") {
        return;
    }
    let Ok(list) = menu.query_selector_all("button:not(:disabled)") else {
        return;
    };
    let len = list.length();
    if len == 0 {
        return;
    }
    e.prevent_default();
    let _ = menu.set_attribute("open", "");
    let active = document().active_element();
    let index = (0..len).find(|i| {
        list.item(*i)
            .is_some_and(|n| n.is_same_node(active.as_deref()))
    });
    let next = match key.as_str() {
        "Home" => 0,
        "End" => len - 1,
        "ArrowUp" => (index.unwrap_or(0) + len - 1) % len,
        _ => index.map_or(0, |i| (i + 1) % len),
    };
    focus(list.item(next).map(|n| n.unchecked_into()));
}
fn close_menus(except: Option<&Element>) {
    if let Ok(menus) = document().query_selector_all(".app-menu details[open]") {
        for i in 0..menus.length() {
            if let Some(m) = menus.item(i).and_then(|n| n.dyn_into::<Element>().ok())
                && Some(&m) != except
            {
                let _ = m.remove_attribute("open");
            }
        }
    }
}
fn menu(title: &'static str, children: Html) -> Html {
    let onfocusout = Callback::from(|e: FocusEvent| {
        let Some(m) = e
            .current_target()
            .and_then(|v| v.dyn_into::<Element>().ok())
        else {
            return;
        };
        let target = e
            .related_target()
            .and_then(|t| t.dyn_into::<web_sys::Node>().ok());
        if !m.contains(target.as_ref()) {
            let _ = m.remove_attribute("open");
        }
    });
    html! {<details class="ui-menu" onkeydown={Callback::from(menu_key)} {onfocusout}>
        <summary class="ui-button ui-button--secondary">{title}</summary>
        <div class="ui-menu__content">{children}</div>
    </details>}
}
pub(super) struct SheetView {
    scope: String,
    mode: String,
    selected: Vec<String>,
    pan: (f64, f64),
    zoom: f64,
    hierarchy: bool,
    inspector: bool,
    palette: bool,
}
impl App {
    fn view_key(&self) -> Option<(String, String)> {
        Some((
            text(self.project.as_ref()?, "id").into(),
            text(self.sheet()?, "id").into(),
        ))
    }
    pub(super) fn remember_sheet_view(&mut self) {
        let Some(key) = self.view_key() else { return };
        if self.editor.origin.is_some() {
            return;
        }
        self.sheet_views.insert(
            key,
            SheetView {
                scope: self.editor.scope.clone(),
                mode: self.editor.mode.clone(),
                selected: self.selected.clone(),
                pan: self.pan,
                zoom: self.zoom,
                hierarchy: self.hierarchy,
                inspector: self.inspector,
                palette: self.palette,
            },
        );
    }
    pub(super) fn recall_sheet_view(&mut self) -> bool {
        let Some(key) = self.view_key() else {
            return false;
        };
        let Some(mut view) = self.sheet_views.remove(&key) else {
            return false;
        };
        let Some(s) = self.sheet() else { return false };
        let exists = |id: &str| {
            entity(s, id).is_some()
                || items(&s["hierarchy"], "containers")
                    .iter()
                    .any(|c| c["id"] == id)
        };
        if !view.scope.is_empty() && !exists(&view.scope) {
            return false;
        }
        view.selected.retain(|id| exists(id));
        self.editor.scope = view.scope;
        self.editor.mode = view.mode;
        self.selected = view.selected;
        self.pan = view.pan;
        self.zoom = view.zoom;
        self.hierarchy = view.hierarchy;
        self.inspector = view.inspector && !self.selected.is_empty();
        self.palette = view.palette;
        true
    }
    pub(super) fn reset_sheet_view(&mut self) {
        self.selected.clear();
        self.inspector = false;
        self.hierarchy = false;
        self.palette = !editor::mobile();
        self.drag = None;
        self.connect_from = None;
        self.clipboard = None;
        self.editor = Default::default();
        self.playback_state = Default::default();
        self.refresh_playback();
        self.problem = Default::default();
        self.tool = "select".into();
        self.pan = (0., 0.);
        self.zoom = 1.;
        self.form.remove("sheetName");
        self.form.remove("menu");
    }
    pub(super) fn reset_project_view(&mut self) {
        self.pending_create = None;
        if self.browser.failed {
            self.projects
                .retain(|p| !self.failed_saves.contains_key(text(p, "id")));
            self.failed_saves.clear();
            self.browser.failed = false;
        }
        self.sheet_views.clear();
        self.reset_sheet_view();
        self.history.clear();
        self.recovery = None;
        self.drafts.clear();
        self.form
            .retain(|key, _| !key.starts_with("newNzp/") && !key.starts_with("newFast/"));
        self.partial_marks.clear();
        self.loss_cache = Default::default();
        self.loss = None;
        self.tab = "summary".into();
        self.metrics = false;
        self.vsm = false;
        self.error.clear();
        self.dialog.clear();
        self.snapshots.clear();
    }
    pub(super) fn toggle_level(&mut self, ctx: &Context<Self>) {
        if self.editor.origin.is_some() {
            self.status = "Режим детализации временный до возврата из подсветки.".into();
            return;
        }
        if self.metrics {
            return;
        }
        let steps = self.editor.mode == "steps"
            || (self.editor.mode.is_empty()
                && self.sheet().is_some_and(|s| s["viewLevel"] == "steps"));
        self.update_editor(
            ctx,
            editor::EditorMsg::Action(if steps { "stations" } else { "steps" }),
        );
    }
    fn command_bar(&self, ctx: &Context<Self>, p: &Value) -> Html {
        let l = ctx.link();
        let open = self.form("menu") == "open";
        let disabled = !self.can_edit() || self.vsm;
        let new_disabled = !self.can_create_project();
        let undo = disabled || !self.history.can_undo(p);
        let redo = disabled || !self.history.can_redo(p);
        let settings = format!("Настройки проекта: {}", text(p, "name"));
        let escape = l.batch_callback(move |e: KeyboardEvent| {
            if !open || e.key() != "Escape" {
                return None;
            }
            e.prevent_default();
            e.stop_propagation();
            focus(document().get_element_by_id("commands-trigger"));
            Some(Msg::Field("menu".into(), String::new()))
        });
        let close = l.batch_callback(|e: MouseEvent| {
            let target = e.target().and_then(|t| t.dyn_into::<Element>().ok())?;
            if target.closest("button").ok().flatten().is_some() {
                close_menus(None);
                return Some(Msg::Field("menu".into(), String::new()));
            }
            close_menus(target.closest("details").ok().flatten().as_ref());
            None
        });
        let import = Callback::from(|_: MouseEvent| {
            if let Some(input) = document().get_element_by_id("import-project") {
                input.unchecked_into::<HtmlInputElement>().click();
            }
        });
        let print = Callback::from(|_: MouseEvent| {
            let _ = web_sys::window().unwrap().print();
        });
        html! {<header class="app-menu">
        <input class="sr-only" id="import-project" type="file" aria-label="Импорт JSON" accept="application/json,.json" disabled={new_disabled} onchange={l.callback(Msg::Import)}/>
        <button class="brand-home" aria-label="Мои проекты" title="Мои проекты" onclick={l.callback(|_|Msg::Close)}><img width="30" height="30" src="static/icon.svg" alt=""/></button>
        <button class="project-badge-btn" aria-label={settings.clone()} title={settings} aria-haspopup="dialog" onclick={l.callback(|_|Msg::Dialog("project".into()))}><span>{text(p,"name")}</span>{icon("M7 10l5 5 5-5")}</button>
        <button id="commands-trigger" class="mobile-commands-toggle" title="Команды" aria-label="Команды" aria-expanded={open.to_string()} aria-controls="app-commands" onclick={l.callback(|_|Msg::Toggle("menu".into()))}>{icon(if open {"M6 6l12 12M18 6L6 18"}else{"M3 6h18M3 12h18M3 18h18"})}</button>
        <nav id="app-commands" class={classes!(open.then_some("commands-open"))} aria-label="Главное меню" onclick={close} onkeydown={escape}>
        {menu("Файл",html! {<>
            <button disabled={new_disabled} onclick={l.callback(|_|Msg::CreateDialog)}>{"Новый проект"}</button>
            <button onclick={l.callback(|_|Msg::Close)}>{"Мои проекты"}</button>
            <button onclick={l.callback(|_|Msg::Dialog("templates".into()))}>{"Открыть шаблон"}</button>
            <button disabled={new_disabled} onclick={import}>{"Импорт JSON"}</button>
            <button onclick={l.callback(|_|Msg::Export)}>{"Экспорт JSON"}</button>
            <button disabled={self.has_numeric_drafts()||self.recovery.is_some()} onclick={l.callback(|_|Msg::Snapshot)}>{"Сохранить снимок локально"}</button>
            <button onclick={l.callback(|_|Msg::Dialog("snapshots".into()))}>{"Локальные снимки"}</button>
            <button onclick={print}>{"Экспорт схемы и отчёта в PDF"}</button>
        </>})}
        {menu("Правка",html! {<>
            <button disabled={undo} onclick={l.callback(|_|Msg::Undo)}>{"Отменить"}</button>
            <button disabled={redo} onclick={l.callback(|_|Msg::Redo)}>{"Повторить"}</button>
            <button disabled={self.selected.is_empty()} onclick={l.callback(|_|Msg::Copy)}>{"Копировать"}</button>
            <button disabled={!self.can_paste()} onclick={l.callback(|_|Msg::Paste)}>{"Вставить"}</button>
            <button disabled={disabled||self.metrics||self.selected.is_empty()} onclick={l.callback(|_|Msg::Editor(editor::EditorMsg::Action("delete")))}>{"Удалить"}</button>
        </>})}
        {menu("Вставка",html! {<>{for NODE_KINDS.iter().copied().map(|(kind,title)|html!{<button disabled={disabled||self.metrics} onclick={l.callback(move|_|Msg::Add(kind.into()))}>{title}</button>})}</>})}
        {menu("Формат",html! {<>
            <button disabled={disabled} onclick={l.callback(|_|Msg::Edit(Command::Align))}>{"Выровнять по сетке 20 px"}</button>
            <button disabled={self.metrics} onclick={l.callback(|_|Msg::Toggle("level".into()))}>{"Столы ↔ Шаги"}</button>
            <button onclick={l.callback(|_|Msg::Toggle("zoom-reset".into()))}>{"Масштаб 100%"}</button>
        </>})}
        <button class={classes!(self.metrics.then_some("menu-active"))} onclick={l.callback(|_|Msg::Metrics(true))}>{"Метрики"}</button>
        {menu("Параметры",html! {<>
            <button onclick={l.callback(|_|Msg::Dialog("shift".into()))}>{"Параметры смены и такта"}</button>
            <button onclick={l.callback(|_|Msg::Dialog("finance".into()))}>{"Финансовая модель и ставки"}</button>
        </>})}
        <button onclick={l.callback(|_|Msg::Dialog("about".into()))}>{"О программе"}</button>
        </nav>
        <div class="menu-right">
            <div class="quick-history-group" role="group" aria-label="Быстрая история">
                <button class="ui-button--icon quick-history-btn" aria-label="Быстрая отмена (Ctrl+Z)" title="Отменить (Ctrl+Z)" disabled={undo} onclick={l.callback(|_|Msg::Undo)}>{icon("M9 4L3 10l6 6M3 10h11a6 6 0 0 1 6 6v3")}</button>
                <button class="ui-button--icon quick-history-btn" aria-label="Быстрый повтор (Ctrl+Shift+Z)" title="Повторить (Ctrl+Shift+Z)" disabled={redo} onclick={l.callback(|_|Msg::Redo)}>{icon("M15 4l6 6-6 6M21 10H10a6 6 0 0 0-6 6v3")}</button>
            </div>
            <div class="workspace-sync">{self.sync_status(ctx)}</div>
            if !self.guest() && self.role()=="leader" {<button title="Команда" aria-label="Команда" disabled={!self.server_available()} onclick={l.callback(|_|Msg::Dialog("team".into()))}>{icon("M15 20v-2a4 4 0 0 0-4-4H7a4 4 0 0 0-4 4v2M9 4a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7M16 4a3.5 3.5 0 0 1 0 7M18 14a4 4 0 0 1 3 4v2")}<span>{"Команда"}</span></button>}
            <button title="Выйти" aria-label="Выйти" onclick={l.callback(|_|Msg::Logout)}>{icon("M10 4H4v16h6m-1-8h12m-5-5 5 5-5 5")}</button>
        </div>
        </header>}
    }
    fn sheet_bar(&self, ctx: &Context<Self>, p: &Value, s: &Value) -> Html {
        let l = ctx.link();
        let sheets = items(p, "sheets");
        let ids: std::rc::Rc<Vec<String>> =
            std::rc::Rc::new(sheets.iter().map(|sh| text(sh, "id").to_string()).collect());
        let len = ids.len();
        let jump = |id: &'static str| {
            l.batch_callback(move |_: MouseEvent| {
                // The target appears only once the summary has been mounted.
                let next = wasm_bindgen::closure::Closure::once_into_js(move || {
                    if let Some(el) = document().get_element_by_id(id) {
                        el.scroll_into_view();
                        focus(Some(el));
                    }
                });
                let _ = web_sys::window()
                    .unwrap()
                    .request_animation_frame(next.unchecked_ref());
                vec![Msg::Metrics(true), Msg::Tab("summary".into())]
            })
        };
        html! {<div class="sheetbar">
            <div class="sheet-tabs" role="tablist" aria-label="Листы проекта">
              {for sheets.iter().enumerate().map(|(i,sh)|{
                let ids=ids.clone(); let id=ids[i].clone();
                let selected=sh["id"]==s["id"];let base=len>1 && p["compareBaselineSheetId"]==sh["id"];
                let name=text(sh,"name"); let title=if base {format!("{name} (базовый лист «Было»)")}else{name.to_owned()};
                let onkeydown=l.batch_callback(move|e:KeyboardEvent|{
                    let next=match e.key().as_str(){"ArrowLeft"=>(i+len-1)%len,"ArrowRight"=>(i+1)%len,"Home"=>0,"End"=>len-1,_=>return None};
                    e.prevent_default();focus(document().get_element_by_id(&format!("sheet-tab-{next}")));
                    Some(Msg::SwitchSheet(ids[next].clone()))
                });
                html!{<button key={id.clone()} role="tab" id={format!("sheet-tab-{i}")} aria-selected={selected.to_string()} tabindex={if selected{"0"}else{"-1"}} data-baseline={base.then_some("true")} {title} {onkeydown} onclick={l.callback({let id=id.clone();move|_|Msg::SwitchSheet(id.clone())})}>if base {{icon("M5 21V4h14l-3 4 3 4H5")}}<span>{name}</span></button>}
              })}
            </div>
            if len >= 2 {
                <button id="sheet-picker-trigger" class="sheetbar-action-btn" aria-label="Найти лист" title="Найти лист" aria-haspopup="dialog"
                    onclick={l.batch_callback(|_|vec![Msg::Field("sheetQuery".into(),String::new()), Msg::Dialog("sheetPicker".into())])}>
                    {icon("M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14M15 15l6 6")}
                </button>
            }
            <button class="sheetbar-action-btn add-sheet" aria-label="+ Новый лист" title="Новый лист" disabled={!self.can_edit()||len>=30} onclick={l.callback(|_|Msg::AddSheet)}>{icon("M12 5v14M5 12h14")}<span>{"Новый лист"}</span></button>
            <button class="sheetbar-action-btn sheet-more" aria-label="Действия листа" title="Действия листа" aria-haspopup="dialog" onclick={l.callback(|_|Msg::Dialog("sheet".into()))}>{icon("M5 12h.01M12 12h.01M19 12h.01")}</button>
            <div class="workspace-modes">
            <div class="workspace-reports">
                if self.editor.origin.is_none() {
                    <button aria-label="Сравнить листы" title="Сравнить листы: Было → Стало" onclick={jump("mx-comparison")}>{icon("M12 3v18M8 6H3v10h5M16 9h5v9h-5")}<span>{"Сравнить"}</span></button>
                    <button aria-label="Ямазуми" title="Ямазуми: загрузка относительно такта" onclick={jump("mx-yamazumi")}>{icon("M3 7h18M5 20v-9h3v9M11 20V3h3v17M17 20v-7h3v7M3 20h18")}<span>{"Ямазуми"}</span></button>
                }
            </div>
            <div class="segmented workspace-mode-switcher" role="group" aria-label="Режим рабочей области">
              <button aria-pressed={(!self.metrics && !self.vsm).to_string()} onclick={l.callback(|_|Msg::Metrics(false))}>{"Схема"}</button>
              <button aria-pressed={self.vsm.to_string()} onclick={l.callback(|_|Msg::Toggle("vsm".into()))}>{"КПСЦ"}</button>
              <button aria-pressed={self.metrics.to_string()} onclick={l.callback(|_|Msg::Metrics(true))}>{"Метрики и 8D"}</button>
            </div>
            </div>
        </div>}
    }
    pub(super) fn workspace_view(&self, ctx: &Context<Self>) -> Html {
        let Some(p) = self.project.as_ref() else {
            return self.projects_view(ctx);
        };
        let Some(s) = self.sheet() else {
            return html! {<main id="workspace-main" tabindex="-1"><p role="alert">{"Не удалось найти активный лист."}</p><button onclick={ctx.link().callback(|_|Msg::Export)}>{"Экспорт JSON"}</button><button onclick={ctx.link().callback(|_|Msg::Close)}>{"Мои проекты"}</button></main>};
        };
        html! {<div class="workspace-shell">
            {self.command_bar(ctx,p)}
            if let Some((sheet,info))=&self.recovery {
                <div class="global-error" role="alert"><p>{format!("Иерархия листа «{sheet}» некорректна. Доступен просмотр для восстановления; редактирование и новые снимки недоступны.")}</p><p>{info}</p><button onclick={ctx.link().callback(|_|Msg::Export)}>{"Экспорт исходного JSON"}</button></div>
            } else if self.role()=="checker" {<div class="status">{"Только просмотр и приёмка. Редактирование доступно другим ролям команды."}</div>}
            if !self.metrics { {self.sheet_bar(ctx,p,s)} }
            if !self.error.is_empty(){<div class="global-error" role="alert">{&self.error}if self.browser.failed {<button disabled={self.browser.saving>0} onclick={ctx.link().callback(|_|Msg::RetrySave)}>{"Повторить сохранение"}</button>}<button onclick={ctx.link().callback(|_|Msg::Error(String::new()))}>{"Закрыть"}</button></div>}
            <main id="workspace-main" class="workspace-main" tabindex="-1" aria-label={if self.metrics{"Метрики и Инфоцентр"}else{"Редактор листа"}}>
                {if self.metrics{self.metrics_view(ctx)}else{self.editor_view(ctx)}}
            </main>
            <footer class="rust-save-bar" role="status" aria-live="polite">
                if self.has_numeric_drafts(){<span class="status warning sheetbar-draft-pill">{"Есть незавершённый ввод"}</span>}
                <span>{&self.status}</span>
                if self.browser.saving>0 {<span>{"Сохранение…"}</span>}
            </footer>
        </div>}
    }
}
