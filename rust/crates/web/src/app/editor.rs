mod connections;
mod navigation;
mod scene;
mod structure;
mod vsm;
use super::*;
pub use navigation::EditorMsg;
pub(super) use navigation::EditorState;
use navigation::{container, containers, focus, parent, title};
use pf_domain::{HierarchyCommandResult as HC, HierarchyPatch};

fn tool_icon(key: &str) -> Html {
    let d = match key {
        "catalog" => "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM17.5 14v7M14 17.5h7",
        "select" => "M4 3l16 9-7 1.5L10 21z",
        "pan" => {
            "M8 12V5a1.5 1.5 0 0 1 3 0v6-8a1.5 1.5 0 0 1 3 0v8-6a1.5 1.5 0 0 1 3 0v7-4a1.5 1.5 0 0 1 3 0v7a7 7 0 0 1-7 7c-3.5 0-5-2-7-5l-3-5c-.8-2 1.4-3 2.6-1.6L8 13z"
        }
        "connect" => "M3 15h6v6H3zM15 3h6v6h-6zM9 18h3V6h3",
        "grid" => "M8 3v18M16 3v18M3 8h18M3 16h18",
        "minus" => "M5 12h14",
        "plus" => "M5 12h14M12 5v14",
        "fit" => "M4 9V4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5",
        "focus" => "M4 12a8 8 0 1 0 16 0 8 8 0 1 0-16 0M12 1v5m0 12v5M1 12h5m12 0h5M11 12h2",
        _ => return Html::default(),
    };
    html! {<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={d}/></svg>}
}

