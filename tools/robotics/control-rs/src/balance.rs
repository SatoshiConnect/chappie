//! BalanceController: linear inverted pendulum (LIPM) ankle-strategy
//! controller with a center-of-pressure (CoP) target.
//!
//! Model: point mass at the measured COM height h above the ankle, with
//! omega = sqrt(g / h). For a desired COM regulation
//!   xdd = -wc^2 (x - x_ref) - 2 zeta wc xdot
//! the LIPM relation `xdd = omega^2 (x - x_cop)` gives the CoP target
//!   x_cop = x_ref + (x - x_ref) (1 + wc^2/omega^2) + 2 zeta wc xdot / omega^2
//! clamped to the foot support region. The ankle joint torque that moves the
//! CoP to x_cop is `tau = -W * x_cop` (W = m g), split equally between the two
//! ankle joints; the same form is used laterally for the ankle roll joints.
//! The sign convention was validated in simulation: positive x is forward and
//! positive pitch tips the base top toward +x.
//!
//! Optional sagittal hip strategy: `tau_hip = -(kp (x - x_ref) + kd xdot)`
//! added to both hip pitch joints. It is disabled by default (gains 0) because
//! the ankle strategy with the stiff leg posture holds the tested disturbances;
//! the term is kept for larger disturbances and future tuning.

use crate::error::ControlError;
use crate::model::RobotModel;
use crate::state_estimation::RobotState;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BalanceConfig {
    /// Desired COM regulation natural frequency, rad/s.
    pub wc_rad_s: f64,
    /// Desired COM regulation damping ratio.
    pub zeta: f64,
    /// CoP target clamp along x (forward), m, in world coordinates relative to
    /// the origin (the scene is built so the ankle origin is at x = 0).
    pub cop_x_min: f64,
    pub cop_x_max: f64,
    /// CoP target clamp along y (left), m.
    pub cop_y_min: f64,
    pub cop_y_max: f64,
    /// Torque bound per ankle joint, N*m (also bounded by the actuator range).
    pub max_ankle_torque_nm: f64,
    /// Optional sagittal hip strategy gains (0 disables the term).
    pub hip_strategy_kp: f64,
    pub hip_strategy_kd: f64,
}

impl Default for BalanceConfig {
    fn default() -> Self {
        Self {
            wc_rad_s: 2.0,
            zeta: 1.2,
            cop_x_min: -0.075,
            cop_x_max: 0.17,
            cop_y_min: -0.13,
            cop_y_max: 0.13,
            max_ankle_torque_nm: 55.0,
            hip_strategy_kp: 0.0,
            hip_strategy_kd: 0.0,
        }
    }
}

