//! The gate over a run: per metric, the daemon's median may not be over an absolute most. The
//! rules are data (`benches/compare-budgets.json`); a metric a rule names that the run did not
//! measure fails.

use crate::Failure;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// One rule of the budgets file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Rule {
    /// The metric, as the results name it.
    pub(crate) metric: String,
    /// The most the daemon may take (lower is better for every metric).
    pub(crate) most: f64,
    /// What `most` is counted in.
    pub(crate) unit: String,
}

/// What the gate said of one rule.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Verdict {
    /// The metric.
    pub(crate) metric: String,
    /// The most the daemon may take.
    pub(crate) limit: f64,
    /// Whether it took no more.
    pub(crate) pass: bool,
    /// Why, in words.
    pub(crate) why: String,
}

impl Verdict {
    /// The verdict as the results file has it.
    pub(crate) fn to_json(&self) -> Value {
        json!({ "metric": self.metric, "limit": crate::stats::round(self.limit), "pass": self.pass, "why": self.why })
    }
}

/// The rules of a budgets file.
pub(crate) fn rules(text: &str) -> Result<Vec<Rule>, Failure> {
    let file: Value = serde_json::from_str(text)
        .map_err(|e| Failure::new(format!("the budgets are not JSON: {e}")))?;
    let rules = file["rules"]
        .as_array()
        .ok_or_else(|| Failure::new("the budgets have no `rules`"))?;
    rules
        .iter()
        .map(|rule| {
            let text = |name: &str| {
                rule[name]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| Failure::new(format!("a rule with no {name}: {rule}")))
            };
            Ok(Rule {
                metric: text("metric")?,
                most: rule["most"]
                    .as_f64()
                    .ok_or_else(|| Failure::new(format!("a rule with no most: {rule}")))?,
                unit: text("unit")?,
            })
        })
        .collect()
}

/// Judges `medians` (per metric) by `rules`.
pub(crate) fn judge(medians: &BTreeMap<String, f64>, rules: &[Rule]) -> Vec<Verdict> {
    rules
        .iter()
        .map(|rule| {
            let metric = rule.metric.clone();
            let Some(&median) = medians.get(&rule.metric) else {
                return Verdict {
                    metric,
                    limit: rule.most,
                    pass: false,
                    why: "not measured".to_owned(),
                };
            };
            let pass = median <= rule.most;
            let why = format!(
                "{median:.3} {} {} {}",
                if pass { "<=" } else { ">" },
                rule.most,
                rule.unit,
            );
            Verdict {
                metric,
                limit: rule.most,
                pass,
                why,
            }
        })
        .collect()
}

/// The medians a results file holds, per metric.
pub(crate) fn medians_of(results: &Value) -> BTreeMap<String, f64> {
    let mut medians = BTreeMap::new();
    if let Some(figures) = results["figures"].as_object() {
        for (metric, figure) in figures {
            if let Some(median) = figure["median"].as_f64() {
                medians.insert(metric.clone(), median);
            }
        }
    }
    medians
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(most: f64) -> Rule {
        Rule {
            metric: "m".to_owned(),
            most,
            unit: "ms".to_owned(),
        }
    }

    fn pass(median: f64, rule: &Rule) -> bool {
        let medians = BTreeMap::from([("m".to_owned(), median)]);
        judge(&medians, std::slice::from_ref(rule))[0].pass
    }

    #[test]
    fn over_the_most_fails_and_at_or_under_passes() {
        assert!(pass(10.0, &rule(10.0)));
        assert!(pass(3.0, &rule(10.0)));
        assert!(!pass(10.5, &rule(10.0)));
    }

    #[test]
    fn a_most_of_zero_takes_only_zero() {
        assert!(pass(0.0, &rule(0.0)));
        assert!(!pass(1.0, &rule(0.0)));
    }

    #[test]
    fn a_metric_not_measured_fails() {
        assert!(!judge(&BTreeMap::new(), &[rule(1.0)])[0].pass);
    }

    #[test]
    fn the_budgets_file_reads_and_a_rule_without_a_most_or_unit_is_refused() {
        let read = rules(r#"{ "rules": [{ "metric": "m", "most": 5, "unit": "ms" }] }"#).unwrap();
        assert_eq!(read, vec![rule(5.0)]);
        assert!(rules(r#"{ "rules": [{ "metric": "m", "unit": "ms" }] }"#).is_err());
        assert!(rules(r#"{ "rules": [{ "metric": "m", "most": 5 }] }"#).is_err());
    }

    #[test]
    fn the_budgets_file_in_the_repository_reads() {
        let text = include_str!("../../../compare-budgets.json");
        let read = rules(text).unwrap();
        for metric in [
            "idle_rss_mb",
            "start_cold_ms",
            "prompt_p50_ms",
            "idle_messages",
        ] {
            assert!(read.iter().any(|rule| rule.metric == metric), "{metric}");
        }
    }

    #[test]
    fn medians_are_read_back_from_a_results_file() {
        let results = json!({ "figures": { "m": { "median": 2.0 } } });
        assert_eq!(medians_of(&results).get("m"), Some(&2.0));
    }
}
