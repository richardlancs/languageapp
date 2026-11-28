//! Summary statistics and bootstrap confidence intervals.

use crate::rng::Rng;

/// Arithmetic mean (0 for an empty slice).
pub fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        0.0
    } else {
        xs.iter().sum::<f64>() / xs.len() as f64
    }
}

/// Percentile (0..=1) by linear interpolation of a sorted slice.
pub fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let pos = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64)
}

/// Percentile bootstrap 95% interval of the mean of `xs`. Deterministic for a seed.
pub fn bootstrap_ci(xs: &[f64], resamples: usize, seed: u64) -> (f64, f64) {
    if xs.is_empty() {
        return (0.0, 0.0);
    }
    let mut rng = Rng::new(seed);
    let n = xs.len();
    let mut means: Vec<f64> = (0..resamples.max(1))
        .map(|_| (0..n).map(|_| xs[rng.below(n)]).sum::<f64>() / n as f64)
        .collect();
    means.sort_by(|a, b| a.total_cmp(b));
    (percentile(&means, 0.025), percentile(&means, 0.975))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mean_and_percentile() {
        assert_eq!(mean(&[1.0, 2.0, 3.0]), 2.0);
        assert_eq!(mean(&[]), 0.0);
        assert_eq!(percentile(&[0.0, 10.0], 0.5), 5.0);
    }

    #[test]
    fn ci_brackets_mean_and_is_deterministic() {
        let xs: Vec<f64> = (0..100).map(|i| f64::from(i % 10)).collect();
        let (lo, hi) = bootstrap_ci(&xs, 500, 3);
        let m = mean(&xs);
        assert!(lo < m && m < hi, "{lo} {m} {hi}");
        assert_eq!(bootstrap_ci(&xs, 500, 3), (lo, hi));
    }

    #[test]
    fn constant_data_has_zero_width() {
        let (lo, hi) = bootstrap_ci(&[2.0; 30], 200, 1);
        assert_eq!((lo, hi), (2.0, 2.0));
    }
}
