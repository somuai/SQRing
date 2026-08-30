//! Shared statistics and regression gates for the Goal 11 harness.

pub mod goal12;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LatencySummary {
    pub samples: usize,
    pub mean_ns: f64,
    pub p50_ns: u64,
    pub p95_ns: u64,
    pub p99_ns: u64,
    pub p99_9_ns: u64,
    pub max_ns: u64,
    pub elapsed_ns: u64,
    pub operations_per_second: f64,
}

pub fn summarize(mut samples: Vec<u64>, elapsed_ns: u64) -> Result<LatencySummary, &'static str> {
    if samples.is_empty() {
        return Err("latency sample set is empty");
    }
    if elapsed_ns == 0 {
        return Err("measured interval is zero");
    }
    samples.sort_unstable();
    let mean_ns =
        samples.iter().map(|sample| *sample as u128).sum::<u128>() as f64 / samples.len() as f64;
    Ok(LatencySummary {
        samples: samples.len(),
        mean_ns,
        p50_ns: nearest_rank(&samples, 0.50),
        p95_ns: nearest_rank(&samples, 0.95),
        p99_ns: nearest_rank(&samples, 0.99),
        p99_9_ns: nearest_rank(&samples, 0.999),
        max_ns: *samples.last().expect("nonempty checked above"),
        elapsed_ns,
        operations_per_second: samples.len() as f64 / (elapsed_ns as f64 / 1_000_000_000.0),
    })
}

pub fn nearest_rank(sorted: &[u64], quantile: f64) -> u64 {
    assert!(!sorted.is_empty());
    assert!((0.0..=1.0).contains(&quantile));
    let rank = (sorted.len() as f64 * quantile).ceil().max(1.0) as usize;
    sorted[rank - 1]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct P999Gate {
    pub maximum_ns: u64,
}

impl P999Gate {
    pub fn evaluate(self, summary: &LatencySummary) -> Result<(), String> {
        if summary.p99_9_ns <= self.maximum_ns {
            Ok(())
        } else {
            Err(format!(
                "p99.9 regression: observed {} ns exceeds {} ns",
                summary.p99_9_ns, self.maximum_ns
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn nearest_rank_fixture_covers_the_documented_tail() {
        let values = (1..=100_000).collect::<Vec<_>>();
        let summary = summarize(values, 100_000).unwrap();
        assert_eq!(summary.p50_ns, 50_000);
        assert_eq!(summary.p95_ns, 95_000);
        assert_eq!(summary.p99_ns, 99_000);
        assert_eq!(summary.p99_9_ns, 99_900);
        assert_eq!(summary.max_ns, 100_000);
    }

    #[test]
    fn real_gate_catches_a_deliberately_injected_p999_regression() {
        let gate = P999Gate { maximum_ns: 10 };
        let passing = summarize(vec![10; 10_000], 10_000).unwrap();
        assert!(gate.evaluate(&passing).is_ok());

        let mut regressed = vec![10; 10_000];
        // The worst 0.2% is enough to move nearest-rank p99.9.
        regressed[9_980..].fill(1_000);
        let regressed = summarize(regressed, 10_000).unwrap();
        assert_eq!(regressed.p99_9_ns, 1_000);
        assert!(gate.evaluate(&regressed).is_err());
    }

    proptest! {
        #[test]
        fn percentile_order_is_monotonic(mut samples in prop::collection::vec(0_u64..1_000_000, 1..2_000)) {
            samples.sort_unstable();
            prop_assert!(nearest_rank(&samples, 0.50) <= nearest_rank(&samples, 0.95));
            prop_assert!(nearest_rank(&samples, 0.95) <= nearest_rank(&samples, 0.99));
            prop_assert!(nearest_rank(&samples, 0.99) <= nearest_rank(&samples, 0.999));
            prop_assert!(nearest_rank(&samples, 0.999) <= *samples.last().unwrap());
        }
    }
}
