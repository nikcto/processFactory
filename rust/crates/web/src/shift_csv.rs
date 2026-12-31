//! The shift table and its Russian Excel export share the same availability rules.
use crate::{items, number, text};
use serde_json::Value;

pub fn financial_available(a: &Value) -> bool {
    !items(a, "errors").iter().any(|e| {
        let p = text(e, "fieldPath");
        p == "finance" || p.starts_with("finance.") || p == "nzpItems" || p.starts_with("nzpItems[")
    })
}

pub fn metric_value<'a>(a: &'a Value, path: &str) -> Option<&'a Value> {
    if (path.starts_with("/finance") || path.starts_with("/nzp")) && !financial_available(a)
        || matches!(
            path,
            "/finance/profitRub" | "/finance/revenueRub" | "/finance/unitCostRub"
        ) && a["effectiveValidOutput"].is_null()
    {
        return None;
    }
    a.pointer(path).filter(|v| !v.is_null())
}

pub fn control_minutes(cfg: &Value) -> Vec<f64> {
    let duration = number(cfg, "durationMin");
    let mut minutes: Vec<_> = if cfg["controlMarkMinutes"].is_null() {
        (1..=10).map(|i| f64::from(i * 2)).collect()
    } else {
        items(cfg, "controlMarkMinutes")
            .iter()
            .filter_map(Value::as_f64)
            .collect()
    };
    minutes.retain(|m| *m <= duration);
    minutes.push(duration);
    minutes.sort_by(f64::total_cmp);
    minutes.dedup();
    minutes
}

pub fn planned(cfg: &Value, minute: f64) -> Option<f64> {
    if cfg["planProfile"] == "custom" {
        cfg["customPlanByMinute"][minute.to_string()].as_f64()
    } else {
        Some((number(cfg, "targetOutput") * minute / number(cfg, "durationMin").max(1.)).round())
    }
}

pub fn plan_at(cfg: &Value, minute: f64, mark: Option<&Value>) -> Option<f64> {
    match mark.and_then(|m| m["plan"].as_f64()) {
        None if cfg["marksMode"] == "manual" => planned(cfg, minute),
        plan => plan,
    }
}

fn decimal(n: f64) -> String {
    n.to_string().replace('.', ",")
}

fn numeric(v: &Value) -> String {
    v.as_f64().map(decimal).unwrap_or_default()
}

