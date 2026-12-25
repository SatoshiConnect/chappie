//! StabilityMonitor: accumulates the Phase 5 balance metrics over a scenario
//! from the estimated state, foot contacts, applied joint torques and the
//! commanded posture targets.
//!
//! Metrics definitions:
//! - duration: simulated time covered by the observed samples (s)
//! - base tilt: max(|roll|, |pitch|) of the base_link orientation, degrees
//! - COM position: measured whole-robot COM in world, m; COM error is the
//!   horizontal distance to the active COM reference (home + weight shift)
//! - support margin: signed distance from the COM ground projection to the
//!   support polygon boundary, m (positive inside)
//! - foot contacts: fraction of samples with left / right / both / any foot
//!   active, plus the final contact flags
//! - joint tracking error: max and RMS over samples of max_joint |q - target|
//! - control effort: per-sample max |torque| (max and RMS), plus mean of the
//!   sum of |torque| across joints per sample
//! - ZMP/CoP consistency: |COM-dynamics ZMP estimate - contact-force CoP|
//! - numerical stability: count of samples with a non-finite state and the
//!   finiteness of the final sample.

use crate::contacts::ContactState;
use crate::state_estimation::RobotState;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BalanceMetrics {
    pub duration_s: f64,
    pub samples: u64,
    pub final_state_finite: bool,
    pub max_tilt_deg: f64,
    pub rms_tilt_deg: f64,
    pub max_pitch_deg: f64,
    pub max_roll_deg: f64,
    pub final_pitch_deg: f64,
    pub final_roll_deg: f64,
    pub final_com: [f64; 3],
    pub com_reference: [f64; 2],
    pub final_com_error_m: f64,
    pub max_com_error_m: f64,
    pub rms_com_error_m: f64,
    pub min_support_margin_m: f64,
    pub final_support_margin_m: f64,
    pub final_base_height_m: f64,
    pub min_base_height_m: f64,
    pub max_com_speed_mps: f64,
    pub left_contact_fraction: f64,
    pub right_contact_fraction: f64,
    pub both_contacts_fraction: f64,
    pub any_contact_fraction: f64,
    pub final_left_contact: bool,
    pub final_right_contact: bool,
    pub max_tracking_error_rad: f64,
    pub rms_tracking_error_rad: f64,
    pub worst_tracking_joint: String,
    pub max_control_effort_nm: f64,
    pub rms_control_effort_nm: f64,
    pub mean_total_abs_torque_nm: f64,
    pub fall_events: u64,
    pub nonfinite_samples: u64,
    pub zmp_cop_error_mean_m: Option<f64>,
    pub zmp_cop_error_max_m: Option<f64>,
    pub zmp_cop_samples: u64,
}

pub struct StabilityMonitor {
    joint_names: Vec<String>,
    ref_x: f64,
    ref_y: f64,
    samples: u64,
    tilt_sq_sum: f64,
    com_err_sq_sum: f64,
    joint_err_sq_sum: f64,
    joint_err_count: u64,
    effort_sq_sum: f64,
    total_abs_torque_sum: f64,
    left_active: u64,
    right_active: u64,
    both_active: u64,
    any_active: u64,
    zmp_err_sum: f64,
    zmp_err_count: u64,
    fall_events: u64,
    max_tilt_deg: f64,
    max_pitch_deg: f64,
    max_roll_deg: f64,
    max_com_error_m: f64,
    min_support_margin_m: f64,
    max_com_speed_mps: f64,
    min_base_height_m: f64,
    max_tracking_error_rad: f64,
    worst_tracking_joint: String,
    max_control_effort_nm: f64,
    zmp_cop_error_max_m: f64,
    nonfinite_samples: u64,
    final_state_finite: bool,
    final_pitch_deg: f64,
    final_roll_deg: f64,
    final_com: [f64; 3],
    final_com_error_m: f64,
    final_support_margin_m: f64,
    final_base_height_m: f64,
    final_left_contact: bool,
    final_right_contact: bool,
    duration_s: f64,
}

