use super::*;
use std::{cell::Cell, rc::Rc};
use wasm_bindgen::JsValue;
pub(super) fn download(name: &str, data: &str) -> Result<(), String> {
    download_text(name, data, "application/json")
        .map_err(|_| "Не удалось создать файл проекта.".to_owned())
}

pub(super) fn download_csv(name: &str, data: &str) -> Result<(), String> {
    download_text(name, data, "text/csv;charset=utf-8")
        .map_err(|_| "Не удалось создать файл CSV с расчётом смены.".to_owned())
}

fn download_text(name: &str, data: &str, mime: &str) -> Result<(), JsValue> {
    let parts = js_sys::Array::of1(&JsValue::from_str(data));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts)?;
    let anchor = web_sys::window()
        .and_then(|w| w.document())
        .ok_or(JsValue::NULL)?
        .create_element("a")?
        .dyn_into::<web_sys::HtmlAnchorElement>()?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)?;
    anchor.set_href(&url);
    anchor.set_download(name);
    anchor.click();
    let _ = web_sys::Url::revoke_object_url(&url);
    Ok(())
}
#[derive(Default)]
pub(super) struct Browser {
    checks_request: Rc<Cell<u64>>,
    checking: Rc<Cell<bool>>,
    refresh_id: Rc<Cell<u64>>,
    refreshing: Rc<Cell<bool>>,
    pub epoch: Rc<Cell<u64>>,
    pub outbox: Vec<Value>,
    pub saving: usize,
    pub failed: bool,
    pub syncing: bool,
    pub again: bool,
    refresh_pending: bool,
    resolving_graph: bool,
    resolving_card: Option<String>,
    card_error: Option<(String, String)>,
    pub waiting: bool,
    pub data: BTreeMap<String, Value>,
    pub listeners: Vec<EventListener>,
    pub dirty: Rc<Cell<bool>>,
}
fn retry_network(
    link: yew::html::Scope<App>,
    epoch: Rc<Cell<u64>>,
    generation: u64,
    ticket: Rc<Cell<u64>>,
    attempt: u64,
) {
    // Some restored tabs miss the online event. Poll only the local flag while
    // offline, keeping a longer backoff when the server itself is unreachable.
    let win = web_sys::window().unwrap();
    let delay = if win.navigator().on_line() && attempt > 1 {
        15_000
    } else {
        1_000
    };
    let callback = wasm_bindgen::closure::Closure::once_into_js(move || {
        if epoch.get() == generation && ticket.get() == attempt {
            if web_sys::window().unwrap().navigator().on_line() {
                link.send_message(Msg::Network);
            } else {
                retry_network(link, epoch, generation, ticket, attempt);
            }
        }
    });
    let _ =
        win.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), delay);
}
fn params() -> web_sys::UrlSearchParams {
    let hash = web_sys::window()
        .unwrap()
        .location()
        .hash()
        .unwrap_or_default();
    web_sys::UrlSearchParams::new_with_str(hash.trim_start_matches('#')).unwrap()
}
pub(super) fn guest_mode(guest: bool) {
    set_flag("pf_guest", guest);
}
// A navigation may cancel both IDB cleanup and the logout request. Explicit
// sign-out wins over a surviving refresh cookie or cached offline profile.
pub(super) fn signed_out(value: bool) {
    set_flag("pf_signed_out", value);
}
fn set_flag(key: &str, enabled: bool) {
    if let Ok(Some(storage)) = web_sys::window().unwrap().local_storage() {
        let _ = if enabled {
            storage.set_item(key, "1")
        } else {
            storage.remove_item(key)
        };
    }
}
impl App {
    pub(super) fn boot(&mut self, ctx: &Context<Self>) {
        let win = web_sys::window().unwrap();
        let link = ctx.link().clone();
        let storage = win.local_storage().ok().flatten();
        let flag = |key: &str| {
            storage
                .as_ref()
                .and_then(|s| s.get_item(key).ok().flatten())
                .as_deref()
                == Some("1")
        };
        if !self.entered && flag("pf_guest") {
            link.send_message(Msg::EnterGuest);
            return;
        }
        if flag("pf_signed_out") {
            return;
        }
        if self.loading || self.browser.refreshing.replace(true) {
            return;
        }
        let refreshing = self.browser.refreshing.clone();
        let ticket = self.browser.refresh_id.clone();
        let attempt = ticket.get().wrapping_add(1);
        ticket.set(attempt);
        let reconnect = self.entered;
        let owner = self.owner.clone();
        self.loading = !reconnect;
        let g = self.generation;
        let epoch = self.browser.epoch.clone();
        spawn_local(async move {
            let response = api::request_detailed("POST", "/auth/refresh", None, None, None).await;
            refreshing.set(false);
            if epoch.get() != g {
                return;
            }
            match response {
                Ok(session) => {
                    let profile = &session["user"];
                    if reconnect
                        && persistence::owner_key(text(profile, "team_id"), text(profile, "id"))
                            .as_deref()
                            != Ok(owner.as_str())
                    {
                        link.send_message(Msg::Authenticated(
                            g,
                            Err(
                                "Сеанс принадлежит другому пользователю. Войдите в свою команду."
                                    .into(),
                            ),
                        ));
                    } else {
                        link.send_message(Msg::Authenticated(g, Ok(session)));
                    }
                }
                Err(e) if !matches!(e.status, 401 | 403) => {
                    let profile = persistence::read_offline_identity().await.ok().flatten();
                    if profile.is_some() {
                        retry_network(link.clone(), epoch, g, ticket, attempt);
                    }
                    if !reconnect {
                        link.send_message(Msg::Offline(g, profile));
                    }
                }
                Err(_) => {
                    let _ = persistence::clear_offline_identity().await;
                    if reconnect {
                        link.send_message(Msg::Authenticated(
                            g,
                            Err(
                                "Сеанс истёк. Войдите повторно. Локальная очередь сохранена."
                                    .into(),
                            ),
                        ));
                    } else {
                        link.send_message(Msg::Offline(g, None));
                    }
                }
            }
        });
    }
    pub(super) fn leaving_project(&self) -> bool {
        self.project
            .as_ref()
            .is_some_and(|p| params().get("project").as_deref() != Some(text(p, "id")))
    }
    pub(super) fn restore_route(&mut self) {
        let params = params();
        let found = params
            .get("project")
            .and_then(|id| self.projects.iter().find(|p| p["id"] == id));
        let Some(mut project) = found.cloned() else {
            self.stash_loss();
            self.loss = None;
            self.project = None;
            self.dialog.clear();
            self.history.clear();
            self.selected.clear();
            self.inspector = false;
            return;
        };
        if let Some(sheet) = params
            .get("sheet")
            .filter(|id| items(&project, "sheets").iter().any(|s| s["id"] == *id))
        {
            project["activeSheetId"] = json!(sheet);
        }
        if active_sheet(&project).is_none() {
            self.error = "Активный лист отсутствует.".into();
            return;
        }
        self.stash_loss();
        if self
            .project
            .as_ref()
            .is_none_or(|old| old["id"] != project["id"])
        {
            self.history.clear();
        }
        persistence::remember_project(&self.owner, text(&project, "id"));
        self.project = Some(project);
        self.loss = None;
        self.dialog.clear();
        self.selected.clear();
        self.inspector = false;
        self.metrics = params.get("view").as_deref() == Some("metrics");
        self.vsm = params.get("view").as_deref() == Some("vsm");
        self.tab = params.get("tab").unwrap_or("summary".into());
        if self.tab == "losses" {
            self.resume_loss();
        }
        self.recalculate();
    }
    pub(super) fn route(&self) -> String {
        let Some(p) = self.project.as_ref() else {
            return String::new();
        };
        let q = web_sys::UrlSearchParams::new().unwrap();
        q.set("project", text(p, "id"));
        q.set("sheet", text(p, "activeSheetId"));
        q.set(
            "view",
            if self.metrics {
                "metrics"
            } else if self.vsm {
                "vsm"
            } else {
                "editor"
            },
        );
        if self.metrics {
            q.set("tab", &self.tab);
        }
        format!("#{}", String::from(q.to_string()))
    }
    pub(super) fn push_route(&self) {
        let win = web_sys::window().unwrap();
        let hash = self.route();
        if win.location().hash().unwrap_or_default() != hash {
            let history = win.history().unwrap();
            let key = JsValue::from_str("pfNavigationIndex");
            let index = history
                .state()
                .ok()
                .and_then(|state| js_sys::Reflect::get(&state, &key).ok()?.as_f64())
                .unwrap_or_default();
            let state = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&state, &key, &JsValue::from_f64(index + 1.));
            let _ = history.push_state_with_url(
                &state,
                "",
                Some(if hash.is_empty() { "#" } else { &hash }),
            );
        }
    }
    pub(super) fn sync(
        &mut self,
        ctx: &Context<Self>,
        refresh: bool,
        resolve: Option<(Value, String)>,
    ) {
        if refresh && self.token.is_none() && !self.guest() {
            self.boot(ctx);
            return;
        }
        let online = web_sys::window().unwrap().navigator().on_line();
        if !online && resolve.is_some() {
            self.error = "Для разрешения конфликта подключитесь к сети.".into();
            return;
        }
        let token = self.token.clone().filter(|_| online);
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.browser.syncing || self.browser.saving != 0 {
            self.browser.again = true;
            self.browser.refresh_pending |= refresh;
            return;
        }
        self.browser.syncing = true;
        let refresh = refresh || self.browser.refresh_pending;
        self.browser.refresh_pending = false;
        self.browser.resolving_graph = resolve
            .as_ref()
            .is_some_and(|(op, _)| op["kind"] == "UPDATE_PROJECT");
        self.browser.resolving_card = resolve
            .as_ref()
            .filter(|(op, _)| op["kind"] != "UPDATE_PROJECT")
            .map(|(op, _)| format!("preview:{}", text(op, "key")));
        let preview = resolve.as_ref().and_then(|(op, _)| {
            let key = format!("preview:{}", text(op, "key"));
            self.form.remove(&key);
            self.browser
                .data
                .remove(&key)
                .filter(|v| v["op"] == *op)
                .map(|v| v["loss"].clone())
        });
        self.browser.again |= resolve.is_some();
        let owner = self.owner.clone();
        let epoch = self.browser.epoch.clone();
        let g = self.generation;
        let link = ctx.link().clone();
        if self.token.is_some() {
            // The browser may resume a suspended tab without firing an online event.
            let ticket = self.browser.refresh_id.clone();
            let attempt = ticket.get().wrapping_add(1);
            ticket.set(attempt);
            if !online {
                retry_network(link.clone(), epoch.clone(), g, ticket, attempt);
            }
        }
        spawn_local(async move {
            let current = || epoch.get() == g;
            let Some(token) = token else {
                link.send_message(Msg::Synced(g, repo.load_owner(&owner).await));
                return;
            };
            let result = if let Some((op, strategy)) = resolve {
                repo.resolve_conflict(&owner, &token, &op, &strategy, preview.as_ref(), current)
                    .await
            } else if refresh {
                repo.refresh_owner(&owner, &token, current).await
            } else {
                repo.sync_owner(&owner, &token, current).await
            };
            link.send_message(Msg::Synced(g, result));
        });
    }
    pub(super) fn synced(&mut self, ctx: &Context<Self>, result: Result<OwnerSnapshot, String>) {
        self.browser.syncing = false;
        let resolving_graph = std::mem::take(&mut self.browser.resolving_graph);
        let resolving_card = self.browser.resolving_card.take();
        match result {
            Ok(snapshot) => {
                self.browser.outbox = snapshot.outbox;
                for mut p in snapshot.projects {
                    let old = self.projects.iter_mut().find(|old| old["id"] == p["id"]);
                    if let Some(old) = old {
                        if persistence::local_revision(old) > persistence::local_revision(&p)
                            || self.failed_saves.contains_key(text(&p, "id"))
                            || self.writes.iter().any(|pending| pending["id"] == p["id"])
                        {
                            continue;
                        }
                        *old = p.clone();
                    } else {
                        self.projects.push(p.clone());
                    }
                    if let Some(active) = self.project.as_ref().filter(|v| v["id"] == p["id"]) {
                        // Navigation by hash and spotlight can select an unsaved sheet.
                        if !resolving_graph
                            && items(&p, "sheets")
                                .iter()
                                .any(|s| s["id"] == active["activeSheetId"])
                        {
                            p["activeSheetId"] = active["activeSheetId"].clone();
                        }
                        let changed = !persistence::same_value(&active["sheets"], &p["sheets"]);
                        if !changed && active["sheets"] != p["sheets"] {
                            // IDB normalizes 1.0 to 1. Preserve exact history snapshots.
                            p["sheets"] = active["sheets"].clone();
                        }
                        let switched = active["activeSheetId"] != p["activeSheetId"];
                        if switched {
                            self.stash_loss();
                            self.loss = None;
                            self.selected.clear();
                            self.inspector = false;
                        }
                        self.project = Some(p);
                        if changed {
                            self.history.clear();
                            if resolving_graph {
                                self.sheet_views.clear();
                                self.reset_sheet_view();
                                self.push_route();
                            }
                        }
                        if changed || switched {
                            self.recalculate();
                        }
                        if self.tab == "losses" {
                            self.resume_loss();
                        }
                    }
                }
                self.status = if !self.server_available() {
                    format!(
                        "Офлайн · на устройстве. В очереди: {}",
                        self.browser.outbox.len()
                    )
                } else if self.browser.outbox.is_empty() {
                    "Синхронизировано".into()
                } else {
                    format!("В очереди изменений: {}", self.browser.outbox.len())
                };
                // A rejected operation in another project must not mask this project's conflict.
                let active_id = self.project.as_ref().map(|p| text(p, "id"));
                if let Some((_, message)) = snapshot
                    .sync_errors
                    .into_iter()
                    .filter(|(id, _)| id.is_empty() || active_id.is_none_or(|active| id == active))
                    .min_by_key(|(id, _)| id.is_empty())
                {
                    self.browser.again = self.browser.refresh_pending;
                    self.browser.card_error = resolving_card.map(|key| (key, message.clone()));
                    self.error = message;
                }
                // An ordinary list refresh must not close the create/import dialog.
                if self.project.is_none() && params().has("project") && self.dialog.is_empty() {
                    self.restore_route();
                    self.restore_editor();
                }
            }
            Err(e) => {
                self.browser.again = self.browser.refresh_pending;
                self.browser.card_error = resolving_card.map(|key| (key, e.clone()));
                self.error = e;
            }
        }
        if self.browser.again {
            self.browser.again = false;
            self.sync(ctx, false, None);
        }
    }
    fn queue(&self) -> impl Iterator<Item = &Value> {
        self.browser.outbox.iter().filter(|o| {
            self.project
                .as_ref()
                .is_none_or(|p| p["id"] == o["projectId"])
        })
    }
    pub(super) fn sync_status(&self, ctx: &Context<Self>) -> Html {
        if self.guest() {
            return html! {<span>{"Гость"}</span>};
        }
        let (state, label) = if self.queue().any(|o| o["status"] == "conflict") {
            ("problem", "Конфликт версий")
        } else if !self.server_available() {
            ("pending", "Офлайн · локальная копия")
        } else if self.browser.failed {
            ("problem", "Ошибка сохранения")
        } else if self.browser.syncing
            || self.browser.saving > 0
            || self.queue().next().is_some()
            || self
                .project
                .as_ref()
                .is_some_and(|p| p["syncMetadata"]["syncState"] != "synced")
        {
            ("pending", "Ожидает синхронизации")
        } else {
            ("saved", "Онлайн · синхронизировано")
        };
        html! {<button class="ui-status ui-status--sync" data-state={state} onclick={ctx.link().callback(|_|Msg::Dialog("sync".into()))}>{label}</button>}
    }
    pub(super) fn sync_view(&self, ctx: &Context<Self>) -> Html {
        let conflicts = self.projects.iter().filter(|project| {
            self.queue()
                .any(|op| op["status"] == "conflict" && op["projectId"] == project["id"])
        });
        html! {<><p>{&self.status}</p><p>{format!("Операций в очереди этого проекта: {}.",self.queue().count())}</p><button disabled={self.browser.syncing} onclick={ctx.link().callback(|_|Msg::Refresh)}>{"Синхронизировать сейчас"}</button>
        {for conflicts.map(|project| self.conflict_download(ctx, project))}
        {for self.queue().map(|op|self.operation_view(ctx,op))}</>}
    }
    fn conflict_download(&self, ctx: &Context<Self>, project: &Value) -> Html {
        // The outbox can hold only a card or a graph. Back up the whole local
        // document for this project, independently of loaded server previews.
        let local = project.clone();
        let epoch = self.browser.epoch.clone();
        let generation = self.generation;
        let export = ctx.link().batch_callback(move |_| {
            if epoch.get() != generation {
                return None;
            }
            let name: String = text(&local, "name")
                .chars()
                .map(|c| match c {
                    '-' | '_' => c,
                    _ if c.is_alphanumeric() => c,
                    _ => '_',
                })
                .collect();
            persistence::export_project_json(&local)
                .and_then(|data| download(&format!("{name}-local.json"), &data))
                .err()
                .map(Msg::Error)
        });
        html! {<div class="ui-alert ui-alert--warning">
            if self.project.is_none() {<strong>{text(project,"name")}</strong>}
            <p>{"Нужна проверка двух версий. Экспортируйте локальный проект перед выбором решения."}</p>
            <button type="button" onclick={export}>{"Экспортировать локальную версию"}</button>
        </div>}
    }
    fn operation_view(&self, ctx: &Context<Self>, op: &Value) -> Html {
        let l = ctx.link();
        let graph = op["kind"] == "UPDATE_PROJECT";
        let project = self
            .projects
            .iter()
            .find(|p| p["id"] == op["projectId"])
            .unwrap_or(&Value::Null);
        let title = if graph {
            "Конфликт графа и параметров".into()
        } else {
            format!("Конфликт карточки {}", text(op, "lossId"))
        };
        if op["status"] != "conflict" {
            return html! {<p>{format!("{} · ожидает отправки: {}",text(project,"name"),if graph{"Граф"}else{"Карточка"})}</p>};
        }
        let key = format!("preview:{}", text(op, "key"));
        let choice = self.form(&key);
        let preview = self
            .browser
            .data
            .get(&key)
            .filter(|v| v["op"] == *op)
            .map(|v| &v["loss"]);
        // Graph resolution may replace every sheet in the project. Never drop
        // an unfinished measurement, including a row on an inactive sheet.
        let unfinished = graph && (!self.drafts.is_empty() || !self.partial_marks.is_empty());
        let busy = unfinished
            || self.browser.syncing
            || self.browser.saving != 0
            || !self.can_edit()
            || !self.server_available();
        let options = if graph {
            vec![
                ("server", "Серверная версия"),
                ("overwrite", "Перезаписать сервер"),
                ("copy", "Создать копию листа"),
            ]
        } else if preview.is_some_and(Value::is_null) {
            vec![
                ("server", "Принять удаление"),
                ("recreate", "Восстановить мою карточку"),
            ]
        } else {
            vec![
                ("server", "Принять серверную карточку"),
                ("overwrite", "Заменить серверную моей"),
            ]
        };
        let load = {
            let op = op.clone();
            let key = key.clone();
            l.callback(move |_| Msg::Remote(key.clone(), op.clone()))
        };
        let resolve = {
            let op = op.clone();
            let choice = choice.clone();
            l.callback(move |_| Msg::Resolve(op.clone(), choice.clone()))
        };
        html! {<section class="rust-panel" aria-label={title.clone()}><h3>{title}</h3><p>{text(project,"name")}</p>
        if unfinished {<p role="alert">{"Завершите ввод чисел и ручных замеров на листах проекта перед разрешением конфликта."}</p>}
        {if !graph{html!{<><section aria-label="Версия на устройстве"><h4>{"Версия на устройстве"}</h4>{text(&op["loss"],"observation")}</section>
        <button disabled={busy} onclick={load}>{if preview.is_some(){"Обновить серверную карточку"}else{"Загрузить серверную карточку"}}</button>
        {for preview.map(|v|html!{<section aria-label="Версия на сервере"><h4>{"Версия на сервере"}</h4>{if v.is_null(){"Карточка отсутствует в доступном серверном проекте."}else{text(v,"observation")}}</section>})}
        {for self.browser.card_error.as_ref().filter(|(id,_)| id==&key).map(|(_,error)|html!{<p role="alert">{error}</p>})}</>}}else{html!{}}}
        <div class="actions">{for options.iter().map(|&(id,title)|{let key=key.clone();html!{<button disabled={busy||(!graph&&preview.is_none())} onclick={l.callback(move|_|Msg::Field(key.clone(),id.into()))}>{title}</button>}})}</div>
        {for options.iter().find(|(id,_)|*id==choice).map(|(_,title)|html!{<section aria-label={if graph{"Подтверждение решения графа"}else{"Подтверждение решения карточки"}}><p>{*title}</p><button disabled={busy} onclick={resolve}>{if graph{"Подтвердить решение графа"}else{"Подтвердить выбор"}}</button></section>})}</section>}
    }
    pub(super) fn update_available(&self) -> bool {
        self.browser.waiting && self.dialog.is_empty() && !self.has_unsaved()
    }
    pub(super) fn activate(&mut self) {
        if !self.update_available() {
            return;
        }
        let win = web_sys::window().unwrap();
        // Another tab can activate the worker while this tab is still editing.
        // Recheck the same guard above even for our own asynchronous activation.
        if js_sys::Reflect::get(&win, &"__pfControllerChanged".into()) == Ok(JsValue::TRUE) {
            let _ = win.location().reload();
            return;
        }
        let Ok(reg) = js_sys::Reflect::get(&win, &"__pfServiceWorkerRegistration".into()) else {
            return;
        };
        let Ok(reg) = reg.dyn_into::<web_sys::ServiceWorkerRegistration>() else {
            return;
        };
        if let Some(waiting) = reg.waiting() {
            let data = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&data, &"type".into(), &"SKIP_WAITING".into());
            if waiting.post_message(&data).is_ok() {
                let _ = js_sys::Reflect::set(&win, &"__pfRequestedUpdate".into(), &JsValue::TRUE);
            }
        }
    }

    pub(super) fn remote(&mut self, ctx: &Context<Self>, key: String, body: Value) {
        if key == "history" {
            self.remote(ctx, "sheet-checks".into(), Value::Null);
        }
        let checks_request = self.browser.checks_request.clone();
        if key == "sheet-checks" {
            checks_request.set(checks_request.get().wrapping_add(1));
            self.browser.data.remove("sheet-checks");
        }
        let ticket = checks_request.get();
        let Some(token) = self.token.clone().filter(|_| self.server_available()) else {
            return;
        };
        if key == "sheet-checks" {
            self.browser.data.insert(key.clone(), Value::Null);
        }
        let checker = self.role() == "checker";
        let checking = self.browser.checking.clone();
        if key == "accept-submit" {
            if checking.replace(true) {
                return;
            }
            self.error.clear();
            self.browser.data.remove("accept-submit");
        }
        let project = self.project.clone().unwrap_or_default();
        let owner = self.owner.clone();
        if key.starts_with("preview:") {
            self.form.remove(&key);
            self.browser.data.remove(&key);
            self.browser.card_error = None;
            self.error.clear();
        }
        let scope = self.route();
        let g = self.generation;
        let link = ctx.link().clone();
        spawn_local(async move {
            let run = async {
                let req = |method, path: String, body: Option<Value>| {
                    let token = token.clone();
                    async move { api::request(method, &path, body, Some(&token)).await }
                };
                if key.starts_with("preview:") {
                    let server =
                        persistence::fetch_project(&owner, &token, &body["projectId"]).await?;
                    let loss = server["losses"]
                        .as_array()
                        .ok_or("Не удалось прочитать карточки.")?
                        .iter()
                        .find(|v| v["id"] == body["lossId"]);
                    return Ok(json!({"op":body,"loss":loss}));
                }
                let base = format!("/projects/{}", api::segment(&project["id"])?);
                let sheet = || {
                    String::from(js_sys::encode_uri_component(text(&project, "activeSheetId")))
                };
                match key.as_str() {
                    "sheet-checks" => {
                        let path = format!("{base}/acceptance-checks?sheet_key={}&limit=10", sheet());
                        req("GET", path, None).await
                    }
                    "history" => {
                        let runs = req("GET", format!("{base}/runs?limit=100"), None).await?;
                        let checks =
                            req("GET", format!("{base}/acceptance-checks?limit=100"), None).await?;
                        Ok(json!({"runs":runs["items"],"checks":checks["items"]}))
                    }
                    "accept" => req("POST", format!("{base}/acceptance-check"), Some(body)).await,
                    "accept-submit" => {
                        let saved = if checker {
                            let path = format!("{base}/runs?sheet_key={}&limit=1", sheet());
                            let runs = req("GET", path, None).await?;
                            items(&runs, "items").first()
                                .filter(|r| r["sheet_key"] == project["activeSheetId"] && !text(r, "id").is_empty())
                                .ok_or("Сохранённых прогонов этого листа нет. Попросите аналитика сохранить расчёт.")?
                                .clone()
                        } else {
                            api::submit_run(&project, &body, &token).await?
                        };
                        if checker && !link.get_component().is_some_and(|app| {
                            app.generation == g && app.route() == scope
                                && app.dialog == "snapshots" && app.server_available()
                        }) {
                            return Err("Проверка отменена: окно закрыто или соединение потеряно.".into());
                        }
                        req(
                            "POST",
                            format!("{base}/acceptance-check"),
                            Some(json!({"run_id":saved["id"],"sheet_key":saved["sheet_key"]})),
                        )
                        .await
                    }
                    "submit" => api::submit_run(&project, &body, &token).await,
                    "run" => {
                        req("GET", format!("{base}/runs/{}", api::segment(&body)?), None).await
                    }
                    _ => Err("Неизвестное действие.".into()),
                }
            }
            .await;
            if key == "accept-submit" {
                checking.set(false);
            }
            let run = if key == "sheet-checks" {
                if ticket != checks_request.get() {
                    return;
                }
                Ok(run.unwrap_or_else(|error| json!({"error":error})))
            } else {
                run
            };
            link.send_message(Msg::Response(g, scope, key, run));
        });
    }
    fn compare_run(&self, before: &Value) -> Html {
        let current = &self.analysis;
        let metrics = [
            ("Выпуск, шт", "/effectiveValidOutput"),
            ("ВПП, с", "/simulatedVppSec"),
            ("НЗП, шт", "/nzp/totalQtyWithoutFasteners"),
            ("Стоимость НЗП, ₽", "/nzp/totalRubWithoutFasteners"),
            ("Нагрузка узкого места, %", "/bottleneck/loadPct"),
            ("Затраты, ₽", "/finance/totalPeriodCostRub"),
            ("Выручка, ₽", "/finance/revenueRub"),
            ("Прибыль, ₽", "/finance/profitRub"),
            ("Себестоимость, ₽", "/finance/unitCostRub"),
        ];
        html! {<table><caption>{"Сравнение с активным листом"}</caption><thead><tr><th>{"Показатель"}</th><th>{"Снимок"}</th><th>{"Сейчас"}</th><th>{"Изменение"}</th></tr></thead><tbody>
        {for metrics.into_iter().map(|(label,path)|{
            let a=before.pointer(path).unwrap_or(&Value::Null);let b=current.pointer(path).unwrap_or(&Value::Null);
            let delta=a.as_f64().zip(b.as_f64()).map(|(a,b)|format!("{:+.2}",b-a)).unwrap_or_else(||"—".into());
            html!{<tr><th scope="row">{label}</th><td>{fmt(a)}</td><td>{fmt(b)}</td><td>{delta}</td></tr>}
        })}</tbody></table>}
    }
    fn audit(check: &Value) -> Html {
        let c = &check["criteria"];
        let amount = |v: &Value| {
            v.as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .map(|n| format!("{n:.2}"))
                .unwrap_or_else(|| fmt(v))
        };
        html! {<details><summary>{format!("{} · {}",text(check,"created_at"),if check["passed"]==true{"Проверка пройдена"}else{"Критерии не выполнены"})}</summary>
        <p>{format!("Прогон {} · версия документа {}",text(check,"run_id"),check["document_version"])}</p>
        <p>{format!("Выпуск {} из {} шт. ВПП {} при лимите {} мин.",amount(&c["actual_output"]),amount(&c["target_output"]),amount(&c["actual_vpp_min"]),amount(&c["vpp_limit_min"]))}</p>
        {for [("output_ok","План выпуска"),("vpp_ok","Лимит ВПП"),("time_unit_confirmed_ok","Единицы времени подтверждены"),("no_div_zero_ok","Нет деления на ноль")].into_iter().map(|(k,label)|html!{<p>{format!("{}: {}",label,if c[k]==true{"да"}else{"нет"})}</p>})}</details>}
    }
    fn sheet_checks(&self, ctx: &Context<Self>) -> Html {
        let checks = self.browser.data.get("sheet-checks");
        let online = self.server_available();
        let loading = checks.is_some_and(Value::is_null);
        let retry = ctx
            .link()
            .callback(|_| Msg::Remote("sheet-checks".into(), Value::Null));
        html! {<section class="mx-acceptance-history" aria-label="История приёмки">
            <div class="actions"><h3>{"История серверных проверок"}</h3>
            <button disabled={!online || loading || self.browser.checking.get()} onclick={retry}>{"Обновить историю"}</button></div>
            if !online { <p>{"История недоступна офлайн. Подключитесь к сети для загрузки."}</p> }
            else if loading { <p role="status">{"Загружается история проверок…"}</p> }
            else if let Some(page) = checks {
                if let Some(error) = page["error"].as_str() { <p role="alert">{error}</p> }
                else if items(page,"items").is_empty() { <p>{"Сохранённых проверок пока нет."}</p> }
                else { {for items(page,"items").iter().map(Self::audit)} }
            }
        </section>}
    }
    pub(super) fn history_view(&self, ctx: &Context<Self>, p: &Value) -> Html {
        let l = ctx.link();
        let history = self.browser.data.get("history").unwrap_or(&Value::Null);
        let current = self.browser.data.get("run");
        let local = self
            .snapshots
            .iter()
            .filter(|r| r["projectId"] == p["id"])
            .collect::<Vec<_>>();
        let run = json!({"projectId":p["id"],"sheetId":p["activeSheetId"],"inputSnapshot":self.sheet(),"analysis":api::compact_analysis(self.analysis.clone())});
        html! {<>
        {if !self.guest()&&matches!(self.role(),"leader"|"analyst"){html!{<button disabled={self.browser.checking.get()||!self.server_available()||self.browser.saving>0||self.browser.syncing||self.has_numeric_drafts()||p["syncMetadata"]["syncState"]!="synced"||api::run_body(p,&run).is_err()} onclick={l.callback(move|_|Msg::Remote("accept-submit".into(),run.clone()))}>{"Сохранить прогон и проверить на сервере"}</button>}}else{html!{}}}
        if !self.guest() && self.role()=="checker" {
            <button disabled={!self.server_available() || self.browser.checking.get() || self.has_numeric_drafts() || self.recovery.is_some()} onclick={l.callback(|_|Msg::Remote("accept-submit".into(),Value::Null))}>{"Проверить последний сохранённый прогон"}</button>
            <p class="ui-help">{"Проверка относится к последнему сохранённому прогону текущего листа."}</p>
        }
        if !self.guest() { {self.sheet_checks(ctx)} }
        if !self.guest() && !self.server_available() {<p role="status">{"Серверная проверка невозможна офлайн. Подключитесь к сети и дождитесь синхронизации."}</p>}
        <h3>{"На устройстве"}</h3>{if local.is_empty(){html!{<p>{"Снимков пока нет."}</p>}}else{html!{}}}{for local.into_iter().map(|r|{let run=r.clone();let a=&r["analysis"];html!{<><details class="rust-panel"><summary>{format!("{} · {}",text(&r["inputSnapshot"],"name"),text(&a["calculationMetadata"],"calculatedAt"))}</summary><p>{format!("Выпуск {} шт · ВПП {} с · прибыль {} ₽",fmt(&a["effectiveValidOutput"]),fmt(&a["simulatedVppSec"]),fmt(&a["finance"]["profitRub"]))}</p>{self.compare_run(a)}{if self.server_available(){html!{<button disabled={!self.can_edit()||p["syncMetadata"]["syncState"]!="synced"} onclick={l.callback(move|_|Msg::Remote("submit".into(),run.clone()))}>{"Сохранить на сервере"}</button>}}else{html!{}}}</details>{self.snapshot_export(ctx,r)}</>}})}
        {if self.server_available(){html!{<><h3>{"Серверные прогоны"}</h3>{for items(history,"runs").iter().map(|run|{let id=run["id"].clone();let body=json!({"run_id":id,"sheet_key":run["sheet_key"]});html!{<div class="rust-panel"><div class="actions"><button class="link-button" onclick={l.callback(move|_|Msg::Remote("run".into(),id.clone()))}>{format!("{} · {}",text(run,"sheet_key"),text(run,"created_at"))}</button><button disabled={!matches!(self.role(),"leader"|"analyst"|"checker")} onclick={l.callback(move|_|Msg::Remote("accept".into(),body.clone()))}>{"Проверить приёмку"}</button></div>{for items(history,"checks").iter().filter(|c|c["run_id"]==run["id"]).map(Self::audit)}{if let Some(v)=current.filter(|v|v["id"]==run["id"]){html!{<><p>{format!("Версия {} · {}",v["project_version"],text(v,"engine_version"))}</p>{self.compare_run(&v["summary"])}</>}}else{html!{}}}</div>}})}</>}}else{html!{<p>{"Приёмка доступна после входа в команду и сохранения прогона на сервере."}</p>}}}</>}
    }
    pub(super) fn team_view(&self, _ctx: &Context<Self>) -> Html {
        let Some(profile) = &self.profile else {
            return html! {<p>{"Вы работаете как гость. Выйдите из демо-режима для входа в команду."}</p>};
        };
        html! {<>
            <h3>{text(profile,"team_title")}</h3>
            <p>{format!("{} · {}",text(profile,"login"),role_label(self.role()))}</p>
            if self.role()=="leader" && self.server_available() {
                <Invitations key={self.owner.clone()} team={profile["team_id"].clone()} token={self.token.clone().unwrap_or_default()} />
            }
        </>}
    }
}

