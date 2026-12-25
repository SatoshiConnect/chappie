//! Trajectory recorder and tracking metrics.
//! The recorder stores one sample per control tick for one tracked joint:
//! time, measured position, measured velocity, target and applied command.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetrySample {
    pub time_s: f64,
    pub position: f64,
    pub velocity: f64,
    pub target: f64,
    pub command: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryRecorder {
    pub joint: String,
    pub unit: String,
    pub samples: Vec<TelemetrySample>,
}

impl TelemetryRecorder {
    pub fn new(joint: &str, unit: &str) -> Self {
        Self {
            joint: joint.to_string(),
            unit: unit.to_string(),
            samples: Vec::new(),
        }
    }

    pub fn record(&mut self, sample: TelemetrySample) {
        self.samples.push(sample);
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    /// Compute tracking metrics for a step from `initial` to `target`.
    pub fn compute_metrics(
        &self,
        initial: f64,
        target: f64,
        limit_violations: u64,
        overspeed_events: u64,
        saturated_samples: u64,
    ) -> TrialMetrics {
        let step = (target - initial).abs();
        // classic 5 % settling band of the step, with a 0.001 unit floor
        let band = (0.05 * step).max(0.001);
        let mut nonfinite_samples = 0u64;
        let mut max_abs_error = 0.0f64;
        let mut sq_sum = 0.0f64;
        let mut overshoot = 0.0f64;
        let mut response_time_s: Option<f64> = None;
        let mut max_abs_velocity = 0.0f64;
        let mut last_bad_time: Option<f64> = None;
        let mut sample_count = 0u64;
        for sample in &self.samples {
            if !sample.position.is_finite()
                || !sample.velocity.is_finite()
                || !sample.target.is_finite()
                || !sample.command.is_finite()
            {
                nonfinite_samples += 1;
                continue;
            }
            sample_count += 1;
            let error = target - sample.position;
            max_abs_error = max_abs_error.max(error.abs());
            sq_sum += error * error;
            max_abs_velocity = max_abs_velocity.max(sample.velocity.abs());
            if target >= initial {
                overshoot = overshoot.max((sample.position - target).max(0.0));
            } else {
                overshoot = overshoot.max((target - sample.position).max(0.0));
            }
            if response_time_s.is_none() && step > 1e-12 {
                if (sample.position - initial).abs() >= 0.05 * step {
                    response_time_s = Some(sample.time_s);
                }
            }
            if error.abs() > band {
                last_bad_time = Some(sample.time_s);
            }
        }
        let (final_position, final_velocity, final_target, duration_s) = match self.samples.last()
        {
            Some(last) => (last.position, last.velocity, last.target, last.time_s),
            None => (f64::NAN, f64::NAN, f64::NAN, 0.0),
        };
        let final_error = if final_position.is_finite() {
            (target - final_position).abs()
        } else {
            f64::INFINITY
        };
        let dt = if self.samples.len() > 1 {
            self.samples[1].time_s - self.samples[0].time_s
        } else {
            0.0
        };
        let settled_within_band = final_error.is_finite() && final_error <= band;
        let settling_time_s = if settled_within_band {
            match last_bad_time {
                Some(time) => Some((time + dt).min(duration_s)),
                None => Some(0.0),
            }
        } else {
            None
        };
        TrialMetrics {
            joint: self.joint.clone(),
            unit: self.unit.clone(),
            initial,
            target,
            step,
            final_position,
            final_error,
            max_abs_error,
            rms_error: if sample_count > 0 {
                (sq_sum / sample_count as f64).sqrt()
            } else {
                f64::INFINITY
            },
            settling_band: band,
            settling_time_s,
            settled_within_band,
            overshoot,
            response_time_s,
            max_abs_velocity,
            limit_violations,
            overspeed_events,
            saturated_samples,
            nonfinite_samples,
            samples: self.samples.len(),
            duration_s,
            final_velocity,
            final_target,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrialMetrics {
    pub joint: String,
    pub unit: String,
    pub initial: f64,
    pub target: f64,
    pub step: f64,
    pub final_position: f64,
    pub final_error: f64,
    pub max_abs_error: f64,
    pub rms_error: f64,
    pub settling_band: f64,
    pub settling_time_s: Option<f64>,
    pub settled_within_band: bool,
    pub overshoot: f64,
    pub response_time_s: Option<f64>,
    pub max_abs_velocity: f64,
    pub limit_violations: u64,
    pub overspeed_events: u64,
    pub saturated_samples: u64,
    pub nonfinite_samples: u64,
    pub samples: usize,
    pub duration_s: f64,
    pub final_velocity: f64,
    pub final_target: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Repeatability {
    pub runs: usize,
    pub mean_final_position: f64,
    pub std_dev_final_position: f64,
    pub range_final_error: f64,
}

pub fn repeatability(final_positions: &[f64], final_errors: &[f64]) -> Repeatability {
    let runs = final_positions.len();
    if runs == 0 {
        return Repeatability {
            runs: 0,
            mean_final_position: f64::NAN,
            std_dev_final_position: f64::NAN,
            range_final_error: f64::NAN,
        };
    }
    let mean = final_positions.iter().sum::<f64>() / runs as f64;
    let variance = final_positions
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f64>()
        / runs as f64;
    let range = match (
        final_errors.iter().cloned().fold(f64::INFINITY, f64::min),
        final_errors.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
    ) {
        (lo, hi) if lo.is_finite() && hi.is_finite() => hi - lo,
        _ => f64::NAN,
    };
    Repeatability {
        runs,
        mean_final_position: mean,
        std_dev_final_position: variance.sqrt(),
        range_final_error: range,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorder(samples: &[(f64, f64)]) -> TelemetryRecorder {
        let mut rec = TelemetryRecorder::new("j1", "rad");
        for (index, (time_s, position)) in samples.iter().enumerate() {
            rec.record(TelemetrySample {
                time_s: *time_s,
                position: *position,
                velocity: if index == 0 { 0.0 } else { 0.0 },
                target: 0.1,
                command: 0.0,
            });
        }
        rec
    }

    #[test]
    fn metrics_for_clean_step_response() {
        let mut samples = Vec::new();
        // exponential approach from 0 to 0.1 rad, dt = 0.01 s, 200 samples
        for i in 0..200 {
            let t = (i + 1) as f64 * 0.01;
            let q = 0.1 * (1.0 - (-t / 0.1).exp());
            samples.push((t, q));
        }
        let rec = recorder(&samples);
        let m = rec.compute_metrics(0.0, 0.1, 0, 0, 0);
        assert!(m.final_error < 0.001);
        assert!(m.settled_within_band);
        assert!(m.settling_time_s.unwrap() < 0.8);
        assert!(m.overshoot.abs() < 1e-9);
        assert!(m.response_time_s.unwrap() > 0.0);
        assert_eq!(m.nonfinite_samples, 0);
        assert_eq!(m.samples, 200);
    }

    #[test]
    fn metrics_detect_overshoot_and_missing_response() {
        let mut rec = TelemetryRecorder::new("j1", "rad");
        for (i, q) in [0.05, 0.12, 0.115, 0.11, 0.1].iter().enumerate() {
            rec.record(TelemetrySample {
                time_s: 0.002 * (i + 1) as f64,
                position: *q,
                velocity: 0.0,
                target: 0.1,
                command: 0.0,
            });
        }
        let m = rec.compute_metrics(0.0, 0.1, 0, 0, 0);
        assert!((m.overshoot - 0.02).abs() < 1e-12);
        assert!(m.settled_within_band);

        let still = recorder(&[(0.002, 0.0), (0.004, 0.0)]);
        let m = still.compute_metrics(0.0, 0.1, 0, 0, 0);
        assert!(m.response_time_s.is_none());
        assert!(!m.settled_within_band);
        assert!(m.settling_time_s.is_none());
    }

    #[test]
    fn metrics_flag_non_finite_samples() {
        let rec = recorder(&[(0.002, f64::NAN), (0.004, 0.1)]);
        let m = rec.compute_metrics(0.0, 0.1, 0, 0, 0);
        assert_eq!(m.nonfinite_samples, 1);
    }

    #[test]
    fn repeatability_summary() {
        let r = repeatability(&[0.1, 0.1, 0.1], &[0.0, 0.0, 0.0]);
        assert_eq!(r.runs, 3);
        assert!(r.std_dev_final_position.abs() < 1e-12, "std {}", r.std_dev_final_position);
        assert!(r.range_final_error.abs() < 1e-12, "range {}", r.range_final_error);
        let r = repeatability(&[0.1, 0.11], &[0.0, 0.01]);
        assert!(r.std_dev_final_position > 0.0);
        assert!((r.range_final_error - 0.01).abs() < 1e-12);
    }
}
