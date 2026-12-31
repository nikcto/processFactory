use super::*;
use EditorMsg::*;
const MEMBER_SEARCH: &str = "hierarchyMemberSearch";

fn candidates(sheet: &Value) -> impl Iterator<Item = &Value> {
    items(sheet, "groups")
        .iter()
        .chain(items(sheet, "nodes").iter().filter(|node| {
            matches!(
                text(node, "kind"),
                "workstation" | "machine" | "assembly" | "otk" | "operation"
            )
        }))
}

fn nested_under(sheet: &Value, child: &Value, ancestor: &str) -> bool {
    let mut id = text(child, "parentContainerId");
    for _ in 0..32 {
        if id.is_empty() {
            break;
        }
        if id == ancestor {
            return true;
        }
        let Some(next) = container(sheet, id) else {
            break;
        };
        id = text(next, "parentContainerId");
    }
    false
}
#[derive(Default)]
struct Preview {
    removed: Vec<String>,
    dissolve: Vec<String>,
    moves: Vec<String>,
    error: String,
    command: Option<Command>,
}
fn process_path(s: &Value, id: &str) -> String {
    let mut path = Vec::new();
    let mut current = id.to_owned();
    while !current.is_empty() && path.len() < 33 {
        path.push(navigation::title(s, &current));
        current = parent(s, &current);
    }
    path.push(text(s, "name").to_owned());
    path.reverse();
    path.join(" / ")
}
impl App {
    fn preview(&self, s: &Value) -> Preview {
        let mut out = Preview::default();
        let d = &self.editor.draft;
        if d["kind"] == "delete" {
            let cmd = Command::Delete(
                items(d, "ids")
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
            );
            if let Some(p) = self
                .project
                .as_ref()
                .and_then(|p| apply(p, cmd.clone()).ok())
                && let Some(next) = active_sheet(&p)
            {
                for k in ["groups", "nodes", "edges", "stickies"] {
                    for v in items(s, k) {
                        let id = text(v, "id");
                        if entity(next, id).is_none() {
                            out.removed.push(id.into())
                        }
                    }
                }
                for c in containers(s) {
                    let id = text(c, "id");
                    if container(next, id).is_none() {
                        out.dissolve.push(id.into())
                    }
                }
                out.dissolve.sort_by_key(|id| {
                    let mut n = 0;
                    let mut k = id.clone();
                    while !k.is_empty() && n < 34 {
                        k = parent(s, &k);
                        n += 1
                    }
                    std::cmp::Reverse(n)
                });
                out.command = Some(cmd);
            }
            return out;
        }
        let mut result = pf_domain::prepare_hierarchy_command_value(s, d, None);
        if let HC::ConfirmationRequired { plan } = &result
            && self.editor.consent
        {
            result =
                pf_domain::prepare_hierarchy_command_value(s, d, Some(&json!(plan.dissolve_ids)));
        }
        match result {
            HC::Ready { plan } | HC::ConfirmationRequired { plan } => {
                out.moves = plan
                    .membership_delta
                    .iter()
                    .map(|m| {
                        format!(
                            "Участник {} · {} → {}",
                            m.entity_id,
                            process_path(s, m.from_container_id.as_deref().unwrap_or_default()),
                            process_path(s, m.to_container_id.as_deref().unwrap_or_default())
                        )
                    })
                    .collect();
                out.dissolve = plan.dissolve_ids;
                out.command = Some(Command::Hierarchy(match plan.patch {
                    HierarchyPatch::Remove => None,
                    HierarchyPatch::Set { hierarchy } => Some(json!(hierarchy)),
                }))
            }
            HC::Rejected {
                reason,
                diagnostics,
            } => {
                out.error = diagnostics
                    .first()
                    .map(|d| d.message_ru.clone())
                    .unwrap_or(reason)
            }
            HC::Noop => {}
        }
        out
    }
    pub(super) fn structure_update(&mut self, ctx: &Context<Self>, msg: EditorMsg) {
        if !self.can_edit() || (self.editor.saving && !matches!(msg, Checked(..) | Committed(..))) {
            return;
        }
        match msg {
            Action("cancel" | "discard") => {
                if matches!(msg, Action("discard")) {
                    self.editor.draft = Value::Null;
                }
                self.editor.dialog = false;
                self.editor.consent = false;
            }
            Action("consent") => self.editor.consent = !self.editor.consent,
            Submit | Action("refresh") => {
                if self.browser.saving != 0 || self.browser.failed {
                    self.error = "Сначала завершите сохранение проекта.".into();
                    return;
                }
                if self.editor.saving {
                    return;
                }
                let Some(repo) = self.repo.clone() else {
                    return;
                };
                let g = self.generation;
                let owner = self.owner.clone();
                let l = ctx.link().clone();
                self.editor.saving = true;
                spawn_local(async move {
                    l.send_message(Msg::Editor(Checked(
                        g,
                        repo.load_owner(&owner).await,
                        matches!(msg, Action("refresh")),
                    )));
                });
            }
            Checked(g, result, refresh) => {
                if g != self.generation || !self.editor.dialog {
                    return;
                }
                self.editor.saving = false;
                let Some(active) = self.project.as_ref() else {
                    return;
                };
                let snapshot = match result {
                    Ok(s) => s,
                    Err(e) => {
                        self.error = e;
                        return;
                    }
                };
                let Some(mut latest) = snapshot
                    .projects
                    .into_iter()
                    .find(|p| p["id"] == active["id"])
                else {
                    self.editor.stale = true;
                    return;
                };
                if refresh {
                    latest["activeSheetId"] = active["activeSheetId"].clone();
                    if active_sheet(&latest).is_none() {
                        return;
                    }
                    if let Some(p) = self.projects.iter_mut().find(|p| p["id"] == latest["id"]) {
                        *p = latest.clone();
                    }
                    self.project = Some(latest);
                    self.history.clear();
                    self.recalculate();
                    self.editor.stale = false;
                    self.editor.consent = false;
                    return;
                }
                if persistence::local_revision(active) != persistence::local_revision(&latest) {
                    self.editor.stale = true;
                    return;
                }
                let Some(s) = self.sheet() else { return };
                let preview = self.preview(s);
                if !preview.error.is_empty()
                    || (!preview.dissolve.is_empty() && !self.editor.consent)
                {
                    return;
                }
                let ancestor = self
                    .ancestors(s)
                    .into_iter()
                    .find(|k| !preview.dissolve.contains(k))
                    .unwrap_or_default();
                let Some(command) = preview.command else {
                    self.editor.dialog = false;
                    self.editor.draft = Value::Null;
                    return;
                };
                let mut candidate = match apply(active, command) {
                    Ok(p) => p,
                    Err(e) => {
                        self.error = e;
                        return;
                    }
                };
                let guest = self.guest();
                initial_metadata(&mut candidate, guest);
                candidate["syncMetadata"]["localRevision"] =
                    json!(persistence::local_revision(active) + 1);
                candidate["syncMetadata"]["syncState"] =
                    json!(if guest { "synced" } else { "pending" });
                candidate["updatedAt"] = json!(now());
                let scope = if preview.dissolve.contains(&self.editor.scope) {
                    ancestor
                } else {
                    self.editor.scope.clone()
                };
                let Some(repo) = self.repo.clone() else {
                    return;
                };
                self.error.clear();
                self.editor.saving = true;
                self.browser.saving += 1;
                let owner = self.owner.clone();
                let link = ctx.link().clone();
                spawn_local(async move {
                    let result = repo.save_project(&owner, &candidate, !guest).await;
                    link.send_message(Msg::Editor(Committed(g, candidate, scope, result)));
                });
            }
            Committed(g, candidate, scope, result) => {
                if self.generation != g {
                    return;
                }
                self.editor.saving = false;
                if let Err(e) = result {
                    self.browser.saving = self.browser.saving.saturating_sub(1);
                    self.editor.stale = e.contains("измен") || e.contains("устар");
                    self.error = e;
                    return;
                }
                let id = text(&candidate, "id").to_owned();
                let revision = persistence::local_revision(&candidate);
                ctx.link().send_message(Msg::Saved(g, id, revision, Ok(())));
                if let Some(p) = self.projects.iter_mut().find(|p| {
                    p["id"] == candidate["id"] && persistence::local_revision(p) < revision
                }) {
                    *p = candidate.clone();
                }
                let Some(active) = self.project.as_mut().filter(|p| {
                    p["id"] == candidate["id"]
                        && p["activeSheetId"] == candidate["activeSheetId"]
                        && persistence::local_revision(p) + 1 == revision
                }) else {
                    return;
                };
                self.history.record(active, &candidate);
                *active = candidate;
                self.recalculate();
                self.editor.scope = scope;
                self.selected = self.editor.draft["id"]
                    .as_str()
                    .map(str::to_owned)
                    .into_iter()
                    .collect();
                self.editor.dialog = false;
                self.inspector = false;
                self.editor.draft = Value::Null;
            }
            Action(action) => {
                self.form.remove(MEMBER_SEARCH);
                let Some(s) = self.sheet() else { return };
                let mut key = self.editor.scope.clone();
                let mut kind = action;
                if action == "delete"
                    && let Some(id) = self
                        .selected
                        .first()
                        .filter(|id| container(s, id).is_some())
                {
                    kind = "dissolve";
                    key = id.clone();
                }
                let c = container(s, &key).unwrap_or(&Value::Null);
                self.editor.draft = match kind {
                    "resume" => self.editor.draft.clone(),
                    "create" => {
                        let members = self
                            .selected
                            .iter()
                            .filter(|id| candidates(s).any(|v| text(v, "id") == id.as_str()))
                            .collect::<Vec<_>>();
                        json!({"kind":kind,"id":web_sys::window().and_then(|w|w.crypto().ok()).map(|c|c.random_uuid()).unwrap_or_else(uid),"title":"","parentContainerId":c["id"],"memberEntityIds":members })
                    }
                    "rename" => json!({"kind":kind,"containerId":key,"title":c["title"]}),
                    "replace_membership" => {
                        json!({"kind":kind,"containerId":key,"memberEntityIds":c["memberEntityIds"]})
                    }
                    "reparent" => {
                        json!({"kind":kind,"containerId":key,"parentContainerId":c["parentContainerId"]})
                    }
                    "delete" => json!({"kind":kind,"ids":self.selected}),
                    _ => json!({"kind":kind,"containerId":key}),
                };
                self.editor.consent = false;
                self.editor.dialog = true;
                self.editor.stale = false;
                self.error.clear();
                if let Some(el) = web_sys::window()
                    .unwrap()
                    .document()
                    .unwrap()
                    .get_element_by_id("structure-menu")
                {
                    let _ = el.remove_attribute("open");
                }
            }
            Field(key, value) => {
                self.editor.draft[key] = value;
                self.editor.consent = false;
            }
            Member(id) => {
                if let Some(m) = self.editor.draft["memberEntityIds"].as_array_mut() {
                    if m.contains(&json!(id)) {
                        m.retain(|v| v != &id)
                    } else {
                        m.push(json!(id));
                    }
                }
                self.editor.consent = false;
            }
            _ => {}
        }
    }
    fn parent_picker(&self, ctx: &Context<Self>, s: &Value) -> Html {
        let d = &self.editor.draft;
        if d.get("parentContainerId").is_none() {
            return Html::default();
        }
        let onchange = ctx.link().callback(|e| {
            let v = input_value(e);
            Msg::Editor(Field(
                "parentContainerId",
                json!((!v.is_empty()).then_some(v)),
            ))
        });
        let current = text(d, "containerId");
        html! {
            <label class="field">{"Родительский контейнер"}
                <select disabled={self.editor.saving} {onchange}>
                    <option value="" selected={d["parentContainerId"].is_null()}>{format!("{} / Вне контейнеров",text(s,"name"))}</option>
                    {for containers(s).iter().map(|c| {
                        let id=text(c,"id");
                        let invalid=!current.is_empty() && (current==id || nested_under(s,c,current));
                        let path=format!("{} · {id}",process_path(s,id));
                        html!{<option value={id.to_owned()} disabled={invalid} selected={d["parentContainerId"]==c["id"]}>{path}</option>}
                    })}
                </select>
            </label>
        }
    }

