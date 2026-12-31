use super::*;

const MODES: [(&str, &str); 3] = [
    ("login", "Войти"),
    ("team", "Создать команду"),
    ("join", "По приглашению"),
];

impl App {
    fn auth_tab(&self, ctx: &Context<Self>, index: usize, mode: &str) -> Html {
        let (key, title) = MODES[index];
        let onkeydown = ctx.link().batch_callback(move |event: KeyboardEvent| {
            let count = MODES.len();
            let next = match event.key().as_str() {
                "ArrowLeft" => (index + count - 1) % count,
                "ArrowRight" => (index + 1) % count,
                "Home" => 0,
                "End" => count - 1,
                _ => return None,
            };
            event.prevent_default();
            let name = MODES[next].0;
            if let Some(button) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(&format!("auth-{name}")))
            {
                let _ = button.unchecked_into::<web_sys::HtmlElement>().focus();
            }
            Some(Msg::AuthMode(name.into()))
        });
        html! {<button type="button" role="tab" id={format!("auth-{key}")} aria-selected={(mode==key).to_string()}
        aria-controls="auth-panel" tabindex={if mode==key{"0"}else{"-1"}} disabled={self.busy}
        {onkeydown} onclick={ctx.link().callback(move|_|Msg::AuthMode(key.into()))}>{title}</button>}
    }

    pub(super) fn auth_view(&self, ctx: &Context<Self>) -> Html {
        let mode = self.form("authMode");
        let (heading, action) = match mode.as_str() {
            "team" => ("Зарегистрировать команду", "Зарегистрировать команду"),
            "join" => ("Присоединиться к команде", "Присоединиться"),
            _ => ("Вход в команду", "Войти"),
        };
        html! {<main id="workspace-main" tabindex="-1" class="auth-layout">
            <header class="auth-intro"><img src="static/icon.svg" alt=""/>
                <div><h1>{"Фабрика процессов"}</h1><p>{"Конструктор производства"}</p></div>
            </header>
            <section class="auth-form" aria-labelledby="auth-heading">
                <div class="ui-tabs auth-tabs" role="tablist" aria-label="Способ входа">
                    {for (0..MODES.len()).map(|i|self.auth_tab(ctx,i,&mode))}
                </div>
                <div role="tabpanel" id="auth-panel" aria-labelledby={format!("auth-{mode}")}>
                    <h2 id="auth-heading" class="ui-heading-workspace">{heading}</h2>
                    <form onsubmit={ctx.link().callback(|e:SubmitEvent|{e.prevent_default();Msg::Authenticate})} aria-busy={self.busy.to_string()}>
                        if mode=="team" {
                            {self.form_field(ctx,"teamCode","Код команды","text",true)}
                            {self.form_field(ctx,"teamTitle","Название команды","text",true)}
                        }
                        if mode=="join" {{self.form_field(ctx,"invite","Код приглашения","text",true)}}
                        {self.form_field(ctx,"login","Логин команды","text",true)}
                        {self.form_field(ctx,"password","Пароль","password",true)}
                        {self.error_view()}
                        <button class="ui-button ui-button--primary auth-submit" disabled={self.busy||self.loading}>{if self.busy{"Подключаемся…"}else{action}}</button>
                    </form>
                </div>
                <div class="auth-local">
                    <div class="auth-divider">{"или"}</div>
                    <button class="ui-button ui-button--secondary" aria-describedby="guest-help" disabled={self.busy||self.loading||self.repo.is_none()} onclick={ctx.link().callback(|_|Msg::EnterGuest)}>
                        <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="2" y="3" width="16" height="14" rx="2.5"/><path d="M2 7h16M5 5h1m1 0h1"/></svg>
                        {"Открыть демо как гость"}
                    </button>
                    <p id="guest-help" class="ui-help">{"На странице «Проекты» нажмите «Открыть пример». Гостевые проекты хранятся только в этом браузере."}</p>
                </div>
            </section>
            <p class="ui-help auth-privacy">{"Для входа не нужны ФИО, почта или телефон."}<br/>{"Другие команды не видят ваши проекты."}</p>
        </main>}
    }

    fn project_row(&self, ctx: &Context<Self>, p: &Value) -> Html {
        let open = p.clone();
        let delete = p.clone();
        let storage = if self.guest() {
            "В браузере"
        } else if p.pointer("/syncMetadata/syncState").and_then(Value::as_str) == Some("synced") {
            "Синхронизировано"
        } else {
            "Локальная копия"
        };
        html! {<tr key={text(p,"id").to_owned()}>
            <td class="projects-name"><button class="link-button" disabled={self.busy} onclick={ctx.link().callback(move|_|Msg::Open(open.clone()))}>{text(p,"name")}</button></td>
            <td class="projects-count"><span class="projects-mobile-label">{"Листов: "}</span>{items(p,"sheets").len()}</td>
            <td class="projects-date"><span class="projects-mobile-label">{"Изменён: "}</span>{text(p,"updatedAt").get(..10).unwrap_or("—")}</td>
            <td class="projects-storage"><span class="ui-muted">{storage}</span></td>
            <td class="projects-actions">
                if self.guest() || self.role()=="leader" {
                    <details class="ui-menu"><summary class="ui-button ui-button--icon" aria-label={format!("Действия проекта {}",text(p,"name"))}>{"⋯"}</summary>
                        <div class="ui-menu__content projects-row-menu"><button class="ui-button--danger" disabled={!self.can_delete_project()} onclick={ctx.link().callback(move|_|Msg::AskDelete(delete.clone()))}>{"Удалить"}</button></div>
                    </details>
                }
            </td>
        </tr>}
    }

    pub(super) fn projects_view(&self, ctx: &Context<Self>) -> Html {
        let projects = sorted_projects(&self.projects, &self.search, self.sort);
        let recent = if self.search.trim().is_empty() && !self.loading {
            persistence::recent_project(&self.owner)
                .and_then(|id| self.projects.iter().find(|p| text(p, "id") == id))
        } else {
            None
        };
        let search = ctx.link().callback(|e: InputEvent| {
            Msg::Field(
                "search".into(),
                e.target_unchecked_into::<HtmlInputElement>().value(),
            )
        });
        let checker = !self.guest() && self.role() == "checker";
        let empty = self.projects.is_empty();
        let l = ctx.link();
        let create = |title: &'static str| html! {<button class="ui-button--primary" disabled={!self.can_create_project()} onclick={l.callback(|_|Msg::CreateDialog)}>{title}</button>};
        let example = || {
            html! {
                if self.can_create_project() {
                    <button class="ui-button ui-button--secondary" onclick={l.callback(|_|Msg::Example)}>{"Открыть пример"}</button>
                }
            }
        };
        html! {<main id="workspace-main" tabindex="-1" class="projects-page">
            <header class="projects-heading">
                <div class="projects-title"><img src="static/icon.svg" alt=""/>
                    <div><h1>{"Проекты"}</h1><p class="ui-muted">{if self.guest(){"Локальная работа · проекты в этом браузере".into()}else{self.profile.as_ref().map(|p|text(p,"team_title").to_owned()).unwrap_or_default()}}
                        if checker { {" · Проверяющий · Только просмотр"} }
                    </p></div>
                </div>
                <div class="actions projects-heading__actions">
                    if !empty && !checker { {example()}{self.import_button(ctx)}{create("Новый проект")} }
                    <button class="ui-button--text" onclick={l.callback(|_|Msg::Logout)}>{"Выйти"}</button>
                </div>
            </header>
            if self.dialog.is_empty() {{self.error_view()}}
            if !checker {{self.project_connection_hint()}}
            if !self.guest() {
                <div class="actions projects-team">
                    <button disabled={!self.server_available()||self.busy} onclick={l.callback(|_|Msg::Refresh)}>{"Обновить список"}</button>
                    <button onclick={l.callback(|_|Msg::Dialog("sync".into()))}>{"Синхронизация"}</button>
                    <button disabled={!self.server_available()} onclick={l.callback(|_|Msg::Dialog("team".into()))}>{"Команда"}</button>
                </div>
            }
            if self.loading {<p role="status">{"Загружаем проекты…"}</p>}
            if empty && !self.loading {
                <section class="projects-empty">
                    if checker {
                        <h2 class="ui-heading-workspace">{"Нет доступных проектов"}</h2>
                        <p>{"Когда команда сохранит проект на сервере, обновите список."}</p>
                    } else {
                        <h2 class="ui-heading-workspace">{"Создайте первую модель процесса"}</h2>
                        <p>{"Начните с простой схемы и уточняйте её по ходу работы."}</p>
                        <p class="projects-path">{"Склад → Операция → Выпуск"}</p>
                        <p class="ui-muted">{"Начальный запас склада нужно задать в свойствах."}</p>
                        <div class="actions">{create("Создать проект")}{example()}{self.import_button(ctx)}</div>
                        if self.guest() {<p class="ui-help">{"Проекты сохраняются в этом браузере. Экспортируйте файл для резервной копии и переноса."}</p>}
                    }
                </section>
            } else if !empty {
                if let Some(p)=recent {
                    <div class="projects-resume"><div><span class="ui-muted">{"Последний открытый проект"}</span><strong>{text(p,"name")}</strong></div>
                        <button class="ui-button--secondary" disabled={self.busy} onclick={l.callback({let open=p.clone();move|_|Msg::Open(open.clone())})}>{"Продолжить"}</button>
                    </div>
                }
                <div class="projects-toolbar">
                    <label class="field">{"Поиск в загруженных проектах"}<input id="projects-search" type="search" value={self.search.clone()} oninput={search}/></label>
                    <label class="field">{"Сортировка проектов"}<select value={self.sort.as_str()} onchange={ctx.link().callback(|e|Msg::Field("sort".into(),input_value(e)))}>
                        {for [(ProjectSort::Recent,"Изменены недавно"),(ProjectSort::Name,"По названию"),(ProjectSort::SheetsDescending,"Сначала больше листов"),(ProjectSort::SheetsAscending,"Сначала меньше листов")].into_iter().map(|(sort,title)|html!{<option value={sort.as_str()} selected={self.sort==sort}>{title}</option>})}
                    </select></label>
                </div>
                if projects.is_empty() && !self.loading {
                    <div class="projects-no-results"><p role="status">{"По этому запросу проектов нет."}</p>
                        <button onclick={l.callback(|_|{
                            if let Some(input)=web_sys::window().and_then(|w|w.document()).and_then(|d|d.get_element_by_id("projects-search")){let _=input.unchecked_into::<HtmlInputElement>().focus();}
                            Msg::Field("search".into(),String::new())
                        })}>{"Сбросить поиск"}</button>
                    </div>
                } else {
                    <div class="projects-registry"><table><caption class="sr-only">{"Доступные проекты"}</caption>
                        <thead><tr><th>{"Название"}</th><th>{"Листов"}</th><th>{"Изменён"}</th><th>{"Хранение"}</th><th><span class="sr-only">{"Действия"}</span></th></tr></thead>
                        <tbody>{for projects.into_iter().map(|p|self.project_row(ctx,p))}</tbody>
                    </table></div>
                }
            }
            <p class="ui-help" role="status">{&self.status}</p>
        </main>}
    }
}
