use crate::graph::Graph;
use crate::*;
use num_bigint::BigInt;
use num_traits::{One, Signed, ToPrimitive, Zero};

#[derive(Clone)]
struct Rational {
    numerator: BigInt,
    denominator: BigInt,
}
fn nonnegative(v: f64, path: &str) -> Result<f64, String> {
    if !v.is_finite() || !(0.0..=MAX_SAFE).contains(&v) {
        Err(format!(
            "{path}: требуется конечное неотрицательное безопасное число."
        ))
    } else {
        Ok(v)
    }
}
fn safe(v: &BigInt, path: &str) -> Result<f64, String> {
    if v.abs() > BigInt::from(MAX_SAFE as u64) {
        Err(format!(
            "{path}: результат превышает безопасный диапазон чисел."
        ))
    } else {
        v.to_f64()
            .ok_or_else(|| format!("{path}: результат превышает безопасный диапазон чисел."))
    }
}
fn decimal(v: f64, path: &str) -> Result<Rational, String> {
    nonnegative(v, path)?;
    let raw = crate::hash::js_number(v);
    let (coefficient, exponent) = raw.split_once('e').unwrap_or((&raw, "0"));
    let (whole, fraction) = coefficient.split_once('.').unwrap_or((coefficient, ""));
    let scale = fraction.len() as i32 - exponent.parse::<i32>().unwrap_or(0);
    let digits = format!("{whole}{fraction}")
        .parse::<BigInt>()
        .map_err(|_| format!("{path}: некорректное десятичное число."))?;
    Ok(if scale >= 0 {
        Rational {
            numerator: digits,
            denominator: BigInt::from(10).pow(scale as u32),
        }
    } else {
        Rational {
            numerator: digits * BigInt::from(10).pow((-scale) as u32),
            denominator: BigInt::one(),
        }
    })
}
fn round(numerator: BigInt, denominator: BigInt) -> BigInt {
    let negative = numerator.is_negative();
    let rounded = (numerator.abs() + &denominator / 2) / denominator;
    if negative { -rounded } else { rounded }
}
pub(crate) fn kopecks(v: f64, path: &str) -> Result<BigInt, String> {
    let d = decimal(v, path)?;
    let result = round(d.numerator * 100, d.denominator);
    safe(&result, path)?;
    Ok(result)
}
pub(crate) fn rubles(v: &BigInt, path: &str) -> Result<f64, String> {
    Ok(safe(v, path)? / 100.)
}
fn count(v: f64, path: &str, min: f64) -> Result<BigInt, String> {
    nonnegative(v, path)?;
    if v.fract() != 0. || v < min {
        return Err(format!(
            "{path}: требуется целое безопасное число не меньше {min}."
        ));
    }
    Ok(BigInt::from(v as u64))
}
fn sum_decimals(values: impl Iterator<Item = f64>, path: &str) -> Result<Rational, String> {
    let parts: Vec<_> = values.map(|v| decimal(v, path)).collect::<Result<_, _>>()?;
    let denominator = parts
        .iter()
        .map(|p| p.denominator.clone())
        .max()
        .unwrap_or_else(BigInt::one);
    let numerator = parts
        .into_iter()
        .map(|p| p.numerator * (&denominator / p.denominator))
        .sum();
    Ok(Rational {
        numerator,
        denominator,
    })
}
fn quantity(v: &Rational, path: &str) -> Result<f64, String> {
    if v.numerator.abs() > BigInt::from(MAX_SAFE as u64) * &v.denominator {
        return Err(format!(
            "{path}: результат превышает безопасный диапазон чисел."
        ));
    }
    format!("{}e-{}", v.numerator, v.denominator.to_string().len() - 1)
        .parse::<f64>()
        .map_err(|_| format!("{path}: некорректное количество."))
}
fn scale(amount: BigInt, factor: &Rational) -> BigInt {
    round(amount * &factor.numerator, factor.denominator.clone())
}

