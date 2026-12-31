use pf_domain::{
    NzpItem, OptionalNullable, ProcessSheet, ShiftMark, WorkstationGroup, create_empty_sheet,
};
use pf_engine::*;
fn sheet(qty: f64) -> ProcessSheet {
    let mut sheet = create_empty_sheet("case", "Лист");
    sheet.nodes[0].stock_qty = Some(qty);
    sheet.shift_config.time_unit_confirmed = true;
    sheet
}
fn run(sheet: &ProcessSheet, horizon: f64) -> SimulationRun {
    let graph = validate_and_normalize_sheet(sheet).normalized_graph;
    run_discrete_simulation(
        &graph,
        sheet,
        &FiniteSimulationOptions {
            horizon_sec: Some(horizon),
            ..Default::default()
        },
    )
    .unwrap()
}
#[test]
fn hash_preserves_absence_and_historical_context() {
    let mut sheet = create_empty_sheet("default", "Лист 1");
    let hash = compute_input_hash(&sheet, None);
    assert_eq!(
        hash,
        "17abf3cf687f5d6fc2fe432505f56cb4ac1b208ef800c954ea8b3057d2e6da5e"
    );
    sheet.nodes.reverse();
    sheet.nodes[0].x += 10.;
    sheet.edges.reverse();
    assert_eq!(compute_input_hash(&sheet, None), hash);
    assert_ne!(compute_input_hash(&sheet, Some("2.1.0")), hash);
    sheet.edges[0].buffer_capacity = OptionalNullable::Missing;
    assert_ne!(compute_input_hash(&sheet, None), hash)
}
#[test]
fn duplicate_source_id_produces_diagnostics() {
    let mut s = sheet(1.);
    s.nodes.push(s.nodes[0].clone());
    let result = analyze_sheet(&s, "");
    assert!(
        result
            .errors
            .iter()
            .any(|d| d.code == "DUPLICATE_ENTITY_ID")
    );
    assert!(result.simulation.is_none());
    assert!(result.normalized_graph.topological_order.is_empty())
}
#[test]
fn explicit_supply_is_not_a_target_or_a_continuous_feed() {
    let mut s = sheet(2.);
    s.nodes[0].stock_qty = None;
    let result = analyze_sheet(&s, "");
    assert!(result.effective_valid_output.is_none());
    assert!(!result.finance.division_by_zero);
    let graph = result.normalized_graph;
    let mut options = FiniteSimulationOptions {
        source_units_by_id: Some([(s.nodes[0].id.clone(), 0.)].into()),
        ..Default::default()
    };
    let empty = run_finite_simulation(&graph, &s, &options).unwrap();
    assert_eq!(empty.simulation.raw_output, 0.);
    assert!(empty.simulation.completed);
    options
        .source_units_by_id
        .as_mut()
        .unwrap()
        .insert(s.nodes[0].id.clone(), 100001.);
    let errors = run_finite_simulation(&graph, &s, &options).unwrap_err();
    assert_eq!(errors[0]["code"], "SIMULATION_LIMIT_EXCEEDED")
}
#[test]
fn horizon_includes_equal_events_and_clips_service() {
    let s = sheet(2.);
    let before = run(&s, 32.);
    assert_eq!(before.station_metrics[0].busy_time_sec, 30.);
    assert_eq!(before.station_metrics[0].processed_units, 0.);
    assert!(
        !before
            .diagnostics
            .iter()
            .any(|d| d["code"] == "SIMULATION_STALLED")
    );
    let end = run(&s, 64.);
    assert_eq!(end.simulation.good_output, 1.);
    assert_eq!(end.simulation.va_time_sec, 62.);
    assert_eq!(end.outputs[0]["unitId"], "unit_5");
    let history = end.simulation.edge_buffer_history.unwrap();
    assert_eq!(
        edge_buffers_at(&history, 62., 64.).unwrap().unwrap()[1].in_transit_qty,
        1.
    );
    assert_eq!(
        edge_buffers_at(&history, 64., 64.).unwrap().unwrap()[1].in_transit_qty,
        0.
    );
    assert!(edge_buffers_at(&history, f64::NAN, 64.).is_err());
    assert!(edge_buffers_at(&history, 65., 64.).is_err())
}
#[test]
fn partial_batch_is_not_dispatched() {
    let mut s = sheet(3.);
    s.edges[0].batch_size = 2.;
    let r = run(&s, 200.);
    assert_eq!(r.simulation.raw_output, 2.);
    assert_eq!(r.remaining_by_edge[&s.edges[0].id], 1);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d["code"] == "SIMULATION_STALLED")
    );
    assert!(!r.simulation.completed)
}
#[test]
fn full_buffer_keeps_finished_unit_in_slot_until_arrival() {
    let mut s = sheet(2.);
    s.nodes[1].time_value = Some(1.);
    s.edges[0].time_value = Some(0.);
    s.edges[1].time_value = Some(5.);
    s.edges[1].buffer_capacity = 1.0.into();
    let r = run(&s, 11.);
    let times: Vec<_> = r
        .trace
        .iter()
        .filter(|v| v["type"] == "blocked" || v["type"] == "released")
        .map(|v| v["timeSec"].as_f64().unwrap())
        .collect();
    assert_eq!(times, [2., 6.]);
    assert_eq!(r.simulation.good_output, 2.);
    assert_eq!(r.simulation.nva_time_sec, 15.)
}
#[test]
fn fanout_and_join_wait_for_both_shared_cart_deliveries() {
    let mut s = sheet(1.);
    s.edges[0].method = "Тележка".into();
    let mut branch = s.edges[0].clone();
    branch.id = "second".into();
    s.edges.push(branch);
    let r = run(&s, 66.);
    assert_eq!(r.simulation.raw_output, 1.);
    assert_eq!(r.simulation.logist_busy_time_sec, 4.);
    assert_eq!(r.simulation.first_raw_output_lead_time_sec, Some(66.));
    assert_eq!(r.simulation.nva_time_sec, 10.);
    assert!(r.simulation.completed);
    s.edges.reverse();
    assert_eq!(run(&s, 66.).trace, r.trace)
}
#[test]
fn initial_wip_and_quality_use_chronological_order() {
    let mut s = sheet(1.);
    s.shift_config.initial_wip_by_edge =
        Some([(s.edges[1].id.clone(), 1.), (s.edges[0].id.clone(), 1.)].into());
    s.shift_config.defect_sequence = Some(vec![true]);
    s.shift_config.rework_sequence = Some(vec![false, true]);
    let r = run(&s, 200.);
    assert_eq!(r.simulation.first_raw_output_lead_time_sec, Some(0.));
    assert_eq!(r.simulation.first_good_output_lead_time_sec, Some(122.));
    assert_eq!(
        (r.simulation.defect_units, r.simulation.rework_units),
        (1., 1.)
    );
    s.shift_config.rework_sequence = Some(vec![true]);
    assert!(analyze_sheet(&s, "").simulation.is_none())
}
#[test]
fn manual_errors_do_not_erase_or_replace_the_forecast() {
    let mut s = sheet(2.);
    s.shift_config.marks_mode = "manual".into();
    s.manual_marks = vec![ShiftMark {
        minute: 20.,
        fact: 4.5,
        ..Default::default()
    }];
    let a = analyze_sheet(&s, "");
    assert_eq!(a.effective_valid_output, Some(4.5));
    assert_eq!(a.simulated_valid_output, 2.);
    assert_eq!(a.finance.revenue_rub, 315000.);
    s.manual_marks.push(s.manual_marks[0].clone());
    let a = analyze_sheet(&s, "");
    assert_eq!(a.output_status, "INCOMPLETE_MANUAL_DATA");
    assert_eq!(a.simulated_valid_output, 2.);
    assert!(a.effective_valid_output.is_none());
    assert!(a.marks.is_empty())
}
#[test]
fn inventory_rounds_before_multiplication_and_excludes_fasteners() {
    let item = NzpItem {
        price_rub: 1.005,
        qty_start: 0.1,
        qty_end: 0.5,
        ..Default::default()
    };
    let mut fastener = item.clone();
    fastener.is_fastener = true;
    let r = calculate_nzp(&[item, fastener]).unwrap();
    assert_eq!(r.total_rub_without_fasteners, 0.51);
    assert_eq!(r.delta_qty_without_fasteners, 0.4);
    assert_eq!(r.items[0].share_pct, 100.);
    assert_eq!(r.items[1].share_pct, 0.);
    assert_eq!(r.fasteners_qty, 0.5)
}
#[test]
fn runtime_work_limit_returns_no_partial_forecast() {
    let mut s = sheet(70000.);
    s.nodes.remove(1);
    s.edges.remove(1);
    s.edges[0].to = s.nodes[1].id.clone();
    s.edges[0].time_value = Some(0.);
    let a = analyze_sheet(&s, "");
    assert!(a.simulation.is_none());
    assert!(a.effective_valid_output.is_none());
    assert_eq!(a.errors[0].code, "SIMULATION_LIMIT_EXCEEDED");
    assert_eq!(
        a.errors[0].message_ru,
        "Превышен лимит вычислительной работы симуляции."
    );
}
#[test]
fn rebalance_moves_only_compatible_boundary_steps() {
    let mut s = sheet(10.);
    let op = s.nodes.remove(1);
    for id in ["a", "b"] {
        s.groups.push(WorkstationGroup {
            id: id.into(),
            code: id.into(),
            title: id.into(),
            kind: "workstation".into(),
            staff: 1.,
            ..Default::default()
        })
    }
    for (id, group, step_no, seconds) in [
        ("a1", "a", 1., 80.),
        ("a2", "a", 2., 100.),
        ("b1", "b", 1., 20.),
    ] {
        let mut step = op.clone();
        step.id = id.into();
        step.kind = "step".into();
        step.station_group_id = Some(group.into());
        step.step_no = Some(step_no);
        step.time_value = Some(seconds);
        s.nodes.push(step)
    }
    s.edges[0].to = "a".into();
    s.edges[1].from = "b".into();
    let mut between = s.edges[0].clone();
    between.id = "between".into();
    between.from = "a".into();
    between.to = "b".into();
    s.edges.push(between);
    let p = propose_optimizations(&s);
    assert_eq!(p[1].before.bottleneck_load_pct, Some(150.));
    assert_eq!(p[1].after.bottleneck_load_pct, Some(100.));
    assert_eq!(p[1].moved_steps[0].step_id, "a2");
    let copy = apply_optimization_proposal(&s, "rebalance_bottleneck", "new", "Новый").unwrap();
    assert_eq!(copy.nodes[3].station_group_id.as_deref(), Some("b"));
    assert_eq!(s.nodes[3].station_group_id.as_deref(), Some("a"));
    s.nodes[3].tooling = Some("Стенд".into());
    assert!(!propose_optimizations(&s)[1].applicable)
}

