//! FallDetector: detects falling, excessive tilt, body-ground contact, loss of
//! foot contact, unstable velocity and numerical divergence from the estimated
//! robot state and the contact state. Thresholds are engineering limits
//! documented in docs/robotics/phase5-balance.md, not manufacturer values.

use crate::contacts::ContactState;
use crate::error::ControlError;
use crate::state_estimation::RobotState;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallReason {
    ExcessiveTilt,
    LowBaseHeight,
    BodyGroundContact,
    LossOfFootContact,
    UnstableVelocity,
    NumericalDivergence,
}

impl FallReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            FallReason::ExcessiveTilt => "excessive_tilt",
            FallReason::LowBaseHeight => "low_base_height",
            FallReason::BodyGroundContact => "body_ground_contact",
            FallReason::LossOfFootContact => "loss_of_foot_contact",
            FallReason::UnstableVelocity => "unstable_velocity",
            FallReason::NumericalDivergence => "numerical_divergence",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FallDetectorConfig {
    /// Base tilt limit (max(|roll|, |pitch|)), degrees.
    pub tilt_limit_deg: f64,
    /// Minimum base height above the ground, m.
    pub min_base_height_m: f64,
    /// Maximum whole-robot COM speed, m/s.
    pub max_com_speed_mps: f64,
    /// Allowed time with no foot contact before LossOfFootContact, s.
    pub max_loss_of_contact_s: f64,
    /// Absolute bound for measured state values before NumericalDivergence.
    pub max_abs_state: f64,
    /// When false, any non-foot geom touching the floor triggers BodyGroundContact.
    pub allow_body_ground_contact: bool,
}

impl Default for FallDetectorConfig {
    fn default() -> Self {
        Self {
            tilt_limit_deg: 25.0,
            min_base_height_m: 0.55,
            max_com_speed_mps: 2.5,
            max_loss_of_contact_s: 0.25,
            max_abs_state: 1.0e3,
            allow_body_ground_contact: false,
        }
    }
}