pub(crate) fn inventory(items: &Value) -> Result<(Value, BigInt), String> {
    let items = arr(items);
    let total_qty = sum_decimals(
        items
            .iter()
            .filter(|v| !b(&v["isFastener"]))
            .map(|v| n(&v["qtyEnd"])),
        "nzpItems.qtyEnd",
    )?;
    let start_qty = sum_decimals(
        items
            .iter()
            .filter(|v| !b(&v["isFastener"]))
            .map(|v| n(&v["qtyStart"])),
        "nzpItems.qtyStart",
    )?;
    let fasteners = sum_decimals(
        items
            .iter()
            .filter(|v| b(&v["isFastener"]))
            .map(|v| n(&v["qtyEnd"])),
        "nzpItems.qtyEnd",
    )?;
    let denominator = total_qty
        .denominator
        .clone()
        .max(start_qty.denominator.clone());
    let delta = Rational {
        numerator: &total_qty.numerator * (&denominator / &total_qty.denominator)
            - &start_qty.numerator * (&denominator / &start_qty.denominator),
        denominator,
    };
    let mut total = BigInt::zero();
    let mut rows = vec![];
    for (i, item) in items.iter().enumerate() {
        let path = format!("nzpItems[{i}]");
        nonnegative(n(&item["qtyStart"]), &format!("{path}.qtyStart"))?;
        let qty = decimal(n(&item["qtyEnd"]), &format!("{path}.qtyEnd"))?;
        let amount = scale(
            kopecks(n(&item["priceRub"]), &format!("{path}.priceRub"))?,
            &qty,
        );
        safe(&amount, &format!("{path}.rowTotalRub"))?;
        if !b(&item["isFastener"]) {
            total += &amount;
        }
        rows.push((item.clone(), amount));
    }
    quantity(&start_qty, "nzpItems.qtyStart")?;
    let rows = rows
        .into_iter()
        .map(|(mut item, amount)| -> Result<Value, String> {
            item["rowTotalRub"] = json!(rubles(&amount, "nzp.rowTotalRub")?);
            item["sharePct"] = json!(if b(&item["isFastener"]) || total.is_zero() {
                0.
            } else {
                amount.to_f64().unwrap_or(0.) / total.to_f64().unwrap_or(1.) * 100.
            });
            item["includedInTotal"] = json!(!b(&item["isFastener"]));
            Ok(item)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((
        json!({"totalQtyWithoutFasteners":quantity(&total_qty,"nzp.totalQtyWithoutFasteners")?,"totalRubWithoutFasteners":rubles(&total,"nzp.totalRubWithoutFasteners")?,"deltaQtyWithoutFasteners":quantity(&delta,"nzp.deltaQtyWithoutFasteners")?,"fastenersQty":quantity(&fasteners,"nzp.fastenersQty")?,"items":rows}),
        total,
    ))
}

/// Ending work in progress, excluding fasteners from the totals and shares.
pub fn calculate_nzp(items: &[pf_domain::NzpItem]) -> Result<pf_domain::NzpResult, String> {
    serde_json::from_value(inventory(&json!(items))?.0).map_err(|e| e.to_string())
}
/// Shift accounting using integer kopecks with half-up decimal rounding.
pub fn calculate_finance(
    sheet: &pf_domain::ProcessSheet,
    graph: &pf_domain::NormalizedGraph,
    good_output: Option<f64>,
    defect_units: f64,
) -> Result<
    (
        pf_domain::FinanceResult,
        Vec<pf_domain::ValidationDiagnostic>,
    ),
    String,
> {
    let (f, ds) = calculate(&sheet_value(sheet), graph, good_output, defect_units)?;
    Ok((
        f,
        serde_json::from_value(json!(ds)).map_err(|e| e.to_string())?,
    ))
}

const MONEY_FIELDS: [&str; 14] = [
    "operatorWageRub",
    "logistWageRub",
    "otkWageRub",
    "prodLeadWageRub",
    "laborManagerWageRub",
    "imprManagerWageRub",
    "areaRatePerSqmRub",
    "tableCostRub",
    "screwdriverCostRub",
    "materialCostPerUnitRub",
    "fixedOverheadOhrRub",
    "safetyFinePerViolationRub",
    "revenuePerUnitRub",
    "clientClaimsRub",
];
pub(crate) fn calculate(
    sheet: &Value,
    graph: &Graph,
    good: Option<f64>,
    defects: f64,
) -> Result<(pf_domain::FinanceResult, Vec<Value>), String> {
    let config = &sheet["finance"];
    for key in MONEY_FIELDS {
        kopecks(n(&config[key]), &format!("finance.{key}"))?;
    }
    for key in [
        "logistCount",
        "otkCount",
        "imprManagerCount",
        "screwdriversCount",
    ] {
        count(n(&config[key]), &format!("finance.{key}"), 0.)?;
    }
    for key in ["shiftCountPerPeriod", "workingDaysPerPeriod"] {
        count(n(&config[key]), &format!("finance.{key}"), 1.)?;
    }
    nonnegative(
        n(&config["depreciationPeriodShifts"]),
        "finance.depreciationPeriodShifts",
    )?;
    if n(&config["depreciationPeriodShifts"]) < 1. {
        return Err(
            "finance.depreciationPeriodShifts: срок амортизации должен быть не меньше 1.".into(),
        );
    }
    nonnegative(n(&config["totalAreaSqm"]), "finance.totalAreaSqm")?;
    nonnegative(
        n(&config["fixedOverheadAllocationFactor"]),
        "finance.fixedOverheadAllocationFactor",
    )?;
    if n(&config["fixedOverheadAllocationFactor"]) > 1. {
        return Err(
            "finance.fixedOverheadAllocationFactor: доля должна быть в диапазоне 0..1.".into(),
        );
    }
    if let Some(good) = good {
        nonnegative(good, "goodOutput")?;
    }
    nonnegative(defects, "defectUnits")?;
    for st in &graph.stations {
        count(st.staff, &format!("stations.{}.staff", st.id), 0.)?;
        nonnegative(st.area_sqm, &format!("stations.{}.areaSqm", st.id))?;
        for (key, v) in [
            ("tableCostRub", st.table_cost_rub),
            ("equipmentCostRub", st.equipment_cost_rub),
            ("overheadRub", st.overhead_rub),
        ] {
            kopecks(v, &format!("stations.{}.{key}", st.id))?;
        }
    }
    for e in &graph.edges {
        kopecks(e.cost_rub, &format!("edges.{}.costRub", e.id))?;
    }
    for v in arr(&sheet["safety"]["violations"]) {
        count(
            n(&v["count"]),
            &format!("safety.violations.{}.count", s(&v["id"])),
            0.,
        )?;
    }
    let output = if b(&sheet["testDivZeroMode"]) {
        Some(0.)
    } else {
        good
    };
    let produced = sum_decimals(
        [output.unwrap_or(0.), defects].into_iter(),
        "finance.producedUnits",
    )?;
    quantity(&produced, "finance.producedUnits")?;
    let productive: Vec<_> = graph
        .stations
        .iter()
        .filter(|st| active(&st.kind))
        .collect();
    let operators: BigInt = productive
        .iter()
        .filter(|st| !st.is_otk && st.kind != "otk")
        .map(|st| count(st.staff, "stations.staff", 0.))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum();
    let derive = b(&config["deriveCountsFromGraph"]);
    let otk = if derive {
        productive
            .iter()
            .filter(|st| st.is_otk || st.kind == "otk")
            .map(|st| count(st.staff, "stations.staff", 0.))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .sum()
    } else {
        count(n(&config["otkCount"]), "finance.otkCount", 0.)?
    };
    let needs_logist = graph
        .edges
        .iter()
        .any(|e| e.requires_shared_logist || e.method == "Тележка");
    let logists = if derive {
        if needs_logist {
            count(
                if n(&config["logistCount"]) == 0. {
                    1.
                } else {
                    n(&config["logistCount"])
                },
                "finance.logistCount",
                0.,
            )?
        } else {
            BigInt::zero()
        }
    } else {
        count(n(&config["logistCount"]), "finance.logistCount", 0.)?
    };
    let tables: Vec<_> = productive
        .iter()
        .filter(|st| {
            st.kind != "zone"
                && (st.is_group || matches!(st.kind.as_str(), "workstation" | "assembly" | "otk"))
        })
        .collect();
    let shifts = count(
        n(&config["shiftCountPerPeriod"]),
        "finance.shiftCountPerPeriod",
        1.,
    )?;
    let rate = |key: &str| kopecks(n(&config[key]), &format!("finance.{key}"));
    let labor = |key: &str, headcount: &BigInt| -> Result<BigInt, String> {
        Ok(round(rate(key)? * headcount, shifts.clone()))
    };
    let area = if n(&config["totalAreaSqm"]) > 0. {
        decimal(n(&config["totalAreaSqm"]), "finance.totalAreaSqm")?
    } else {
        sum_decimals(
            graph.stations.iter().map(|st| st.area_sqm),
            "stations.areaSqm",
        )?
    };
    let allocation = decimal(
        n(&config["fixedOverheadAllocationFactor"]),
        "finance.fixedOverheadAllocationFactor",
    )?;
    let (_, ending) = inventory(&sheet["nzpItems"])?;
    let table_cost: BigInt = tables
        .iter()
        .map(|st| {
            kopecks(
                if st.is_group || st.table_cost_rub > 0. {
                    st.table_cost_rub
                } else {
                    n(&config["tableCostRub"])
                },
                &format!("stations.{}.tableCostRub", st.id),
            )
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum();
    let graph_equipment: BigInt = productive
        .iter()
        .map(|st| {
            kopecks(
                st.equipment_cost_rub,
                &format!("stations.{}.equipmentCostRub", st.id),
            )
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum();
    let equipment = if derive && graph_equipment > BigInt::zero() {
        graph_equipment
    } else {
        rate("screwdriverCostRub")?
            * count(
                n(&config["screwdriversCount"]),
                "finance.screwdriversCount",
                0.,
            )?
    };
    let capex = table_cost + equipment;
    safe(&capex, "finance.capex")?;
    let capital = match s(&config["depreciationMode"]) {
        "per_period_allocated" => {
            let p = decimal(
                n(&config["depreciationPeriodShifts"]),
                "finance.depreciationPeriodShifts",
            )?;
            round(capex * p.denominator, p.numerator)
        }
        "full_capex_shift_provisional" => capex,
        _ => BigInt::zero(),
    };
    let node_overhead: BigInt = graph
        .stations
        .iter()
        .map(|st| kopecks(st.overhead_rub, "stations.overheadRub"))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum();
    let transport: BigInt = graph
        .edges
        .iter()
        .map(|e| kopecks(e.cost_rub, "edges.costRub"))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum();
    let violations: BigInt = arr(&sheet["safety"]["violations"])
        .iter()
        .map(|v| count(n(&v["count"]), "safety.violations.count", 0.))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum();
    let money = [
        ("operatorsLaborRub", labor("operatorWageRub", &operators)?),
        ("otkLaborRub", labor("otkWageRub", &otk)?),
        ("logistLaborRub", labor("logistWageRub", &logists)?),
        (
            "managementLaborRub",
            round(
                rate("prodLeadWageRub")?
                    + rate("laborManagerWageRub")?
                    + rate("imprManagerWageRub")?
                        * count(
                            n(&config["imprManagerCount"]),
                            "finance.imprManagerCount",
                            0.,
                        )?,
                shifts.clone(),
            ),
        ),
        (
            "areaRentRub",
            round(
                rate("areaRatePerSqmRub")? * area.numerator,
                area.denominator * &shifts,
            ),
        ),
        ("tablesAndEquipmentRub", capital),
        (
            "fixedOverheadRub",
            round(
                rate("fixedOverheadOhrRub")? * allocation.numerator,
                allocation.denominator,
            ),
        ),
        ("nodeOverheadRub", round(node_overhead, shifts)),
        ("transportCostRub", scale(transport, &produced)),
        (
            "materialsConsumedRub",
            scale(rate("materialCostPerUnitRub")?, &produced),
        ),
        (
            "safetyFinesRub",
            rate("safetyFinePerViolationRub")? * violations,
        ),
        ("clientClaimsRub", rate("clientClaimsRub")?),
        ("endingWipReferenceRub", ending),
    ];
    let include_wip = s(&config["costAccountingMode"]) == "rck_stand_provisional";
    let total: BigInt = money
        .iter()
        .filter(|(key, _)| include_wip || *key != "endingWipReferenceRub")
        .map(|(_, v)| v)
        .sum();
    let output_qty = decimal(output.unwrap_or(0.), "goodOutput")?;
    let revenue = scale(rate("revenuePerUnitRub")?, &output_qty);
    let breakdown: serde_json::Map<String, Value> = money
        .iter()
        .map(|(key, v)| {
            Ok((
                key.to_string(),
                json!(rubles(v, &format!("finance.breakdown.{key}"))?),
            ))
        })
        .collect::<Result<_, String>>()?;
    let result = pf_domain::FinanceResult {
        accounting_status: "PROVISIONAL".into(),
        cost_period: s(&config["costPeriod"]).into(),
        cost_accounting_mode: s(&config["costAccountingMode"]).into(),
        depreciation_mode: s(&config["depreciationMode"]).into(),
        derived_operator_count: safe(&operators, "finance.derivedOperatorCount")?,
        derived_otk_count: safe(&otk, "finance.derivedOtkCount")?,
        derived_logist_count: safe(&logists, "finance.derivedLogistCount")?,
        derived_tables_count: tables.len() as f64,
        breakdown: serde_json::from_value(Value::Object(breakdown)).map_err(|e| e.to_string())?,
        total_period_cost_rub: rubles(&total, "finance.totalPeriodCostRub")?,
        revenue_rub: rubles(&revenue, "finance.revenueRub")?,
        profit_rub: rubles(&(revenue - &total), "finance.profitRub")?,
        unit_cost_rub: if output.is_none() || output == Some(0.) {
            None
        } else {
            Some(rubles(
                &round(&total * &output_qty.denominator, output_qty.numerator),
                "finance.unitCostRub",
            )?)
        },
        division_by_zero: output == Some(0.),
        cost_scope_label_ru: if output.is_none() {
            "Предварительная неполная сумма затрат одной смены: выпуск неизвестен."
        } else if include_wip {
            "Предварительные затраты одной смены с конечным НЗП (стенд РЦК)."
        } else {
            "Предварительные затраты одной смены без конечного НЗП."
        }
        .into(),
    };
    let ids = vec![s(&sheet["id"]).to_owned()];
    let mut ds = vec![warning(
        "PROVISIONAL_FINANCE_PERIOD",
        "Финансовая модель предварительная: ставки периода приведены к одной смене; правила периода и амортизации требуют подтверждения.",
        "finance.costPeriod",
        &ids,
    )];
    if s(&config["costAccountingMode"]) == "rck_stand_provisional" {
        ds.push(warning("LEGACY_RCK_WIP_DOUBLE_COUNT_RISK","Режим стенда РЦК прибавляет конечный НЗП к расходам; возможен двойной учёт материалов.","finance.costAccountingMode",&ids));
    }
    if output.is_none() {
        ds.push(warning("INCOMPLETE_MANUAL_DATA","Выпуск неизвестен: показана неполная сумма затрат с материалами только известного брака; выручка и себестоимость не определены.","manualMarks",&ids));
    } else if output == Some(0.) {
        ds.push(warning(
            "DIVISION_BY_ZERO",
            "При нулевом выпуске себестоимость единицы не определена.",
            "finance.unitCostRub",
            &ids,
        ));
    }
    let priced: Vec<_> = graph
        .edges
        .iter()
        .filter(|e| e.cost_rub > 0.)
        .map(|e| e.id.clone())
        .collect();
    if !priced.is_empty() {
        ds.push(warning("PROVISIONAL_FINANCE_PERIOD","Транспорт предварительно оценён как сумма ставок всех рёбер на каждое выпущенное и бракованное изделие; фактическое число перевозок не передано.","edges.costRub",&priced));
    }
    Ok((result, ds))
}
pub(crate) fn unavailable(sheet: &Value) -> pf_domain::FinanceResult {
    let config = &sheet["finance"];
    pf_domain::FinanceResult{accounting_status:"PROVISIONAL".into(),cost_period:s(&config["costPeriod"]).into(),cost_accounting_mode:s(&config["costAccountingMode"]).into(),depreciation_mode:s(&config["depreciationMode"]).into(),cost_scope_label_ru:"Финансовая модель не рассчитана: исправьте ошибки ввода. Числовые поля являются служебными заполнителями.".into(),..Default::default()}
}

/// Exact ratio comparison through IEEE-754 integer significands.
pub(crate) fn compare_ratios(a: f64, a_slots: f64, b: f64, b_slots: f64) -> std::cmp::Ordering {
    let (an, ae) = binary(a);
    let (bn, be) = binary(b);
    let mut left = an * BigInt::from(b_slots as u64);
    let mut right = bn * BigInt::from(a_slots as u64);
    if ae > be {
        left <<= (ae - be) as usize;
    } else {
        right <<= (be - ae) as usize;
    }
    left.cmp(&right)
}
pub(crate) fn binary(v: f64) -> (BigInt, i32) {
    let bits = v.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1 << 52) - 1);
    if exponent == 0 {
        (BigInt::from(fraction), -1074)
    } else {
        (BigInt::from((1 << 52) | fraction), exponent - 1023 - 52)
    }
}