#[derive(Clone, Copy)]
struct FittedCanvas {
    pan: (f64, f64),
    zoom: f64,
    size: (f64, f64),
    vsm: bool,
}
fn canvas_size() -> (f64, f64) {
    measured_canvas_size().unwrap_or((800., 500.))
}
fn measured_canvas_size() -> Option<(f64, f64)> {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(".process-canvas").ok().flatten())
        .map(|e| {
            let r = e.get_bounding_client_rect();
            (r.width(), r.height())
        })
}
pub(super) fn mobile() -> bool {
    web_sys::window()
        .and_then(|w| w.inner_width().ok()?.as_f64())
        .is_some_and(|w| w < 1100.)
}
pub(super) fn name(s: &Value, id: &str) -> String {
    match entity(s, id) {
        Some(("edges", e)) => format!(
            "{} → {}",
            [text(e, "from")].map(|i| entity(s, i).map(|(_, n)| text(n, "title")).unwrap_or(i))[0],
            entity(s, text(e, "to"))
                .map(|(_, n)| text(n, "title"))
                .unwrap_or("?")
        ),
        Some(("stickies", n)) => text(n, "text").into(),
        Some((_, n)) => text(n, "title").into(),
        None => id.into(),
    }
}
impl App {
    pub(super) fn presentation_mode(&self, s: &Value) -> &str {
        if matches!(entity(s, &self.editor.scope), Some(("groups", _))) {
            "steps"
        } else if !self.editor.mode.is_empty() && !self.can_edit() {
            &self.editor.mode
        } else if !containers(s).is_empty() && self.editor.mode.is_empty() {
            "hierarchy"
        } else if s["viewLevel"] == "steps" {
            "steps"
        } else {
            "stations"
        }
    }
    pub(super) fn focus_entity(&mut self, id: String) {
        if self.sheet().and_then(|s| entity(s, &id)).is_none() {
            return;
        }
        self.metrics = false;
        self.dialog.clear();
        self.selected = vec![id.clone()];
        self.inspector = true;
        if mobile() {
            self.palette = false;
        }
        self.editor.mode.clear();
        self.editor.scope = self.sheet().map(|s| parent(s, &id)).unwrap_or_default();
        if let Some((_, n)) = self.sheet().and_then(|s| entity(s, &id))
            && n.get("x").is_some()
        {
            let (w, h) = canvas_size();
            self.pan = (
                w / 2. - (number(n, "x") + 80.) * self.zoom,
                h / 2. - (number(n, "y") + 38.) * self.zoom,
            );
        }
    }
    pub(super) fn zoom_canvas(&mut self, factor: f64) {
        // A wide selection may fit below the normal 10% floor. Never zoom
        // back in when the user asks to zoom out from that fitted view.
        let zoom = (self.zoom * factor).clamp(self.zoom.min(0.1), 3.);
        if zoom == self.zoom {
            return;
        }
        if mobile() {
            let (w, h) = canvas_size();
            let center = (w / 2., h / 2.);
            let mut anchor = (
                (center.0 - self.pan.0) / self.zoom,
                (center.1 - self.pan.1) / self.zoom,
            );
            if zoom > self.zoom
                && let Some(sheet) = self.sheet()
            {
                let scene = self.scene(sheet, &self.projection(sheet));
                let distance = |(x, y): (f64, f64)| (anchor.0 - x).hypot(anchor.1 - y);
                if let Some(point) = scene
                    .nodes
                    .iter()
                    .map(|(_, n)| (number(n, "x") + 82., number(n, "y") + 41.))
                    .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
                    && distance(point) * zoom > center.1.max(80.)
                {
                    anchor = point;
                }
            }
            self.pan = (center.0 - anchor.0 * zoom, center.1 - anchor.1 * zoom);
        }
        self.zoom = zoom;
    }
    pub(super) fn fit(&mut self) {
        self.editor.fitted = None;
        let Some(s) = self.sheet() else { return };
        let (mut left, mut top, mut right, mut bottom) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        let projection = self.projection(s);
        let scene = self.scene(s, &projection);
        for (kind, n) in &scene.nodes {
            let (x, y) = self.coords(n);
            let (width, height) = self.node_size(kind, n);
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + width);
            bottom = bottom.max(y + height);
        }
        for &(x, y) in scene.points.values() {
            left = left.min(x - 12.);
            top = top.min(y - 12.);
            right = right.max(x + 12.);
            bottom = bottom.max(y + 12.);
        }
        if !left.is_finite() {
            return;
        }
        let (w, h) = canvas_size();
        self.zoom = ((w - 48.) / (right - left))
            .min((h - 48.) / (bottom - top))
            .clamp(0.1, 1.);
        if !mobile() && self.zoom > 0.9 && right - left + 12. <= w && bottom - top + 12. <= h {
            self.zoom = 1.;
        }
        self.pan = (
            (w - (right + left) * self.zoom) / 2.,
            (h - (bottom + top) * self.zoom) / 2.,
        );
        self.editor.fitted = Some(FittedCanvas {
            pan: self.pan,
            zoom: self.zoom,
            size: (w, h),
            vsm: self.vsm,
        });
    }
    pub(super) fn add_node(&mut self, _ctx: &Context<Self>, kind: String) {
        if !self.can_edit() || self.vsm {
            return;
        }
        if kind == "step" {
            let group = self
                .form
                .remove("stepTarget")
                .or_else(|| self.selected.first().cloned())
                .unwrap_or_default();
            if !matches!(
                self.sheet().and_then(|s| entity(s, &group)),
                Some(("groups", _))
            ) {
                self.dialog = "step".into();
                return;
            }
            self.selected = vec![group];
        }
        self.dialog.clear();
        self.tool = format!("add:{kind}");
        self.connect_from = None;
        canvas_input::focus_canvas();
        if mobile() {
            self.palette = false;
            self.inspector = false;
        }
    }
    pub(super) fn diagnostics(&self, ctx: &Context<Self>) -> Html {
        html! {<ul role="region" aria-label="Диагностика">{for ["errors","warnings"].into_iter().flat_map(|key|items(&self.analysis,key)).map(|d|{let id=items(d,"entityIds").first().and_then(Value::as_str).unwrap_or("").to_owned();html!{<li><button class="ui-button--text" onclick={ctx.link().callback(move|_|if id.is_empty(){Msg::Dialog("shift".into())}else{Msg::Focus(id.clone())})}>{text(d,"messageRu")}</button></li>}})}</ul>}
    }
    pub(super) fn editor_view(&self, ctx: &Context<Self>) -> Html {
        let s = self.sheet().unwrap();
        let errors = items(&self.analysis, "errors").len();
        let palette = self.palette && (!mobile() || (!self.hierarchy && !self.inspector));
        let close_navigator = mobile() && self.hierarchy;
        let l = ctx.link();
        let filter = self.form("catalog").to_lowercase();
        html! {<section class="editor-workspace" aria-label="Редактор листа">
        {self.pathbar(ctx,s)}<span class="editor-announcement sr-only" aria-live="polite">{self.status.clone()}</span>{self.structure_dialog(ctx,s)}<div class="validator-strip">{if let Some((_,tab,_))=&self.editor.origin{html!{<button onclick={l.callback(|_|Msg::Editor(EditorMsg::Action("back-to-metrics")))}>{if tab=="losses"{"← Вернуться к 8D"}else{"← Вернуться в Метрики"}}</button>}}else{html!{}}}{if let Some(id)=self.form.get("lossReturn").cloned(){html!{<button onclick={l.batch_callback(move|_|vec![Msg::SwitchSheet(id.clone()),Msg::Metrics(true),Msg::Tab("losses".into())])}>{"← Вернуться к 8D"}</button>}}else{html!{}}}<button class={classes!("validator-trigger",(errors>0).then_some("has-errors"))} onclick={l.callback(|_|Msg::Dialog("validation".into()))}>{format!("Ошибок: {} · предупреждений {}",errors,items(&self.analysis,"warnings").len())}</button>
        <div class="editor-live-kpis">{for [("Выпуск","effectiveValidOutput"),("ВПП, с","simulatedVppSec")].into_iter().map(|(title,key)|html!{<span class="live-kpi-chip"><span>{title}</span><strong>{fmt(&self.analysis[key])}</strong></span>})}</div>
        <button class="queue-switch" aria-label="Очереди модели" aria-expanded={self.playback_state.open.to_string()} onclick={l.callback(|_|Msg::Playback(playback::PlaybackMsg::Toggle))}>{"Очереди"}</button><button disabled={!self.can_edit()||self.vsm} onclick={l.callback(|_|Msg::Add("step".into()))}>{"Шаг"}</button>{if mobile() || !self.inspector{html!{<button class="inspector-trigger" aria-expanded={self.inspector.to_string()} onclick={l.callback(|_|Msg::Toggle("inspector".into()))}>{"Свойства"}</button>}}else{html!{}}}
        {if self.tool.starts_with("add:"){html!{<span class="editor-context-message">{format!("Размещение: {} · {} · нажмите на холст или Enter",label(&self.tool[4..]),self.selected.first().map(|id|name(s,id)).unwrap_or_default())}</span>}}else if self.tool=="zoom"{html!{<span class="editor-context-message">{"Лупа · нажмите на схему или Enter · V — выбор"}</span>}}else{html!{}}}</div>
        <div class={classes!("editor-layout",palette.then_some("has-palette"),self.inspector.then_some("has-inspector"))}>
        <div class="editor-toolrail"><div class="toolrail-primary" role="group" aria-label="Инструменты схемы"><button aria-label={if mobile(){"Каталог"}else if palette{"Скрыть каталог"}else{"Показать каталог"}} aria-expanded={palette.to_string()} onclick={l.batch_callback(move |_| {
            let mut actions = Vec::new();
            if close_navigator { actions.push(Msg::Editor(EditorMsg::Action("navigator"))); }
            actions.push(Msg::Toggle("palette".into()));
            actions
        })}>{tool_icon("catalog")}<small>{"Каталог"}</small></button>
        {for [("select","Выбор"),("pan","Рука"),("connect","Связь")].into_iter().map(|(key,title)|html!{<button aria-label={title} disabled={key=="connect"&&(!self.can_edit()||self.vsm)} aria-pressed={(self.tool==key).to_string()} onclick={l.callback(move|_|Msg::Tool(key.into()))}>{tool_icon(key)}<small>{title}</small></button>})}
        <button aria-pressed={self.grid.to_string()} onclick={l.callback(|_|Msg::Toggle("grid".into()))}>{tool_icon("grid")}<small>{"Сетка"}</small></button></div></div>
        {self.drawer(ctx,"palette",palette,html!{<aside class="palette" aria-label="Каталог элементов"><div class="palette-header-row"><h2>{"Каталог элементов"}</h2><button class="palette-collapse-btn" aria-label={if mobile(){"Закрыть каталог"}else{"Свернуть каталог"}} onclick={l.callback(|_|Msg::Toggle("palette".into()))}>{"×"}</button></div>
        <div class="palette-quick-tools">{for [("stations","Столы"),("steps","Шаги"),("hierarchy","Иерархия")].into_iter().map(|(m,t)|html!{<button disabled={self.editor.origin.is_some()} aria-pressed={(self.presentation_mode(s)==m).to_string()} onclick={l.callback(move|_|Msg::Editor(EditorMsg::Action(m)))}>{t}</button>})}</div><div class="palette-quick-tools"><button aria-pressed={(self.tool=="select").to_string()} aria-keyshortcuts="V" onclick={l.callback(|_|Msg::Tool("select".into()))}>{"Выбор"}</button><button aria-pressed={(self.tool=="zoom").to_string()} aria-keyshortcuts="Z" title="Лупа (Z)" onclick={l.callback(|_|Msg::Tool("zoom".into()))}>{"Лупа"}</button><button disabled={!self.can_edit()||self.vsm} onclick={l.callback(|_|Msg::Tool("connect".into()))}>{"Связь"}</button></div><label class="palette-search">{"Поиск"}<input type="search" value={self.form("catalog")} oninput={l.callback(|e:InputEvent|Msg::Field("catalog".into(),e.target_unchecked_into::<HtmlInputElement>().value()))}/></label>
        <h2>{"Процесс"}</h2><div class="palette-cards">{for NODE_KINDS.iter().copied().filter(|(k,t)|*k!="step"&&t.to_lowercase().contains(&filter)).map(|(kind,title)|html!{<button draggable={(self.can_edit()&&!self.vsm).to_string()} ondragstart={Callback::from(move|e|canvas_input::drag_start(e,kind))} disabled={!self.can_edit()||self.vsm} aria-pressed={(self.tool==format!("add:{kind}")).to_string()} onclick={l.callback(move|_|Msg::Add(kind.into()))}><span class={format!("palette-preview palette-preview--{kind}")}><span/><i/><i/></span>{title}</button>})}</div>
        <h2>{"Транспорт"}</h2><select aria-label="Способ передачи" onchange={l.callback(|e|Msg::Field("transport".into(),input_value(e)))}>{for METHODS.iter().map(|&m|html!{<option selected={m==self.form("transport")}>{m}</option>})}</select>
        <details><summary>{"Список объектов"}</summary>{self.object_list(ctx,s)}</details><button disabled={!self.can_edit()||self.vsm||self.selected.is_empty()} onclick={l.callback(|_|Msg::Editor(EditorMsg::Action("delete")))}>{"Удалить выбранное"}</button></aside>})}
        <div class="editor-canvas-column">{if self.hierarchy{self.hierarchy_panel(ctx,s)}else{html!{}}}
        {self.canvas(ctx,s)}{self.playback(ctx,s)}</div>
        {self.drawer(ctx,"inspector",self.inspector,html!{<aside class="inspector-wrap open" aria-label="Свойства"><div class="editor-panel-header"><h2>{"Свойства"}</h2><button aria-label="Закрыть свойства" onclick={l.callback(|_|Msg::Toggle("inspector".into()))}>{"×"}</button></div><div class="inspector">{self.inspect(ctx,s)}</div></aside>})}</div></section>}
    }
    fn drawer(&self, ctx: &Context<Self>, kind: &'static str, open: bool, content: Html) -> Html {
        if !mobile() {
            return if open {
                content
            } else {
                html! {}
            };
        }
        html! {<dialog data-editor-drawer={kind} role="dialog" aria-label={if kind=="palette"{"Каталог"}else{"Свойства объекта"}} data-show={open.to_string()} oncancel={ctx.link().callback(move|e:Event|{e.prevent_default();Msg::Toggle(kind.into())})}>{if open{content}else{html!{}}}</dialog>}
    }
    fn object_list(&self, ctx: &Context<Self>, s: &Value) -> Html {
        html! {<div class="rust-list">{for ["groups","nodes","edges","stickies"].into_iter().flat_map(|k|items(s,k)).map(|n|{let id=text(n,"id").to_owned();let title=if n.get("from").is_some(){format!("Связь {}",id.chars().take(6).collect::<String>())}else{name(s,&id)};html!{<button title={name(s,&id)} aria-pressed={self.selected.contains(&id).to_string()} onclick={ctx.link().batch_callback({let inspect=mobile()&&self.tool!="connect";move|e:MouseEvent|{let mut v=vec![Msg::Select(id.clone(),e.shift_key())];if inspect{v.push(Msg::Toggle("inspector".into()));}v}})}>{title}</button>}})}</div>}
    }
    fn coords(&self, n: &Value) -> (f64, f64) {
        if self.drag.as_ref().is_some_and(|d| d.0 == n["id"])
            && let (Ok(x), Ok(y)) = (self.form("dragX").parse(), self.form("dragY").parse())
        {
            return (x, y);
        }
        (number(n, "x"), number(n, "y"))
    }
    fn node_size(&self, kind: &str, node: &Value) -> (f64, f64) {
        if kind == "groups" && !self.vsm {
            (number(node, "w"), number(node, "h"))
        } else {
            (164., if self.vsm { 102. } else { 76. })
        }
    }
    fn canvas(&self, ctx: &Context<Self>, s: &Value) -> Html {
        let zoom = self.zoom;
        let l = ctx.link();
        let buffers = self.buffers();
        let projection = self.projection(s);
        let scene = self.scene(s, &projection);
        let draw_node = |n: &Value, k: &str| {
            let id = text(n, "id").to_owned();
            let key = id.clone();
            let (x, y) = self.coords(n);
            let (w, h) = self.node_size(k, n);
            let title = title(s, &id);
            let caption = if title.chars().nth(19).is_some() {
                format!("{}…", title.chars().take(18).collect::<String>())
            } else {
                title.clone()
            };
            let kind = text(n, "kind");
            let stat = items(&self.analysis, "stationMetrics")
                .iter()
                .find(|m| m["stationId"] == id)
                .unwrap_or(&Value::Null);
            let subtitle = match kind {
                "warehouse" => format!("Запас: {} шт", fmt(&n["stockQty"])),
                "output" => format!("Выпуск: {} шт", fmt(&self.analysis["effectiveValidOutput"])),
                "ref" => "Ссылка на лист".into(),
                "container" => "Процесс · открыть ↗".into(),
                _ if k == "groups" => text(n, "code").to_owned(),
                _ if k == "stickies" => String::new(),
                _ => format!(
                    "{} {} · {} чел.",
                    fmt(&n["timeValue"]),
                    text(n, "timeUnit"),
                    fmt(&n["staff"])
                ),
            };
            let selected = self.selected.contains(&id) || self.connect_from.as_ref() == Some(&id);
            html! {<g key={key.clone()} class={classes!("rust-node","diagram-node",k.to_owned(),kind.to_owned(),selected.then_some("selected"))} data-entity-id={id.clone()} transform={format!("translate({x} {y})")} role="button" tabindex="0" aria-label={title.clone()} aria-pressed={selected.to_string()} ondblclick={l.batch_callback({let k=key.clone();let open=matches!(kind,"container")||n.get("code").is_some();move|_|open.then(||Msg::Editor(EditorMsg::Open(k.clone())))})} onpointerdown={l.callback(move|e|{canvas_input::finish_field_edit();Msg::NodeDown(id.clone(),e)})} onkeydown={l.batch_callback(move|e:KeyboardEvent|matches!(e.key().as_str(),"Enter"|" ").then(||{e.prevent_default();Msg::Select(key.clone(),e.shift_key())}))}><title>{title.clone()}</title><rect width={w.to_string()} height={h.to_string()} rx="7"/><path d={format!("M 7 2 H {}",w-7.)}/><text x="10" y="23" font-weight="600">{caption}</text><text x="10" y="43">{subtitle}</text>{if k=="nodes"&&stat.is_object(){html!{<text x="10" y="63">{format!("Загрузка {}%",fmt(&stat["loadPct"]))}</text>}}else{html!{}}}{if self.vsm&&stat.is_object(){html!{<text x="10" y="85">{format!("Цикл {} с",fmt(&stat["elapsedCycleSec"]))}</text>}}else{html!{}}}</g>}
        };
        html! {<><section class="canvas-area rust-canvas" aria-label={if self.vsm{"Карта потока создания ценности"}else{"Холст процесса"}}><svg class="process-canvas" tabindex="0" aria-label="Схема процесса" data-tool={self.tool.clone()} ondragover={Callback::from(canvas_input::drag_over)} ondrop={l.batch_callback(canvas_input::drop_node)} onpointerdown={l.callback(|e|{canvas_input::finish_field_edit();Msg::CanvasDown(e)})} onpointermove={l.callback(Msg::CanvasMove)} onpointerup={l.callback(|_|Msg::CanvasUp)} onpointercancel={l.callback(|_|Msg::CanvasUp)}>
        <defs><pattern id="grid" width="20" height="20" patternUnits="userSpaceOnUse" patternTransform={format!("translate({} {}) scale({})",self.pan.0,self.pan.1,self.zoom)}><circle cx="1" cy="1" r="1" fill="var(--diagram-grid)"/></pattern>{for [("arrow","var(--diagram-line)"),("arrow-selected","var(--action)")].into_iter().map(|(id,color)|html!{<marker id={id} markerUnits="userSpaceOnUse" markerWidth="11" markerHeight="12" refX="10" refY="6" orient="auto"><path d="M0 1L10 6L0 11Z" fill={color}/></marker>})}</defs>
        {if self.grid{html!{<rect width="100%" height="100%" fill="url(#grid)"/>}}else{html!{}}}
        <g transform={format!("translate({} {}) scale({})",self.pan.0,self.pan.1,self.zoom)}>
        {for scene.edges.iter().filter_map(|(edge_id,a,b)|{let (x,y)=*a;let (u,v)=*b;let (_,edge)=entity(s,edge_id)?;let middle=(x+u)/2.;let pos=(y+v)/2.;let path=format!("M{x} {y} C{middle} {y}, {middle} {v}, {u} {v}");let id=text(edge,"id").to_owned();let title=name(s,&id);let selected=self.selected.contains(&id);let buffer=buffers.iter().find(|b|b.edge_id==id);let key=id.clone();Some(html!{<g data-edge-id={id.clone()} class={classes!("rust-edge",selected.then_some("selected"))} role="button" tabindex="0" aria-label={title.clone()} aria-pressed={selected.to_string()} onkeydown={l.batch_callback(move|e:KeyboardEvent|matches!(e.key().as_str(),"Enter"|" ").then(||{e.prevent_default();Msg::Select(key.clone(),e.shift_key())}))} onpointerdown={l.callback(move|e:PointerEvent|{e.stop_propagation();canvas_input::finish_field_edit();Msg::Select(id.clone(),e.shift_key())})}><title>{title}</title><path d={path.clone()} fill="none" stroke="transparent" stroke-width="20"/><path class="edge-line" d={path} marker-end={if selected{"url(#arrow-selected)"}else{"url(#arrow)"}}/><text x={middle.to_string()} y={(pos-10.).to_string()} text-anchor="middle">{format!("{} {} ×{}",fmt(&edge["timeValue"]),text(edge,"timeUnit"),fmt(&edge["batchSize"]))}</text>{if let Some(b)=buffer{self.buffer_label(b,middle,pos+18.)}else{html!{}}}</g>})})}
        {for scene.nodes.iter().map(|(k,n)|draw_node(n,k))}{self.port_view(ctx,s,&projection,&scene)}
        </g></svg>{for scene.markers.iter().map(|(id,x,y)|self.problem_marker(ctx,s,id,*x,*y))}<div class="canvas-controls" role="group" aria-label="Масштаб и позиция схемы"><button aria-label="Уменьшить масштаб" onclick={l.callback(move|_|Msg::Zoom((zoom-0.1)/zoom))}>{tool_icon("minus")}</button><button title="Вернуть масштаб 100%" onclick={l.callback(move|_|Msg::Zoom(1./zoom))}>{format!("{:.0}%",zoom*100.)}</button><button aria-label="Увеличить масштаб" onclick={l.callback(move|_|Msg::Zoom((zoom+0.1)/zoom))}>{tool_icon("plus")}</button><button title="Вписать всю схему" onclick={l.callback(|_|Msg::Fit)}>{tool_icon("fit")}{"Вписать"}</button><button class="focus-selection" disabled={!self.can_focus_selection(&scene)} onclick={l.callback(|_|Msg::FocusSelection)}>{tool_icon("focus")}{"К выделенному"}</button></div></section>
        {if self.vsm {self.vsm_summary(ctx,s,&projection,&scene)} else {html!{}}}</>}
    }
    fn inspect(&self, ctx: &Context<Self>, s: &Value) -> Html {
        let l = ctx.link();
        let Some(id) = self.selected.first() else {
            return self.shift_fields(ctx);
        };
        if let Some(c) = container(s, id) {
            let key = id.clone();
            return html! {<><h3>{text(c,"title")}</h3><p>{format!("Участников: {}",items(c,"memberEntityIds").len())}</p><button onclick={l.callback(move|_|Msg::Editor(EditorMsg::Open(key.clone())))}>{"Открыть процесс"}</button></>};
        }
        let Some((key, n)) = entity(s, id) else {
            return self.object_list(ctx, s);
        };
        let kind = text(n, "kind");
        let field = |t: &str, k: &str| self.entity_field(ctx, id, t, k, true);
        let txt = |t: &str, k: &str| self.entity_field(ctx, id, t, k, false);
        let choice = |title: &str, k: &'static str, options: &[(&str, &str)]| {
            let id = id.clone();
            let onchange = l.callback(move |event| {
                let input = input_value(event);
                let value = if input.is_empty() && matches!(k, "refSheetId" | "timeUnit") {
                    Value::Null
                } else {
                    Value::String(input)
                };
                Msg::Edit(Command::SetEntity {
                    id: id.clone(),
                    field: k.into(),
                    value,
                })
            });
            let selected =
                n[k].as_str()
                    .unwrap_or(if k == "executionMode" { "serial" } else { "" });
            html! {<label class="field">{title}<select aria-label={title.to_owned()} disabled={!self.can_edit()} {onchange}>{for options.iter().map(|&(v,t)|html!{<option selected={selected==v} value={v.to_owned()}>{t}</option>})}</select></label>}
        };
        let lock_id = id.clone();
        let ref_id = text(n, "refSheetId").to_owned();
        let mut options = items(self.project.as_ref().unwrap(), "sheets")
            .iter()
            .filter(|x| x["id"] != s["id"])
            .map(|x| (text(x, "id"), text(x, "name")))
            .collect::<Vec<_>>();
        options.insert(0, ("", "Выберите лист"));
        html! {<><h3>{if key=="stickies" {"Заметка".to_owned()} else {name(s,id)}}</h3>{if key=="edges"&&self.editor.flow==*id{html!{<button onclick={l.callback(|_|Msg::Editor(EditorMsg::Action("return")))}>{"Вернуться к потоку"}</button>}}else{html!{}}}
        {match key{"edges"=>html!{<>{self.edge_endpoints(ctx,s,n)}{choice("Передача","method",&METHODS.iter().map(|&v|(v,v)).collect::<Vec<_>>())}{field("Размер партии","batchSize")}{field("Вместимость буфера","bufferCapacity")}{field("Стоимость, ₽","costRub")}</>},"stickies"=>self.sticky_text(ctx,id,text(n,"text")),_=>txt("Название","title")}}
        {if key=="edges"||(key=="nodes"&&!matches!(kind,"warehouse"|"output"|"ref")){html!{<div class="two-fields">{field(if key=="edges"{"Время переноса"}else{"Время"},"timeValue")}{choice("Единица","timeUnit",&[("","Выберите"),("сек","сек"),("мин","мин")])}</div>}}else{html!{}}}
        {match kind{"warehouse"=>html!{<>{field("Доступно комплектов на начало смены","stockQty")}{field("Вместимость склада","capacityQty")}{field("Цена комплекта, ₽","unitPriceRub")}{txt("Правило хранения","storageRule")}</>},"output"=>field("Цель на смену","targetRatePerShift"),"ref"=>html!{<>{choice("Лист","refSheetId",&options)}<button aria-label={format!("Открыть лист: {}",options.iter().find(|(id,_)|*id==ref_id).map(|(_,t)|*t).unwrap_or(""))} disabled={ref_id.is_empty()} onclick={l.callback(move|_|Msg::SwitchSheet(ref_id.clone()))}>{"Открыть лист"}</button></>},"step"=>html!{<>
            {field("Персонал","staff")}
            <details><summary>{"Ресурсы и режим"}</summary>
                {choice("Режим выполнения","executionMode",&[("serial","Последовательно"),("parallel_independent","Независимые изделия"),("parallel_split","Совместная операция")])}
                {field("Измеренный цикл, с","elapsedCycleSec")}
                if let Some(station)=items(s,"groups").iter().find(|g|g["id"]==n["stationGroupId"]) {
                    <label class="field">{"Стол"}<input readonly=true value={format!("{} {}",text(station,"code"),text(station,"title"))}/></label>
                }
            </details>
            {field("Номер шага","stepNo")}{txt("Критерий качества","qualityCriterion")}{txt("Оснастка","tooling")}{txt("Навык","requiredSkill")}<h3>{"Зависит от шагов"}</h3>{for items(s,"nodes").iter().filter(|m|m["stationGroupId"]==n["stationGroupId"]&&m["id"]!=n["id"]).map(|m|{let mut deps=items(n,"dependsOnStepIds").to_vec();let checked=deps.contains(&m["id"]);if checked{deps.retain(|d|d!=&m["id"])}else{deps.push(m["id"].clone())}let id=id.clone();html!{<label class="checkbox"><input type="checkbox" checked={checked} disabled={!self.can_edit()} onchange={l.callback(move|_|Msg::Edit(Command::SetEntity{id:id.clone(),field:"dependsOnStepIds".into(),value:json!(deps)}))}/>{text(m,"title")}</label>}})}</>},_ if matches!(key,"groups"|"nodes")=>html!{<>{field("Сотрудников","staff")}{choice("Режим выполнения","executionMode",&[("serial","Последовательно"),("parallel_independent","Независимо"),("parallel_split","Совместно")])}{choice("Источник цикла","cycleTimeSource",&[("steps_sum","Сумма шагов"),("measured_elapsed","Замер"),("parallel_split_confirmed","Подтверждено разделение")])}{field("Измеренный цикл, с","elapsedCycleSec")}</>},_=>html!{}}}
        {if key=="groups"{html!{<>{txt("Код","code")}{field("Стол, ₽","tableCostRub")}{field("Оборудование, ₽","equipmentCostRub")}{field("Площадь, м²","areaSqm")}<div class="two-fields">{field("Ширина","w")}{field("Высота","h")}</div><button disabled={!self.can_edit()||self.vsm} onclick={l.callback(|_|Msg::Add("step".into()))}>{"Добавить шаг"}</button></>}}else if key=="nodes"{field("Накладные расходы, ₽","overheadRub")}else{html!{}}}
        if matches!(key,"groups"|"nodes") {
            <details class="inspector-placement"><summary>{"Размещение"}</summary>
                if n["locked"]==true || self.vsm {
                    <p class="muted">{if self.vsm {"Координаты задаются на схеме."} else {"Чтобы изменить координаты, снимите блокировку."}}</p>
                    <div class="two-fields">{for [ ("X","x"), ("Y","y") ].into_iter().map(|(label,axis)|html!{<label class="field">{label}<input disabled=true value={number(n,axis).to_string()}/></label>})}</div>
                } else {
                    <div class="two-fields">{field("X","x")}{field("Y","y")}</div>
                }
            </details>
        }
        {if key=="groups" || (key=="nodes" && connections::is_production_node(n)){self.connections(ctx,s,id)}else{html!{}}}
        {if n.get("locked").is_some(){html!{<label class="checkbox"><input type="checkbox" checked={n["locked"]==true} disabled={!self.can_edit()} onchange={l.callback(move|e:Event|Msg::Edit(Command::SetEntity{id:lock_id.clone(),field:"locked".into(),value:json!(e.target_unchecked_into::<HtmlInputElement>().checked())}))}/>{"Заблокировать"}</label>}}else{html!{}}}
        <div class="actions"><button onclick={l.callback(|_|Msg::Copy)}>{"Копировать"}</button><button disabled={!self.can_paste()} onclick={l.callback(|_|Msg::Paste)}>{"Вставить"}</button>{self.problem_panel(ctx,s,id)}<button class="ui-button--danger" disabled={!self.can_edit()||self.vsm} onclick={l.callback(|_|Msg::Editor(EditorMsg::Action("delete")))}>{"Удалить"}</button></div></>}
    }
}