fn cell(value: &str) -> String {
    // CSV quoting alone does not keep a user-supplied formula from executing in Excel.
    let trimmed =
        value.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}');
    let prefix = if trimmed.starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    if value.contains([';', '"', '\r', '\n']) || !prefix.is_empty() {
        format!("\"{prefix}{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

fn mark(a: &Value, minute: f64) -> &Value {
    let marks = items(a, "marks");
    let index = marks.partition_point(|m| number(m, "minute") < minute);
    marks
        .get(index)
        .filter(|m| m["minute"].as_f64() == Some(minute))
        .unwrap_or(&Value::Null)
}

/// Export already-computed marks. For manual sheets, pass the separate automatic
/// scenario shown in the shift tab as `forecast`. Missing values stay blank.
pub fn export(sheet: &Value, analysis: &Value, forecast: &Value) -> Result<String, String> {
    let cfg = &sheet["shiftConfig"];
    let manual = cfg["marksMode"] == "manual";
    if items(analysis, "errors")
        .iter()
        .any(|e| text(e, "fieldPath").starts_with("manualMarks"))
    {
        return Err("Исправьте ошибки ручных отметок перед выгрузкой смены.".into());
    }
    let duration = number(cfg, "durationMin");
    if duration <= 0.
        || items(analysis, "errors")
            .iter()
            .any(|e| text(e, "fieldPath").starts_with("shiftConfig.controlMarkMinutes"))
    {
        return Err("Проверьте длительность смены и контрольные минуты перед выгрузкой.".into());
    }
    let source = if manual {
        "Ручной факт"
    } else {
        "Прогноз модели"
    };
    let status = if sheet["testDivZeroMode"] == true {
        "Тестовый нулевой выпуск"
    } else {
        match text(analysis, "outputStatus") {
            "INCOMPLETE_MANUAL_DATA" => "Нет итогового ручного факта",
            "INVALID_GRAPH" => "Ошибка схемы",
            "OK" if analysis["effectiveValidOutput"].is_number() => "Рассчитан",
            _ => "Недоступен",
        }
    };
    let mut csv = String::from(concat!(
        "\u{feff}Лист;Источник;Минута;План, шт;Прогноз годных, шт;Ручной факт, шт;Отклонение, шт;Причина;",
        "Выпуск годных, шт;ВПП модели, с;Себестоимость, ₽/шт;Прибыль, ₽;Статус выпуска\r\n"
    ));
    let name = cell(text(sheet, "name"));
    for minute in control_minutes(cfg) {
        let m = mark(analysis, minute);
        let model = if manual { mark(forecast, minute) } else { m };
        let total = |path| {
            if minute == duration {
                metric_value(analysis, path)
                    .map(numeric)
                    .unwrap_or_default()
            } else {
                String::new()
            }
        };
        let row = [
            name.clone(),
            source.into(),
            decimal(minute),
            plan_at(cfg, minute, Some(m))
                .map(decimal)
                .unwrap_or_default(),
            numeric(&model["fact"]),
            if manual {
                numeric(&m["fact"])
            } else {
                String::new()
            },
            numeric(&m["deviation"]),
            cell(text(m, "reason")),
            total("/effectiveValidOutput"),
            total("/simulatedVppSec"),
            total("/finance/unitCostRub"),
            total("/finance/profitRub"),
            if minute == duration {
                status.into()
            } else {
                String::new()
            },
        ];
        csv.push_str(&row.join(";"));
        csv.push_str("\r\n");
    }
    Ok(csv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sheet() -> Value {
        let mut s = pf_domain::create_empty_sheet("test", "Смена 1");
        s.shift_config.time_unit_confirmed = true;
        s.nodes[0].stock_qty = Some(1.);
        json!(s)
    }

    fn analyze(sheet: &Value) -> Value {
        json!(pf_engine::analyze_sheet_value(
            sheet,
            "2026-12-30T00:00:00Z"
        ))
    }

    #[test]
    fn auto_preserves_decimal_precision_and_zero_without_inventing_manual_fact() {
        let s = json!({"name":"Лист", "shiftConfig":{"durationMin":1.5,"controlMarkMinutes":[0.25,1.5]}});
        let a = json!({"marks":[{"minute":0.25,"plan":1,"fact":0,"deviation":-1},
            {"minute":1.5,"plan":2,"fact":1,"deviation":-1}],"effectiveValidOutput":1,
            "simulatedVppSec":42.125,"finance":{"unitCostRub":3.004,"profitRub":-1.25},"outputStatus":"OK"});
        let csv = export(&s, &a, &Value::Null).unwrap();
        assert!(csv.starts_with("\u{feff}Лист;Источник;Минута;"));
        let rows: Vec<_> = csv.split_terminator("\r\n").collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], "Лист;Прогноз модели;0,25;1;0;;-1;;;;;;");
        assert_eq!(
            rows[2],
            "Лист;Прогноз модели;1,5;2;1;;-1;;1;42,125;3,004;-1,25;Рассчитан"
        );
    }

    #[test]
    fn manual_missing_end_never_borrows_forecast_or_finance_defaults() {
        let mut s = sheet();
        let forecast = analyze(&s);
        s["shiftConfig"]["marksMode"] = json!("manual");
        s["manualMarks"] = json!([{"minute":2,"plan":1,"fact":0,"reason":"Ремонт"}]);
        let csv = export(&s, &analyze(&s), &forecast).unwrap();
        let first: Vec<_> = csv.lines().nth(1).unwrap().split(';').collect();
        let last: Vec<_> = csv.lines().last().unwrap().split(';').collect();
        assert_eq!(&first[5..8], &["0", "-1", "Ремонт"]);
        assert_eq!(&last[3..5], &["10", "1"]);
        assert_eq!(&last[5..9], &["", "", "", ""]);
        assert_eq!(&last[10..], &["", "", "Нет итогового ручного факта"]);
    }

    #[test]
    fn missing_manual_marks_use_custom_plan_only_where_defined() {
        let s = json!({"name":"Цех", "shiftConfig":{"durationMin":3,"marksMode":"manual",
            "controlMarkMinutes":[1,2],"planProfile":"custom","customPlanByMinute":{"1":0,"3":7}}});
        let csv = export(&s, &Value::Null, &Value::Null).unwrap();
        let rows: Vec<_> = csv
            .lines()
            .skip(1)
            .map(|row| row.split(';').collect::<Vec<_>>())
            .collect();
        assert_eq!(&rows[0][2..7], &["1", "0", "", "", ""]);
        assert_eq!(&rows[1][2..7], &["2", "", "", "", ""]);
        assert_eq!(&rows[2][2..7], &["3", "7", "", "", ""]);
    }

    #[test]
    fn manual_zero_at_end_is_a_result_and_unit_cost_stays_blank() {
        let mut s = sheet();
        s["shiftConfig"]["marksMode"] = json!("manual");
        s["shiftConfig"]["controlMarkMinutes"] = json!([2]);
        s["manualMarks"] = json!([{"minute":20,"plan":10,"fact":0,"reason":"Стоп"}]);
        let csv = export(&s, &analyze(&s), &Value::Null).unwrap();
        let last: Vec<_> = csv.lines().last().unwrap().split(';').collect();
        assert_eq!(&last[2..9], &["20", "10", "", "0", "-10", "Стоп", "0"]);
        assert_eq!(last[10], "");
        assert!(last[11].starts_with('-'));
    }

    #[test]
    fn invalid_manual_sequence_is_rejected() {
        let mut s = sheet();
        s["shiftConfig"]["marksMode"] = json!("manual");
        s["manualMarks"] = json!([{"minute":2,"plan":1,"fact":2,"reason":""},
            {"minute":20,"plan":10,"fact":1,"reason":""}]);
        assert!(
            export(&s, &analyze(&s), &Value::Null)
                .unwrap_err()
                .contains("ручных отметок")
        );
    }

    #[test]
    fn text_quotes_and_formula_prefixes_are_safe_without_changing_numbers() {
        let s = json!({"name":"Цех; \"А\"", "shiftConfig":{"durationMin":1,"marksMode":"manual"}});
        let a = json!({"marks":[{"minute":1,"fact":0,"plan":3,"deviation":-3,"reason":"\t=1+1;\nПауза"}]});
        let csv = export(&s, &a, &Value::Null).unwrap();
        assert!(csv.contains("\r\n\"Цех; \"\"А\"\"\";Ручной факт;1;3;;0;-3;\"'\t=1+1;\nПауза\";"));
    }

    #[test]
    fn inventory_or_finance_errors_hide_financial_results_but_not_output() {
        for path in ["nzpItems[1].priceRub", "finance.operatorWageRub"] {
            let a = json!({"errors":[{"fieldPath":path}],"effectiveValidOutput":2,"finance":{"profitRub":3}});
            assert_eq!(metric_value(&a, "/effectiveValidOutput"), Some(&json!(2)));
            assert_eq!(metric_value(&a, "/finance/profitRub"), None);
        }
    }
}