    fn member_picker(&self, ctx: &Context<Self>, s: &Value) -> Html {
        let d = &self.editor.draft;
        if d.get("memberEntityIds").is_none() {
            return Html::default();
        }
        let search = self.form(MEMBER_SEARCH);
        let query = search.trim().to_lowercase();
        let selected = items(d, "memberEntityIds");
        let visible = candidates(s)
            .filter(|n| {
                query.is_empty()
                    || ["title", "id"]
                        .iter()
                        .any(|k| text(n, k).to_lowercase().contains(&query))
            })
            .collect::<Vec<_>>();
        let oninput = ctx.link().callback(|e: InputEvent| {
            Msg::Field(
                MEMBER_SEARCH.into(),
                e.target_unchecked_into::<HtmlInputElement>().value(),
            )
        });
        let current = text(d, "containerId");
        let nested = containers(s)
            .iter()
            .filter(|c| !current.is_empty() && nested_under(s, c, current))
            .collect::<Vec<_>>();
        html! {<>
            <label class="field">{"Поиск участников"}
                <input type="search" placeholder="Название или ID" aria-controls="member-options" value={search} {oninput} disabled={self.editor.saving}/>
            </label>
            <small role="status">{format!("Найдено: {} · Выбрано всего: {}",visible.len(),selected.len())}</small>
            <fieldset class="hierarchy-member-list" id="member-options" aria-label="Участники">
                if visible.is_empty() { <p>{"Участники не найдены"}</p> }
                {for visible.into_iter().map(|n| {
                    let id=text(n,"id").to_owned();
                    let owner=parent(s,&id);
                    let label=format!("{} · {id}",text(n,"title"));
                    let transfer=(!owner.is_empty() && owner!=current).then(||format!("Перенести из {} · {owner}",process_path(s,&owner)));
                    let key=id.clone();
                    let onchange=ctx.link().callback(move|_|Msg::Editor(Member(id.clone())));
                    html!{<label key={key} class="checkbox">
                        <input disabled={self.editor.saving} type="checkbox" checked={selected.contains(&n["id"])} {onchange}/>
                        <span>{label}{transfer.map(|text|html!{<small>{text}</small>}).unwrap_or_default()}</span>
                    </label>}
                })}
            </fieldset>
            if !nested.is_empty() {
                <details>
                    <summary>{"Вложенные контейнеры: состав только для просмотра"}</summary>
                    {for nested.into_iter().map(|c| {
                        let id=text(c,"id");
                        let members=items(c,"memberEntityIds").iter().filter_map(Value::as_str).map(|id|format!("{} · {id}",name(s,id))).collect::<Vec<_>>();
                        html!{<p>{format!("{} · {id}",process_path(s,id))}
                            <small>{if members.is_empty(){"Нет прямых участников".to_owned()}else{members.join(", ")}}</small>
                        </p>}
                    })}
                </details>
            }
        </>}
    }