fn role_label(role: &str) -> &str {
    match role {
        "leader" => "Руководитель",
        "analyst" => "Аналитик",
        "developer" => "Разработчик",
        "checker" => "Проверяющий",
        other => other,
    }
}

#[derive(PartialEq, Properties)]
struct TeamProps {
    team: Value,
    token: String,
}

// The dialog owns its code. Late results target only the unmounted Yew scope.
#[derive(Default)]
struct Invitations {
    list: Option<Value>,
    role: String,
    code: Option<(Value, String)>,
    field: NodeRef,
    notice: &'static str,
    error: Option<String>,
    loading: bool,
    copying: bool,
}

enum InviteAction {
    List,
    Create,
    Revoke(Value),
}
enum TeamMsg {
    Role(String),
    Start(InviteAction),
    Done(InviteAction, Result<Value, String>),
    Copy,
    Copied(bool),
}

fn write_clipboard(code: &str) -> Result<js_sys::Promise, JsValue> {
    let navigator = web_sys::window().ok_or(JsValue::NULL)?.navigator();
    let clipboard = js_sys::Reflect::get(&navigator, &"clipboard".into())?;
    let write =
        js_sys::Reflect::get(&clipboard, &"writeText".into())?.dyn_into::<js_sys::Function>()?;
    write.call1(&clipboard, &code.into())?.dyn_into()
}

