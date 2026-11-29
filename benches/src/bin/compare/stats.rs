//! Figures from repeated runs: one value a run, said as the median with its spread.

use serde_json::{Value, json};
use std::time::Duration;

/// The runs of one measure: the median and the lowest and highest of them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Figure {
    /// The middle run (the upper one of two).
    pub(crate) median: f64,
    /// The lowest run.
    pub(crate) min: f64,
    /// The highest run.
    pub(crate) max: f64,
    /// Each run's value, in the order they ran.
    pub(crate) runs: Vec<f64>,
}

impl Figure {
    /// The figure of `runs`; `None` for none.
    pub(crate) fn of(runs: Vec<f64>) -> Option<Self> {
        let mut sorted = runs.clone();
        sorted.sort_by(f64::total_cmp);
        Some(Self {
            median: quantile(&sorted, 500)?,
            min: *sorted.first()?,
            max: *sorted.last()?,
            runs,
        })
    }

    /// The figure as the results file has it.
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "median": round(self.median),
            "min": round(self.min),
            "max": round(self.max),
            "runs": self.runs.iter().copied().map(round).collect::<Vec<_>>(),
        })
    }
}

/// The value at `permille` of `sorted` (sorted ascending), as the earlier bench took a quantile, so
/// figures stay comparable with the budgets taken from it:
/// the item at `floor(q * n)`, the last for `q = 1`.
pub(crate) fn quantile(sorted: &[f64], permille: usize) -> Option<f64> {
    let at = (sorted.len() * permille / 1000).min(sorted.len().checked_sub(1)?);
    sorted.get(at).copied()
}

/// The quantile of unsorted `values`.
pub(crate) fn quantile_of(values: &[f64], permille: usize) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    quantile(&sorted, permille)
}

/// A span in milliseconds.
pub(crate) fn ms(span: Duration) -> f64 {
    span.as_secs_f64() * 1000.0
}

/// Kibibytes in mebibytes.
pub(crate) fn mib(kb: u64) -> f64 {
    f64::from(u32::try_from(kb).unwrap_or(u32::MAX)) / 1024.0
}

/// Milliseconds counted as an integer, as a figure.
pub(crate) fn millis(count: u64) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

/// Three decimals: what a figure is written with.
pub(crate) fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_median_and_spread_hold_whatever_the_order() {
        let figure = Figure::of(vec![5.0, 1.0, 3.0]).unwrap();
        assert_eq!((figure.median, figure.min, figure.max), (3.0, 1.0, 5.0));
        assert_eq!(figure.runs, vec![5.0, 1.0, 3.0]);
        assert!(Figure::of(Vec::new()).is_none());
    }

    #[test]
    fn quantiles_take_the_floor_item_and_the_last_at_one() {
        let sorted: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(quantile(&sorted, 500), Some(51.0));
        assert_eq!(quantile(&sorted, 990), Some(100.0));
        assert_eq!(quantile(&sorted, 1000), Some(100.0));
        assert_eq!(quantile(&[], 500), None);
    }
}
