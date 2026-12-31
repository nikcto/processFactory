use super::*;

// Return focus to the opener before Yew removes the dialog.
pub(super) fn close_modal() {
    if let Some(modal) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("pf-modal"))
    {
        modal.unchecked_into::<web_sys::HtmlDialogElement>().close();
    }
}

fn picker_arrows(event: KeyboardEvent) {
    if event.is_composing() || !matches!(event.key().as_str(), "ArrowDown" | "ArrowUp") {
        return;
    }
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Some(active) = doc.active_element() else {
        return;
    };
    let Ok(list) = doc.query_selector_all(
        "#pf-modal input[type=search], #pf-modal .sheet-results button:enabled",
    ) else {
        return;
    };
    let Some(index) = (0..list.length()).find(|&i| active.is_same_node(list.item(i).as_ref()))
    else {
        return;
    };
    let next = if event.key() == "ArrowUp" {
        index.saturating_sub(1)
    } else {
        index + 1
    };
    if let Some(node) = list.item(next) {
        event.prevent_default();
        event.stop_propagation();
        let _ = node.unchecked_into::<web_sys::HtmlElement>().focus();
    }
}

fn finish_sheet_picker(target: Option<(usize, String)>) -> Vec<Msg> {
    let mut messages = vec![Msg::CloseDialog];
    let focus_id = if let Some((index, id)) = target {
        messages.push(Msg::SwitchSheet(id));
        format!("sheet-tab-{index}")
    } else {
        "sheet-picker-trigger".into()
    };
    // Close before Yew removes the dialog: otherwise the rest of the page is inert.
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        if let Some(modal) = doc.get_element_by_id("pf-modal") {
            modal.unchecked_into::<web_sys::HtmlDialogElement>().close();
        }
        if let Some(el) = doc.get_element_by_id(&focus_id) {
            let _ = el.unchecked_into::<web_sys::HtmlElement>().focus();
        }
    }
    messages
}