#[test]
fn linear_adapter_preserves_partial_service() {
    let mut graph = validate_and_normalize_sheet(&sheet(0.)).normalized_graph;
    let r = simulate_linear_flow(&graph, 3., 125.).unwrap();
    assert_eq!(r.output_lead_times_sec, [64., 124.]);
    assert_eq!(r.mean_raw_lead_time_sec, Some(94.));
    assert_eq!(r.va_time_sec, 123.);
    assert!(!r.completed);
    graph.edges[0].batch_size = 2.;
    assert!(simulate_linear_flow(&graph, 3., 125.).is_err())
}
#[test]
fn metrics_handle_ambiguous_observations_and_unknown_manual_output() {
    let mut s = sheet(3.);
    s.shift_config.quality_yield_pct = 50.;
    let mut r = run(&s, s.shift_config.duration_min * 60.);
    let a = analyze_sheet(&s, "");
    let basis = resolve_metrics_output(&s, Some(&r.simulation));
    assert_eq!(basis.effective_good_output, Some(1.));
    assert_eq!(basis.quality_yield_pct, Some(100. * (1. / 3.)));
    let m = compute_metrics_and_bzp(&s, &a.normalized_graph, &r, &a.finance);
    assert_eq!(m.bzp, a.bzp);
    assert_eq!(m.station_metrics[0].load_pct, Some(50.));
    r.station_metrics.push(r.station_metrics[0].clone());
    let ambiguous = compute_metrics_and_bzp(&s, &a.normalized_graph, &r, &a.finance);
    assert_eq!(ambiguous.takt_status, "NOT_APPLICABLE");
    assert!(ambiguous.station_metrics[0].load_pct.is_none());
    s.shift_config.marks_mode = "manual".into();
    let unknown = resolve_metrics_output(&s, Some(&r.simulation));
    assert_eq!(unknown.source, "unavailable");
    assert!(unknown.quality_yield_pct.is_none());
    assert!(unknown.effective_good_output.is_none())
}
#[test]
fn fractional_input_keeps_the_original_binary_value() {
    let mut s = sheet(2.);
    s.nodes[1].time_value = Some(1.6500000000000001);
    let bytes = serde_json::to_vec(&s).unwrap();
    let parsed: ProcessSheet = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(parsed.nodes[1].time_value, s.nodes[1].time_value);
    assert_eq!(
        compute_input_hash(&parsed, None),
        compute_input_hash(&s, None)
    );
    let a = analyze_sheet(&parsed, "");
    assert!(
        a.simulation
            .unwrap()
            .logist_busy_time_sec
            .is_sign_positive()
    )
}
#[test]
fn malformed_inventory_draft_yields_diagnostic() {
    let mut raw = serde_json::json!(sheet(2.));
    raw["nzpItems"] = serde_json::json!([{"priceRub":1,"qtyEnd":1,"qtyStart":0}]);
    let result = analyze_sheet_value(&raw, "");
    assert!(!result.is_valid);
    assert!(result.errors.iter().any(|d| d.field_path == "nzpItems"));
    assert!(
        analyze_sheet_value(&serde_json::json!({}), "")
            .simulation
            .is_none()
    );
}
#[test]
fn subnormal_and_maximum_cycle_loads_keep_representable_values() {
    let mut s = sheet(1.);
    let a = analyze_sheet(&s, "");
    let r = run(&s, 70.);
    let mut g = a.normalized_graph;
    let min = f64::from_bits(1);
    for (d, takt, expected) in [
        (min, 150., min),
        (min, 200., 0.),
        (f64::MAX, f64::MAX, 100.),
    ] {
        s.shift_config.takt_sec = takt;
        g.stations
            .iter_mut()
            .find(|st| st.staff == 1.)
            .unwrap()
            .elapsed_cycle_sec = Some(d);
        let m = compute_metrics_and_bzp(&s, &g, &r, &a.finance);
        assert_eq!(m.bottleneck.load_pct, Some(expected))
    }
}