    pub(super) fn structure_dialog(&self, ctx: &Context<Self>, s: &Value) -> Html {
        if !self.editor.dialog {
            return html! {};
        }
        let l = ctx.link();
        let d = &self.editor.draft;
        let kind = text(d, "kind");
        let preview = self.preview(s);
        let title = match kind {
            "delete" => "Удалить производственные объекты",
            "dissolve" => "Расформировать процесс",
            "rename" => "Переименовать процесс",
            "reparent" => "Изменить родителя",
            "replace_membership" => "Изменить состав",
            _ => "Создать контейнер процесса",
        };
        let contain_focus = Callback::from(|e: KeyboardEvent| {
            if e.key() != "Tab" {
                return;
            }
            let Some(target) = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            else {
                return;
            };
            let Some(dialog) = target.closest("dialog").ok().flatten() else {
                return;
            };
            let Ok(list) = dialog.query_selector_all(
                "button:enabled, input:enabled, select:enabled, textarea:enabled, a[href], summary",
            ) else {
                return;
            };
            let controls: Vec<_> = (0..list.length())
                .filter_map(|i| list.item(i)?.dyn_into::<web_sys::HtmlElement>().ok())
                .filter(|v| v.offset_width() > 0)
                .collect();
            if let (Some(start), Some(end)) = (controls.first(), controls.last()) {
                let (from, to) = if e.shift_key() {
                    (start, end)
                } else {
                    (end, start)
                };
                if from.is_same_node(Some(&target)) {
                    e.prevent_default();
                    let _ = to.focus();
                }
            }
        });
        html! {<dialog class="ui-dialog ui-dialog--wide" id="structure-modal" onkeydown={contain_focus} aria-busy={self.editor.saving.to_string()} aria-labelledby="structure-title" oncancel={l.callback(|e:Event|{e.prevent_default();Msg::Editor(Action("cancel"))})}><header class="ui-dialog__header"><h2 id="structure-title">{title}</h2><button aria-label="Закрыть диалог" disabled={self.editor.saving} onclick={l.callback(|_|Msg::Editor(Action("cancel")))}>{"×"}</button></header><div class="ui-dialog__body hierarchy-form">{self.error_view()}
        {if d.get("title").is_some(){html!{<label class="field">{"Название процесса"}<input id="process-name" disabled={self.editor.saving} value={text(d,"title").to_owned()} oninput={l.callback(|e:InputEvent|Msg::Editor(Field("title",json!(e.target_unchecked_into::<HtmlInputElement>().value()))))}/></label>}}else{html!{}}}
        {self.parent_picker(ctx,s)}
        {self.member_picker(ctx,s)}
        <section aria-label="Предварительный просмотр"><h3>{"Предпросмотр изменений"}</h3>{for preview.moves.iter().map(|m|html!{<p>{m}</p>})}<ul>{for preview.removed.iter().map(|id|html!{<li>{id}</li>})}</ul><ol>{for preview.dissolve.iter().map(|id|html!{<li>{format!("{} · {id}",navigation::title(s,id))}</li>})}</ol>{if !preview.dissolve.is_empty(){html!{<label class="checkbox"><input disabled={self.editor.saving} type="checkbox" checked={self.editor.consent} onchange={l.callback(|_|Msg::Editor(Action("consent")))}/>{"Подтверждаю расформирование всех перечисленных контейнеров"}</label>}}else{html!{}}}<p class="ui-error">{&preview.error}</p></section>
        {if self.editor.stale{html!{<p role="alert">{"Проект изменился в другом окне."}<button onclick={l.callback(|_|Msg::Editor(Action("refresh")))}>{"Обновить просмотр"}</button></p>}}else{html!{}}}<div class="ui-dialog__actions"><button disabled={self.editor.saving} onclick={l.callback(|_|Msg::Editor(Action("discard")))}>{"Сбросить ввод"}</button><button disabled={self.editor.saving} onclick={l.callback(|_|Msg::Editor(Action("cancel")))}>{"Отмена"}</button><button class="primary" disabled={self.editor.saving||self.editor.stale||!preview.error.is_empty()||(!preview.dissolve.is_empty()&&!self.editor.consent)} onclick={l.callback(|_|Msg::Editor(Submit))}>{"Применить"}</button></div></div></dialog>}
    }
}