impl Invitations {
    fn start(&mut self, ctx: &Context<Self>, action: InviteAction) {
        self.loading = true;
        self.error = None;
        let props = ctx.props();
        let team = props.team.clone();
        let token = props.token.clone();
        let role = self.role.clone();
        ctx.link().send_future(async move {
            let result = async {
                let base = format!("/teams/{}/invites", api::segment(&team)?);
                let (method, path, body) = match &action {
                    InviteAction::List => ("GET", base, None),
                    InviteAction::Create => (
                        "POST",
                        base,
                        Some(json!({"role":role,"expires_in_hours":24,"max_uses":1})),
                    ),
                    InviteAction::Revoke(id) => {
                        ("DELETE", format!("{base}/{}", api::segment(id)?), None)
                    }
                };
                api::request(method, &path, body, Some(&token)).await
            }
            .await;
            TeamMsg::Done(action, result)
        });
    }
}

impl Component for Invitations {
    type Properties = TeamProps;
    type Message = TeamMsg;

    fn create(ctx: &Context<Self>) -> Self {
        let mut dialog = Self {
            role: "analyst".into(),
            ..Self::default()
        };
        dialog.start(ctx, InviteAction::List);
        dialog
    }

    fn update(&mut self, ctx: &Context<Self>, msg: TeamMsg) -> bool {
        match msg {
            TeamMsg::Role(role) => self.role = role,
            TeamMsg::Start(_) | TeamMsg::Copy if self.loading || self.copying => return false,
            TeamMsg::Start(action) => self.start(ctx, action),
            TeamMsg::Done(action, result) => {
                self.loading = false;
                match (action, result) {
                    (_, Err(err)) => self.error = Some(err),
                    (InviteAction::List, Ok(list)) => self.list = Some(list),
                    (InviteAction::Create, Ok(invite)) => {
                        self.code = Some((
                            invite["id"].clone(),
                            text(&invite, "invite_code").to_owned(),
                        ));
                        self.notice = "Приглашение создано. Скопируйте код перед закрытием.";
                        self.start(ctx, InviteAction::List);
                    }
                    (InviteAction::Revoke(id), Ok(_)) => {
                        if self.code.as_ref().is_some_and(|(issued, _)| *issued == id) {
                            self.code = None;
                        }
                        self.notice = "Приглашение отозвано.";
                        self.start(ctx, InviteAction::List);
                    }
                }
            }
            TeamMsg::Copy => {
                let Some((_, code)) = &self.code else {
                    return false;
                };
                self.copying = true;
                let pending = write_clipboard(code);
                ctx.link().send_future(async move {
                    let copied = match pending {
                        Ok(promise) => wasm_bindgen_futures::JsFuture::from(promise).await.is_ok(),
                        Err(_) => false,
                    };
                    TeamMsg::Copied(copied)
                });
            }
            TeamMsg::Copied(copied) => {
                self.copying = false;
                self.notice = if copied {
                    "Код скопирован."
                } else {
                    if let Some(input) = self.field.cast::<HtmlInputElement>() {
                        let _ = input.focus();
                        input.select();
                    }
                    "Выделите и скопируйте код из поля."
                };
            }
        }
        true
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let l = ctx.link();
        let busy = self.loading || self.copying;
        html! {<>
            <p>{"Код приглашения действует 24 часа и показывается только один раз."}</p>
            <label class="field">{"Роль нового участника"}
                <select disabled={busy} onchange={l.callback(|e|TeamMsg::Role(input_value(e)))}>
                    {for ["analyst","developer","checker"].into_iter().map(|role|html!{
                        <option value={role} selected={self.role==role}>{role_label(role)}</option>
                    })}
                </select>
            </label>
            <button type="button" class="primary" disabled={busy} onclick={l.callback(|_|TeamMsg::Start(InviteAction::Create))}>{"Создать приглашение"}</button>
            if let Some((_,code)) = &self.code {
                <section aria-label="Созданное приглашение" class="ui-alert">
                    <label class="field">{"Одноразовый код"}
                        <input readonly=true autocomplete="off" ref={self.field.clone()} value={code.clone()}
                            onfocus={Callback::from(|e:FocusEvent|e.target_unchecked_into::<HtmlInputElement>().select())}
                            onclick={Callback::from(|e:MouseEvent|e.target_unchecked_into::<HtmlInputElement>().select())}/>
                    </label>
                    <button type="button" disabled={busy} onclick={l.callback(|_|TeamMsg::Copy)}>{"Копировать"}</button>
                </section>
            }
            <p role="status">{if self.loading {"Загружаем приглашения…"} else {self.notice}}</p>
            if let Some(error) = &self.error {
                <div role="alert" class="ui-alert ui-alert--danger actions">{error}
                    <button disabled={busy} onclick={l.callback(|_|TeamMsg::Start(InviteAction::List))}>{"Повторить загрузку"}</button>
                </div>
            }
            <h3>{"Приглашения"}</h3>
            if let Some(list) = &self.list {
                if items(list,"items").is_empty() && !self.loading {<p>{"Приглашений пока нет"}</p>}
                {for items(list,"items").iter().map(|entry|{
                    let id = entry["id"].clone();
                    let role = role_label(text(entry,"role"));
                    let expires = text(entry,"expires_at");
                    let date = String::from(js_sys::Date::new(&expires.into()).to_locale_string("ru-RU",&JsValue::UNDEFINED));
                    let revoked = !entry["revoked_at"].is_null();
                    html!{<div class="actions" key={text(entry,"id").to_owned()}>
                        <strong>{role}</strong>
                        <span>{format!("Использовано {}/{}",entry["used_count"],entry["max_uses"])}</span>
                        <span class="ui-muted">{"До "}<time datetime={expires.to_owned()}>{date}</time></span>
                        <button disabled={busy||revoked} aria-label={format!("Отозвать приглашение: {role}, {}",text(entry,"id"))}
                            onclick={l.callback(move |_|TeamMsg::Start(InviteAction::Revoke(id.clone())))}>
                            {if revoked {"Отозвано"} else {"Отозвать"}}
                        </button>
                    </div>}
                })}
            }
        </>}
    }
}