impl StabilityMonitor {
    pub fn new(joint_names: Vec<String>, ref_x: f64, ref_y: f64) -> Self {
        let mut monitor = Self {
            joint_names,
            ref_x,
            ref_y,
            samples: 0,
            tilt_sq_sum: 0.0,
            com_err_sq_sum: 0.0,
            joint_err_sq_sum: 0.0,
            joint_err_count: 0,
            effort_sq_sum: 0.0,
            total_abs_torque_sum: 0.0,
            left_active: 0,
            right_active: 0,
            both_active: 0,
            any_active: 0,
            zmp_err_sum: 0.0,
            zmp_err_count: 0,
            fall_events: 0,
            max_tilt_deg: 0.0,
            max_pitch_deg: 0.0,
            max_roll_deg: 0.0,
            max_com_error_m: 0.0,
            min_support_margin_m: f64::INFINITY,
            max_com_speed_mps: 0.0,
            min_base_height_m: f64::INFINITY,
            max_tracking_error_rad: 0.0,
            worst_tracking_joint: String::new(),
            max_control_effort_nm: 0.0,
            zmp_cop_error_max_m: 0.0,
            nonfinite_samples: 0,
            final_state_finite: true,
            final_pitch_deg: 0.0,
            final_roll_deg: 0.0,
            final_com: [0.0; 3],
            final_com_error_m: 0.0,
            final_support_margin_m: 0.0,
            final_base_height_m: 0.0,
            final_left_contact: false,
            final_right_contact: false,
            duration_s: 0.0,
        };
        monitor.reset(ref_x, ref_y);
        monitor
    }

    pub fn reset(&mut self, ref_x: f64, ref_y: f64) {
        self.ref_x = ref_x;
        self.ref_y = ref_y;
        self.samples = 0;
        self.tilt_sq_sum = 0.0;
        self.com_err_sq_sum = 0.0;
        self.joint_err_sq_sum = 0.0;
        self.joint_err_count = 0;
        self.effort_sq_sum = 0.0;
        self.total_abs_torque_sum = 0.0;
        self.left_active = 0;
        self.right_active = 0;
        self.both_active = 0;
        self.any_active = 0;
        self.zmp_err_sum = 0.0;
        self.zmp_err_count = 0;
        self.fall_events = 0;
        self.max_tilt_deg = 0.0;
        self.max_pitch_deg = 0.0;
        self.max_roll_deg = 0.0;
        self.max_com_error_m = 0.0;
        self.min_support_margin_m = f64::INFINITY;
        self.max_com_speed_mps = 0.0;
        self.min_base_height_m = f64::INFINITY;
        self.max_tracking_error_rad = 0.0;
        self.worst_tracking_joint.clear();
        self.max_control_effort_nm = 0.0;
        self.zmp_cop_error_max_m = 0.0;
        self.nonfinite_samples = 0;
        self.final_state_finite = true;
        self.final_pitch_deg = 0.0;
        self.final_roll_deg = 0.0;
        self.final_com = [0.0; 3];
        self.final_com_error_m = 0.0;
        self.final_support_margin_m = 0.0;
        self.final_base_height_m = 0.0;
        self.final_left_contact = false;
        self.final_right_contact = false;
        self.duration_s = 0.0;
    }

    pub fn set_com_ref(&mut self, ref_x: f64, ref_y: f64) {
        self.ref_x = ref_x;
        self.ref_y = ref_y;
    }

    pub fn note_fall(&mut self) {
        self.fall_events += 1;
    }

    pub fn samples(&self) -> u64 {
        self.samples
    }

