use super::*;
use pf_domain::{EdgeBufferHistory as History, EdgeBufferState as Buffer};
use serde::Deserialize;
use std::collections::BTreeSet;
use wasm_bindgen::closure::Closure;
use web_sys::{Element, ResizeObserver};

struct LayoutWatch {
    observer: ResizeObserver,
    _handler: Closure<dyn FnMut()>,
}
impl Drop for LayoutWatch {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

#[derive(Clone, Copy)]
struct Box2D {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}
impl Box2D {
    fn measure(el: &Element) -> Self {
        let r = el.get_bounding_client_rect();
        Self {
            x: r.left(),
            y: r.top(),
            w: r.width(),
            h: r.height(),
        }
    }
    fn fits(self, viewport: Self, reserved: &[Self]) -> bool {
        self.x >= viewport.x + 8.
            && self.y >= viewport.y + 8.
            && self.x + self.w <= viewport.x + viewport.w - 8.
            && self.y + self.h <= viewport.y + viewport.h - 8.
            && reserved.iter().all(|b| {
                self.x >= b.x + b.w + 3.
                    || self.y >= b.y + b.h + 3.
                    || self.x + self.w + 3. <= b.x
                    || self.y + self.h + 3. <= b.y
            })
    }
}

fn place_label(
    anchor: Box2D,
    w: f64,
    h: f64,
    viewport: Box2D,
    reserved: &[Box2D],
) -> Option<(Box2D, f64, f64)> {
    let (x, y) = (anchor.x, anchor.y);
    // A full label step can jump from overlapping a node straight past
    // the canvas edge. Probe midway too, keeping the same maximum reach.
    for step in 0..=6 {
        let band = f64::from(step) / 2.;
        let v = 9. + band * (h + 8.);
        let u = 9. + band * (w + 8.);
        for (dx, dy) in [(0., v), (0., -v), (u, 0.), (-u, 0.)] {
            let leader = Box2D {
                x: x + dx.min(0.),
                y: y + dy.min(0.),
                w: dx.abs().max(1.),
                h: dy.abs().max(1.),
            };
            let b = Box2D {
                x: x + dx
                    + if dx == 0. {
                        -w / 2.
                    } else if dx < 0. {
                        -w
                    } else {
                        0.
                    },
                y: y + dy
                    + if dy == 0. {
                        -h / 2.
                    } else if dy < 0. {
                        -h
                    } else {
                        0.
                    },
                w,
                h,
            };
            if b.fits(viewport, reserved) && leader.fits(viewport, reserved) {
                return Some((b, dx, dy));
            }
        }
    }
    None
}
fn all(root: &Element, selector: &str) -> Vec<Element> {
    let Ok(nodes) = root.query_selector_all(selector) else {
        return vec![];
    };
    (0..nodes.length())
        .filter_map(|i| nodes.item(i)?.dyn_into().ok())
        .collect()
}
fn attr(el: &Element, key: &str, value: f64) {
    let _ = el.set_attribute(key, &value.to_string());
}

const OBSTACLES: &str = ".rust-node,.diagram-node,.diagram-sticky,.hierarchy-port,.kpsc-annotation,.kpsc-wip,.rust-edge>text,.canvas-controls,.map-problem-marker";
fn layout_queues(root: &Element, coverage: &Element) {
    let Ok(Some(svg)) = root.query_selector(".process-canvas") else {
        return;
    };
    let labels = all(&svg, ".queue-label");
    for el in all(&svg, ".queue-label text") {
        let _ = el.remove_attribute("transform");
    }
    let viewport = Box2D::measure(&svg);
    let mut reserved: Vec<_> = all(root, OBSTACLES)
        .iter()
        .map(Box2D::measure)
        .filter(|r| r.w > 0. && r.h > 0.)
        .collect();
    let measured: Vec<_> = labels
        .iter()
        .filter_map(|g| {
            let get = |selector: &str| g.query_selector(selector).ok().flatten();
            let anchor = Box2D::measure(&get(".queue-unit")?);
            let text = get("text")?;
            let size = Box2D::measure(&text);
            let title = g
                .parent_element()?
                .query_selector(":scope > text")
                .ok()
                .flatten();
            let title_top = title.as_ref().map(|el| Box2D::measure(el).y);
            Some((
                g,
                anchor,
                text,
                size,
                get("rect")?,
                get(".queue-leader")?,
                title_top,
            ))
        })
        .collect();
    let mut count = 0;
    let mut seen = BTreeSet::new();
    for (g, anchor, text, size, rect, line, title_top) in measured {
        let scale = anchor.w / 16.;
        let id = g.get_attribute("data-queue-edge").unwrap_or_default();
        // If the edge is low in the viewport, attach above its own caption.
        // The leader must not cut through the caption or another obstacle.
        let placement = |y| {
            place_label(
                Box2D { y, ..anchor },
                size.w + 12. * scale,
                size.h + 8. * scale,
                viewport,
                &reserved,
            )
            .map(|(b, dx, dy)| (b, dx, dy, y - anchor.y))
        };
        if scale > 0.
            && size.w > 0.
            && size.h > 0.
            && !seen.contains(&id)
            && let Some((b, dx, dy, offset)) =
                placement(anchor.y).or_else(|| title_top.and_then(|y| placement(y - 5.)))
        {
            let x = (b.x - anchor.x) / scale;
            let y = (b.y - anchor.y) / scale;
            attr(&rect, "x", x);
            attr(&rect, "y", y);
            attr(&rect, "width", b.w / scale);
            attr(&rect, "height", b.h / scale);
            attr(&line, "x2", dx / scale);
            attr(&line, "y1", offset / scale);
            attr(&line, "y2", (offset + dy) / scale);
            let _ = text.set_attribute(
                "transform",
                &format!(
                    "translate({} {})",
                    (b.x - size.x) / scale + 6.,
                    (b.y - size.y) / scale + 4.
                ),
            );
            let _ = g.class_list().add_1("buffer-annotation");
            let _ = g.set_attribute("data-buffer-edge-id", &id);
            seen.insert(id);
            reserved.push(b);
            count += 1;
        } else {
            let _ = g.class_list().remove_1("buffer-annotation");
            let _ = g.remove_attribute("data-buffer-edge-id");
        }
    }
    let total = coverage.get_attribute("data-total").unwrap_or_default();
    coverage.set_text_content(Some(&format!(
        "На карте {count} из {total} подписей. Все значения — в таблице очередей"
    )));
    if let Some(doc) = root.owner_document()
        && let Some(hint) = doc.get_element_by_id("queue-overflow")
        && let Ok(Some(region)) = doc.query_selector(".buffer-playback-table-region")
    {
        if region.scroll_width() > region.client_width() {
            let _ = hint.remove_attribute("hidden");
        } else {
            let _ = hint.set_attribute("hidden", "");
        }
    }
}

#[derive(Default)]
pub(super) struct PlaybackState {
    watch: Option<LayoutWatch>,
    scope: String,
    pub(super) open: bool,
    time: f64,
    draft: String,
    invalid: bool,
    source: Option<Timeline>,
    rows: Vec<(String, Buffer)>,
    notice: (&'static str, &'static str),
}
struct Timeline {
    history: History,
    horizon: f64,
    events: Vec<f64>,
}
pub enum PlaybackMsg {
    Toggle,
    Draft(String),
    Commit,
    Cancel,
    Seek(f64),
}
const FAILED: (&str, &str) = (
    "Ошибка источника",
    "Не удалось показать очереди этого расчёта",
);
fn restore_focus(event: Event) {
    let details = event.target_unchecked_into::<web_sys::Element>();
    if details.has_attribute("open") {
        return;
    }
    let Some(active) = details
        .owner_document()
        .and_then(|doc| doc.active_element())
    else {
        return;
    };
    if details.contains(Some(&active))
        && let Ok(Some(summary)) = details.query_selector("summary")
    {
        let _ = summary.unchecked_into::<web_sys::HtmlElement>().focus();
    }
}
fn seconds(time: f64) -> String {
    let raw: String = js_sys::Number::from(time)
        .to_string_with_radix(10)
        .map(String::from)
        .unwrap_or_else(|_| time.to_string());
    raw.replace('.', ",")
}
fn rows(sheet: &Value, states: Vec<Buffer>) -> Option<Vec<(String, Buffer)>> {
    let mut by_id = BTreeMap::new();
    for state in states {
        if [state.ready_qty, state.in_transit_qty, state.received_qty]
            .iter()
            .any(|n| n.fract() != 0. || !(0.0..=9_007_199_254_740_991.).contains(n))
            || by_id.insert(state.edge_id.clone(), state).is_some()
        {
            return None;
        }
    }
    let mut names = BTreeMap::new();
    for g in items(sheet, "groups") {
        names.insert(
            text(g, "id"),
            format!("{} · {}", text(g, "code"), text(g, "title")),
        );
    }
    for n in items(sheet, "nodes").iter().filter(|n| n["kind"] != "ref") {
        names.insert(text(n, "id"), text(n, "title").to_owned());
    }
    let mut totals = BTreeMap::new();
    let mut edges = vec![];
    for e in items(sheet, "edges") {
        if let Some(state) = by_id.remove(text(e, "id")) {
            let pair = (text(e, "from"), text(e, "to"));
            let count = totals.entry(pair).or_insert(0usize);
            *count += 1;
            edges.push((pair, *count, state));
        }
    }
    if !by_id.is_empty() {
        return None;
    }
    edges
        .into_iter()
        .map(|(pair, index, state)| {
            let mut label = format!("{} → {}", names.get(pair.0)?, names.get(pair.1)?);
            if totals[&pair] > 1 {
                label.push_str(&format!(" · переход {index}"));
            }
            Some((label, state))
        })
        .collect()
}
impl PlaybackState {
    fn seek(&mut self, sheet: &Value, time: f64) {
        let Some(source) = &self.source else { return };
        if !(0.0..=source.horizon).contains(&time) {
            self.invalid = true;
            return;
        }
        let values = match &source.history {
            History::Available { .. } => {
                pf_engine::edge_buffers_at(&source.history, time, source.horizon)
                    .ok()
                    .flatten()
            }
            History::NotRecorded { final_state, .. }
            | History::LimitExceeded { final_state, .. } => Some(final_state.clone()),
        };
        if let Some(slice) = values.and_then(|v| rows(sheet, v)) {
            self.rows = slice;
            self.time = time;
            self.draft = seconds(time);
            self.invalid = false;
        } else {
            self.source = None;
            self.notice = FAILED;
            self.rows.clear();
        }
    }
    fn refresh(&mut self, sheet: &Value, analysis: &Value) {
        self.source = None;
        self.rows.clear();
        let meta = &analysis["calculationMetadata"];
        let sim = &analysis["simulation"];
        let raw = &sim["edgeBufferHistory"];
        if meta["schemaVersion"] != sheet["schemaVersion"]
            || meta["inputHash"]
                != pf_engine::compute_input_hash_value(sheet, text(meta, "engineVersion"))
        {
            self.notice = ("Расчёт обновляется", "Расчёт обновляется");
            return;
        }
        if analysis["isValid"] != true || sim.is_null() {
            self.notice = (
                "Очереди недоступны",
                "Очереди недоступны: завершите данные и проверьте диагностику",
            );
            return;
        }
        if raw.is_null() {
            self.notice = ("История не сохранена", "История очередей не сохранена");
            return;
        }
        self.notice = FAILED;
        let Some(horizon) = sim["horizonSec"]
            .as_f64()
            .filter(|h| h.is_finite() && *h >= 0.)
        else {
            return;
        };
        if raw["timelineVersion"] != 1 || raw["source"] != "simulation" {
            return;
        }
        let Ok(history) = History::deserialize(raw) else {
            return;
        };
        let mut events = vec![];
        self.notice = match &history {
            History::Available { changes, .. } => {
                events.extend(changes.iter().map(|c| c.time_sec));
                if !events.is_sorted() || events.iter().any(|t| !(0.0..=horizon).contains(t)) {
                    return;
                }
                events.dedup();
                ("", "")
            }
            History::NotRecorded { .. } => (
                "Только конец расчёта",
                "История очередей не сохранена. Доступно только состояние на конец расчёта",
            ),
            History::LimitExceeded { .. } => (
                "Лимит истории",
                "История очередей недоступна: превышен лимит изменений. Доступно состояние на конец расчёта",
            ),
        };
        let time = if matches!(history, History::Available { .. }) {
            self.time
        } else {
            horizon
        };
        self.source = Some(Timeline {
            history,
            horizon,
            events,
        });
        self.seek(sheet, time);
    }
}

impl App {
    pub(super) fn buffer_label(&self, b: &Buffer, x: f64, y: f64) -> Html {
        let label = self
            .playback_state
            .rows
            .iter()
            .find(|(_, row)| row.edge_id == b.edge_id)
            .map(|(name, _)| name.as_str())
            .unwrap_or("");
        html! {<g class="queue-label" role="img" data-queue-edge={b.edge_id.clone()}
            transform={format!("translate({x} {}) scale({})",y-18.,1./self.zoom)}
            aria-label={format!("Очереди на переходе {label}, время {} с. Перед операцией {}, готово к отправке {}, в пути {}. Модельный прогноз",seconds(self.playback_state.time),b.received_qty,b.ready_qty,b.in_transit_qty)}>
            <line class="queue-unit" x2="16" y2="16" visibility="hidden"/>
            <line class="queue-leader"/>
            <rect rx="4"/>
            <text>
                <tspan x="0" dy="0">{format!("Перед: {}", b.received_qty)}</tspan>
                <tspan x="0" dy="1.5em">{format!("Готово: {}", b.ready_qty)}</tspan>
                <tspan x="0" dy="1.5em">{format!("В пути: {}", b.in_transit_qty)}</tspan>
            </text>
        </g>}
    }
    pub(super) fn render_playback(&mut self) {
        self.playback_state.watch = None;
        if !self.playback_state.open {
            return;
        }
        let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        if let Ok(Some(panel)) = doc.query_selector("details.buffer-playback[open]")
            && panel.get_attribute("open").as_deref() != Some("")
        {
            let _ = panel.set_attribute("open", "");
        }
        let Some(coverage) = doc.get_element_by_id("queue-coverage") else {
            return;
        };
        let Ok(Some(root)) = doc.query_selector(".canvas-area") else {
            return;
        };
        layout_queues(&root, &coverage);
        let canvas = root.clone();
        let handler = Closure::<dyn FnMut()>::new(move || layout_queues(&canvas, &coverage));
        if let Ok(observer) = ResizeObserver::new(handler.as_ref().unchecked_ref()) {
            for el in all(
                &root,
                &format!(".process-canvas,.queue-label text,{OBSTACLES}"),
            ) {
                observer.observe(&el);
            }
            if let Ok(Some(el)) = doc.query_selector(".buffer-playback-table-region") {
                observer.observe(&el);
            }
            self.playback_state.watch = Some(LayoutWatch {
                observer,
                _handler: handler,
            });
        }
    }
    pub(super) fn refresh_playback(&mut self) {
        let Some(sheet) = self.project.as_ref().and_then(active_sheet) else {
            self.playback_state = Default::default();
            return;
        };
        let meta = &self.analysis["calculationMetadata"];
        let scope = json!([
            self.owner,
            self.project.as_ref().map(|p| text(p, "id")),
            sheet["id"],
            meta["inputHash"],
            meta["engineVersion"]
        ])
        .to_string();
        let state = &mut self.playback_state;
        if state.scope != scope {
            *state = PlaybackState {
                scope,
                ..Default::default()
            };
        }
        state.refresh(sheet, &self.analysis);
    }
    pub(super) fn update_playback(&mut self, _ctx: &Context<Self>, msg: PlaybackMsg) -> bool {
        let Some(sheet) = self.project.as_ref().and_then(active_sheet) else {
            return false;
        };
        let state = &mut self.playback_state;
        match msg {
            PlaybackMsg::Toggle => state.open = !state.open,
            PlaybackMsg::Draft(v) => {
                state.draft = v;
                state.invalid = false;
            }
            PlaybackMsg::Cancel => {
                state.draft = seconds(state.time);
                state.invalid = false;
            }
            PlaybackMsg::Commit => state.seek(
                sheet,
                state
                    .draft
                    .trim()
                    .replace(',', ".")
                    .parse()
                    .unwrap_or(f64::NAN),
            ),
            PlaybackMsg::Seek(time) => state.seek(sheet, time),
        }
        true
    }
    pub(super) fn buffers(&self) -> Vec<Buffer> {
        if self.playback_state.open && !self.has_numeric_drafts() {
            self.playback_state
                .rows
                .iter()
                .map(|(_, b)| b.clone())
                .collect()
        } else {
            vec![]
        }
    }
    fn time_controls(&self, ctx: &Context<Self>, source: &Timeline) -> Html {
        use PlaybackMsg::*;
        let state = &self.playback_state;
        let horizon = source.horizon;
        if horizon == 0. {
            return html! {<p>{"Единственный момент: 0 с"}</p>};
        }
        let time = state.time;
        let prev = source
            .events
            .partition_point(|t| *t < time)
            .checked_sub(1)
            .map(|i| source.events[i]);
        let next = source
            .events
            .get(source.events.partition_point(|t| *t <= time))
            .copied();
        let l = ctx.link();
        let button = |title: &'static str, label: &'static str, target: Option<f64>| {
            html! {
                <button type="button" aria-label={label} title={target.map(|t|format!("{label}: {} с",seconds(t)))} disabled={target.is_none()} onclick={l.batch_callback(move |_|target.map(|t|Msg::Playback(Seek(t))))}>{title}</button>
            }
        };
        html! {<>
            <div class="buffer-playback-time">
                <label for="queue-time">{"Время модели, с"}
                    <input id="queue-time" inputmode="decimal" type="text" value={state.draft.clone()} aria-invalid={state.invalid.to_string()}
                        aria-describedby={if state.invalid{"queue-error"}else{"queue-horizon"}}
                        oninput={l.callback(|e:InputEvent|Msg::Playback(Draft(e.target_unchecked_into::<HtmlInputElement>().value())))}
                        onblur={l.callback(|_|Msg::Playback(Commit))}
                        onkeydown={l.batch_callback(|e:KeyboardEvent|{let msg=match e.key().as_str(){"Enter"=>Commit,"Escape"=>Cancel,_=>return None};e.prevent_default();Some(Msg::Playback(msg))})}/>
                </label>
                <span id="queue-horizon">{format!("из {} с",seconds(horizon))}</span>
                <label class="buffer-playback-range" for="queue-range">{"Выбрать время модели"}
                    <input id="queue-range" type="range" min="0" max={horizon.to_string()} step="any" value={time.to_string()}
                        aria-valuetext={format!("{} секунд из {}, модельный прогноз",seconds(time),seconds(horizon))}
                        oninput={l.callback(|e:InputEvent|Msg::Playback(Seek(e.target_unchecked_into::<HtmlInputElement>().value_as_number())))}
                        onkeydown={l.batch_callback(move |e:KeyboardEvent|{let t=match e.key().as_str(){"Home"=>0.,"End"=>horizon,_=>return None};e.prevent_default();Some(Msg::Playback(Seek(t)))})}/>
                </label>
            </div>
            if state.invalid {<p class="error-text" id="queue-error" role="alert">{format!("Введите время от 0 до {} с",seconds(horizon))}</p>}
            <div class="buffer-playback-navigation" role="group" aria-label="Переход по времени модели">
                {button("В начало","В начало",(time!=0.).then_some(0.))}
                {button("Пред. событие","Предыдущее время события",prev)}
                {button("След. событие","Следующее время события",next)}
                {button("В конец","В конец",(time!=horizon).then_some(horizon))}
            </div>
            if prev.is_none()||next.is_none(){<p class="buffer-playback-hint">{if prev.is_none(){"Ранее событий нет. "}else{""}}{if next.is_none(){"Позднее событий нет."}else{""}}</p>}
        </>}
    }
    fn buffer_table(&self, s: &Value, final_only: bool) -> Html {
        let state = &self.playback_state;
        let count = state.rows.len();
        let refs: BTreeSet<_> = items(s, "nodes")
            .iter()
            .filter(|n| n["kind"] == "ref")
            .map(|n| text(n, "id"))
            .collect();
        let nav = items(s, "edges")
            .iter()
            .any(|e| refs.contains(text(e, "from")) || refs.contains(text(e, "to")));
        let time = seconds(state.time);
        html! {<>
            <p class="buffer-playback-applied" aria-live="polite">{format!("{}: {time} с",if final_only{"Конец расчёта"}else{"Выбранный момент"})}</p>
            <p>{"Перед — перед операцией; готово — готово к отправке; в пути — транспортируется."}</p>
            <p class="buffer-playback-hint">{"Условные единицы данного перехода. Количества разных переходов не складываются в выпуск или денежный НЗП"}</p>
            <p id="queue-coverage" data-total={count.to_string()}></p>
            if nav {<p>{"Навигационные связи не участвуют в DES."}</p>}
            <details class="buffer-playback-table" ontoggle={Callback::from(restore_focus)}>
                <summary>{format!("Таблица очередей · {count} переходов")}</summary>
                <div class="buffer-playback-table-region" role="region" aria-label="Таблица очередей" tabindex="0">
                    <table><caption>{format!("Буферы на {}: {time} с",if final_only{"конец расчёта"}else{"выбранный момент"})}</caption>
                        <thead><tr>{for ["Переход","Перед операцией","Готово к отправке","В пути"].into_iter().map(|t|html!{<th scope="col">{t}</th>})}</tr></thead>
                        <tbody>{for state.rows.iter().map(|(label,b)|html!{<tr key={b.edge_id.clone()} data-buffer-row={b.edge_id.clone()}>
                            <th scope="row">{label}<span class="sr-only">{format!(". ID перехода: {}",b.edge_id)}</span></th>
                            <td>{b.received_qty}</td><td>{b.ready_qty}</td><td>{b.in_transit_qty}</td>
                        </tr>})}</tbody>
                    </table>
                </div>
                <p id="queue-overflow" class="buffer-playback-hint" hidden=true>{"Таблица прокручивается по горизонтали"}</p>
            </details>
        </>}
    }
    pub(super) fn playback(&self, ctx: &Context<Self>, s: &Value) -> Html {
        let state = &self.playback_state;
        let paused = self.has_numeric_drafts();
        let (short, message) = if paused {
            (
                "Завершите ввод",
                "Очереди приостановлены: завершите ввод или отмените его клавишей Escape",
            )
        } else {
            state.notice
        };
        html! {<details class="buffer-playback" open={state.open} ontoggle={Callback::from(restore_focus)} onkeydown={Callback::from(|e:KeyboardEvent|e.stop_propagation())}>
            <summary onclick={ctx.link().callback(|e:MouseEvent|{e.prevent_default();Msg::Playback(PlaybackMsg::Toggle)})}>
                <span>{"Очереди DES"}</span>if !short.is_empty(){<span class="buffer-playback-state">{short}</span>}else if let Some(source)=&state.source{<span class="buffer-playback-state">{format!("{} / {} с",seconds(state.time),seconds(source.horizon))}</span>}
            </summary>
            if state.open {<div class="buffer-playback-content">
                <p class="buffer-playback-provenance">{"Модельный прогноз · не производственный замер"}</p>
                <p class="buffer-playback-context">{format!("Лист: {}",text(s,"name"))}<span class="buffer-playback-source">{format!("Версия расчёта: {}",text(&self.analysis["calculationMetadata"],"engineVersion"))}</span></p>
                if !message.is_empty(){<p role="status" class={classes!("buffer-playback-message",(short=="Лимит истории").then_some("warning"))}>{message}</p>}
                if let Some(source)=state.source.as_ref().filter(|_|!paused){
                    if matches!(source.history,History::Available{..}){{self.time_controls(ctx,source)}}
                    {self.buffer_table(s,!matches!(source.history,History::Available{..}))}
                }
            </div>}
        </details>}
    }
}
