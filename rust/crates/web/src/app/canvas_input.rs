use super::*;
use web_sys::{DragEvent, Element, SvgElement};

const NODE_MIME: &str = "application/x-pf-node";

pub(super) fn drag_start(event: DragEvent, kind: &str) {
    if let Some(data) = event.data_transfer() {
        data.set_effect_allowed("copy");
        let _ = data.set_data(NODE_MIME, kind);
    }
}

pub(super) fn drag_over(event: DragEvent) {
    if let Some(data) = event.data_transfer()
        && data.types().includes(&NODE_MIME.into(), 0)
    {
        event.prevent_default();
        data.set_drop_effect("copy");
    }
}

pub(super) fn drop_node(event: DragEvent) -> Option<Msg> {
    let data = event.data_transfer()?;
    let kind = data.get_data(NODE_MIME).ok()?;
    if kind.is_empty() {
        return None;
    }
    event.prevent_default();
    let rect = canvas_target(&event)?.get_bounding_client_rect();
    Some(Msg::DropNode(
        kind,
        event.client_x() as f64 - rect.left(),
        event.client_y() as f64 - rect.top(),
    ))
}

// Selection can replace the inspector before the browser's default pointer
// action blurs its field. Commit the old field while its callbacks are live.
pub(super) fn finish_field_edit() {
    if let Some(field) = web_sys::window()
        .and_then(|win| win.document())
        .and_then(|doc| doc.active_element())
        .filter(|el| matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA"))
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
    {
        let _ = field.blur();
    }
}

pub(super) fn focus_canvas() {
    if let Some(canvas) = web_sys::window()
        .and_then(|win| win.document())
        .and_then(|doc| doc.query_selector("svg.process-canvas").ok().flatten())
        .and_then(|el| el.dyn_into::<SvgElement>().ok())
    {
        let _ = canvas.focus();
    }
}

impl App {
    fn zoom_at(&mut self, x: f64, y: f64, factor: f64) {
        let zoom = (self.zoom * factor).clamp(self.zoom.min(0.1), 3.);
        let ratio = zoom / self.zoom;
        self.pan = (x - (x - self.pan.0) * ratio, y - (y - self.pan.1) * ratio);
        self.zoom = zoom;
    }

    pub(super) fn place_node(&mut self, ctx: &Context<Self>, kind: String, x: f64, y: f64) {
        if !self.can_edit() || self.vsm || !NODE_KINDS.iter().any(|&(k, _)| k == kind) {
            return;
        }
        let reference = kind == "ref";
        let id = uid();
        let added = self.edit(
            ctx,
            Command::Add {
                kind,
                id: id.clone(),
                group: self.selected.first().cloned(),
                x: (x - self.pan.0) / self.zoom,
                y: (y - self.pan.1) / self.zoom,
            },
        );
        // A new reference needs a destination. Keep the drop point in place
        // while opening its properties, including on narrow layouts.
        if added && reference {
            self.selected = vec![id];
            self.inspector = true;
            if editor::mobile() {
                self.palette = false;
                self.hierarchy = false;
            }
        }
        self.tool = "select".into();
        self.connect_from = None;
    }

    fn use_tool_at(&mut self, ctx: &Context<Self>, x: f64, y: f64) -> bool {
        if self.tool == "zoom" {
            self.zoom_at(x, y, 1.25);
        } else if let Some(kind) = self.tool.strip_prefix("add:") {
            self.place_node(ctx, kind.to_owned(), x, y);
        } else {
            return false;
        }
        true
    }

    pub(super) fn pointer_tool(&mut self, ctx: &Context<Self>, e: &PointerEvent) -> bool {
        if e.button() != 0 || !(self.tool == "zoom" || self.tool.starts_with("add:")) {
            return false;
        }
        let Some(canvas) = canvas_target(e) else {
            return false;
        };
        let rect = canvas.get_bounding_client_rect();
        self.use_tool_at(
            ctx,
            e.client_x() as f64 - rect.left(),
            e.client_y() as f64 - rect.top(),
        )
    }

    pub(super) fn wheel_canvas(&mut self, e: &WheelEvent) {
        let Some(canvas) = canvas_target(e) else {
            return;
        };
        let rect = canvas.get_bounding_client_rect();
        if e.delta_y() == 0. {
            self.pan.0 -= e.delta_x();
        } else {
            self.zoom_at(
                e.client_x() as f64 - rect.left(),
                e.client_y() as f64 - rect.top(),
                if e.delta_y() < 0. { 1.12 } else { 1. / 1.12 },
            );
        }
    }

    pub(super) fn canvas_key(
        &mut self,
        ctx: &Context<Self>,
        e: &KeyboardEvent,
        target: &Element,
    ) -> bool {
        if e.alt_key()
            || e.meta_key()
            || e.ctrl_key()
            || target
                .closest("button, summary, a, [role=menu], [role=toolbar]")
                .ok()
                .flatten()
                .is_some()
        {
            return false;
        }
        let step = if e.shift_key() { 100. } else { 20. };
        let offset = match e.key().as_str() {
            "ArrowLeft" => Some((-step, 0.)),
            "ArrowRight" => Some((step, 0.)),
            "ArrowUp" => Some((0., -step)),
            "ArrowDown" => Some((0., step)),
            _ => None,
        };
        if let Some((dx, dy)) = offset {
            if self.selected.is_empty() || self.vsm || !self.can_edit() || self.drag.is_some() {
                return false;
            }
            self.edit(
                ctx,
                Command::Nudge {
                    ids: self.selected.clone(),
                    dx,
                    dy,
                },
            );
        } else if e.key() == "Enter" && target.matches("svg.process-canvas").unwrap_or(false) {
            let rect = target.get_bounding_client_rect();
            if !self.use_tool_at(ctx, rect.width() / 2., rect.height() / 2.) {
                return false;
            }
        } else if e.code() == "KeyV" || e.key().eq_ignore_ascii_case("v") {
            ctx.link().send_message(Msg::Tool("select".into()));
        } else if e.code() == "KeyZ" || e.key().eq_ignore_ascii_case("z") {
            ctx.link().send_message(Msg::Tool("zoom".into()));
        } else {
            return false;
        }
        e.prevent_default();
        true
    }
}