    pub fn observe(
        &mut self,
        state: &RobotState,
        contacts: &ContactState,
        torques: &[f64],
        targets: &[f64],
    ) {
        self.samples += 1;
        self.final_state_finite = state.is_finite();
        self.duration_s = state.time_s;
        if !state.is_finite() {
            self.nonfinite_samples += 1;
        }
        let pitch_deg = state.base.pitch.to_degrees();
        let roll_deg = state.base.roll.to_degrees();
        let tilt_deg = state.base.tilt_rad().to_degrees();
        if tilt_deg.is_finite() {
            self.max_tilt_deg = self.max_tilt_deg.max(tilt_deg);
            self.tilt_sq_sum += tilt_deg * tilt_deg;
            self.max_pitch_deg = self.max_pitch_deg.max(pitch_deg.abs());
            self.max_roll_deg = self.max_roll_deg.max(roll_deg.abs());
        }
        let ex = state.com.pos[0] - self.ref_x;
        let ey = state.com.pos[1] - self.ref_y;
        let com_error = (ex * ex + ey * ey).sqrt();
        if com_error.is_finite() {
            self.max_com_error_m = self.max_com_error_m.max(com_error);
            self.com_err_sq_sum += com_error * com_error;
        }
        let com_speed = (state.com.vel[0].powi(2)
            + state.com.vel[1].powi(2)
            + state.com.vel[2].powi(2))
        .sqrt();
        if com_speed.is_finite() {
            self.max_com_speed_mps = self.max_com_speed_mps.max(com_speed);
        }
        if state.support_margin.is_finite() {
            self.min_support_margin_m = self.min_support_margin_m.min(state.support_margin);
        }
        if state.base.pos[2].is_finite() {
            self.min_base_height_m = self.min_base_height_m.min(state.base.pos[2]);
        }
        let mut sample_tracking_error = 0.0f64;
        let mut worst_index = None;
        for index in 0..state.joint_positions.len().min(targets.len()) {
            let error = (state.joint_positions[index] - targets[index]).abs();
            if error.is_finite() {
                self.joint_err_sq_sum += error * error;
                self.joint_err_count += 1;
                if error > sample_tracking_error {
                    sample_tracking_error = error;
                    worst_index = Some(index);
                }
            }
        }
        if sample_tracking_error > self.max_tracking_error_rad {
            self.max_tracking_error_rad = sample_tracking_error;
            if let Some(index) = worst_index {
                if let Some(name) = self.joint_names.get(index) {
                    self.worst_tracking_joint = name.clone();
                }
            }
        }
        let mut sample_effort = 0.0f64;
        let mut total_abs = 0.0f64;
        for torque in torques {
            if torque.is_finite() {
                sample_effort = sample_effort.max(torque.abs());
                total_abs += torque.abs();
            }
        }
        if sample_effort.is_finite() {
            self.max_control_effort_nm = self.max_control_effort_nm.max(sample_effort);
            self.effort_sq_sum += sample_effort * sample_effort;
            self.total_abs_torque_sum += total_abs;
        }
        if contacts.left.active {
            self.left_active += 1;
        }
        if contacts.right.active {
            self.right_active += 1;
        }
        if contacts.both_active() {
            self.both_active += 1;
        }
        if contacts.any_active() {
            self.any_active += 1;
        }
        if state.zmp_valid {
            if let Some(cop) = contacts.cop_world {
                if contacts.any_active() {
                    let dx = state.zmp_raw[0] - cop[0];
                    let dy = state.zmp_raw[1] - cop[1];
                    let error = (dx * dx + dy * dy).sqrt();
                    if error.is_finite() {
                        self.zmp_err_sum += error;
                        self.zmp_err_count += 1;
                        self.zmp_cop_error_max_m = self.zmp_cop_error_max_m.max(error);
                    }
                }
            }
        }
        self.final_pitch_deg = pitch_deg;
        self.final_roll_deg = roll_deg;
        self.final_com = state.com.pos;
        self.final_com_error_m = com_error;
        self.final_support_margin_m = state.support_margin;
        self.final_base_height_m = state.base.pos[2];
        self.final_left_contact = contacts.left.active;
        self.final_right_contact = contacts.right.active;
    }