#[test]
fn invalid_times_have_distinct_hashes_and_do_not_become_missing_times() {
    let mut s = sheet(1.);
    let mut hashes = std::collections::BTreeSet::new();
    for time in [
        None,
        Some(f64::NAN),
        Some(f64::INFINITY),
        Some(f64::NEG_INFINITY),
    ] {
        s.nodes[1].time_value = time;
        let a = analyze_sheet(&s, "");
        assert_eq!(
            a.calculation_metadata.input_hash,
            compute_input_hash(&s, None)
        );
        assert!(hashes.insert(a.calculation_metadata.input_hash));
        assert!(a.errors.iter().any(|d| d.field_path == "nodes[1].timeValue"
            && d.code
                == if time.is_none() {
                    "MISSING_TIME_VALUE"
                } else {
                    "NEGATIVE_VALUE"
                }))
    }
}
#[test]
fn historical_hash_uses_explicit_schema_and_engine_context() {
    let mut input = serde_json::json!({"schemaVersion":2,"groups":[],"nodes":[],"edges":[],"shiftConfig":{},"manualMarks":[],"nzpItems":[],"safety":{},"personnel":{},"finance":{},"testDivZeroMode":false});
    assert_eq!(
        compute_input_hash_value(&input, "2.1.0-provisional"),
        "6a8ab9daabeb5fea31f37140acb8e917d9f4e27e0b67902867b8dd1837c27e6a"
    );
    input["schemaVersion"] = serde_json::json!(3);
    assert_eq!(
        compute_input_hash_value(&input, "2.2.0-provisional"),
        "82522dda851e0a0dd17134905c451e7f954b241954d1d3715d4e75f8decc42b5"
    )
}
