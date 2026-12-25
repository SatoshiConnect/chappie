//! SafetySupervisor: owns the latched emergency stop and the fall detector.
//! It is the only component that can stop a standing simulation for safety
//! reasons; scenario/AI layers can request an emergency stop but cannot bypass
//! the detector or clear a latch without a reset.

use crate::contacts::ContactState;
use crate::error::ControlError;
use crate::fall::{FallDetector, FallDetectorConfig, FallEvent};
use crate::safety::EmergencyStop;
use crate::state_estimation::RobotState;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StopCause {
    Fall { event: FallEvent },
    EmergencyStop { detail: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupervisorStop {
    pub time_s: f64,
    pub reason: String,
    pub cause: StopCause,
}

pub struct SafetySupervisor {
    estop: EmergencyStop,
    fall_detector: FallDetector,
    stop: Option<SupervisorStop>,
}

impl SafetySupervisor {
    pub fn new(config: FallDetectorConfig) -> Result<Self, ControlError> {
        Ok(Self {
            estop: EmergencyStop::new(),
            fall_detector: FallDetector::new(config)?,
            stop: None,
        })
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.is_some()
    }

    pub fn stop(&self) -> Option<&SupervisorStop> {
        self.stop.as_ref()
    }

    pub fn reason(&self) -> Option<&str> {
        self.stop.as_ref().map(|s| s.reason.as_str())
    }

    pub fn estop_latched(&self) -> bool {
        self.estop.is_latched()
    }

    pub fn estop_triggers(&self) -> u64 {
        self.estop.triggers
    }

    pub fn fall_triggers(&self) -> u64 {
        self.fall_detector.triggers
    }

    pub fn fall_config(&self) -> &FallDetectorConfig {
        self.fall_detector.config()
    }

    /// Latch a stop requested by an operator or test. The first stop wins.
    pub fn emergency_stop(&mut self, time_s: f64, detail: impl Into<String>) -> SupervisorStop {
        let detail = detail.into();
        self.estop.trigger(detail.clone());
        if let Some(existing) = &self.stop {
            return existing.clone();
        }
        let stop = SupervisorStop {
            time_s,
            reason: format!("emergency_stop: {detail}"),
            cause: StopCause::EmergencyStop { detail },
        };
        self.stop = Some(stop.clone());
        stop
    }

    /// Observe one state sample. Returns the new stop event when a stop is
    /// triggered by this sample; returns None when already stopped.
    pub fn observe(
        &mut self,
        state: &RobotState,
        contacts: &ContactState,
        dt: f64,
    ) -> Option<SupervisorStop> {
        if self.stop.is_some() {
            return None;
        }
        let event = self.fall_detector.observe(state, contacts, dt)?;
        let reason = event.reason.as_str().to_string();
        self.estop.trigger(reason.clone());
        let stop = SupervisorStop {
            time_s: if state.time_s.is_finite() {
                state.time_s
            } else {
                0.0
            },
            reason,
            cause: StopCause::Fall { event },
        };
        self.stop = Some(stop.clone());
        Some(stop)
    }

    /// Clear the latched stop and the detector history. Only a reset may call this.
    pub fn reset(&mut self) {
        self.estop.clear();
        self.fall_detector.reset();
        self.stop = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::FootContactState;
    use crate::state_estimation::{BaseState, ComState, RobotState};

    fn state(time_s: f64, pitch_deg: f64) -> RobotState {
        RobotState {
            time_s,
            base: BaseState {
                pos: [0.0, 0.0, 0.9],
                quat: [1.0, 0.0, 0.0, 0.0],
                lin_vel: [0.0; 3],
                ang_vel: [0.0; 3],
                roll: 0.0,
                pitch: pitch_deg.to_radians(),
                yaw: 0.0,
            },
            com: ComState {
                pos: [0.0, 0.0, 0.87],
                vel: [0.0; 3],
                acc_est: [0.0; 3],
            },
            joint_positions: vec![0.0],
            joint_velocities: vec![0.0],
            actuator_forces: vec![0.0],
            support_polygon: vec![[-0.1, -0.1], [0.1, -0.1], [0.1, 0.1], [-0.1, 0.1]],
            support_margin: 0.05,
            com_projection: [0.0, 0.0],
            zmp_raw: [0.0, 0.0],
            zmp_estimate: [0.0, 0.0],
            zmp_valid: true,
        }
    }

    fn contacts() -> ContactState {
        let foot = FootContactState {
            active: true,
            contact_count: 1,
            normal_force_n: 100.0,
            cop: Some([0.0, 0.0]),
        };
        ContactState {
            time_s: 0.0,
            left: foot,
            right: foot,
            non_foot_ground_contacts: 0,
            total_contacts: 2,
            vertical_force_n: 200.0,
            cop_world: Some([0.0, 0.0]),
        }
    }

    #[test]
    fn fall_latches_stop_and_blocks_further_events() {
        let mut supervisor = SafetySupervisor::new(FallDetectorConfig::default()).unwrap();
        assert!(!supervisor.is_stopped());
        assert!(supervisor.observe(&state(1.0, 0.0), &contacts(), 0.002).is_none());
        let stop = supervisor.observe(&state(2.0, 40.0), &contacts(), 0.002);
        let stop = stop.expect("excessive tilt must stop the run");
        assert_eq!(stop.reason, "excessive_tilt");
        assert!(supervisor.is_stopped());
        assert!(supervisor.estop_latched());
        assert_eq!(supervisor.estop_triggers(), 1);
        // already stopped: no second event
        assert!(supervisor.observe(&state(2.002, 45.0), &contacts(), 0.002).is_none());
        // reset clears everything
        supervisor.reset();
        assert!(!supervisor.is_stopped());
        assert!(!supervisor.estop_latched());
        assert!(supervisor.observe(&state(0.5, 0.0), &contacts(), 0.002).is_none());
    }

    #[test]
    fn emergency_stop_is_latched_and_keeps_first_cause() {
        let mut supervisor = SafetySupervisor::new(FallDetectorConfig::default()).unwrap();
        let stop = supervisor.emergency_stop(0.5, "operator request");
        assert_eq!(stop.reason, "emergency_stop: operator request");
        assert!(supervisor.is_stopped());
        let second = supervisor.emergency_stop(0.6, "second request");
        assert_eq!(second.reason, "emergency_stop: operator request");
        assert_eq!(supervisor.estop_triggers(), 1);
        assert!(supervisor.observe(&state(0.7, 60.0), &contacts(), 0.002).is_none());
        supervisor.reset();
        assert!(!supervisor.is_stopped());
    }
}