    pub fn snapshot(&self) -> BalanceMetrics {
        let n = self.samples.max(1) as f64;
        let min_margin = if self.min_support_margin_m.is_finite() {
            self.min_support_margin_m
        } else {
            0.0
        };
        let min_height = if self.min_base_height_m.is_finite() {
            self.min_base_height_m
        } else {
            0.0
        };
        BalanceMetrics {
            duration_s: self.duration_s,
            samples: self.samples,
            final_state_finite: self.final_state_finite,
            max_tilt_deg: self.max_tilt_deg,
            rms_tilt_deg: (self.tilt_sq_sum / n).sqrt(),
            max_pitch_deg: self.max_pitch_deg,
            max_roll_deg: self.max_roll_deg,
            final_pitch_deg: self.final_pitch_deg,
            final_roll_deg: self.final_roll_deg,
            final_com: self.final_com,
            com_reference: [self.ref_x, self.ref_y],
            final_com_error_m: self.final_com_error_m,
            max_com_error_m: self.max_com_error_m,
            rms_com_error_m: (self.com_err_sq_sum / n).sqrt(),
            min_support_margin_m: min_margin,
            final_support_margin_m: self.final_support_margin_m,
            final_base_height_m: self.final_base_height_m,
            min_base_height_m: min_height,
            max_com_speed_mps: self.max_com_speed_mps,
            left_contact_fraction: self.left_active as f64 / n,
            right_contact_fraction: self.right_active as f64 / n,
            both_contacts_fraction: self.both_active as f64 / n,
            any_contact_fraction: self.any_active as f64 / n,
            final_left_contact: self.final_left_contact,
            final_right_contact: self.final_right_contact,
            max_tracking_error_rad: self.max_tracking_error_rad,
            rms_tracking_error_rad: if self.joint_err_count > 0 {
                (self.joint_err_sq_sum / self.joint_err_count as f64).sqrt()
            } else {
                0.0
            },
            worst_tracking_joint: self.worst_tracking_joint.clone(),
            max_control_effort_nm: self.max_control_effort_nm,
            rms_control_effort_nm: (self.effort_sq_sum / n).sqrt(),
            mean_total_abs_torque_nm: self.total_abs_torque_sum / n,
            fall_events: self.fall_events,
            nonfinite_samples: self.nonfinite_samples,
            zmp_cop_error_mean_m: if self.zmp_err_count > 0 {
                Some(self.zmp_err_sum / self.zmp_err_count as f64)
            } else {
                None
            },
            zmp_cop_error_max_m: if self.zmp_err_count > 0 {
                Some(self.zmp_cop_error_max_m)
            } else {
                None
            },
            zmp_cop_samples: self.zmp_err_count,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::FootContactState;
    use crate::state_estimation::{BaseState, ComState, RobotState};

    fn state(tilt_deg: f64, com_x: f64) -> RobotState {
        RobotState {
            time_s: 1.0,
            base: BaseState {
                pos: [0.0, 0.0, 0.9],
                quat: [1.0, 0.0, 0.0, 0.0],
                lin_vel: [0.0; 3],
                ang_vel: [0.0; 3],
                roll: 0.0,
                pitch: tilt_deg.to_radians(),
                yaw: 0.0,
            },
            com: ComState {
                pos: [com_x, 0.0, 0.87],
                vel: [0.0; 3],
                acc_est: [0.0; 3],
            },
            joint_positions: vec![0.1],
            joint_velocities: vec![0.0],
            actuator_forces: vec![0.0],
            support_polygon: vec![[-0.1, -0.1], [0.1, -0.1], [0.1, 0.1], [-0.1, 0.1]],
            support_margin: 0.05,
            com_projection: [com_x, 0.0],
            zmp_raw: [com_x, 0.0],
            zmp_estimate: [com_x, 0.0],
            zmp_valid: true,
        }
    }

    fn contacts() -> ContactState {
        let foot = FootContactState {
            active: true,
            contact_count: 2,
            normal_force_n: 100.0,
            cop: Some([-0.0164, 0.0]),
        };
        ContactState {
            time_s: 1.0,
            left: foot,
            right: foot,
            non_foot_ground_contacts: 0,
            total_contacts: 4,
            vertical_force_n: 200.0,
            cop_world: Some([-0.0164, 0.0]),
        }
    }

    #[test]
    fn aggregates_tilt_tracking_effort_and_contacts() {
        let mut monitor = StabilityMonitor::new(vec!["j".into()], -0.0164, 0.0);
        monitor.observe(&state(2.0, -0.0164), &contacts(), &[3.0, -4.0], &[0.0]);
        monitor.observe(&state(4.0, -0.0064), &contacts(), &[1.0, 2.0], &[0.0]);
        let metrics = monitor.snapshot();
        assert_eq!(metrics.samples, 2);
        assert!((metrics.max_tilt_deg - 4.0).abs() < 1e-12);
        assert!((metrics.max_roll_deg - 0.0).abs() < 1e-12);
        let rms = ((4.0 + 16.0) / 2.0f64).sqrt();
        assert!((metrics.rms_tilt_deg - rms).abs() < 1e-12);
        assert!((metrics.max_com_error_m - 0.01).abs() < 1e-12);
        assert!((metrics.max_tracking_error_rad - 0.1).abs() < 1e-12);
        assert_eq!(metrics.worst_tracking_joint, "j");
        assert!((metrics.max_control_effort_nm - 4.0).abs() < 1e-12);
        let effort_rms = ((16.0 + 4.0) / 2.0f64).sqrt();
        assert!((metrics.rms_control_effort_nm - effort_rms).abs() < 1e-12);
        assert!((metrics.mean_total_abs_torque_nm - 5.0).abs() < 1e-12);
        assert_eq!(metrics.left_contact_fraction, 1.0);
        assert_eq!(metrics.both_contacts_fraction, 1.0);
        assert!(metrics.final_left_contact && metrics.final_right_contact);
        assert!(metrics.zmp_cop_error_mean_m.unwrap() > 0.0);
        assert_eq!(metrics.nonfinite_samples, 0);
    }

    #[test]
    fn nonfinite_samples_are_counted() {
        let mut monitor = StabilityMonitor::new(vec!["j".into()], 0.0, 0.0);
        let mut s = state(0.0, 0.0);
        s.com.pos[0] = f64::NAN;
        monitor.observe(&s, &contacts(), &[0.0], &[0.0]);
        let metrics = monitor.snapshot();
        assert_eq!(metrics.nonfinite_samples, 1);
        assert!(!metrics.final_state_finite);
    }
}
