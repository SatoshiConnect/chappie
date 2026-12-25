//! Motion primitives and smooth trajectory generation.
//! Every profile is a trapezoidal/triangular velocity profile that respects a
//! configured maximum velocity and maximum acceleration.

use crate::error::ControlError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct MotionLimits {
    pub max_velocity: f64,
    pub max_acceleration: f64,
}

impl Default for MotionLimits {
    fn default() -> Self {
        Self {
            max_velocity: 0.5,
            max_acceleration: 1.0,
        }
    }
}

impl MotionLimits {
    pub fn validate(&self) -> Result<(), ControlError> {
        if !self.max_velocity.is_finite()
            || !self.max_acceleration.is_finite()
            || self.max_velocity <= 0.0
            || self.max_acceleration <= 0.0
        {
            return Err(ControlError::InvalidArgument(format!(
                "invalid motion limits: max_velocity={}, max_acceleration={}",
                self.max_velocity, self.max_acceleration
            )));
        }
        Ok(())
    }

    /// Smallest possible duration for a move from `start` to `target`.
    pub fn minimum_duration(&self, start: f64, target: f64) -> Result<f64, ControlError> {
        self.validate()?;
        TrapezoidProfile::new(start, target, *self).map(|profile| profile.duration)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TrapezoidProfile {
    start: f64,
    target: f64,
    sign: f64,
    distance: f64,
    max_acceleration: f64,
    t_accel: f64,
    t_flat: f64,
    v_peak: f64,
    time_scale: f64,
    pub duration: f64,
}

impl TrapezoidProfile {
    pub fn new(start: f64, target: f64, limits: MotionLimits) -> Result<Self, ControlError> {
        limits.validate()?;
        if !start.is_finite() || !target.is_finite() {
            return Err(ControlError::InvalidArgument(
                "profile start and target must be finite".into(),
            ));
        }
        let delta = target - start;
        let distance = delta.abs();
        if distance < 1e-12 {
            return Ok(Self {
                start,
                target,
                sign: 0.0,
                distance: 0.0,
                max_acceleration: limits.max_acceleration,
                t_accel: 0.0,
                t_flat: 0.0,
                v_peak: 0.0,
                time_scale: 1.0,
                duration: 0.0,
            });
        }
        let sign = delta.signum();
        let a = limits.max_acceleration;
        let v_max = limits.max_velocity;
        let t_accel_triangle = (distance / a).sqrt();
        let v_triangle = a * t_accel_triangle;
        let (t_accel, t_flat, v_peak);
        if v_triangle <= v_max {
            t_accel = t_accel_triangle;
            t_flat = 0.0;
            v_peak = v_triangle;
        } else {
            t_accel = v_max / a;
            let d_accel = 0.5 * a * t_accel * t_accel;
            t_flat = (distance - 2.0 * d_accel) / v_max;
            v_peak = v_max;
        }
        let duration = 2.0 * t_accel + t_flat;
        Ok(Self {
            start,
            target,
            sign,
            distance,
            max_acceleration: a,
            t_accel,
            t_flat,
            v_peak,
            time_scale: 1.0,
            duration,
        })
    }

    /// Same motion retimed to finish in exactly `duration` seconds. Rejected if
    /// `duration` is shorter than the minimum-time profile (limits are never
    /// exceeded: stretching time only lowers speed and acceleration).
    pub fn with_duration(
        start: f64,
        target: f64,
        limits: MotionLimits,
        duration: f64,
    ) -> Result<Self, ControlError> {
        if !duration.is_finite() || duration <= 0.0 {
            return Err(ControlError::InvalidArgument(format!(
                "duration must be finite and positive, got {duration}"
            )));
        }
        let mut profile = Self::new(start, target, limits)?;
        if profile.duration <= 0.0 {
            return Ok(profile);
        }
        if duration + 1e-9 < profile.duration {
            return Err(ControlError::InvalidArgument(format!(
                "requested duration {duration} s is shorter than the minimum {:.4} s allowed by the limits",
                profile.duration
            )));
        }
        let scale = duration / profile.duration;
        profile.time_scale = scale;
        profile.duration = duration;
        Ok(profile)
    }

    pub fn start(&self) -> f64 {
        self.start
    }

    pub fn target(&self) -> f64 {
        self.target
    }

    pub fn position(&self, time_s: f64) -> f64 {
        if self.duration <= 0.0 {
            return self.target;
        }
        let t = (time_s / self.time_scale).clamp(0.0, self.duration / self.time_scale);
        let s = if t < self.t_accel {
            0.5 * self.max_acceleration * t * t
        } else if t < self.t_accel + self.t_flat {
            0.5 * self.max_acceleration * self.t_accel * self.t_accel
                + self.v_peak * (t - self.t_accel)
        } else {
            let remaining = self.duration / self.time_scale - t;
            (self.distance - 0.5 * self.max_acceleration * remaining * remaining).max(0.0)
        };
        self.start + self.sign * s
    }

    pub fn velocity(&self, time_s: f64) -> f64 {
        if self.duration <= 0.0 || time_s < 0.0 || time_s > self.duration {
            return 0.0;
        }
        let t = time_s / self.time_scale;
        let base_duration = self.duration / self.time_scale;
        let speed = if t < self.t_accel {
            self.max_acceleration * t
        } else if t < self.t_accel + self.t_flat {
            self.v_peak
        } else {
            self.max_acceleration * (base_duration - t)
        };
        self.sign * (speed.max(0.0) / self.time_scale)
    }
}

/// A planned motion: one optional profile per joint index. Joints without a
/// profile keep their current target.
#[derive(Debug, Clone)]
pub struct PlannedMotion {
    pub profiles: Vec<Option<TrapezoidProfile>>,
    pub duration: f64,
}

impl PlannedMotion {
    /// Write the interpolated setpoint for every joint at `time_s` into `targets`.
    pub fn setpoint(&self, time_s: f64, targets: &mut [f64]) {
        for (index, profile) in self.profiles.iter().enumerate() {
            if let Some(profile) = profile {
                targets[index] = if time_s >= self.duration {
                    profile.target()
                } else {
                    profile.position(time_s)
                };
            }
        }
    }
}

/// Motion primitives accepted by the controller. Targets are absolute joint
/// values (rad for revolute, m for slide).
#[derive(Debug, Clone)]
pub enum MotionPrimitive {
    /// Hold the given targets; an empty list holds the present position.
    HoldPosition { targets: Vec<(String, f64)> },
    /// Move one joint from its measured position to `target`.
    MoveJoint { joint: String, target: f64, limits: MotionLimits },
    /// Move several joints together (others hold their current position).
    MoveJointGroup { targets: Vec<(String, f64)>, limits: MotionLimits },
    /// Timed interpolation from the present pose to `pose` over `duration_s`.
    InterpolatePose {
        pose: Vec<(String, f64)>,
        duration_s: f64,
        limits: MotionLimits,
    },
    /// Move all joints back to the neutral (initial) pose.
    ReturnToNeutral { limits: MotionLimits },
    /// Abort the active motion and hold the present position.
    StopMotion,
    /// Reset MuJoCo state, targets and safety latches.
    ResetSimulation,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trapezoid_respects_velocity_and_acceleration_limits() {
        let limits = MotionLimits {
            max_velocity: 0.5,
            max_acceleration: 1.0,
        };
        let profile = TrapezoidProfile::new(0.0, 0.2, limits).unwrap();
        let dt = 0.001;
        let mut prev = profile.position(0.0);
        let mut max_speed = 0.0f64;
        let mut prev_speed = 0.0f64;
        let mut max_accel = 0.0f64;
        let mut t = 0.0;
        while t <= profile.duration + dt {
            let pos = profile.position(t);
            let speed = profile.velocity(t);
            max_speed = max_speed.max(speed.abs());
            if t > 0.0 {
                max_accel = max_accel.max(((speed - prev_speed).abs()) / dt);
                assert!(pos + 1e-12 >= prev, "profile must be monotonic");
                prev = pos;
            }
            prev_speed = speed;
            t += dt;
        }
        assert!(max_speed <= limits.max_velocity + 1e-9, "max_speed={max_speed}");
        assert!(max_accel <= limits.max_acceleration + 1e-6, "max_accel={max_accel}");
        assert!((profile.position(profile.duration) - 0.2).abs() < 1e-12);
        assert!((profile.position(profile.duration + 1.0) - 0.2).abs() < 1e-12);
        assert_eq!(profile.velocity(0.0), 0.0);
        assert_eq!(profile.velocity(profile.duration), 0.0);
    }

    #[test]
    fn short_move_uses_triangular_profile() {
        let limits = MotionLimits {
            max_velocity: 10.0,
            max_acceleration: 1.0,
        };
        let profile = TrapezoidProfile::new(0.0, 0.02, limits).unwrap();
        // triangular: 0.02 = 0.5 * 1 * t_accel^2 * 2 -> t_accel = sqrt(0.02)
        assert!((profile.duration - 2.0 * 0.02f64.sqrt()).abs() < 1e-9);
        assert!(profile.velocity(profile.duration / 2.0) < limits.max_velocity);
    }

    #[test]
    fn zero_distance_profile_holds_target() {
        let profile = TrapezoidProfile::new(1.0, 1.0, MotionLimits::default()).unwrap();
        assert_eq!(profile.duration, 0.0);
        assert_eq!(profile.position(0.5), 1.0);
        assert_eq!(profile.velocity(0.5), 0.0);
    }

    #[test]
    fn negative_direction_profile() {
        let profile = TrapezoidProfile::new(0.0, -0.1, MotionLimits::default()).unwrap();
        assert!(profile.position(profile.duration) < 0.0);
        assert!((profile.position(profile.duration) + 0.1).abs() < 1e-12);
        assert!(profile.velocity(profile.duration / 2.0) < 0.0);
    }

    #[test]
    fn retimed_profile_keeps_limits_and_ends_exactly() {
        let limits = MotionLimits {
            max_velocity: 0.5,
            max_acceleration: 1.0,
        };
        let profile = TrapezoidProfile::with_duration(0.0, 0.1, limits, 2.0).unwrap();
        assert!((profile.duration - 2.0).abs() < 1e-12);
        assert!((profile.position(2.0) - 0.1).abs() < 1e-12);
        let mut max_speed = 0.0f64;
        let mut max_accel = 0.0f64;
        let mut prev_speed = 0.0;
        let mut t = 0.0;
        while t <= 2.0 {
            let speed = profile.velocity(t);
            max_speed = max_speed.max(speed.abs());
            if t > 0.0 {
                max_accel = max_accel.max((speed - prev_speed).abs() / 0.001);
            }
            prev_speed = speed;
            t += 0.001;
        }
        assert!(max_speed <= limits.max_velocity + 1e-9);
        assert!(max_accel <= limits.max_acceleration + 1e-6);
        // shorter than the time-optimal profile is rejected
        assert!(TrapezoidProfile::with_duration(0.0, 0.5, limits, 0.1).is_err());
        assert!(TrapezoidProfile::with_duration(0.0, 0.5, limits, 0.0).is_err());
    }

    #[test]
    fn invalid_limits_and_values_rejected() {
        assert!(MotionLimits { max_velocity: 0.0, max_acceleration: 1.0 }.validate().is_err());
        assert!(MotionLimits { max_velocity: 1.0, max_acceleration: -1.0 }.validate().is_err());
        assert!(TrapezoidProfile::new(0.0, f64::NAN, MotionLimits::default()).is_err());
        assert!(MotionLimits::default().minimum_duration(0.0, 0.3).unwrap() > 0.9);
    }
}