impl App {
    pub(super) fn sheet_text(&self, ctx: &Context<Self>, title: &str, path: &str) -> Html {
        let value = self
            .sheet()
            .and_then(|s| s.pointer(path))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let path = path.to_owned();
        let input = self.text_input(
            ctx,
            title,
            &format!("sheet/{path}"),
            value,
            None,
            move |value| Command::SetSheet {
                path: path.clone(),
                value: json!(value),
            },
        );
        html! {<label class="field">{title}{input}</label>}
    }
    pub(super) fn sheet_choice(
        &self,
        ctx: &Context<Self>,
        title: &str,
        path: &str,
        opts: &[(&str, &str)],
    ) -> Html {
        let value = self
            .sheet()
            .and_then(|s| s.pointer(path))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let path = path.to_owned();
        html! {<label class="field">{title}<select aria-label={title.to_owned()} disabled={!self.can_edit()} onchange={ctx.link().callback(move|e|Msg::Edit(Command::SetSheet{path:path.clone(),value:json!(input_value(e))}))}>{for opts.iter().map(|&(v,t)|html!{<option value={v.to_owned()} selected={v==value}>{t}</option>})}</select></label>}
    }
    fn numbers(&self, ctx: &Context<Self>, block: &str, fields: &[(&str, &str)]) -> Html {
        html! {<div class="rust-fields">{for fields.iter().map(|(k,t)|self.sheet_number(ctx,t,&format!("/{block}/{k}")))}</div>}
    }
    pub(super) fn shift_fields(&self, ctx: &Context<Self>) -> Html {
        html! {<><h3>{"Смена и план"}</h3>{self.sheet_text(ctx,"Название смены","/shiftConfig/shiftLabel")}{self.numbers(ctx,"shiftConfig",&[("durationMin","Длительность, мин"),("taktSec","Такт, с"),("targetOutput","Цель выпуска, шт"),("vppLimitMin","Лимит ВПП, мин"),])}<h3>{"Качество"}</h3>{self.numbers(ctx,"shiftConfig",&[("qualityYieldPct","Выход годных, %"),("reworkUnits","Переделка, шт"),("defectUnits","Брак, шт")])}{self.sheet_bool(ctx,"Подтверждаю: время в секундах (такт и операции)","/shiftConfig/timeUnitConfirmed")}<h3>{"Ресурсы и начальные очереди"}</h3>{self.sheet_bool(ctx,"Общий логист","/shiftConfig/singleSharedLogist")}{self.sheet_bool(ctx,"Начальный НЗП на связях","/shiftConfig/initialPipelineWip")}
        {if let Some(s)=self.sheet(){let wip=&s["shiftConfig"]["initialWipByEdge"];html!{<><p>{"Укажите целые комплекты в приёмной очереди перехода. Один флажок не создаёт задел."}</p><div class="rust-fields">{for items(s,"edges").iter().map(|e|{let id=text(e,"id").to_owned();let mut values=if wip.is_object(){wip.clone()}else{json!({})};let cfg=s["shiftConfig"].clone();let v=json!(number(&values,&id));values[&id]=json!(0);self.number_field(ctx,&format!("{}, переход {id}, комплектов",editor::name(s,&id)),&format!("wip/{id}"),&v,move|value|{let mut map=values.clone();map[&id]=value;let mut next=cfg.clone();next["initialWipByEdge"]=map;Command::SetSheet{path:"/shiftConfig".into(),value:next}})})}</div><h3>{"Персонал"}</h3>{self.numbers(ctx,"personnel",&[("workScore","Работа, 0–10"),("teamScore","Команда, 0–10"),("leaderScore","Руководитель, 0–10"),("idleLimitPct","Лимит простоя, %")])}</>}}else{html!{}}}</>}
    }
    pub(super) fn finance_table(&self, ctx: &Context<Self>, a: &Value) -> Html {
        let f = &a["finance"];
        let valid = !self.has_numeric_drafts() && metrics::financial_available(a);
        html! {<details class="pf-cost"><summary>{"Финансы и статьи · Весь лист"}</summary>{if self.dialog!="finance"{html!{<button onclick={ctx.link().callback(|_|Msg::Dialog("finance".into()))}>{"Ставки и учёт"}</button>}}else{html!{}}}<p>{format!("Операторы: {} · ОТК: {} · Логисты: {} · Столы: {}",fmt(&f["derivedOperatorCount"]),fmt(&f["derivedOtkCount"]),fmt(&f["derivedLogistCount"]),fmt(&f["derivedTablesCount"]))}</p><div class="mx-table-region" role="region" tabindex="0" aria-label="Статьи финансовой модели"><table><caption>{"Статьи затрат за смену"}</caption><thead><tr><th scope="col">{"Статья"}</th><th scope="col">{"За смену, ₽"}</th></tr></thead><tbody>{for [("Операторы","operatorsLaborRub"),("ОТК","otkLaborRub"),("Логистика","logistLaborRub"),("Управление","managementLaborRub"),("Аренда","areaRentRub"),("Столы и оборудование","tablesAndEquipmentRub"),("Накладные расходы","fixedOverheadRub"),("Расходы узлов","nodeOverheadRub"),("Транспорт","transportCostRub"),("Материалы","materialsConsumedRub"),("Штрафы","safetyFinesRub"),("Рекламации","clientClaimsRub"),("Конечный НЗП (справочно)","endingWipReferenceRub")].into_iter().map(|(label,k)|html!{<tr><th>{label}</th><td>{if valid{fmt(&f["breakdown"][k])}else{"—".into()}}</td></tr>})}{for [("Итого расходы","totalPeriodCostRub"),("Выручка","revenueRub"),("Прибыль","profitRub")].into_iter().map(|(label,k)|html!{<tr><th scope="row">{label}</th><td>{if valid&&(k=="totalPeriodCostRub"||!a["effectiveValidOutput"].is_null()){fmt(&f[k])}else{"—".into()}}</td></tr>})}</tbody></table></div></details>}
    }
    fn finance(&self, ctx: &Context<Self>) -> Html {
        let f = &self.analysis["finance"];
        html! {<><p>{text(f,"costScopeLabelRu")}</p>{self.sheet_choice(ctx,"Период ставок","/finance/costPeriod",&[("shift","Смена"),("month","Месяц"),("year","Год")])}{self.sheet_choice(ctx,"Учёт затрат","/finance/costAccountingMode",&[("normalized_period","Нормализованный период"),("rck_stand_provisional","Стенд РЦК")])}{self.sheet_choice(ctx,"Учёт оборудования","/finance/depreciationMode",&[("per_period_allocated","По периодам"),("full_capex_shift_provisional","Все вложения на смену"),("excluded_from_unit_cost","Исключить из себестоимости")])}{self.sheet_bool(ctx,"Выводить ресурсы из графа","/finance/deriveCountsFromGraph")}{self.numbers(ctx,"finance",&[("operatorWageRub","Оператор, ₽"),("logistWageRub","Логист, ₽"),("logistCount","Логистов"),("otkWageRub","ОТК, ₽"),("otkCount","Контролёров ОТК"),("prodLeadWageRub","Руководитель, ₽"),("laborManagerWageRub","Менеджер труда, ₽"),("imprManagerWageRub","Менеджер улучшений, ₽"),("imprManagerCount","Менеджеров улучшений"),("areaRatePerSqmRub","Цена м², ₽"),("totalAreaSqm","Площадь, м²"),("tableCostRub","Стол, ₽"),("screwdriverCostRub","Шуруповёрт, ₽"),("screwdriversCount","Шуруповёртов"),("materialCostPerUnitRub","Материалы на единицу, ₽"),("fixedOverheadOhrRub","Общехозяйственные, ₽"),("safetyFinePerViolationRub","Штраф за нарушение, ₽"),("revenuePerUnitRub","Выручка на единицу, ₽"),("clientClaimsRub","Рекламации, ₽"),("shiftCountPerPeriod","Смен за период"),("workingDaysPerPeriod","Рабочих дней"),("depreciationPeriodShifts","Смен амортизации"),("fixedOverheadAllocationFactor","Доля накладных расходов")])}{self.finance_table(ctx,&self.analysis)}<h3>{"Результат, ₽"}</h3>{for [("Затраты","totalPeriodCostRub"),("Выручка","revenueRub"),("Прибыль","profitRub"),("Себестоимость","unitCostRub")].into_iter().map(|(t,k)|html!{<p>{format!("{t} · {}",if !self.has_numeric_drafts()&&metrics::financial_available(&self.analysis)&&(k=="totalPeriodCostRub"||self.analysis["effectiveValidOutput"].is_number()){fmt(&f[k])}else{"—".into()})}</p>})}</>}
    }
    pub(super) fn snapshot_export(&self, ctx: &Context<Self>, r: &Value) -> Html {
        let run = r.clone();
        let export = ctx.link().batch_callback(move |_| {
            serde_json::to_string_pretty(&run)
                .map_err(|e| e.to_string())
                .and_then(|data| download(&format!("snapshot-{}.json", text(&run, "id")), &data))
                .err()
                .map(Msg::Error)
        });
        html! {<button onclick={export}>{"Экспорт снимка JSON"}</button>}
    }
    fn server_result(&self, p: &Value) -> Html {
        let Some(v) = self
            .browser
            .data
            .get("accept-submit")
            .filter(|v| v["project_id"] == p["id"] && v["sheet_key"] == p["activeSheetId"])
        else {
            return Html::default();
        };
        let c = &v["criteria"];
        let outdated = p["syncMetadata"]["syncState"] != "synced"
            || p["syncMetadata"]["serverVersion"] != v["document_version"];
        let amount = |n: &Value| {
            n.as_str()
                .map(|s| {
                    if s.contains('.') {
                        s.trim_end_matches('0').trim_end_matches('.')
                    } else {
                        s
                    }
                })
                .map(str::to_owned)
                .unwrap_or_else(|| fmt(n))
        };
        html! {<section class="mx-server-result" role="status">
            <h3>{if v["passed"]==true{"Серверная проверка: критерии выполнены"}else{"Серверная проверка: критерии не выполнены"}}</h3>
            <p>{format!("Прогон {} · версия документа {} · {}",text(v,"run_id"),v["document_version"],text(v,"created_at"))}</p>
            {if outdated {html!{<p class="ui-alert ui-alert--warning">{"Документ изменился после проверки. Этот результат относится к сохранённому прогону."}</p>}} else {html!{}}}
            <ul>{for [("output_ok",format!("Выпуск: {} из {} шт",amount(&c["actual_output"]),amount(&c["target_output"]))),("vpp_ok",format!("ВПП: {} при лимите {} мин",amount(&c["actual_vpp_min"]),amount(&c["vpp_limit_min"]))),("time_unit_confirmed_ok","Секунды подтверждены".into()),("no_div_zero_ok","Нет деления на ноль".into())].into_iter().map(|(k,label)|html!{<li>{format!("{label} — {}",if c[k]==true{"да"}else{"нет"})}</li>})}</ul>
        </section>}
    }
    fn sheet_picker(&self, ctx: &Context<Self>, project: &Value, active: &Value) -> Html {
        let l = ctx.link();
        let query = self.form("sheetQuery");
        let matches = pf_web::navigation::matching_sheets(items(project, "sheets"), &query);
        let blocked = self.has_numeric_drafts();
        let first = matches.first().map(|(i, s)| (*i, text(s, "id").to_owned()));
        let close = l.batch_callback(|_: MouseEvent| finish_sheet_picker(None));
        let onkeydown = l.batch_callback(move |e: KeyboardEvent| {
            if e.is_composing() {
                return vec![];
            }
            match e.key().as_str() {
                "Escape" => {
                    e.prevent_default();
                    e.stop_propagation();
                    finish_sheet_picker(None)
                }
                "Enter" => {
                    e.prevent_default();
                    if blocked || first.is_none() {
                        vec![]
                    } else {
                        finish_sheet_picker(first.clone())
                    }
                }
                _ => vec![],
            }
        });
        html! {
            <dialog id="pf-modal" class="ui-dialog sheet-search" onkeydown={Callback::from(picker_arrows)} aria-labelledby="pf-title"
                oncancel={l.batch_callback(|e: Event| {e.prevent_default(); finish_sheet_picker(None)})}>
                <header class="ui-dialog__header"><h2 id="pf-title">{"Найти лист"}</h2>
                    <button aria-label="Закрыть диалог" onclick={close.clone()}>{"×"}</button>
                </header>
                <div class="ui-dialog__body">
                    <label class="ui-field">{"Название листа"}
                        <input type="search" autofocus=true value={query} {onkeydown}
                            oninput={l.callback(|e: InputEvent| Msg::Field("sheetQuery".into(),e.target_unchecked_into::<HtmlInputElement>().value()))}/>
                    </label>
                    if blocked {<p class="ui-alert" role="alert">{"Завершите числовой ввод на текущем листе, чтобы перейти к другому."}</p>}
                    <p class="ui-help" role="status">{if matches.is_empty(){"Листы не найдены".to_owned()}else{format!("Найдено: {}",matches.len())}}</p>
                    <ul class="sheet-results" aria-label="Результаты поиска">
                        {for matches.into_iter().map(|(index, sheet)| {
                            let id = text(sheet,"id").to_owned();
                            let current = sheet["id"] == active["id"];
                            let base = sheet["id"] == project["compareBaselineSheetId"];
                            html!{<li key={index}>
                                <button class="ui-button--text" disabled={blocked} aria-current={current.then_some("true")}
                                    onclick={l.batch_callback(move |_| finish_sheet_picker(Some((index,id.clone()))))}>
                                    {format!("{}. {}",index+1,text(sheet,"name"))}
                                </button>
                                if current {<span class="ui-help">{" · Текущий"}</span>}
                                if base {<span class="ui-help">{" · Базовый лист «Было»"}</span>}
                            </li>}
                        })}
                    </ul>
                    <div class="ui-dialog__actions"><button onclick={close}>{"Закрыть"}</button></div>
                </div>
            </dialog>
        }
    }

