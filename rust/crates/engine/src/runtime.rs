//! A finite cohort enters at zero. Fan-out copies and AND assemblies therefore
//! inherit the same entry time; only the beginning of each wait changes.
use crate::{graph::Graph, preflight::*, *};
use pf_domain::{EdgeBufferChange, EdgeBufferHistory, EdgeBufferState, NormalizedEdge};
use std::collections::{BTreeMap, VecDeque};
#[derive(Default)]
struct Buffer {
    ready: VecDeque<(usize, usize)>,
    received: VecDeque<usize>,
    transit: usize,
}
impl Buffer {
    fn occupancy(&self) -> usize {
        self.ready.len() + self.transit + self.received.len()
    }
    fn state(&self, edge: &NormalizedEdge) -> EdgeBufferState {
        EdgeBufferState {
            edge_id: edge.id.clone(),
            ready_qty: self.ready.len() as f64,
            in_transit_qty: self.transit as f64,
            received_qty: self.received.len() as f64,
        }
    }
}
struct Slot {
    station: usize,
    index: usize,
    unit: Option<usize>,
    finished: Option<(u64, usize)>,
    blocked: bool,
}
enum Event {
    End(usize),
    Arrival(usize, Vec<usize>, Option<usize>),
}
#[derive(Default)]
pub(crate) struct Service {
    pub intervals: Vec<(f64, f64)>,
    pub processed: usize,
}
pub(crate) struct Runtime<'a> {
    g: &'a Graph,
    buffers: Vec<Buffer>,
    incoming: Vec<Vec<usize>>,
    outgoing: Vec<Vec<usize>>,
    slots: Vec<Slot>,
    sources: Vec<(usize, VecDeque<usize>)>,
    busy: Vec<bool>,
    output: BTreeSet<&'a str>,
    queue: BTreeMap<(u64, usize), Event>,
    active: BTreeMap<usize, Option<f64>>,
    sequence: usize,
    unit_seq: usize,
    now: f64,
    work: usize,
    trace_count: usize,
    capture: bool,
    initial: Vec<EdgeBufferState>,
    changes: Option<Vec<EdgeBufferChange>>,
    pub services: Vec<Service>,
    pub logistics: Vec<(f64, f64)>,
    pub outputs: Vec<(usize, String, f64)>,
    pub trace: Vec<Value>,
    pub remaining: BTreeMap<String, usize>,
    pub nva: f64,
    pub completed: bool,
    pub stalled: bool,
}
impl<'a> Runtime<'a> {
    fn charge(&mut self, n: usize) -> SimResult<()> {
        self.work += n;
        if self.work > 500_000 {
            return Err(limit("Превышен лимит вычислительной работы симуляции.", ""));
        }
        Ok(())
    }
    fn sort_work(&mut self, n: usize) -> SimResult<()> {
        self.charge(n * (usize::BITS - n.leading_zeros()) as usize)
    }
    fn next(&mut self) -> usize {
        self.sequence += 1;
        self.sequence - 1
    }
    fn record(
        &mut self,
        id: &str,
        kind: &str,
        unit: Option<usize>,
        qty: Option<usize>,
        resource: Option<String>,
    ) -> SimResult<()> {
        if self.trace_count >= EVENTS {
            return Err(limit("Превышен лимит истории симуляции.", ""));
        }
        self.trace_count += 1;
        let seq = self.next();
        if self.capture {
            let mut record =
                json!({"timeSec":self.now,"eventSequence":seq,"entityId":id,"type":kind});
            if let Some(unit) = unit {
                record["unitId"] = json!(format!("unit_{unit}"))
            }
            if let Some(qty) = qty {
                record["quantity"] = json!(qty)
            }
            if let Some(resource) = resource {
                record["resourceId"] = json!(resource)
            }
            self.trace.push(record)
        }
        Ok(())
    }
    fn schedule(&mut self, end: f64, id: &str, event: Event) -> SimResult<()> {
        if !end.is_finite() {
            return Err(vec![error(
                "SIMULATION_LIMIT_EXCEEDED",
                "Переполнение времени события.",
                "",
                &[id.to_owned()],
            )]);
        }
        let seq = self.next(); // Positive IEEE-754 bit patterns are monotone. Sequence is unique even for zero-duration service.
        self.queue.insert((end.to_bits(), seq), event);
        Ok(())
    }
    fn make(&mut self, waiting: bool) -> SimResult<usize> {
        if self.active.len() >= COMPONENTS {
            return Err(limit("Превышен лимит одновременных компонентов.", ""));
        }
        let id = self.unit_seq;
        self.unit_seq += 1;
        self.active.insert(id, waiting.then_some(self.now));
        Ok(id)
    }
    fn retire(&mut self, id: usize) {
        if let Some(Some(start)) = self.active.remove(&id) {
            self.nva += self.now - start
        }
    }
    fn observe(&mut self, e: usize, cause: &str) {
        let Some(changes) = &mut self.changes else {
            return;
        };
        if changes.len() == 200_000 {
            self.changes = None;
            self.initial.clear();
            return;
        }
        let st = self.buffers[e].state(&self.g.edges[e]);
        changes.push(EdgeBufferChange {
            edge_id: st.edge_id,
            ready_qty: st.ready_qty,
            in_transit_qty: st.in_transit_qty,
            received_qty: st.received_qty,
            time_sec: self.now,
            observation_sequence: changes.len() as f64,
            cause: cause.into(),
        });
    }
    fn snapshot(&self) -> Vec<EdgeBufferState> {
        self.buffers
            .iter()
            .zip(&self.g.edges)
            .map(|(buf, e)| buf.state(e))
            .collect()
    }
    pub fn history(&mut self) -> EdgeBufferHistory {
        let final_state = self.snapshot();
        match self.changes.take() {
            Some(changes) => EdgeBufferHistory::Available {
                timeline_version: 1,
                source: "simulation".into(),
                initial: std::mem::take(&mut self.initial),
                changes,
                final_state,
            },
            None => EdgeBufferHistory::LimitExceeded {
                timeline_version: 1,
                source: "simulation".into(),
                final_state,
            },
        }
    }
    fn room(&mut self, st: usize) -> SimResult<bool> {
        self.charge(self.outgoing[st].len())?;
        Ok(self.outgoing[st].iter().all(|&e| {
            self.g.edges[e]
                .buffer_capacity
                .is_none_or(|cap| self.buffers[e].occupancy() < (cap as usize))
        }))
    }
    fn release(&mut self, st: usize, id: usize) -> SimResult<()> {
        self.retire(id);
        self.charge(self.outgoing[st].len())?;
        for i in 0..self.outgoing[st].len() {
            let e = self.outgoing[st][i];
            let unit = self.make(true)?;
            let seq = self.next();
            self.buffers[e].ready.push_back((unit, seq));
            self.observe(e, "release")
        }
        Ok(())
    }
    fn receive(&mut self, e: usize, unit: usize) -> SimResult<()> {
        let to = &self.g.edges[e].to;
        if self.output.contains(to.as_str()) {
            self.retire(unit);
            self.outputs.push((unit, to.clone(), self.now));
            self.record(to, "output", Some(unit), Some(1), None)?
        } else {
            self.buffers[e].received.push_back(unit)
        }
        Ok(())
    }
    fn release_finished(&mut self) -> SimResult<bool> {
        let mut changed = false;
        self.charge(self.slots.len())?;
        let mut finished: Vec<_> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| slot.finished.map(|key| (key, i)))
            .collect();
        self.sort_work(finished.len())?;
        finished.sort_unstable();
        for (_, i) in finished {
            let st = self.slots[i].station;
            let unit = self.slots[i].unit;
            let id = &self.g.stations[st].id;
            if !self.room(st)? {
                if !self.slots[i].blocked {
                    self.record(id, "blocked", unit, None, None)?
                }
                self.slots[i].blocked = true;
                continue;
            }
            if self.slots[i].blocked {
                self.record(id, "released", unit, None, None)?
            }
            self.release(st, unit.unwrap())?;
            self.slots[i].unit = None;
            self.slots[i].finished = None;
            self.slots[i].blocked = false;
            changed = true
        }
        Ok(changed)
    }
    fn release_sources(&mut self) -> SimResult<bool> {
        let mut changed = false;
        self.charge(self.sources.len())?;
        for i in 0..self.sources.len() {
            let st = self.sources[i].0;
            while !self.sources[i].1.is_empty() && self.room(st)? {
                let id = self.sources[i].1.pop_front().unwrap();
                self.release(st, id)?;
                changed = true
            }
        }
        Ok(changed)
    }
    fn dispatch(&mut self) -> SimResult<bool> {
        self.charge(self.buffers.len())?;
        // Enqueue sequence is globally increasing with time, so it orders simultaneous full batches too.
        let mut requests: Vec<_> = self
            .buffers
            .iter()
            .enumerate()
            .filter(|(_, buf)| buf.transit == 0)
            .filter_map(|(i, buf)| {
                buf.ready
                    .get(self.g.edges[i].batch_size as usize - 1)
                    .map(|u| (u.1, i))
            })
            .collect();
        self.sort_work(requests.len())?;
        requests.sort_unstable();
        let mut changed = false;
        for (_, i) in requests {
            let e = &self.g.edges[i];
            let end = self.now + e.transport_time_sec.unwrap();
            self.charge(if e.requires_shared_logist {
                self.busy.len()
            } else {
                1
            })?;
            let logist = if e.requires_shared_logist {
                let Some(k) = self.busy.iter().position(|v| !*v) else {
                    continue;
                };
                self.busy[k] = true;
                self.logistics.push((self.now, end));
                Some(k)
            } else {
                None
            };
            let qty = e.batch_size as usize;
            let units = self.buffers[i].ready.drain(..qty).map(|u| u.0).collect();
            self.buffers[i].transit = qty;
            self.observe(i, "transport_start");
            self.record(
                &e.id,
                "transport_start",
                None,
                Some(qty),
                logist.map(|k| format!("logist_{k}")),
            )?;
            self.schedule(end, &e.id, Event::Arrival(i, units, logist))?;
            changed = true
        }
        Ok(changed)
    }
    fn start(&mut self) -> SimResult<bool> {
        let mut changed = false;
        self.charge(self.slots.len())?;
        for i in 0..self.slots.len() {
            if self.slots[i].unit.is_some() {
                continue;
            }
            let st = self.slots[i].station;
            self.charge(self.incoming[st].len())?;
            if self.incoming[st]
                .iter()
                .any(|&e| self.buffers[e].received.is_empty())
            {
                continue;
            }
            for j in 0..self.incoming[st].len() {
                let e = self.incoming[st][j];
                let u = self.buffers[e].received.pop_front().unwrap();
                self.observe(e, "station_start");
                self.retire(u)
            }
            let unit = self.make(false)?;
            self.slots[i].unit = Some(unit);
            let station = &self.g.stations[st];
            let end = self.now + station.elapsed_cycle_sec.or(station.duration_sec).unwrap();
            self.services[st].intervals.push((self.now, end));
            self.record(
                &station.id,
                "process_start",
                Some(unit),
                None,
                Some(format!("{}:{}", station.id, self.slots[i].index)),
            )?;
            self.schedule(end, &station.id, Event::End(i))?;
            changed = true
        }
        Ok(changed)
    }
    fn wake(&mut self) -> SimResult<()> {
        loop {
            let mut changed = self.release_finished()?;
            changed |= self.release_sources()?;
            changed |= self.dispatch()?;
            changed |= self.start()?;
            if !changed {
                return Ok(());
            }
        }
    }
    fn apply(&mut self, key: (u64, usize), event: Event) -> SimResult<()> {
        self.now = f64::from_bits(key.0);
        match event {
            Event::End(i) => {
                let slot = &mut self.slots[i];
                slot.finished = Some(key);
                let unit = slot.unit;
                let st = slot.station;
                self.active.insert(unit.unwrap(), Some(self.now));
                self.services[st].processed += 1;
                self.record(&self.g.stations[st].id, "process_end", unit, None, None)?
            }
            Event::Arrival(i, units, logist) => {
                self.buffers[i].transit = 0;
                if let Some(k) = logist {
                    self.busy[k] = false
                }
                self.record(
                    &self.g.edges[i].id,
                    "transport_arrive",
                    None,
                    Some(units.len()),
                    logist.map(|k| format!("logist_{k}")),
                )?;
                for unit in units {
                    self.charge(self.output.len())?;
                    self.receive(i, unit)?
                }
                self.observe(i, "transport_arrive")
            }
        }
        self.wake()
    }
    pub fn execute(g: &'a Graph, settings: &Settings, capture: bool) -> SimResult<Self> {
        let count = g.stations.len();
        let mut rt = Self {
            g,
            buffers: Vec::new(),
            incoming: vec![vec![]; count],
            outgoing: vec![vec![]; count],
            slots: vec![],
            sources: vec![],
            busy: vec![false; settings.logistics],
            output: g.output_ids.iter().map(String::as_str).collect(),
            queue: BTreeMap::new(),
            active: BTreeMap::new(),
            sequence: 0,
            unit_seq: 0,
            now: 0.,
            work: 0,
            trace_count: 0,
            capture,
            initial: vec![],
            changes: Some(vec![]),
            services: (0..count).map(|_| Service::default()).collect(),
            logistics: vec![],
            outputs: vec![],
            trace: vec![],
            remaining: BTreeMap::new(),
            nva: 0.,
            completed: false,
            stalled: false,
        };
        let mut by_id = BTreeMap::new();
        for (i, st) in g.stations.iter().enumerate() {
            by_id.insert(&st.id, i);
            if st.kind == "warehouse" {
                let mut units = VecDeque::new();
                for _ in 0..settings.sources[&st.id] {
                    units.push_back(rt.make(true)?)
                }
                rt.sources.push((i, units))
            } else if active(&st.kind) {
                for index in 0..if st.execution_mode == "parallel_independent" {
                    st.staff as usize
                } else {
                    1
                } {
                    rt.slots.push(Slot {
                        station: i,
                        index,
                        unit: None,
                        finished: None,
                        blocked: false,
                    })
                }
            }
        }
        let mut edge_ids = BTreeMap::new();
        for (i, e) in g.edges.iter().enumerate() {
            edge_ids.insert(&e.id, i);
            rt.buffers.push(Buffer::default());
            rt.incoming[by_id[&e.to]].push(i);
            rt.outgoing[by_id[&e.from]].push(i)
        }
        for (id, qty) in &settings.wip {
            for _ in 0..*qty {
                let unit = rt.make(true)?;
                rt.receive(edge_ids[id], unit)?
            }
        }
        rt.initial = rt.snapshot();
        rt.wake()?;
        let mut events = 0;
        let mut exhausted = true;
        while let Some((key, event)) = rt.queue.pop_first() {
            if f64::from_bits(key.0) > settings.horizon {
                exhausted = false;
                break;
            }
            events += 1;
            if events > EVENTS {
                return Err(limit("Превышен лимит событий симуляции.", ""));
            }
            rt.apply(key, event)?
        }
        for start in rt.active.values().flatten() {
            rt.nva += settings.horizon - start
        }
        rt.completed = rt.active.is_empty();
        rt.stalled = exhausted && !rt.completed;
        rt.remaining = g
            .edges
            .iter()
            .zip(&rt.buffers)
            .map(|(e, buf)| (e.id.clone(), buf.occupancy()))
            .collect();
        Ok(rt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_history_limit_preserves_final_state_on_overflow() {
        let mut sheet = pf_domain::create_empty_sheet("cap", "test");
        sheet.nodes[0].stock_qty = Some(0.);
        let input = json!(sheet);
        let validation = graph::validate(&input);
        let g = &validation.graph;
        let settings = prepare(g, &input, &validation, &Default::default()).unwrap();
        let mut rt = Runtime::execute(g, &settings, false).unwrap();
        for _ in 0..200_000 {
            rt.observe(0, "release")
        }
        let changes = rt.changes.as_ref().unwrap();
        assert_eq!(changes.len(), 200_000);
        assert_eq!(changes.last().unwrap().observation_sequence, 199_999.);
        rt.buffers[0].transit = 7;
        rt.observe(0, "transport_start");
        let history = rt.history();
        assert!(edge_buffers_at(&history, 0., 0.).unwrap().is_none());
        let EdgeBufferHistory::LimitExceeded { final_state, .. } = history else {
            panic!("overflow must discard incomplete timeline")
        };
        assert_eq!(final_state[0].in_transit_qty, 7.);
        assert_eq!(rt.sequence, 0);
    }
}