impl FallDetectorConfig {
    pub fn validate(&self) -> Result<(), ControlError> {
        if !(self.tilt_limit_deg.is_finite() && self.tilt_limit_deg > 0.0) {
            return Err(ControlError::InvalidArgument(
                "tilt_limit_deg must be finite and positive".into(),
            ));
        }
        if !(self.min_base_height_m.is_finite() && self.min_base_height_m > 0.0) {
            return Err(ControlError::InvalidArgument(
                "min_base_height_m must be finite and positive".into(),
            ));
        }
        if !(self.max_com_speed_mps.is_finite() && self.max_com_speed_mps > 0.0) {
            return Err(ControlError::InvalidArgument(
                "max_com_speed_mps must be finite and positive".into(),
            ));
        }
        if !(self.max_loss_of_contact_s.is_finite() && self.max_loss_of_contact_s > 0.0) {
            return Err(ControlError::InvalidArgument(
                "max_loss_of_contact_s must be finite and positive".into(),
            ));
        }
        if !(self.max_abs_state.is_finite() && self.max_abs_state > 0.0) {
            return Err(ControlError::InvalidArgument(
                "max_abs_state must be finite and positive".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FallEvent {
    pub reason: FallReason,
    pub reason_text: String,
    pub time_s: f64,
    pub pitch_deg: f64,
    pub roll_deg: f64,
    pub base_height_m: f64,
    pub com_speed_mps: f64,
    pub non_foot_ground_contacts: usize,
    pub detail: String,
}

pub struct FallDetector {
    config: FallDetectorConfig,
    lost_contact_time_s: f64,
    pub triggers: u64,
}

impl FallDetector {
    pub fn new(config: FallDetectorConfig) -> Result<Self, ControlError> {
        config.validate()?;
        Ok(Self {
            config,
            lost_contact_time_s: 0.0,
            triggers: 0,
        })
    }

    pub fn config(&self) -> &FallDetectorConfig {
        &self.config
    }

    pub fn reset(&mut self) {
        self.lost_contact_time_s = 0.0;
    }

    fn finite_or_zero(value: f64) -> f64 {
        if value.is_finite() {
            value
        } else {
            0.0
        }
    }

    fn event(&mut self, state: &RobotState, contacts: &ContactState, reason: FallReason, detail: String) -> Option<FallEvent> {
        self.triggers += 1;
        let com_speed = (state.com.vel[0].powi(2)
            + state.com.vel[1].powi(2)
            + state.com.vel[2].powi(2))
        .sqrt();
        Some(FallEvent {
            reason,
            reason_text: reason.as_str().to_string(),
            time_s: Self::finite_or_zero(state.time_s),
            pitch_deg: Self::finite_or_zero(state.base.pitch.to_degrees()),
            roll_deg: Self::finite_or_zero(state.base.roll.to_degrees()),
            base_height_m: Self::finite_or_zero(state.base.pos[2]),
            com_speed_mps: Self::finite_or_zero(com_speed),
            non_foot_ground_contacts: contacts.non_foot_ground_contacts,
            detail,
        })
    }

    /// Check one state sample. The first violated condition wins in this order:
    /// numerical divergence, body-ground contact, excessive tilt, low base
    /// height, unstable velocity, loss of foot contact.
    pub fn observe(
        &mut self,
        state: &RobotState,
        contacts: &ContactState,
        dt: f64,
    ) -> Option<FallEvent> {
        if !state.is_finite() {
            return self.event(
                state,
                contacts,
                FallReason::NumericalDivergence,
                "non-finite value in the estimated robot state".into(),
            );
        }
        let max_state = state
            .base
            .pos
            .iter()
            .chain(state.base.lin_vel.iter())
            .chain(state.base.ang_vel.iter())
            .chain(state.com.pos.iter())
            .chain(state.com.vel.iter())
            .chain(state.joint_positions.iter())
            .chain(state.joint_velocities.iter())
            .fold(0.0f64, |acc, v| acc.max(v.abs()));
        if !max_state.is_finite() || max_state > self.config.max_abs_state {
            return self.event(
                state,
                contacts,
                FallReason::NumericalDivergence,
                format!(
                    "state magnitude {max_state} exceeds bound {}",
                    self.config.max_abs_state
                ),
            );
        }
        if !self.config.allow_body_ground_contact && contacts.non_foot_ground_contacts > 0 {
            return self.event(
                state,
                contacts,
                FallReason::BodyGroundContact,
                format!(
                    "{} non-foot geom contact(s) with the floor",
                    contacts.non_foot_ground_contacts
                ),
            );
        }
        let tilt_deg = state.base.tilt_rad().to_degrees();
        if tilt_deg > self.config.tilt_limit_deg {
            return self.event(
                state,
                contacts,
                FallReason::ExcessiveTilt,
                format!(
                    "base tilt {tilt_deg:.2} deg exceeds {:.2} deg",
                    self.config.tilt_limit_deg
                ),
            );
        }
        if state.base.pos[2] < self.config.min_base_height_m {
            return self.event(
                state,
                contacts,
                FallReason::LowBaseHeight,
                format!(
                    "base height {:.3} m below {:.3} m",
                    state.base.pos[2], self.config.min_base_height_m
                ),
            );
        }
        let com_speed =
            (state.com.vel[0].powi(2) + state.com.vel[1].powi(2) + state.com.vel[2].powi(2)).sqrt();
        if com_speed > self.config.max_com_speed_mps {
            return self.event(
                state,
                contacts,
                FallReason::UnstableVelocity,
                format!(
                    "COM speed {com_speed:.3} m/s exceeds {:.3} m/s",
                    self.config.max_com_speed_mps
                ),
            );
        }
        if contacts.any_active() {
            self.lost_contact_time_s = 0.0;
        } else {
            self.lost_contact_time_s += dt.max(0.0);
            if self.lost_contact_time_s > self.config.max_loss_of_contact_s {
                return self.event(
                    state,
                    contacts,
                    FallReason::LossOfFootContact,
                    format!(
                        "no foot contact for {:.3} s",
                        self.lost_contact_time_s
                    ),
                );
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::{ContactState, FootContactState};
    use crate::state_estimation::{BaseState, ComState, RobotState};

    fn contacts(any_active: bool, non_foot: usize) -> ContactState {
        let foot = FootContactState {
            active: any_active,
            contact_count: usize::from(any_active),
            normal_force_n: if any_active { 100.0 } else { 0.0 },
            cop: if any_active { Some([0.0, 0.0]) } else { None },
        };
        ContactState {
            time_s: 0.0,
            left: foot,
            right: foot,
            non_foot_ground_contacts: non_foot,
            total_contacts: usize::from(any_active),
            vertical_force_n: if any_active { 200.0 } else { 0.0 },
            cop_world: if any_active { Some([0.0, 0.0]) } else { None },
        }
    }

    fn state() -> RobotState {
        RobotState {
            time_s: 1.0,
            base: BaseState {
                pos: [0.0, 0.0, 0.9],
                quat: [1.0, 0.0, 0.0, 0.0],
                lin_vel: [0.0; 3],
                ang_vel: [0.0; 3],
                roll: 0.0,
                pitch: 0.0,
                yaw: 0.0,
            },
            com: ComState {
                pos: [0.0, 0.0, 0.87],
                vel: [0.0; 3],
                acc_est: [0.0; 3],
            },
            joint_positions: vec![0.0; 2],
            joint_velocities: vec![0.0; 2],
            actuator_forces: vec![0.0; 2],
            support_polygon: vec![[-0.1, -0.1], [0.1, -0.1], [0.1, 0.1], [-0.1, 0.1]],
            support_margin: 0.1,
            com_projection: [0.0, 0.0],
            zmp_raw: [0.0, 0.0],
            zmp_estimate: [0.0, 0.0],
            zmp_valid: true,
        }
    }

    #[test]
    fn healthy_state_has_no_event() {
        let mut detector = FallDetector::new(FallDetectorConfig::default()).unwrap();
        let s = state();
        let c = contacts(true, 0);
        for _ in 0..100 {
            assert!(detector.observe(&s, &c, 0.002).is_none());
        }
        assert_eq!(detector.triggers, 0);
    }

    #[test]
    fn detects_each_failure_mode_in_priority_order() {
        let mut detector = FallDetector::new(FallDetectorConfig::default()).unwrap();
        let c = contacts(true, 0);
        let mut s = state();
        s.base.pitch = 30f64.to_radians();
        let hit = detector.observe(&s, &c, 0.002).unwrap();
        assert_eq!(hit.reason, FallReason::ExcessiveTilt);
        assert_eq!(hit.reason_text, "excessive_tilt");

        let mut s = state();
        s.base.pos[2] = 0.4;
        assert_eq!(detector.observe(&s, &c, 0.002).unwrap().reason, FallReason::LowBaseHeight);

        let mut s = state();
        s.com.vel[0] = 3.0;
        assert_eq!(detector.observe(&s, &c, 0.002).unwrap().reason, FallReason::UnstableVelocity);

        let s = state();
        assert_eq!(
            detector.observe(&s, &contacts(true, 1), 0.002).unwrap().reason,
            FallReason::BodyGroundContact
        );

        let mut s = state();
        s.com.pos[0] = f64::NAN;
        assert_eq!(
            detector.observe(&s, &c, 0.002).unwrap().reason,
            FallReason::NumericalDivergence
        );
    }

    #[test]
    fn loss_of_foot_contact_requires_sustained_time() {
        let mut detector = FallDetector::new(FallDetectorConfig::default()).unwrap();
        let s = state();
        let no_contact = contacts(false, 0);
        // 0.1 s without contact: below the 0.25 s limit
        for _ in 0..50 {
            assert!(detector.observe(&s, &no_contact, 0.002).is_none());
        }
        let mut hit = None;
        for _ in 0..200 {
            hit = detector.observe(&s, &no_contact, 0.002);
            if hit.is_some() {
                break;
            }
        }
        assert_eq!(hit.unwrap().reason, FallReason::LossOfFootContact);
    }
}
