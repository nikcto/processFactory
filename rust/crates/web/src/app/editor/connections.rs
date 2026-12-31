use super::*;
use std::collections::HashSet;

pub(super) fn is_production_node(node: &Value) -> bool {
    matches!(
        text(node, "kind"),
        "warehouse" | "output" | "workstation" | "machine" | "assembly" | "otk" | "operation"
    )
}

fn endpoints(sheet: &Value) -> impl Iterator<Item = &Value> {
    items(sheet, "groups").iter().chain(
        items(sheet, "nodes")
            .iter()
            .filter(|n| is_production_node(n)),
    )
}

// Index only the neighbours in the relevant direction: changing a source
// must check other incoming edges, changing a destination the outgoing ones.
fn blocked<'a>(
    sheet: &'a Value,
    fixed: &'a str,
    source: bool,
    except: Option<&str>,
) -> HashSet<&'a str> {
    let (anchor, other) = if source {
        ("to", "from")
    } else {
        ("from", "to")
    };
    let mut ids = HashSet::from([fixed]);
    for edge in items(sheet, "edges") {
        if text(edge, anchor) == fixed && Some(text(edge, "id")) != except {
            ids.insert(text(edge, other));
        }
    }
    ids
}

impl App {
    pub(super) fn connections(&self, ctx: &Context<Self>, sheet: &Value, from: &str) -> Html {
        let link = ctx.link();
        let key = self.draft_key(&format!("connect/{from}"));
        let blocked = blocked(sheet, from, false, None);
        let to = self.form(&key);
        let valid = !blocked.contains(to.as_str()) && endpoints(sheet).any(|n| text(n, "id") == to);
        let rows = items(sheet,"edges").iter().filter_map(|edge| {
            let (label, peer) = if text(edge,"from")==from { ("Куда",text(edge,"to")) }
                else if text(edge,"to")==from { ("Откуда",text(edge,"from")) } else { return None };
            let id = text(edge,"id").to_owned();
            let connecting = self.tool=="connect";
            let open = link.batch_callback(move |_:MouseEvent| {
                let mut messages = Vec::new();
                if connecting { messages.push(Msg::Tool("select".into())); }
                messages.push(Msg::Select(id.clone(),false));
                if mobile() { messages.push(Msg::Toggle("inspector".into())); }
                messages
            });
            Some(html!{<li><button onclick={open}>{format!("{label}: {}",name(sheet,peer))}</button></li>})
        }).collect::<Vec<_>>();
        let method = self
            .form
            .get("transport")
            .cloned()
            .unwrap_or_else(|| "Вручную".into());
        let add = link.batch_callback({
            let from = from.to_owned();
            let key = key.clone();
            let to = to.clone();
            move |_: MouseEvent| {
                vec![
                    Msg::Edit(Command::Connect {
                        from: from.clone(),
                        to: to.clone(),
                        id: uid(),
                        method: method.clone(),
                    }),
                    Msg::Field(key.clone(), String::new()),
                ]
            }
        });
        let readonly = !self.can_edit() || self.vsm;
        html! {<details key={from.to_owned()}>
            <summary>{"Связи"}</summary>
            if rows.is_empty() { <p class="ui-help">{"Связей пока нет"}</p> }
            else { <ul class="connection-list rust-list">{for rows}</ul> }
            <label class="field">{"Соединить с"}
                <select aria-label="Соединить с" key={items(sheet,"edges").len().to_string()} disabled={readonly} onchange={link.callback(move |e|Msg::Field(key.clone(),input_value(e)))}>
                    <option value="" selected={!valid}>{"Выберите объект"}</option>
                    {for endpoints(sheet).filter(|n|text(n,"id")!=from).map(|node|{
                        let id=text(node,"id");
                        let used=blocked.contains(id);
                        html!{<option disabled={used} selected={valid && id==to} value={id.to_owned()}>{text(node,"title")}{if used{" · уже соединены"}else{""}}</option>}
                    })}
                </select>
            </label>
            <button disabled={readonly || !valid} onclick={add}>{"Добавить связь"}</button>
        </details>}
    }

    pub(super) fn edge_endpoints(&self, ctx: &Context<Self>, sheet: &Value, edge: &Value) -> Html {
        let exists = |id: &str| endpoints(sheet).any(|n| text(n, "id") == id);
        let (from, to) = (text(edge, "from"), text(edge, "to"));
        // Reconnect validates both endpoints together. Keep the first choice local
        // when repairing an imported edge with neither endpoint available.
        let repair = !exists(from) && !exists(to);
        let key = self.draft_key(&format!("repair/{}", json!([edge["id"], from, to])));
        let source_key = format!("{key}/from");
        let target_key = format!("{key}/to");
        let staged = |key: &str| {
            self.form
                .get(key)
                .map(String::as_str)
                .filter(|id| repair && exists(id))
        };
        let from = staged(&source_key).unwrap_or(from);
        let to = staged(&target_key).unwrap_or(to);
        let reset = move || {
            vec![
                Msg::Field(source_key.clone(), String::new()),
                Msg::Field(target_key.clone(), String::new()),
            ]
        };
        let select = |source: bool| {
            let id = text(edge, "id").to_owned();
            let (label, current, fixed) = if source {
                ("Откуда", from, to)
            } else {
                ("Куда", to, from)
            };
            let pending = !exists(fixed);
            let blocked = if pending {
                HashSet::new()
            } else {
                blocked(sheet, fixed, source, Some(&id))
            };
            let missing = !exists(current);
            let onchange = ctx.link().batch_callback({
                let field = format!("{key}/{}", if source { "from" } else { "to" });
                let reset = reset.clone();
                let fixed = fixed.to_owned();
                move |event| {
                    let chosen = input_value(event);
                    if pending {
                        return vec![Msg::Field(field.clone(), chosen)];
                    }
                    let (from, to) = if source {
                        (chosen, fixed.clone())
                    } else {
                        (fixed.clone(), chosen)
                    };
                    let mut changes = vec![Msg::Edit(Command::Reconnect {
                        id: id.clone(),
                        from,
                        to,
                    })];
                    if repair {
                        changes.extend(reset());
                    }
                    changes
                }
            });
            html! {<label class="field">{label}<select key={missing.to_string()} aria-label={label} {onchange} disabled={!self.can_edit()||self.vsm||(pending&&!repair)}>
                if missing { <option selected=true disabled=true value={current.to_owned()}>{format!("Недоступен: {current}")}</option> }
                {for endpoints(sheet).map(|node|{
                    let value=text(node,"id");
                    html!{<option value={value.to_owned()} selected={current==value} disabled={blocked.contains(value)}>{text(node,"title")}</option>}
                })}
            </select></label>}
        };
        let controls = html! {<>{select(true)}{select(false)}</>};
        html! {<>
            {controls}
            if repair && self.can_edit() && !self.vsm {
                <p class="ui-help" role="status">{"Выберите начало и конец связи. Оба значения сохранятся вместе."}</p>
                if exists(from) || exists(to) {
                    <button onclick={ctx.link().batch_callback(move |_: MouseEvent| reset())}>{"Сбросить выбор"}</button>
                }
            }
        </>}
    }
}
