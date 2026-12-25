//! Safety layer: joint limit guard, velocity monitor, emergency stop and
//! numerical instability detection.

use crate::error::ControlError;
use crate::feedback::JointState;
use crate::model::RobotModel;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SafetyConfig {
    /// Measured position may exceed a joint limit by this much before it counts
    /// as a violation (MuJoCo soft limits allow a small overshoot).
    pub limit_tolerance: f64,
    /// Peak allowed absolute joint velocity. `None` records peaks only.
    pub max_joint_velocity: Option<f64>,
    /// Absolute bound for measured positions/velocities before an instability
    /// fault is raised.
    pub max_abs_state: f64,
}

impl Default for SafetyConfig {
    fn default() -> Self {
        Self {
            limit_tolerance: 1e-3,
            max_joint_velocity: None,
            max_abs_state: 1e3,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LimitViolation {
    pub joint: String,
    pub position: f64,
    pub lower: f64,
    pub upper: f64,
}

pub struct JointLimitGuard {
    tolerance: f64,
    pub violations: u64,
    pub last: Option<LimitViolation>,
}

impl JointLimitGuard {
    pub fn new(tolerance: f64) -> Self {
        Self {
            tolerance,
            violations: 0,
            last: None,
        }
    }

    pub fn observe(&mut self, model: &RobotModel, state: &JointState) -> Option<LimitViolation> {
        for (index, spec) in model.joints().iter().enumerate() {
            if !spec.limited {
                continue;
            }
            let q = state.positions[index];
            if q < spec.lower - self.tolerance || q > spec.upper + self.tolerance {
                let violation = LimitViolation {
                    joint: spec.name.clone(),
                    position: q,
                    lower: spec.lower,
                    upper: spec.upper,
                };
                self.violations += 1;
                self.last = Some(violation.clone());
                return Some(violation);
            }
        }
        None
    }

    pub fn reset(&mut self) {
        self.violations = 0;
        self.last = None;
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct VelocityEvent {
    pub joint: String,
    pub velocity: f64,
    pub limit: f64,
}

pub struct VelocityMonitor {
    limit: Option<f64>,
    pub peak_velocity: Vec<f64>,
    pub events: u64,
    pub last: Option<VelocityEvent>,
}

impl VelocityMonitor {
    pub fn new(limit: Option<f64>, joints: usize) -> Self {
        Self {
            limit,
            peak_velocity: vec![0.0; joints],
            events: 0,
            last: None,
        }
    }

    pub fn observe(&mut self, model: &RobotModel, state: &JointState) -> Option<VelocityEvent> {
        let mut hit = None;
        for index in 0..model.len() {
            let speed = state.velocities[index].abs();
            if speed > self.peak_velocity[index] {
                self.peak_velocity[index] = speed;
            }
            if let Some(limit) = self.limit {
                if speed > limit {
                    let event = VelocityEvent {
                        joint: model.joint_at(index).name.clone(),
                        velocity: speed,
                        limit,
                    };
                    self.events += 1;
                    hit = Some(event);
                }
            }
        }
        if hit.is_some() {
            self.last = hit.clone();
        }
        hit
    }

    pub fn peak(&self, index: usize) -> f64 {
        self.peak_velocity[index]
    }

    pub fn reset(&mut self) {
        self.peak_velocity.iter_mut().for_each(|v| *v = 0.0);
        self.events = 0;
        self.last = None;
    }
}

pub struct EmergencyStop {
    latched: bool,
    reason: Option<String>,
    pub triggers: u64,
}

impl Default for EmergencyStop {
    fn default() -> Self {
        Self::new()
    }
}

impl EmergencyStop {
    pub fn new() -> Self {
        Self {
            latched: false,
            reason: None,
            triggers: 0,
        }
    }

    pub fn trigger(&mut self, reason: impl Into<String>) {
        if !self.latched {
            self.triggers += 1;
            self.latched = true;
            self.reason = Some(reason.into());
        }
    }

    pub fn clear(&mut self) {
        self.latched = false;
        self.reason = None;
    }

    pub fn is_latched(&self) -> bool {
        self.latched
    }

    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
}

/// Detect non-finite or out-of-bound measured state.
pub fn check_instability(
    model: &RobotModel,
    state: &JointState,
    max_abs: f64,
) -> Result<(), ControlError> {
    crate::feedback::check_measured_state(model, state, max_abs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{JointKind, JointSpec};

    fn model() -> RobotModel {
        RobotModel::from_joints(vec![JointSpec {
            name: "j1".into(),
            actuator: 0,
            actuator_name: "m1".into(),
            joint_id: 0,
            kind: JointKind::Revolute,
            qpos_adr: 0,
            dof_adr: 0,
            limited: true,
            lower: -0.5,
            upper: 0.5,
            ctrl_limited: true,
            ctrl_lower: -5.0,
            ctrl_upper: 5.0,
        }])
    }

    fn state(q: f64, v: f64) -> JointState {
        JointState {
            time_s: 0.0,
            positions: vec![q],
            velocities: vec![v],
            actuator_forces: vec![0.0],
            raw_qpos: vec![q],
            raw_qvel: vec![v],
        }
    }

    #[test]
    fn limit_guard_detects_violation_only_outside_tolerance() {
        let model = model();
        let mut guard = JointLimitGuard::new(1e-3);
        assert!(guard.observe(&model, &state(0.5005, 0.0)).is_none());
        assert_eq!(guard.violations, 0);
        let hit = guard.observe(&model, &state(0.502, 0.0)).unwrap();
        assert_eq!(hit.joint, "j1");
        assert_eq!(guard.violations, 1);
    }

    #[test]
    fn velocity_monitor_tracks_peak_and_limit() {
        let model = model();
        let mut monitor = VelocityMonitor::new(Some(0.5), 1);
        assert!(monitor.observe(&model, &state(0.0, -0.4)).is_none());
        assert_eq!(monitor.peak(0), 0.4);
        let hit = monitor.observe(&model, &state(0.0, 0.8)).unwrap();
        assert_eq!(hit.joint, "j1");
        assert_eq!(monitor.events, 1);
        assert_eq!(monitor.peak(0), 0.8);
    }

    #[test]
    fn emergency_stop_latches_until_cleared() {
        let mut estop = EmergencyStop::new();
        assert!(!estop.is_latched());
        estop.trigger("test");
        estop.trigger("second");
        assert!(estop.is_latched());
        assert_eq!(estop.triggers, 1);
        assert_eq!(estop.reason(), Some("test"));
        estop.clear();
        assert!(!estop.is_latched());
        assert!(estop.reason().is_none());
    }

    #[test]
    fn instability_detects_non_finite_and_out_of_bound() {
        let model = model();
        assert!(check_instability(&model, &state(0.1, 0.1), 1e3).is_ok());
        assert!(check_instability(&model, &state(f64::NAN, 0.0), 1e3).is_err());
        assert!(check_instability(&model, &state(0.0, f64::INFINITY), 1e3).is_err());
        assert!(check_instability(&model, &state(0.0, 0.0), 0.01).is_ok());
        assert!(check_instability(&model, &state(0.02, 0.0), 0.01).is_err());
        assert!(check_instability(&model, &state(0.0, -0.02), 0.01).is_err());
    }
}