impl BalanceConfig {
    pub fn validate(&self) -> Result<(), ControlError> {
        if !(self.wc_rad_s.is_finite() && self.wc_rad_s > 0.0) {
            return Err(ControlError::InvalidArgument(format!(
                "wc_rad_s must be finite and positive, got {}",
                self.wc_rad_s
            )));
        }
        if !(self.zeta.is_finite() && self.zeta >= 0.0) {
            return Err(ControlError::InvalidArgument(format!(
                "zeta must be finite and non-negative, got {}",
                self.zeta
            )));
        }
        if !(self.cop_x_min.is_finite()
            && self.cop_x_max.is_finite()
            && self.cop_x_min < self.cop_x_max)
        {
            return Err(ControlError::InvalidArgument(
                "cop_x_min must be smaller than cop_x_max".into(),
            ));
        }
        if !(self.cop_y_min.is_finite()
            && self.cop_y_max.is_finite()
            && self.cop_y_min < self.cop_y_max)
        {
            return Err(ControlError::InvalidArgument(
                "cop_y_min must be smaller than cop_y_max".into(),
            ));
        }
        if !(self.max_ankle_torque_nm.is_finite() && self.max_ankle_torque_nm > 0.0) {
            return Err(ControlError::InvalidArgument(
                "max_ankle_torque_nm must be finite and positive".into(),
            ));
        }
        if !(self.hip_strategy_kp.is_finite()
            && self.hip_strategy_kd.is_finite()
            && self.hip_strategy_kp >= 0.0
            && self.hip_strategy_kd >= 0.0)
        {
            return Err(ControlError::InvalidArgument(
                "hip strategy gains must be finite and non-negative".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct BalanceOutput {
    /// Desired CoP in world x,y after clamping.
    pub cop_target: [f64; 2],
    /// COM error relative to the reference, world x,y, m.
    pub com_error: [f64; 2],
    /// Total sagittal ankle torque (sum of both ankles), N*m.
    pub tau_pitch_total: f64,
    /// Total lateral ankle torque (sum of both ankles), N*m.
    pub tau_roll_total: f64,
    /// Per-ankle torques written to the left and right pitch joints.
    pub ankle_pitch_torques: [f64; 2],
    pub ankle_roll_torques: [f64; 2],
    /// True when the CoP target or ankle torque bound clipped the command.
    pub saturated: bool,
    /// LIPM natural frequency used, rad/s.
    pub omega_rad_s: f64,
}

pub struct BalanceController {
    config: BalanceConfig,
    weight_n: f64,
    omega_rad_s: f64,
    home_x: f64,
    home_y: f64,
    ref_x: f64,
    ref_y: f64,
    ankle_pitch: [usize; 2],
    ankle_roll: [usize; 2],
    hip_pitch: [usize; 2],
}

fn find_joint(model: &RobotModel, name: &str) -> Result<usize, ControlError> {
    model
        .index_of(name)
        .ok_or_else(|| ControlError::UnknownJoint(name.to_string()))
}

impl BalanceController {
    /// `com_height_m` is the measured COM height above the ankle pitch axis.
    /// `com_ref` is the home COM ground projection in world x,y.
    pub fn new(
        model: &RobotModel,
        config: BalanceConfig,
        total_mass_kg: f64,
        gravity_z: f64,
        com_height_m: f64,
        com_ref: [f64; 2],
    ) -> Result<Self, ControlError> {
        config.validate()?;
        if !(total_mass_kg.is_finite() && total_mass_kg > 0.0) {
            return Err(ControlError::InvalidArgument(format!(
                "total mass must be positive, got {total_mass_kg}"
            )));
        }
        if !(gravity_z.is_finite() && gravity_z < 0.0) {
            return Err(ControlError::InvalidArgument(format!(
                "gravity z must be negative, got {gravity_z}"
            )));
        }
        if !(com_height_m.is_finite() && com_height_m > 0.1) {
            return Err(ControlError::InvalidArgument(format!(
                "COM height must be > 0.1 m, got {com_height_m}"
            )));
        }
        if !(com_ref[0].is_finite() && com_ref[1].is_finite()) {
            return Err(ControlError::InvalidArgument(
                "COM reference must be finite".into(),
            ));
        }
        let ankle_pitch = [
            find_joint(model, "L_ankle_pitch_joint")?,
            find_joint(model, "R_ankle_pitch_joint")?,
        ];
        let ankle_roll = [
            find_joint(model, "L_ankle_roll_joint")?,
            find_joint(model, "R_ankle_roll_joint")?,
        ];
        let hip_pitch = [
            find_joint(model, "L_hip_pitch_joint")?,
            find_joint(model, "R_hip_pitch_joint")?,
        ];
        let omega_rad_s = (-gravity_z / com_height_m).sqrt();
        Ok(Self {
            config,
            weight_n: total_mass_kg * (-gravity_z),
            omega_rad_s,
            home_x: com_ref[0],
            home_y: com_ref[1],
            ref_x: com_ref[0],
            ref_y: com_ref[1],
            ankle_pitch,
            ankle_roll,
            hip_pitch,
        })
    }

    pub fn config(&self) -> &BalanceConfig {
        &self.config
    }

    pub fn weight_n(&self) -> f64 {
        self.weight_n
    }

    pub fn omega_rad_s(&self) -> f64 {
        self.omega_rad_s
    }

    pub fn reference(&self) -> [f64; 2] {
        [self.ref_x, self.ref_y]
    }

    pub fn home(&self) -> [f64; 2] {
        [self.home_x, self.home_y]
    }

    pub fn set_home(&mut self, com_ref: [f64; 2]) {
        self.home_x = com_ref[0];
        self.home_y = com_ref[1];
        self.ref_x = com_ref[0];
        self.ref_y = com_ref[1];
    }

    pub fn set_com_target(&mut self, offset_x: f64, offset_y: f64) -> Result<(), ControlError> {
        if !(offset_x.is_finite() && offset_y.is_finite()) {
            return Err(ControlError::InvalidArgument(
                "COM target offset must be finite".into(),
            ));
        }
        self.ref_x = self.home_x + offset_x;
        self.ref_y = self.home_y + offset_y;
        Ok(())
    }

    pub fn reset_target(&mut self) {
        self.ref_x = self.home_x;
        self.ref_y = self.home_y;
    }

    pub fn compute(&self, state: &RobotState) -> BalanceOutput {
        let ex = state.com.pos[0] - self.ref_x;
        let ey = state.com.pos[1] - self.ref_y;
        let omega2 = self.omega_rad_s * self.omega_rad_s;
        let wc2 = self.config.wc_rad_s * self.config.wc_rad_s;
        let ki = 1.0 + wc2 / omega2;
        let kd = 2.0 * self.config.zeta * self.config.wc_rad_s / omega2;
        let raw_xp = self.ref_x + ex * ki + kd * state.com.vel[0];
        let raw_yp = self.ref_y + ey * ki + kd * state.com.vel[1];
        let xp = raw_xp.clamp(self.config.cop_x_min, self.config.cop_x_max);
        let yp = raw_yp.clamp(self.config.cop_y_min, self.config.cop_y_max);
        let mut saturated = (xp - raw_xp).abs() > 1e-12 || (yp - raw_yp).abs() > 1e-12;
        let mut tau_pitch_total = -self.weight_n * xp;
        let mut tau_roll_total = -self.weight_n * yp;
        let pitch_limit = 2.0 * self.config.max_ankle_torque_nm;
        let roll_limit = 2.0 * self.config.max_ankle_torque_nm;
        if tau_pitch_total.abs() > pitch_limit {
            tau_pitch_total = tau_pitch_total.clamp(-pitch_limit, pitch_limit);
            saturated = true;
        }
        if tau_roll_total.abs() > roll_limit {
            tau_roll_total = tau_roll_total.clamp(-roll_limit, roll_limit);
            saturated = true;
        }
        let ankle_pitch_torques = [tau_pitch_total * 0.5, tau_pitch_total * 0.5];
        let ankle_roll_torques = [tau_roll_total * 0.5, tau_roll_total * 0.5];
        BalanceOutput {
            cop_target: [xp, yp],
            com_error: [ex, ey],
            tau_pitch_total,
            tau_roll_total,
            ankle_pitch_torques,
            ankle_roll_torques,
            saturated,
            omega_rad_s: self.omega_rad_s,
        }
    }

    /// Add the balance torques (and optional hip strategy) to `torques`
    /// (model joint order). Joints are clipped later by the caller against the
    /// actuator `ctrlrange`.
    pub fn apply(
        &self,
        model: &RobotModel,
        state: &RobotState,
        output: &BalanceOutput,
        torques: &mut [f64],
    ) -> Result<(), ControlError> {
        if torques.len() != model.len() {
            return Err(ControlError::InvalidArgument(
                "torque vector length does not match the model".into(),
            ));
        }
        for (side, joint) in self.ankle_pitch.iter().enumerate() {
            torques[*joint] += output.ankle_pitch_torques[side];
        }
        for (side, joint) in self.ankle_roll.iter().enumerate() {
            torques[*joint] += output.ankle_roll_torques[side];
        }
        if self.config.hip_strategy_kp > 0.0 || self.config.hip_strategy_kd > 0.0 {
            let ex = state.com.pos[0] - self.ref_x;
            let hip_total = -(self.config.hip_strategy_kp * ex
                + self.config.hip_strategy_kd * state.com.vel[0]);
            for joint in self.hip_pitch {
                torques[joint] += 0.5 * hip_total;
            }
        }
        if torques.iter().any(|v| !v.is_finite()) {
            return Err(ControlError::Instability(
                "non-finite balance torque command".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{JointKind, JointSpec};

    fn model() -> RobotModel {
        let names = [
            "L_ankle_pitch_joint",
            "R_ankle_pitch_joint",
            "L_ankle_roll_joint",
            "R_ankle_roll_joint",
            "L_hip_pitch_joint",
            "R_hip_pitch_joint",
        ];
        RobotModel::from_joints(
            names
                .iter()
                .enumerate()
                .map(|(i, name)| JointSpec {
                    name: (*name).into(),
                    actuator: i,
                    actuator_name: format!("m{i}"),
                    joint_id: i,
                    kind: JointKind::Revolute,
                    qpos_adr: i,
                    dof_adr: i,
                    limited: true,
                    lower: -1.0,
                    upper: 1.0,
                    ctrl_limited: true,
                    ctrl_lower: -60.0,
                    ctrl_upper: 60.0,
                })
                .collect(),
        )
    }

    fn state(com: [f64; 3], vel: [f64; 3]) -> RobotState {
        RobotState {
            time_s: 0.0,
            base: crate::state_estimation::BaseState {
                pos: [0.0; 3],
                quat: [1.0, 0.0, 0.0, 0.0],
                lin_vel: [0.0; 3],
                ang_vel: [0.0; 3],
                roll: 0.0,
                pitch: 0.0,
                yaw: 0.0,
            },
            com: crate::state_estimation::ComState {
                pos: com,
                vel,
                acc_est: [0.0; 3],
            },
            joint_positions: vec![0.0; 6],
            joint_velocities: vec![0.0; 6],
            actuator_forces: vec![0.0; 6],
            support_polygon: Vec::new(),
            support_margin: 0.0,
            com_projection: [com[0], com[1]],
            zmp_raw: [com[0], com[1]],
            zmp_estimate: [com[0], com[1]],
            zmp_valid: false,
        }
    }

    fn controller() -> BalanceController {
        BalanceController::new(
            &model(),
            BalanceConfig::default(),
            20.8926884,
            -9.81,
            0.82,
            [-0.0164, -0.0011],
        )
        .unwrap()
    }

    #[test]
    fn equilibrium_torque_matches_weight_times_com_offset() {
        let c = controller();
        let out = c.compute(&state([-0.0164, -0.0011, 0.8735], [0.0; 3]));
        // tau_total = -W * x_cop, x_cop = x_ref -> +W * 0.0164
        let expected = 20.8926884 * 9.81 * 0.0164;
        assert!((out.tau_pitch_total - expected).abs() < 1e-9, "{}", out.tau_pitch_total);
        assert!((out.ankle_pitch_torques[0] - expected * 0.5).abs() < 1e-9);
        assert!(!out.saturated);
    }

    #[test]
    fn forward_com_error_commands_negative_total_torque() {
        let c = controller();
        let out = c.compute(&state([0.05, -0.0011, 0.8735], [0.0; 3]));
        assert!(out.tau_pitch_total < 0.0, "CoP target ahead of COM");
        assert!(out.cop_target[0] > 0.05);
    }

    #[test]
    fn cop_target_and_torque_are_clamped() {
        let c = controller();
        let out = c.compute(&state([2.0, 2.0, 0.8735], [0.0; 3]));
        assert!(out.saturated);
        assert!((out.cop_target[0] - 0.17).abs() < 1e-12);
        assert!((out.cop_target[1] - 0.13).abs() < 1e-12);
        assert!(out.tau_pitch_total.abs() <= 2.0 * 55.0 + 1e-9);
    }

    #[test]
    fn apply_adds_to_ankles_and_hip_strategy_is_off_by_default() {
        let c = controller();
        let m = model();
        let s = state([-0.0164, -0.0011, 0.8735], [0.0; 3]);
        let out = c.compute(&s);
        let mut torques = vec![1.0; 6];
        c.apply(&m, &s, &out, &mut torques).unwrap();
        assert!((torques[0] - (1.0 + out.ankle_pitch_torques[0])).abs() < 1e-12);
        assert!((torques[1] - (1.0 + out.ankle_pitch_torques[1])).abs() < 1e-12);
        assert!((torques[4] - 1.0).abs() < 1e-12, "hip strategy disabled");
        let mut cfg = BalanceConfig::default();
        cfg.hip_strategy_kp = 10.0;
        let mut cfg_controller =
            BalanceController::new(&m, cfg, 20.89, -9.81, 0.82, [-0.0164, -0.0011]).unwrap();
        cfg_controller.set_com_target(0.04, 0.0).unwrap();
        let out = cfg_controller.compute(&s);
        let mut torques = vec![0.0; 6];
        cfg_controller.apply(&m, &s, &out, &mut torques).unwrap();
        assert!(torques[4].abs() > 0.0);
        assert!((torques[4] - torques[5]).abs() < 1e-12);
    }

    #[test]
    fn invalid_configuration_is_rejected() {
        let m = model();
        let mut cfg = BalanceConfig::default();
        cfg.wc_rad_s = 0.0;
        assert!(BalanceController::new(&m, cfg, 20.0, -9.81, 0.82, [0.0, 0.0]).is_err());
        assert!(BalanceController::new(&m, BalanceConfig::default(), -1.0, -9.81, 0.82, [0.0, 0.0]).is_err());
        assert!(BalanceController::new(&m, BalanceConfig::default(), 20.0, 9.81, 0.82, [0.0, 0.0]).is_err());
    }
}
