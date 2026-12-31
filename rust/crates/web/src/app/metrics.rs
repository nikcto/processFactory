use super::*;
pub(super) use pf_web::shift_csv::financial_available;
use pf_web::shift_csv::{self, metric_value, planned};
use std::borrow::Cow;
fn output_source(sheet: &Value, analysis: &Value) -> &'static str {
    if analysis.is_null() {
        "Неактуально"
    } else if sheet["testDivZeroMode"] == true {
        "Тест: 0 изделий"
    } else if sheet["shiftConfig"]["marksMode"] == "manual" {
        if analysis["effectiveValidOutput"].is_null() {
            "Факт не задан"
        } else {
            "Ручной факт"
        }
    } else if analysis["effectiveValidOutput"].is_null() {
        "Нет прогноза"
    } else {
        "Прогноз модели"
    }
}
fn jump_to(id: &'static str) -> Callback<MouseEvent> {
    Callback::from(move |_| {
        if let Some(el) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(id))
        {
            el.scroll_into_view();
            let _ = el.unchecked_into::<web_sys::HtmlElement>().focus();
        }
    })
}
fn focus_mark(minute: f64) -> Callback<MouseEvent> {
    Callback::from(move |_| {
        if let Some(row) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|doc| doc.get_element_by_id(&format!("mx-mark-{minute}")))
        {
            row.scroll_into_view();
            if let Ok(Some(input)) = row.query_selector("input")
                && let Ok(input) = input.dyn_into::<HtmlInputElement>()
            {
                let _ = input.focus();
            }
        }
    })
}
fn shift_chart(
    cfg: &Value,
    minutes: &[f64],
    marks: &[Value],
    forecast: &[Value],
    stale: bool,
) -> Html {
    let manual = cfg["marksMode"] == "manual";
    let slot = 688. / minutes.len().max(1) as f64;
    let bar = ((slot - 10.) / 2.).clamp(8., 26.);
    let center = |index: usize| 48. + slot * (index as f64 + 0.5);
    let mark_at = |minute: f64| marks.iter().find(|m| number(m, "minute") == minute);
    let plan_at = |minute: f64| shift_csv::plan_at(cfg, minute, mark_at(minute));
    let max = minutes
        .iter()
        .filter_map(|m| plan_at(*m))
        .chain(
            marks
                .iter()
                .chain(forecast)
                .filter_map(|m| m["fact"].as_f64()),
        )
        .fold(number(cfg, "targetOutput").max(1.), f64::max)
        .ceil();
    let height = |n: f64| (198. * n / max).max(if n > 0. { 3. } else { 0. });
    let line = minutes
        .iter()
        .enumerate()
        .filter_map(|(index, minute)| {
            let n = forecast.iter().find(|m| number(m, "minute") == *minute)?["fact"].as_f64()?;
            Some(format!("{},{}", center(index), 224. - 198. * n / max))
        })
        .collect::<Vec<_>>()
        .join(" ");
    html! {<>
        <svg class="mx-line-chart mx-column-chart" data-orientation="vertical" viewBox="0 0 760 264" role="img" aria-label="План и факт выпуска. Числовые значения доступны в таблице ниже.">
            {for [0.,(max*0.5).round(),max].into_iter().map(|tick|{
                let y=224.-198.*tick/max;
                html!{<g>
                    <line x1="48" y1={y.to_string()} x2="736" y2={y.to_string()} class={if tick==0.{"mx-chart-axis"}else{"mx-chart-grid"}}/>
                    <text x="40" y={(y+4.).to_string()} text-anchor="end">{tick}{if tick==max{" шт"}else{""}}</text>
                </g>}
            })}
            <line x1="48" y1="26" x2="48" y2="224" class="mx-chart-axis"/>
            {for minutes.iter().copied().enumerate().map(|(index,minute)|{
                let cx=center(index);
                let plan=plan_at(minute).filter(|_|!stale);
                let fact=mark_at(minute).and_then(|m|m["fact"].as_f64()).filter(|_|!stale);
                html!{<g class="mx-shift-col-group" onclick={focus_mark(minute)}>
                    if let Some(n)=plan {
                        <rect x={(cx-bar-2.).to_string()} y={(224.-height(n)).to_string()} width={bar.to_string()} height={height(n).to_string()} rx="2" class="mx-bar-plan"/>
                    }
                    if let Some(n)=fact {
                        <rect x={(cx+2.).to_string()} y={(224.-height(n)).to_string()} width={bar.to_string()} height={height(n).to_string()} rx="2" class={classes!("mx-bar-fact",plan.is_some_and(|p|n<p).then_some("mx-bar-lag"))}/>
                        <text x={(cx+2.+bar/2.).to_string()} y={(219.-height(n)).max(14.).to_string()} text-anchor="middle" class="mx-bar-value">{display(&json!(n))}</text>
                    }
                    <text x={cx.to_string()} y="244" text-anchor="middle">{minute}{if index+1==minutes.len(){" мин"}else{""}}</text>
                </g>}
            })}
            if manual && !stale && !line.is_empty() {<polyline points={line} fill="none" class="mx-forecast-line"/>}
        </svg>
        if stale {<p class="ui-help">{"График неактуален: завершите числовой ввод."}</p>}
        <p class="mx-chart-legend">
            <span class="mx-plan-bar-key">{"План — светлый столбец"}</span>
            <span class="mx-fact-bar-key">{if manual{"Ручной факт"}else{"Прогноз модели"}}{" — вертикальный столбец"}</span>
            <span class="mx-lag-bar-key">{"Отставание от плана"}</span>
            if manual {<span class="mx-forecast-key">{"Отдельный прогноз модели — пунктир"}</span>}
        </p>
    </>}
}
const KPIS: [(&str, &str, &str); 4] = [
    ("Выпуск годных", "/effectiveValidOutput", "шт"),
    ("ВПП первой годной единицы", "/simulatedVppSec", "с"),
    ("Себестоимость", "/finance/unitCostRub", "₽"),
    ("Прибыль", "/finance/profitRub", "₽"),
];
fn display(v: &Value) -> String {
    fmt(v).trim_end_matches(".00").replace('.', ",")
}
fn metric(a: &Value, path: &str) -> String {
    display(metric_value(a, path).unwrap_or(&Value::Null))
}
fn transfer_values(sheet: &Value, field: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    let values = items(sheet, "edges")
        .iter()
        .filter_map(|edge| match &edge[field] {
            Value::Number(_) => Some(display(&edge[field])),
            Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
            _ => None,
        })
        .filter(|value| seen.insert(value.clone()))
        .collect::<Vec<_>>();
    if values.is_empty() {
        "—".into()
    } else {
        values.join(", ")
    }
}
fn shift_forecast(s: &Value) -> Value {
    if s["shiftConfig"]["marksMode"] != "manual" {
        return Value::Null;
    }
    let mut next = s.clone();
    next["shiftConfig"]["marksMode"] = json!("auto");
    json!(pf_engine::analyze_sheet_value(&next, &now()))
}
fn shift_filename(sheet: &Value) -> String {
    let name: String = text(sheet, "name")
        .trim()
        .chars()
        .take(48)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mode = if sheet["testDivZeroMode"] == true {
        "тест-ноль"
    } else if sheet["shiftConfig"]["marksMode"] == "manual" {
        "факт"
    } else {
        "прогноз"
    };
    let stamp = now().replace(':', "-");
    format!("Смена-{name}-{mode}-{stamp}.csv")
}
fn delta(before: &Value, after: &Value, path: &str) -> String {
    let read = |v: &Value| metric_value(v, path).and_then(Value::as_f64);
    display(&json!(read(after).zip(read(before)).map(|(a, b)| a - b)))
}
impl App {
    fn metrics_data<'a>(&'a self, sheet: &'a Value) -> (Cow<'a, Value>, Cow<'a, Value>) {
        if !self.can_edit() && self.form("zero") == "on" {
            let mut preview = sheet.clone();
            preview["testDivZeroMode"] = json!(true);
            let analysis = json!(pf_engine::analyze_sheet_value(&preview, &now()));
            (Cow::Owned(preview), Cow::Owned(analysis))
        } else {
            (Cow::Borrowed(sheet), Cow::Borrowed(&self.analysis))
        }
    }
    pub(super) fn download_shift_csv(&mut self) {
        match self.export_shift_csv() {
            Ok(name) => self.status = format!("Расчёт смены выгружен: {name}"),
            Err(e) => self.error = e,
        }
    }
    fn export_shift_csv(&self) -> Result<String, String> {
        let sheet = self
            .sheet()
            .ok_or("Для выгрузки CSV выберите лист смены.")?;
        if self.recovery.is_some() {
            return Err("Перед выгрузкой расчёта восстановите иерархию проекта.".into());
        }
        if self.has_numeric_drafts() || self.editor.draft.is_object() {
            return Err("Перед выгрузкой CSV завершите ввод или отмените изменения.".into());
        }
        let (sheet, analysis) = self.metrics_data(sheet);
        if let Some(error) = items(&analysis, "errors").first() {
            return Err(format!(
                "Исправьте ошибку расчёта перед выгрузкой CSV: {}",
                text(error, "messageRu")
            ));
        }
        let data = shift_csv::export(&sheet, &analysis, &shift_forecast(&sheet))?;
        let name = shift_filename(&sheet);
        session::download_csv(&name, &data)?;
        Ok(name)
    }
    pub(super) fn local_check(&self, s: &Value) -> Html {
        let (sheet, analysis) = self.metrics_data(s);
        let (s, a) = (sheet.as_ref(), analysis.as_ref());
        let cfg = &s["shiftConfig"];
        let fresh = !self.has_numeric_drafts();
        let has_output = cfg["marksMode"] != "auto"
            || !a["simulation"].is_null()
            || s["testDivZeroMode"] == true;
        let output = a["effectiveValidOutput"]
            .as_f64()
            .filter(|_| fresh && has_output);
        let vpp = a["simulatedVppSec"]
            .as_f64()
            .filter(|_| fresh)
            .map(|v| v / 60.);
        let time = cfg["timeUnitConfirmed"] == true;
        let safe = output.is_some_and(|n| n > 0.)
            && financial_available(a)
            && a["finance"]["divisionByZero"] == false;
        let rows = [
            (
                "План выпуска",
                output.is_some_and(|v| v >= number(cfg, "targetOutput")),
                format!(
                    "{} / {} шт",
                    display(&json!(output)),
                    display(&cfg["targetOutput"])
                ),
            ),
            (
                "Лимит ВПП",
                fresh
                    && a["simulatedVppSec"]
                        .as_f64()
                        .is_some_and(|seconds| seconds <= number(cfg, "vppLimitMin") * 60.),
                format!(
                    "{} / {} мин",
                    display(&json!(vpp)),
                    display(&cfg["vppLimitMin"])
                ),
            ),
            (
                "Единицы времени",
                time,
                if time {
                    "Секунды подтверждены"
                } else {
                    "Не подтверждены"
                }
                .into(),
            ),
            (
                "Защита себестоимости",
                safe,
                if output.is_none() {
                    "Выпуск неизвестен"
                } else if output == Some(0.) {
                    "Нулевой выпуск (div/0)"
                } else if safe {
                    "Деление на ноль исключено"
                } else {
                    "Расчёт недоступен"
                }
                .into(),
            ),
        ];
        html! {<section class="mx-acceptance">
        <p>{if self.guest(){"Результат рассчитан на устройстве. Для серверного аудита войдите в команду."}else{"Серверная проверка появляется только после ответа сервера и относится к сохранённому прогону."}}</p>
        <h3>{"Текущая локальная предварительная проверка"}</h3>
        <p class="ui-help">{format!("Текущий лист: {}. {}",text(s,"name"),if fresh {"Предварительная оценка, не серверный аудит."}else{"Результат неактуален: завершите числовой ввод."})}</p>
        <div class="mx-table-region" role="region" aria-label="Четыре локальных критерия" tabindex="0"><table>
        <caption class="mx-visually-hidden">{"Критерии текущей локальной оценки"}</caption>
        <thead><tr><th scope="col">{"Критерий"}</th><th scope="col">{"Значение"}</th><th scope="col">{"Результат"}</th></tr></thead>
        <tbody>{for rows.into_iter().map(|(title,ok,detail)|html!{<tr><th scope="row">{title}</th><td>{detail}</td><td>{if ok{"Выполнен"}else{"Не выполнен / нет данных"}}</td></tr>})}</tbody>
        </table></div></section>}
    }
    pub(super) fn metrics_view(&self, ctx: &Context<Self>) -> Html {
        let l = ctx.link();
        let s = self.sheet().unwrap();
        let slice = self.form(&format!("slice/{}", text(s, "id")));
        let (sheet, analysis) = self.metrics_data(s);
        let (s, a) = (sheet.as_ref(), analysis.as_ref());
        let writable = self.can_edit();
        let zero = if writable {
            s["testDivZeroMode"] == true
        } else {
            self.form("zero") == "on"
        };
        let toggle = l.callback(move |_| {
            if writable {
                Msg::Edit(Command::SetSheet {
                    path: "/testDivZeroMode".into(),
                    value: json!(!zero),
                })
            } else {
                Msg::Field("zero".into(), if zero { "" } else { "on" }.into())
            }
        });
        let acceptance = if self.guest() {
            "guest-check"
        } else {
            "snapshots"
        };
        html! {<section class="mx-view" aria-label="Метрики и Инфоцентр"><header class="mx-header"><button onclick={l.callback(|_|Msg::Metrics(false))}>{"← К схеме"}</button><h1 class="ui-heading-workspace" data-workspace-heading="" tabindex="-1">{"Метрики и Инфоцентр"}</h1><label class="mx-header-field">{"Активный лист"}<select aria-label="Активный лист" onchange={l.callback(|e|Msg::SwitchSheet(input_value(e)))}>{for items(self.project.as_ref().unwrap(),"sheets").iter().map(|sh|html!{<option value={text(sh,"id").to_owned()} selected={sh["id"]==s["id"]}>{text(sh,"name")}</option>})}</select></label>
            <div class="mx-toolbar">
                <button class="primary" disabled={zero||self.has_numeric_drafts()} onclick={l.callback(|_|Msg::Dialog("optimizer".into()))}>{"Предложить оптимизацию"}</button>
                <details class="mx-checks">
                    <summary>{"Проверка расчёта"}</summary>
                    <div>
                        <button aria-pressed={zero.to_string()} onclick={toggle.clone()}>{"Проверить нулевой выпуск"}</button>
                        <button disabled={self.recovery.is_some()} onclick={l.callback(move|_|Msg::Dialog(acceptance.into()))}>{"Запустить прогон приёмки"}</button>
                    </div>
                </details>
            </div></header>
        <div class="mx-calculation-state">{self.sheet_bool(ctx,"Подтверждаю: время в секундах (такт и операции)","/shiftConfig/timeUnitConfirmed")}<span class="mx-source">{"Выпуск: "}{if self.has_numeric_drafts(){"неактуально"}else{output_source(s,a)}}</span><span class="ui-help">{"— нет данных · 0 — нулевое значение"}</span></div>

        if zero {<p class="ui-alert ui-alert--warning" role="status">{"Тест нулевого выпуска включён. "}{if writable {"Тест записан в текущем листе. "} else {"Изменено только локальное представление; лист не меняется. "}}<button onclick={toggle}>{"Выключить тест"}</button></p>}
        {if s["shiftConfig"]["timeUnitConfirmed"]!=true{html!{<p role="alert">{"Подтвердите секунды для оценки такта."}</p>}}else{html!{}}}
        {if a["effectiveValidOutput"].is_null(){html!{<p role="status">{"Выпуск не задан или расчёт недоступен. Неизвестное значение не заменяется нулём."}</p>}}else if a["finance"]["divisionByZero"]==true{html!{<p role="alert">{"Нулевой выпуск · себестоимость единицы недоступна (div/0)."}</p>}}else{html!{}}}
        {if self.has_numeric_drafts(){html!{<p role="status">{"Есть незавершённый числовой ввод."}</p>}}else{html!{}}}
        <details class="mx-diagnostics"><summary>{format!("Ошибки расчёта: {} · предупреждения: {}",items(a,"errors").len(),items(a,"warnings").len())}</summary>{self.diagnostics(ctx)}</details>
        <div class="mx-navigation"><div class="mx-tabs ui-tabs" role="tablist" aria-label="Разделы Метрик и Инфоцентра">{for [("summary","Сводка, БКИЗП и сравнение смен"),("shift","Прогон смены и НЗП"),("losses","Потери · 5 почему · Исикава · 8D")].into_iter().enumerate().map(|(i,(id,title))|html!{<button role="tab" id={format!("mx-tab-{i}")} tabindex={if self.tab==id{"0"}else{"-1"}} aria-controls="mx-panel" onkeydown={l.batch_callback(move|e:KeyboardEvent|{let j=match e.key().as_str(){"ArrowRight"=>(i+1)%3,"ArrowLeft"=>(i+2)%3,"Home"=>0,"End"=>2,_=>return None};e.prevent_default();if let Some(el)=web_sys::window()?.document()?.get_element_by_id(&format!("mx-tab-{j}")){let _=el.unchecked_into::<web_sys::HtmlElement>().focus();}Some(Msg::Tab(["summary","shift","losses"][j].into()))})} aria-selected={(self.tab==id).to_string()} onclick={l.callback(move|_|Msg::Tab(id.into()))} aria-label={title} data-short={["Сводка","Смена и НЗП","Потери"][i]}><span class="mx-tab-long">{title}</span></button>})}</div>
            if self.tab=="summary" {<div class="mx-jumps"><button class="ui-button--text" onclick={jump_to("mx-yamazumi")}>{"К Ямазуми"}</button><button class="ui-button--text" onclick={jump_to("mx-comparison")}>{"К сравнению"}</button></div>}
            else if !slice.is_empty() { {self.yamazumi_filter(ctx,s,a,&slice)} }
        </div>
        {self.loss_notice()}
        <div class="mx-panels" role="tabpanel" id="mx-panel">{match self.tab.as_str(){"shift"=>self.shift_tab(ctx,s,a),"losses"=>self.losses(ctx,s),_=>self.summary(ctx,s,a,&slice)}}</div></section>}
    }
    fn yamazumi_filter(&self, ctx: &Context<Self>, s: &Value, a: &Value, slice: &str) -> Html {
        let key = format!("slice/{}", text(s, "id"));
        let change = ctx
            .link()
            .callback(move |e| Msg::Field(key.clone(), input_value(e)));
        html! {<label class="mx-filter"><span>{"Срез · "}<span id="mx-slice-scope">{"только для Ямазуми в сводке"}</span></span>
            <select aria-label="Срез" aria-describedby="mx-slice-scope" onchange={change}>
                <option value="" selected={slice.is_empty()}>{"Весь процесс"}</option>
                {for items(a,"stationMetrics").iter().map(|m|html!{<option selected={m["stationId"]==slice} value={text(m,"stationId").to_owned()}>{text(m,"title")}</option>})}
            </select>
        </label>}
    }
    fn yamazumi(&self, ctx: &Context<Self>, s: &Value, a: &Value, slice: &str) -> Html {
        let stations = items(a, "stationMetrics");
        let rows = stations
            .iter()
            .filter(|m| slice.is_empty() || m["stationId"] == slice)
            .collect::<Vec<_>>();
        let stale = self.has_numeric_drafts();
        let confirmed = s["shiftConfig"]["timeUnitConfirmed"] == true;
        let load = |m: &Value| m["loadPct"].as_f64().filter(|_| confirmed && !stale);
        let peak = rows.iter().filter_map(|m| load(m)).reduce(f64::max);
        let max = (peak.unwrap_or_default().max(100.) * 1.1 / 10.).ceil() * 10.;
        let focus = |m: &Value| {
            let sheet = text(s, "id").to_owned();
            let id = text(m, "stationId").to_owned();
            ctx.link()
                .callback(move |_| Msg::Spotlight(sheet.clone(), id.clone(), id.clone()))
        };
        let blank = if stale {
            "Неактуально"
        } else if !confirmed {
            "Секунды не подтверждены"
        } else {
            "Загрузка не рассчитана"
        };
        let scope = if slice.is_empty() {
            "Все рабочие места".into()
        } else {
            format!(
                "Показан РМ: {}",
                rows.first().map_or("Не найден", |m| text(m, "title"))
            )
        };
        html! {<section id="mx-yamazumi" class="mx-card-section" tabindex="-1">
            <div class="mx-section-heading"><h2>{"Ямазуми — загрузка РМ"}</h2></div>
            {self.yamazumi_filter(ctx,s,a,slice)}
            <p class="ui-help">{scope}</p>
            <p class="ui-help">{"Загрузка к такту, %. Пунктир — такт 100 %."}</p>
            <div class="mx-yama-chart" data-orientation="vertical" role="img" aria-label={format!("Загрузка РМ, шкала от 0 до {max} процентов. Точные значения в таблице ниже.")}>
                if rows.is_empty(){<p>{"Нет рабочих мест для выбранного фильтра."}</p>}else{
                <div class="mx-yama-vertical-wrap" aria-hidden="true" style={format!("min-width:{}px",(rows.len()*88+50).max(320))}>
                    <div class="mx-yama-yaxis"><span>{format!("{max} %")}</span><span>{format!("{} %",max/2.)}</span><span>{"0 %"}</span></div>
                    <div class="mx-yama-stage">
                        <div class="pf-scale">
                        {for [0,50,100].into_iter().map(|v|html!{<div class="mx-yama-gridline" style={format!("bottom:{v}%")}/>})}
                        if peak.is_some(){<i class="mx-yama-takt-line" style={format!("bottom:{}%",10000./max)}></i>}
                        </div>
                        <div class="mx-yama-columns">
                            {for rows.iter().map(|m| html!{<div class="mx-yama-col">
                                if let Some(pct)=load(m){
                                    <div class="mx-yama-track" onclick={focus(m)} title={format!("{}: {} % к такту — нажмите для перехода к РМ",text(m,"title"),display(&m["loadPct"]))}>
                                        <span class={classes!("mx-yama-bar",(m["isOverTakt"]==true).then_some("mx-overload"))} style={format!("height:{}%",pct*100./max)}><strong>{format!("{} %",display(&m["loadPct"]))}</strong></span>
                                    </div>
                                }else{<div class="mx-yama-empty-col"><span class="ui-help">{blank}</span></div>}
                                <span class="mx-yama-col-label" title={text(m,"title").to_owned()}>{text(m,"title")}</span>
                            </div>})}
                        </div>
                    </div>
                </div>}
            </div>
            <p class="ui-help">{if confirmed&&!stale{"Горизонтальный пунктир — линия такта (100%). "}else{""}}{"Столбец или название РМ в таблице открывает объект на схеме с возвратом в анализ."}</p>
            <div class="mx-table-region" role="region" tabindex="0" aria-label="Ямазуми: значения по рабочим местам">
                <table><caption class="mx-visually-hidden">{"Точные значения загрузки рабочих мест"}</caption>
                <thead><tr>{for ["РМ","Цикл, с","К такту, %","Занятость, %"].into_iter().map(|label|html!{<th scope="col">{label}</th>})}</tr></thead>
                <tbody>{for rows.iter().map(|m|html!{<tr><th scope="row"><button class="mx-station-link ui-button--text" data-spotlight-origin={text(m,"stationId").to_owned()} onclick={focus(m)}>{text(m,"title")}</button></th>
                    <td>{if stale{"—".into()}else if m["elapsedCycleSec"].is_null(){display(&m["durationSec"])}else{display(&m["elapsedCycleSec"])}}</td>
                    <td>{display(&json!(load(m)))}</td><td>{if stale||a["simulation"].is_null(){"—".into()}else{display(&m["simulatedUtilizationPct"])}}</td></tr>})}
                    if rows.is_empty(){<tr><td colspan="4">{"Добавьте рабочие места для анализа."}</td></tr>}
                </tbody></table>
            </div>
            <p>{"Узкое место: "}<strong>{if stale{"Неактуально"}else{a["bottleneck"]["title"].as_str().unwrap_or("Не задано")}}</strong>{". "}{if stale{""}else{text(&a["bottleneck"],"reasonRu")}}</p>
            <p class="ui-help">{format!("Критический путь: {} с — нижняя оценка, не симуляционное ВПП.",if stale{"—".into()}else{display(&a["criticalPathLowerBoundSec"])})}</p>
        </section>}
    }
    fn comparison(&self, ctx: &Context<Self>, p: &Value, s: &Value, a: &Value) -> Html {
        let sheets = items(p, "sheets");
        let Some(other) = sheets.iter().find(|x| x["id"] != s["id"]) else {
            return html! {<p>{"Для сравнения создайте ещё один лист."}</p>};
        };
        let base = sheets
            .iter()
            .find(|x| x["id"] == p["compareBaselineSheetId"])
            .unwrap_or(other);
        let active_base = base["id"] == s["id"];
        let target_key = format!("comparison/{}", json!([p["id"], base["id"]]));
        let selected = self.form(&target_key);
        let target = if active_base {
            sheets
                .iter()
                .find(|x| x["id"] != base["id"] && x["id"] == selected)
                .unwrap_or(other)
        } else {
            s
        };
        let alt = json!(pf_engine::analyze_sheet_value(
            if active_base { target } else { base },
            &now()
        ));
        let current = if self.has_numeric_drafts() {
            &Value::Null
        } else {
            a
        };
        let (before, after) = if active_base {
            (current, &alt)
        } else {
            (&alt, current)
        };
        let l = ctx.link();
        let options = |id: &Value, skip_base: bool| {
            sheets.iter()
            .filter(|x| !skip_base || x["id"] != base["id"])
            .map(|x| html!{<option value={text(x,"id").to_owned()} selected={&x["id"]==id}>{text(x,"name")}</option>})
            .collect::<Html>()
        };
        html! {<>
            <div class="mx-compare-fields">
                <label class="mx-filter">{"Было: базовый лист"}
                    <select disabled={!self.can_edit()} onchange={l.callback(|e|Msg::Edit(Command::SetProject{field:"compareBaselineSheetId".into(),value:json!(input_value(e))}))}>{options(&base["id"],false)}</select>
                </label>
                <label class="mx-filter">{"Стало: лист для сравнения"}
                    <select onchange={l.callback(move|e| if active_base {Msg::Field(target_key.clone(),input_value(e))} else {Msg::SwitchSheet(input_value(e))})}>{options(&target["id"],true)}</select>
                </label>
            </div>
            <p class="ui-help">{if active_base {"«Было» — активный лист. Выбор в поле «Стало» влияет только на сравнение."} else {"«Стало» — активный лист. При выборе другого листа обновится вся сводка."}}</p>
            <div class="mx-table-region" role="region" tabindex="0" aria-label="Сравнение смен">
                <table role="table"><caption class="mx-visually-hidden">{"Сравнение двух названных листов"}</caption>
                <thead role="rowgroup"><tr role="row"><th role="columnheader" scope="col">{"Показатель"}</th>
                    <th role="columnheader" scope="col">{"Было"}<span class="mx-column-sheet">{" · "}{text(base,"name")}</span><small>{output_source(if active_base {s} else {base},before)}</small></th>
                    <th role="columnheader" scope="col">{"Стало"}<span class="mx-column-sheet">{" · "}{text(target,"name")}</span><small>{output_source(target,after)}</small></th>
                    <th role="columnheader" scope="col">{"Изменение"}</th>
                </tr></thead>
                <tbody role="rowgroup">{for KPIS.into_iter().chain([
                    ("Критический путь","/criticalPathLowerBoundSec","с"),
                    ("Простои персонала","/bzp/personnelIdlePct","%"),
                    ("НЗП без метизов","/nzp/totalQtyWithoutFasteners","шт"),
                    ("НЗП без метизов","/nzp/totalRubWithoutFasteners","₽"),
                    ("Загрузка узкого места","/bottleneck/loadPct","%")
                ]).map(|(title,path,unit)|html!{<tr role="row">
                    <th role="rowheader" scope="row">{format!("{title}, {unit}")}</th><td role="cell">{metric(before,path)}</td><td role="cell">{metric(after,path)}</td><td role="cell">{delta(before,after,path)}</td>
                </tr>})}
                {for [("Передаточные партии, шт","batchSize"),("Способы передачи","method")].into_iter().map(|(title,field)|html!{<tr role="row" class="mx-transfer-row">
                    <th role="rowheader" scope="row">{title}</th>
                    <td role="cell">{transfer_values(base,field)}</td>
                    <td role="cell">{transfer_values(target,field)}</td>
                    <td role="cell">{"—"}</td>
                </tr>})}</tbody></table>
            </div>
        </>}
    }
    fn summary(&self, ctx: &Context<Self>, s: &Value, a: &Value, slice: &str) -> Html {
        let p = self.project.as_ref().unwrap();
        let b = &a["bzp"];
        let l = ctx.link();
        let stale = self.has_numeric_drafts();
        let forecast = |path: &str| {
            if stale || a["simulation"].is_null() {
                "—".to_owned()
            } else {
                metric(a, path)
            }
        };

        let blocked =
            !self.can_edit() || self.has_numeric_drafts() || items(p, "sheets").len() >= 30;
        let source = s.clone();
        html! {<div class="mx-summary">
        <div class="mx-kpis" aria-label="Краткий итог листа">{for [("Выпуск годных","/effectiveValidOutput","шт","shift"),("ВПП первой единицы · прогноз","/simulatedVppSec","мин","time"),("НЗП без метизов","/nzp/totalQtyWithoutFasteners","шт","nzp"),("Себестоимость единицы","/finance/unitCostRub","₽","finance")].into_iter().map(|(title,path,unit,action)|html!{<button class="mx-kpi-card" onclick={l.batch_callback(move|_|match action{"finance"=>vec![Msg::Dialog("finance".into())],"time"=>{if let Some(el)=web_sys::window().and_then(|w|w.document()).and_then(|d|d.get_element_by_id("mx-yamazumi")){el.scroll_into_view();}vec![]},_=>vec![Msg::Field("shiftSection".into(),action.into()),Msg::Tab("shift".into())]})}><span>{title}</span><strong>{if stale{"—".into()}else if action=="time"{display(&json!(a["simulatedVppSec"].as_f64().map(|x|x/60.)))}else{metric(a,path)}}<small>{format!(" {unit}")}</small></strong></button>})}</div>
        <section class="mx-bkizp" aria-label="Стенд БКИЗП">{for [("Б","Безопасность",if b["safetyOk"]==true{"В норме".into()}else{"Нарушения".into()},"safety"),("К","Качество",format!("{} %",display(&b["qualityYieldPct"])),"shift"),("И","Исполнение",format!("{} / {} шт",display(&a["effectiveValidOutput"]),display(&s["shiftConfig"]["targetOutput"])),"shift"),("З","Затраты",format!("Прибыль {} ₽",metric(a,"/finance/profitRub")),"finance"),("П","Персонал",format!("Простой {} %",display(&b["personnelIdlePct"])),"personnel")].into_iter().map(|(letter,title,v,section)|html!{<details><summary><b>{letter}</b><span>{title}<strong>{if stale{"Неактуально".into()}else{v}}</strong></span></summary><div class="mx-detail-body">{match letter{
        "Б"=>html!{<>{self.sheet_number(ctx,"Несчастные случаи","/safety/accidentsCount")}{self.sheet_number(ctx,"Опасные ситуации","/safety/nearMissCount")}{for items(&s["safety"],"violations").iter().enumerate().map(|(i,v)|self.sheet_number(ctx,text(v,"title"),&format!("/safety/violations/{i}/count")))}</>},
        "К"=>html!{<>
            if s["shiftConfig"]["marksMode"]=="manual" {<p>{"Ручной годный выпуск не определяет первичные предъявления: фактическое качество неизвестно."}</p>}
            <p>{format!("Прогноз: первичный выпуск {}, брак {}, направлено на доработку {}.",forecast("/simulation/rawOutput"),forecast("/simulation/defectUnits"),forecast("/simulation/reworkUnits"))}</p>
            {self.sheet_number(ctx,"Годность в модели, %","/shiftConfig/qualityYieldPct")}
            {self.sheet_number(ctx,"Фактический брак, шт","/shiftConfig/defectUnits")}
        </>},
        "И"=>html!{<p>{format!("Выполнение заказа: {} %",if stale||a["effectiveValidOutput"].is_null(){"—".into()}else{display(&b["orderCompletionPct"])})}</p>},
        "З"=>html!{<p>{text(&a["finance"],"costScopeLabelRu")}</p>},
        _=>html!{<>
            <p>{format!("Прогноз по человеко-времени назначенных ресурсов. Простой рабочих мест: {} %.",forecast("/personnel/stationIdlePct"))}</p>
            {for [("workScore","Удовлетворённость работой, 0–10"),("teamScore","Работа команды, 0–10"),("leaderScore","Руководство, 0–10"),("idleLimitPct","Предельный простой, %")].into_iter().map(|(k,t)|self.sheet_number(ctx,t,&format!("/personnel/{k}")))}</>}}}<button onclick={l.callback(move|_|Msg::Dialog(section.into()))}>{"Параметры"}</button></div></details>})}</section>
        <div class="mx-summary-columns">{self.yamazumi(ctx,s,a,slice)}
        <section id="mx-comparison" tabindex="-1"><h2>{"Было → Стало"}</h2>{self.comparison(ctx,p,s,a)}<div class="mx-comparison-actions"><button disabled={blocked} onclick={l.callback(move|_|{Msg::Edit(Command::Variant(pf_web::duplicate_sheet(&source,uid()),None))})}>{"Дублировать для сравнения"}</button><button disabled={blocked} onclick={l.callback(|_|Msg::Edit(Command::Variant(json!(pf_domain::create_empty_sheet(uid(),"Новый лист")),None)))}>{"Новый пустой лист"}</button></div></section></div>{self.finance_table(ctx,a)}</div>}
    }
    fn shift_tab(&self, ctx: &Context<Self>, s: &Value, a: &Value) -> Html {
        let l = ctx.link();
        let cfg = &s["shiftConfig"];
        let manual = cfg["marksMode"] == "manual";
        let minutes = shift_csv::control_minutes(cfg);
        let hide = self.form("showFasteners") == "no";
        let inventory = self.form("shiftSection") == "nzp";
        let stale = self.has_numeric_drafts();
        let forecast = if inventory {
            Value::Null
        } else {
            shift_forecast(s)
        };
        let marks = if manual {
            items(s, "manualMarks")
        } else {
            items(a, "marks")
        };
        let mark_errors: Vec<_> = items(a, "errors")
            .iter()
            .filter_map(|e| {
                let path = text(e, "fieldPath").strip_prefix("manualMarks")?;
                let minute = path
                    .strip_prefix('[')
                    .and_then(|p| p.split_once(']'))
                    .and_then(|(index, _)| index.parse::<usize>().ok())
                    .and_then(|i| s["manualMarks"][i]["minute"].as_f64())
                    .unwrap_or_else(|| number(cfg, "durationMin"));
                Some((minute, text(e, "messageRu")))
            })
            .collect();
        let available = !stale
            && !items(a, "errors")
                .iter()
                .any(|e| text(e, "fieldPath").contains("nzpItems"));
        let add_key = format!("newNzp/{}", text(s, "id"));
        let name = self.form(&add_key);
        let fast_key = format!("newFast/{}", text(s, "id"));
        let clear_fast = fast_key.clone();
        let fast = self.form(&fast_key) == "yes";
        let clear = add_key.clone();
        html! {<div class="mx-shift"><div class="mx-toolbar">{for [("shift","Хронометраж"),("nzp","Запасы (НЗП)")].into_iter().map(|(id,title)|html!{<button aria-pressed={((id=="nzp")==inventory).to_string()} onclick={l.callback(move|_|Msg::Field("shiftSection".into(),id.into()))}>{title}</button>})}</div><section hidden={inventory}><div class="mx-section-heading"><h2>{"Смена — план и факт"}</h2>{self.sheet_choice(ctx,"Источник отметок","/shiftConfig/marksMode",&[("auto","Прогноз модели"),("manual","Ручной факт")])}<button class="ui-button--text" onclick={l.callback(|_|Msg::Dialog("shift".into()))}>{"Параметры смены"}</button><button disabled={self.recovery.is_some()||self.has_numeric_drafts()||self.editor.draft.is_object()||!items(a,"errors").is_empty()} onclick={l.callback(|_|Msg::ExportShiftCsv)}>{"Смена → CSV"}</button></div>
        <p>{if manual{format!("Ручной факт · заполнено {} из {} отметок. До ввода факта план и причина остаются в черновике.",minutes.iter().filter(|v|marks.iter().any(|m|number(m,"minute")==**v&&m["fact"].is_number())).count(),minutes.len())}else{"Прогноз модели по конечному запасу склада. Это не производственный замер.".into()}}</p>
        {if manual&&a["effectiveValidOutput"].is_null(){html!{<p role="alert" class="ui-alert ui-alert--warning">{format!("Ручные данные неполны или немонотонны. Заполните отметки, включая конец смены {} мин. ",number(cfg,"durationMin"))}<button class="ui-button--text" onclick={focus_mark(number(cfg,"durationMin"))}>{"К последней отметке"}</button></p>}}else{html!{}}}
        if !mark_errors.is_empty() {
            <div class="mx-mark-error-summary"><p>{"Проверьте отметки смены:"}</p>
                <ul>{for mark_errors.iter().map(|&(minute,message)|html!{<li><button class="ui-button--text" onclick={focus_mark(minute)}>{message}</button></li>})}</ul>
            </div>
        }
        {shift_chart(cfg,&minutes,marks,items(&forecast,"marks"),stale)}
        <div class="mx-table-region" role="region" tabindex="0" aria-label="Отметки смены: план, факт и причины"><table class={classes!(manual.then_some("mx-manual-marks"))}><caption class="mx-visually-hidden">{if manual{"Ручные отметки смены"}else{"Прогнозные отметки модели"}}</caption><thead><tr>{for ["Минута","План, шт",if manual{"Факт, шт"}else{"Прогноз, шт"},"Отклонение, шт","Причина"].into_iter().map(|label|html!{<th scope="col">{label}</th>})}</tr></thead><tbody>{for minutes.into_iter().map(|minute|{let pending=if manual{self.partial_mark(minute)}else{Value::Null};let m=marks.iter().find(|m|number(m,"minute")==minute).unwrap_or(&pending);let default_plan=planned(cfg,minute).unwrap_or(0.);let plan=m["plan"].as_f64().unwrap_or(default_plan);html!{<tr id={format!("mx-mark-{minute}")}><th scope="row">{minute}<span class="mx-mark-mobile-label">{" мин"}</span>{for mark_errors.iter().filter(|(at,_)|*at==minute).map(|&(_,message)|html!{<p class="ui-error">{message}</p>})}</th>{for [("plan","План"),("fact","Факт")].into_iter().map(|(key,title)|{let v=if key=="plan"{json!(plan)}else{m[key].clone()};html!{<td>{if manual{self.number_field(ctx,&format!("{title} на {minute} мин"),&format!("mark/{minute}/{key}"),&v,move|value|Command::Mark{minute,plan:default_plan,field:key,value})}else{html!{<>{if stale&&key=="fact"{"—".into()}else{display(&m[key])}}</>}}}</td>}})}<td><span class="mx-mark-mobile-label">{"Отклонение, шт: "}</span>{display(&json!(m["fact"].as_f64().zip(m["plan"].as_f64()).filter(|_|!stale).map(|(f,p)|f-p)))}</td><td>{if manual{html!{<><label class="mx-mark-reason-field"><span class="mx-mark-mobile-label">{"Причина"}</span>{self.text_input(ctx,&format!("Причина на {minute} мин"),&format!("mark/{minute}/reason"),text(m,"reason").to_owned(),None,move|value|Command::Mark{minute,plan:default_plan,field:"reason",value:json!(value)})}</label><div class="mx-reason-chips">{for ["Ожидание","Брак","Переналадка"].into_iter().map(|reason|html!{<button class="ui-button--text" disabled={!self.can_edit()} onclick={l.callback(move|_|Msg::Edit(Command::Mark{minute,plan:default_plan,field:"reason",value:json!(reason)}))}>{reason}</button>})}</div></>}}else{html!{<>{m["reason"].as_str().filter(|t|!t.is_empty()).unwrap_or("—")}</>}}}</td></tr>}})}</tbody></table></div>{if manual{html!{<details><summary>{"Числовой прогноз модели отдельно от факта"}</summary><div class="mx-table-region" tabindex="0" role="region" aria-label="Отдельный прогноз DES"><table><caption class="mx-visually-hidden">{"Прогноз модели, а не ручной факт"}</caption><thead><tr><th scope="col">{"Минута"}</th><th scope="col">{"Прогноз годных, шт"}</th></tr></thead><tbody>{for items(&forecast,"marks").iter().map(|m|html!{<tr><th scope="row">{display(&m["minute"])}</th><td>{if stale{"—".into()}else{display(&m["fact"])}}</td></tr>})}</tbody></table></div></details>}}else{html!{}}}</section>
        <section class="mx-inventory" hidden={!inventory}><h2>{"Незавершённое производство"}</h2><p>{if available{format!("Итого: {} шт · {} ₽",display(&a["nzp"]["totalQtyWithoutFasteners"]),display(&a["nzp"]["totalRubWithoutFasteners"]))}else{"Итог НЗП недоступен: проверьте позиции.".into()}}</p><p>{"Без метизов. Фильтр меняет только список."}</p><label class="checkbox"><input type="checkbox" checked={!hide} onchange={l.callback(move|_|Msg::Field("showFasteners".into(),if hide{"yes"}else{"no"}.into()))}/>{"Показывать метизы"}</label>
        <div class="mx-table-region" role="region" aria-label="Бланк НЗП" tabindex="0"><table class="mx-inventory-table"><caption class="mx-visually-hidden">{"Позиции НЗП, цены, количество и включение в итог"}</caption>
        <thead><tr>{for ["Позиция","Цена, ₽/шт","Начало, шт","Конец, шт","Сумма, ₽","Доля, %","Учёт и действие"].into_iter().map(|t|html!{<th scope="col">{t}</th>})}</tr></thead><tbody>
        {for items(s,"nzpItems").iter().enumerate().filter(|(_,n)|!hide||n["isFastener"]!=true).map(|(i,n)|{let id=text(n,"id").to_owned();let title=text(n,"name");let row=items(&a["nzp"],"items").iter().find(|r|r["id"]==n["id"]).unwrap_or(&Value::Null);html!{<tr key={text(n,"id").to_owned()}><th scope="row">{self.sheet_text(ctx,&format!("Название позиции {title}"),&format!("/nzpItems/{i}/name"))}</th>
          {for [("Цена, ₽/шт","priceRub"),("Начало, шт","qtyStart"),("Конец, шт","qtyEnd")].into_iter().map(|(t,k)|html!{<td>{self.sheet_number(ctx,&format!("{t}: {title}"),&format!("/nzpItems/{i}/{k}"))}</td>})}
          {for [("Сумма, ₽","rowTotalRub"),("Доля, %","sharePct")].into_iter().map(|(t,k)|html!{<td><span class="mx-cell-label">{format!("{t}: ")}</span>{if available{display(&row[k])}else{"—".into()}}</td>})}
          <td>{self.sheet_bool(ctx,if n["isFastener"]==true{"Метизы · не входит"}else{"Входит"},&format!("/nzpItems/{i}/isFastener"))}<button aria-label={format!("Удалить позицию {title}")} disabled={!self.can_edit()||stale} onclick={l.batch_callback(move|_|web_sys::window()?.confirm_with_message("Удалить позицию? Действие можно отменить.").ok()?.then(||Msg::Edit(Command::DeleteNzp(id.clone()))))}>{"Удалить"}</button></td></tr>}})}
        {if items(s,"nzpItems").is_empty(){html!{<tr><td colspan="7">{"Позиции не добавлены. Внесите фактические запасы с бланка."}</td></tr>}}else if hide&&items(s,"nzpItems").iter().all(|v|v["isFastener"]==true){html!{<tr><td colspan="7">{"Все позиции скрыты фильтром метизов. Итог не изменился."}</td></tr>}}else{html!{}}}
        </tbody></table></div>
        <form class="rust-fields" onsubmit={l.batch_callback(move|e:SubmitEvent|{e.prevent_default();let name=name.trim();if name.is_empty(){return vec![];}vec![Msg::Edit(Command::AddNzp(json!({"id":uid(),"name":name,"priceRub":0,"qtyStart":0,"qtyEnd":0,"isFastener":fast}))),Msg::Field(clear.clone(),String::new()),Msg::Field(clear_fast.clone(),String::new())]})}><label class="field">{"Новая позиция"}<input required=true maxlength="200" disabled={!self.can_edit()} value={self.form(&add_key)} oninput={l.callback(move|e:InputEvent|Msg::Field(add_key.clone(),e.target_unchecked_into::<HtmlInputElement>().value()))}/></label><label class="checkbox"><input type="checkbox" disabled={!self.can_edit()} checked={fast} onchange={l.callback(move|_|Msg::Field(fast_key.clone(),if fast{""}else{"yes"}.into()))}/>{"Метизы"}</label><button disabled={!self.can_edit()||stale}>{"Добавить позицию"}</button></form><h3>{"Доля в стоимости НЗП · Без метизов"}</h3>{Self::inventory_chart(a,available)}</section></div>}
    }
    fn inventory_chart(a: &Value, available: bool) -> Html {
        if !available {
            return html! {<p class="ui-help">{"Доли не показаны: нет актуального расчёта."}</p>};
        }
        let mut rows = items(&a["nzp"], "items")
            .iter()
            .filter(|r| r["includedInTotal"] == true)
            .peekable();
        if rows.peek().is_none() {
            return html! {<p class="ui-help">{"Нет включённых позиций НЗП для построения диаграммы."}</p>};
        }
        html! {<div class="mx-nzp-chart" data-orientation="vertical" role="img" aria-label="Доля позиций в стоимости НЗП без метизов">
        <div class="mx-nzp-yaxis" aria-hidden="true">{for [100,50,0].map(|n|html!{<span>{format!("{n} %")}</span>})}</div>
        <div class="mx-nzp-stage">{for [100,50,0].map(|n|html!{<div class="mx-yama-gridline" style={format!("bottom:{n}%")} aria-hidden="true"/>})}
        <div class="mx-nzp-columns">{for rows.map(|r|{
            let pct=number(r,"sharePct");let height=if pct>0.{pct.clamp(2.,100.)}else{0.};
            let name=text(r,"name");let share=format!("{} %",display(&r["sharePct"]));let cost=format!("{} ₽",display(&r["rowTotalRub"]));
            html!{<div class="mx-nzp-col" key={text(r,"id").to_owned()}><div class="mx-nzp-col-track" aria-hidden="true" title={format!("{name}: {share} ({cost})")}><span class="mx-nzp-col-bar" style={format!("height:{height}%")}><strong>{share}</strong></span></div><span class="mx-nzp-col-label" title={name.to_owned()}>{name}</span><small class="mx-nzp-col-sum">{cost}</small></div>}
        })}</div></div></div>}
    }

    pub(super) fn optimize(&mut self, ctx: &Context<Self>, kind: String) {
        let current = kind.starts_with("current:");
        let kind = kind.trim_start_matches("current:");
        if !self.can_edit() || self.has_numeric_drafts() || self.form("zero") == "on" {
            return;
        }
        let Some(s) = self.sheet() else { return };
        if self.form("confirmed") != format!("{kind}:{s}") {
            return;
        }
        if current
            && !web_sys::window().is_some_and(|w| {
                w.confirm_with_message(
                    "Применить оптимизацию к текущему листу? Действие можно отменить.",
                )
                .unwrap_or(false)
            })
        {
            return;
        }
        let result = serde_json::from_value::<pf_domain::ProcessSheet>(s.clone())
            .map_err(|e| e.to_string())
            .and_then(|s| {
                if current {
                    return pf_engine::propose_optimizations(&s)
                        .into_iter()
                        .find(|p| p.id == kind && p.applicable)
                        .map(|p| p.proposed_sheet)
                        .ok_or_else(|| "Предложение недоступно.".to_owned());
                }
                pf_engine::apply_optimization_proposal(
                    &s,
                    kind,
                    &uid(),
                    &format!("{} — улучшение", s.name),
                )
            });
        match result {
            Ok(next) => {
                let cmd = if current {
                    Command::SetSheet {
                        path: String::new(),
                        value: json!(next),
                    }
                } else {
                    Command::Variant(json!(next), None)
                };
                if self.edit(ctx, cmd) {
                    self.form.remove("confirmed");
                    self.dialog.clear();
                    self.tab = "summary".into();
                    self.selected.clear();
                    self.loss = None;
                }
            }
            Err(e) => self.error = e,
        }
    }
    pub(super) fn optimizer(&self, ctx: &Context<Self>, s: &Value) -> Html {
        let l = ctx.link();
        let Some(proposals) = serde_json::from_value::<pf_domain::ProcessSheet>(s.clone())
            .ok()
            .map(|s| pf_engine::propose_optimizations(&s))
        else {
            return html! {<p>{"Проверьте исходные данные листа."}</p>};
        };
        let selected = self.form("proposal");
        let Some(active) = proposals
            .iter()
            .find(|p| p.id == selected)
            .or_else(|| proposals.iter().find(|p| p.applicable))
            .or_else(|| proposals.first())
        else {
            return html! {<p>{"Для этого листа нет предложений."}</p>};
        };
        let id = active.id.clone();
        let a = json!(active.before);
        let b = json!(active.after);
        let token = format!("{id}:{s}");
        let checked = self.form("confirmed") == token;
        let disabled = !active.applicable || !self.can_edit() || self.has_numeric_drafts();
        let current = format!("current:{id}");
        let limit = self
            .project
            .as_ref()
            .is_some_and(|p| items(p, "sheets").len() >= 30);
        html! {<div class="mx-optimizer"><label class="field">{"Предложение"}<select onchange={l.batch_callback(|e|vec![Msg::Field("proposal".into(),input_value(e)),Msg::Field("confirmed".into(),String::new())])}>{for proposals.iter().map(|p|html!{<option value={p.id.clone()} selected={p.id==id}>{&p.title_ru}</option>})}</select></label><p>{&active.description_ru}</p><ul>{for active.preconditions_ru.iter().chain(&active.warnings_ru).map(|t|html!{<li>{t}</li>})}</ul><section class="table-scroll" aria-label="Предпросмотр оптимизации Было Стало"><table><thead><tr><th>{"Показатель"}</th><th>{"До"}</th><th>{"После"}</th><th>{"Изменение"}</th></tr></thead><tbody>{for [("Годный выпуск, шт","effectiveValidOutput"),("Критический путь (нижняя оценка), с","criticalPathLowerBoundSec"),("Число рабочих мест","stationCount"),("ВПП первой годной единицы","simulatedVppSec"),("Загрузка узкого места, %","bottleneckLoadPct"),("Себестоимость, ₽","unitCostRub"),("Прибыль, ₽","profitRub")].into_iter().map(|(t,k)|html!{<tr><th>{t}</th><td>{display(&a[k])}</td><td>{display(&b[k])}</td><td>{delta(&a,&b,&format!("/{k}"))}</td></tr>})}<tr><th>{"Узкое место"}</th><td>{a["bottleneckTitle"].as_str().unwrap_or("—")}</td><td>{b["bottleneckTitle"].as_str().unwrap_or("—")}</td><td>{"—"}</td></tr></tbody></table><h3>{"Состав изменений"}</h3>{for active.proposed_sheet.edges.iter().filter_map(|e|{let old=items(s,"edges").iter().find(|x|x["id"]==e.id)?;let new=json!(e);(old["batchSize"].as_f64()!=new["batchSize"].as_f64()).then(||html!{<p>{format!("Переход {}: партия {} → {} шт",e.id,display(&old["batchSize"]),display(&new["batchSize"]))}</p>})})}{for active.moved_steps.iter().map(|m|html!{<p>{format!("{} · {} → {}",m.step_title,m.from_station_code,m.to_station_code)}</p>})}</section><label class="checkbox"><input type="checkbox" disabled={disabled} checked={checked} onchange={l.callback(move|_:Event|Msg::Field("confirmed".into(),if checked{String::new()}else{token.clone()}))}/>{"Подтверждаю технологическую выполнимость и проверку условий предложения"}</label><button class="primary" disabled={disabled||!checked||limit} onclick={l.callback(move|_|Msg::ApplyOptimization(id.clone()))}>{"Создать новый лист"}</button><button disabled={disabled||!checked} onclick={l.callback(move|_|Msg::ApplyOptimization(current.clone()))}>{"Применить к текущему листу"}</button></div>}
    }
}