    pub(super) fn dialog_view(&self, ctx: &Context<Self>) -> Html {
        let l = ctx.link();
        let s = self.sheet().unwrap_or(&Value::Null);
        let p = self.project.as_ref().unwrap_or(&Value::Null);
        if self.dialog == "sheetPicker" {
            return self.sheet_picker(ctx, p, s);
        }
        let close = l.callback(|_: MouseEvent| {
            close_modal();
            Msg::CloseDialog
        });
        let actions = |confirm: Html| {
            html! {
                <div class="ui-dialog__actions">
                    <button type="button" onclick={close.clone()}>{"Отмена"}</button>
                    {confirm}
                </div>
            }
        };
        let selected = self.selected.clone();
        let sid = text(s, "id").to_owned();
        let (title, content) = match self.dialog.as_str() {
            "create" => (
                "Новый проект",
                html! {<form onsubmit={l.callback(|e:SubmitEvent|{e.prevent_default();Msg::Create})}>{self.form_field(ctx,"projectName","Название проекта","text",true)}{self.project_connection_hint()}{actions(html!{<button class="primary" disabled={!self.can_create_project()}>{"Создать"}</button>})}</form>},
            ),
            "delete" => (
                "Удалить проект?",
                html! {<><p>{self.delete_target.as_ref().map(|p|text(p,"name")).unwrap_or_default()}</p>{self.project_connection_hint()}{actions(html!{<button class="danger-button" disabled={!self.can_delete_project()} onclick={l.callback(|_|Msg::Delete)}>{"Удалить проект"}</button>})}</>},
            ),
            "deleteObjects" => (
                "Удалить выбранные объекты?",
                html! {<><p>{"Связанные переходы и шаги выбранных групп также будут удалены."}</p>{actions(html!{<button class="danger-button" onclick={l.callback(move|_|Msg::Confirm(Command::Delete(selected.clone())))}>{"Удалить"}</button>})}</>},
            ),
            "step" => (
                "Куда добавить шаг?",
                html! {<><label class="field">{"Рабочее место"}<select aria-label="Рабочее место" onchange={l.callback(|e|Msg::Field("stepTarget".into(),input_value(e)))}><option value="" selected={self.form("stepTarget").is_empty()}>{"Выберите группу"}</option>{for items(s,"groups").iter().map(|n|html!{<option value={text(n,"id").to_owned()} selected={self.form("stepTarget")==text(n,"id")}>{text(n,"title")}</option>})}</select></label>{actions(html!{<button class="primary" disabled={self.form("stepTarget").is_empty()} onclick={l.callback(|_|Msg::Add("step".into()))}>{"Добавить шаг"}</button>})}</>},
            ),
            "project" => (
                "Настройки проекта",
                html! {<><label class="field">{"Название проекта"}<input disabled={!self.can_edit()} value={text(p,"name").to_owned()} onchange={l.callback(|e|Msg::Edit(Command::SetProject{field:"name".into(),value:json!(input_value(e))}))}/></label><button onclick={l.callback(|_|Msg::Export)}>{"Экспорт JSON"}</button></>},
            ),
            "sheet" => (
                "Настройки листа",
                html! {<>{self.sheet_text(ctx,"Название листа","/name")}<div class="actions"><button onclick={l.callback(|_|Msg::DuplicateSheet)}>{"Дублировать лист"}</button><button class="danger-button" disabled={items(p,"sheets").len()<2} onclick={l.callback(|_|Msg::Dialog("removeSheet".into()))}>{"Удалить лист"}</button></div></>},
            ),
            "removeSheet" => (
                "Удалить лист и его наблюдения?",
                actions(
                    html! {<button class="danger-button" onclick={l.callback(move|_|Msg::Confirm(Command::RemoveSheet(sid.clone())))}>{"Удалить лист"}</button>},
                ),
            ),
            "templates" => (
                "Встроенные шаблоны процессов",
                html! {<>
                    <h3>{"Сборка насосов"}</h3>
                    <p>{"Сравните загрузку рабочих мест до и после улучшения. Пример откроется как отдельный проект."}</p>
                    {self.project_connection_hint()}
                    {actions(html!{<button type="button" class="primary" disabled={!self.can_create_project()} onclick={l.callback(|_|Msg::Example)}>{"Открыть пример"}</button>})}
                </>},
            ),
            "shift" => ("Параметры смены и такта", self.shift_fields(ctx)),
            "finance" => ("Финансы", self.finance(ctx)),
            "personnel" => (
                "Персонал",
                self.numbers(
                    ctx,
                    "personnel",
                    &[
                        ("workScore", "Работа"),
                        ("teamScore", "Команда"),
                        ("leaderScore", "Руководитель"),
                        ("idleLimitPct", "Предел простоя, %"),
                    ],
                ),
            ),
            "safety" => (
                "Безопасность",
                html! {<>{self.numbers(ctx,"safety",&[("accidentsCount","Несчастные случаи"),("nearMissCount","Опасные ситуации")])}{for items(&s["safety"],"violations").iter().enumerate().map(|(i,v)|self.sheet_number(ctx,text(v,"title"),&format!("/safety/violations/{i}/count")))}</>},
            ),
            "validation" => ("Проверка схемы", self.diagnostics(ctx)),
            "optimizer" => ("Предложить оптимизацию", self.optimizer(ctx, s)),
            "guest-check" => ("Локальная предварительная проверка", self.local_check(s)),
            "snapshots" if self.guest() => ("Локальные снимки расчёта", self.history_view(ctx, p)),
            "snapshots" => (
                "Проверка расчёта и история",
                html! {<>{self.local_check(s)}{self.server_result(p)}{self.history_view(ctx,p)}</>},
            ),
            "team" => ("Команда", self.team_view(ctx)),
            "sync" => ("Синхронизация и сохранение", self.sync_view(ctx)),
            "about" => (
                "Управление схемой",
                html! {<><p>{"Выберите элемент каталога и нажмите на холст. Для связи выберите два объекта по очереди."}</p><p>{"Shift добавляет к выделению. Ctrl+C и Ctrl+V копируют фрагмент. Ctrl+Z отменяет изменение. Колесо с Ctrl изменяет масштаб."}</p></>},
            ),
            _ => return html! {},
        };
        let confirmation = matches!(
            self.dialog.as_str(),
            "step" | "create" | "delete" | "deleteObjects" | "removeSheet"
        );
        let wide = !confirmation
            && !matches!(
                self.dialog.as_str(),
                "sheet" | "project" | "templates" | "about" | "personnel" | "safety"
            );
        html! {
            <dialog id="pf-modal" class={classes!("ui-dialog", wide.then_some("ui-dialog--wide"))}
                aria-labelledby="pf-title" oncancel={l.callback(|e:Event|{e.prevent_default();close_modal();Msg::CloseDialog})}>
                <header class="ui-dialog__header">
                    <h2 id="pf-title">{title}</h2>
                    <button type="button" aria-label="Закрыть диалог" onclick={close.clone()}>{"×"}</button>
                </header>
                <div class="ui-dialog__body" key={self.dialog.clone()}>{self.error_view()}{content}</div>
                if !confirmation {
                    <footer class="ui-dialog__actions"><button onclick={close}>{"Закрыть"}</button></footer>
                }
            </dialog>
        }
    }
}
