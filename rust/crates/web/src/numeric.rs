//! Shared validation for sheet settings, inspector fields and work-in-progress.
//! An empty optional field must not silently turn into a measured zero.
#[derive(Clone, Copy)]
pub struct NumericSpec {
    pub integer: bool,
    optional: bool,
    min: f64,
    max: Option<f64>,
}

impl NumericSpec {
    pub fn for_field(path: &str) -> Self {
        let field = path.rsplit('/').next().unwrap_or_default();
        if path.starts_with("wip/") {
            return Self {
                integer: true,
                optional: false,
                min: 0.,
                max: None,
            };
        }
        Self {
            integer: matches!(
                field,
                "stockQty" | "capacityQty" | "staff" | "stepNo" | "batchSize" | "bufferCapacity"
            ),
            optional: matches!(
                field,
                "stockQty"
                    | "capacityQty"
                    | "bufferCapacity"
                    | "elapsedCycleSec"
                    | "timeValue"
                    | "unitPriceRub"
                    | "targetRatePerShift"
            ),
            min: match field {
                "x" | "y" => -10_000.,
                "staff"
                | "stepNo"
                | "batchSize"
                | "durationMin"
                | "taktSec"
                | "shiftCountPerPeriod"
                | "workingDaysPerPeriod"
                | "depreciationPeriodShifts" => 1.,
                _ => 0.,
            },
            max: match field {
                "fixedOverheadAllocationFactor" => Some(1.),
                "workScore" | "teamScore" | "leaderScore" => Some(10.),
                "qualityYieldPct" | "idleLimitPct" => Some(100.),
                _ => None,
            },
        }
    }

    pub fn parse(self, raw: &str) -> Result<Option<f64>, String> {
        let input = raw.trim();
        if input.is_empty() && self.optional {
            return Ok(None);
        }
        let value = input.replace(',', ".").parse::<f64>().ok().filter(|n| {
            n.is_finite()
                && *n >= self.min
                && self.max.is_none_or(|max| *n <= max)
                && (!self.integer || n.fract() == 0. && *n <= 9_007_199_254_740_991.)
        });
        value.map(Some).ok_or_else(|| {
            format!(
                "Введите {}число не меньше {}{}.",
                if self.integer { "целое " } else { "" },
                self.min,
                self.max
                    .map(|max| format!(" и не больше {max}"))
                    .unwrap_or_default()
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_zero_and_fractional_input_are_distinct() {
        let stock = NumericSpec::for_field("node/stockQty");
        assert_eq!(stock.parse("  "), Ok(None));
        assert_eq!(stock.parse("0"), Ok(Some(0.)));
        for bad in ["-1", "0,2", "NaN", "inf", "1e400", "9007199254740992"] {
            assert!(stock.parse(bad).is_err());
        }
        assert_eq!(
            NumericSpec::for_field("node/timeValue").parse(" 1,25 "),
            Ok(Some(1.25))
        );
        assert_eq!(
            NumericSpec::for_field("group/x").parse("-16"),
            Ok(Some(-16.))
        );
    }
    #[test]
    fn bounds_apply_to_settings_and_edge_ids_are_opaque() {
        for (field, good, bad) in [
            ("wip/x", "0", "-1"),
            ("wip/timeValue", "1", ""),
            ("edge/batchSize", "1", "0"),
            ("/shiftConfig/qualityYieldPct", "100", "100.01"),
            ("/personnel/teamScore", "9,5", "11"),
            ("/finance/fixedOverheadAllocationFactor", "1", "1.2"),
        ] {
            let spec = NumericSpec::for_field(field);
            assert!(spec.parse(good).is_ok());
            assert!(spec.parse(bad).is_err());
        }
    }
}
