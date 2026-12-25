//! PostureController: per-joint position PD plus MuJoCo bias-force gravity
//! compensation for the whole-body posture.
//!
//! Gain groups are name-based and documented in docs/robotics/phase5-balance.md:
//! - legs (hip pitch/yaw, knee): stiff position hold to keep the leg chain
//!   rigid so ankle joint torque acts on the whole body;
//! - hip roll: softer than the sagittal leg joints to allow lateral weight
//!   shifting;
//! - ankles: no position stiffness (torque damping only); balance torque comes
//!   from `BalanceController` so the two loops do not fight;
//! - waist: same stiffness as the legs; arms and grippers: low gains.
//!
//! Every torque is bounded by the actuator `ctrlrange` read from the model.

use crate::error::ControlError;
use crate::model::RobotModel;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct JointGains {
    pub kp: f64,
    pub kd: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PostureConfig {
    pub leg_kp: f64,
    pub leg_kd: f64,
    pub hip_roll_kp: f64,
    pub hip_roll_kd: f64,
    pub ankle_kp: f64,
    pub ankle_kd: f64,
    pub waist_kp: f64,
    pub waist_kd: f64,
    pub shoulder_kp: f64,
    pub shoulder_kd: f64,
    pub arm_kp: f64,
    pub arm_kd: f64,
    pub gripper_kp: f64,
    pub gripper_kd: f64,
    pub gravity_compensation: bool,
}

impl Default for PostureConfig {
    fn default() -> Self {
        Self {
            leg_kp: 80.0,
            leg_kd: 3.0,
            hip_roll_kp: 40.0,
            hip_roll_kd: 5.0,
            ankle_kp: 0.0,
            ankle_kd: 0.6,
            waist_kp: 80.0,
            waist_kd: 3.0,
            shoulder_kp: 5.0,
            shoulder_kd: 0.4,
            arm_kp: 1.0,
            arm_kd: 0.1,
            gripper_kp: 2.0,
            gripper_kd: 0.1,
            gravity_compensation: true,
        }
    }
}

impl PostureConfig {
    pub fn validate(&self) -> Result<(), ControlError> {
        let pairs = [
            ("leg_kp", self.leg_kp),
            ("leg_kd", self.leg_kd),
            ("hip_roll_kp", self.hip_roll_kp),
            ("hip_roll_kd", self.hip_roll_kd),
            ("ankle_kp", self.ankle_kp),
            ("ankle_kd", self.ankle_kd),
            ("waist_kp", self.waist_kp),
            ("waist_kd", self.waist_kd),
            ("shoulder_kp", self.shoulder_kp),
            ("shoulder_kd", self.shoulder_kd),
            ("arm_kp", self.arm_kp),
            ("arm_kd", self.arm_kd),
            ("gripper_kp", self.gripper_kp),
            ("gripper_kd", self.gripper_kd),
        ];
        for (name, value) in pairs {
            if !value.is_finite() || value < 0.0 {
                return Err(ControlError::InvalidArgument(format!(
                    "posture gain {name} must be finite and non-negative, got {value}"
                )));
            }
        }
        Ok(())
    }

    /// Gain group for one actuator joint name.
    pub fn gains_for(&self, joint: &str) -> JointGains {
        if joint == "L_hip_roll_joint" || joint == "R_hip_roll_joint" {
            JointGains {
                kp: self.hip_roll_kp,
                kd: self.hip_roll_kd,
            }
        } else if joint.starts_with("L_hip")
            || joint.starts_with("R_hip")
            || joint.starts_with("L_knee")
            || joint.starts_with("R_knee")
        {
            JointGains {
                kp: self.leg_kp,
                kd: self.leg_kd,
            }
        } else if joint.starts_with("L_ankle") || joint.starts_with("R_ankle") {
            JointGains {
                kp: self.ankle_kp,
                kd: self.ankle_kd,
            }
        } else if joint.starts_with("waist") {
            JointGains {
                kp: self.waist_kp,
                kd: self.waist_kd,
            }
        } else if joint.contains("shoulder_pitch")
            || joint.contains("shoulder_roll")
            || joint.contains("elbow_roll")
        {
            JointGains {
                kp: self.shoulder_kp,
                kd: self.shoulder_kd,
            }
        } else if joint.contains("gripper") {
            JointGains {
                kp: self.gripper_kp,
                kd: self.gripper_kd,
            }
        } else {
            JointGains {
                kp: self.arm_kp,
                kd: self.arm_kd,
            }
        }
    }
}

pub struct PostureController {
    config: PostureConfig,
    gains: Vec<JointGains>,
    targets: Vec<f64>,
}

impl PostureController {
    pub fn new(model: &RobotModel, config: PostureConfig) -> Result<Self, ControlError> {
        config.validate()?;
        let gains = model
            .joints()
            .iter()
            .map(|spec| config.gains_for(&spec.name))
            .collect();
        Ok(Self {
            config,
            gains,
            targets: vec![0.0; model.len()],
        })
    }

    pub fn config(&self) -> &PostureConfig {
        &self.config
    }

    pub fn targets(&self) -> &[f64] {
        &self.targets
    }

    pub fn gains(&self) -> &[JointGains] {
        &self.gains
    }

    pub fn set_targets(&mut self, targets: Vec<f64>) -> Result<(), ControlError> {
        if targets.len() != self.targets.len() {
            return Err(ControlError::InvalidArgument(format!(
                "expected {} joint targets, got {}",
                self.targets.len(),
                targets.len()
            )));
        }
        if !targets.iter().all(|v| v.is_finite()) {
            return Err(ControlError::InvalidArgument(
                "posture targets must be finite".into(),
            ));
        }
        self.targets = targets;
        Ok(())
    }

    /// Joint torques in model order. `bias` is `qfrc_bias[dof_adr]` per joint
    /// (gravity + Coriolis feedforward from MuJoCo).
    pub fn compute(
        &self,
        model: &RobotModel,
        joint_positions: &[f64],
        joint_velocities: &[f64],
        bias: &[f64],
    ) -> Result<Vec<f64>, ControlError> {
        let n = model.len();
        if joint_positions.len() != n || joint_velocities.len() != n || bias.len() != n {
            return Err(ControlError::InvalidArgument(
                "posture input length does not match the model".into(),
            ));
        }
        let mut torques = Vec::with_capacity(n);
        for index in 0..n {
            let spec = model.joint_at(index);
            let gains = self.gains[index];
            let mut torque = gains.kp * (self.targets[index] - joint_positions[index])
                - gains.kd * joint_velocities[index];
            if self.config.gravity_compensation {
                torque += bias[index];
            }
            if !torque.is_finite() {
                return Err(ControlError::Instability(format!(
                    "non-finite posture torque for joint {}",
                    spec.name
                )));
            }
            let limit = spec.torque_limit();
            if limit.is_finite() {
                torque = torque.clamp(-limit, limit);
            }
            torques.push(torque);
        }
        Ok(torques)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{JointKind, JointSpec};

    fn spec(name: &str) -> JointSpec {
        JointSpec {
            name: name.into(),
            actuator: 0,
            actuator_name: "m".into(),
            joint_id: 0,
            kind: JointKind::Revolute,
            qpos_adr: 0,
            dof_adr: 0,
            limited: true,
            lower: -1.0,
            upper: 1.0,
            ctrl_limited: true,
            ctrl_lower: -10.0,
            ctrl_upper: 10.0,
        }
    }

    #[test]
    fn gain_groups_follow_joint_names() {
        let config = PostureConfig::default();
        assert!((config.gains_for("L_knee_pitch_joint").kp - 80.0).abs() < 1e-12);
        assert!((config.gains_for("L_hip_roll_joint").kp - 40.0).abs() < 1e-12);
        assert!((config.gains_for("L_hip_roll_joint").kd - 5.0).abs() < 1e-12);
        assert!((config.gains_for("L_ankle_pitch_joint").kp - 0.0).abs() < 1e-12);
        assert!((config.gains_for("L_ankle_roll_joint").kd - 0.6).abs() < 1e-12);
        assert!((config.gains_for("waist_pitch_joint").kp - 80.0).abs() < 1e-12);
        assert!((config.gains_for("L_shoulder_pitch_joint").kp - 5.0).abs() < 1e-12);
        assert!((config.gains_for("L_elbow_roll_joint").kp - 5.0).abs() < 1e-12);
        assert!((config.gains_for("left_R_gripper_joint").kp - 2.0).abs() < 1e-12);
        assert!((config.gains_for("L_wrist_pitch_joint").kp - 1.0).abs() < 1e-12);
    }

    #[test]
    fn pd_gravity_compensation_and_bounds() {
        let model = RobotModel::from_joints(vec![spec("L_knee_pitch_joint")]);
        let controller = PostureController::new(&model, PostureConfig::default()).unwrap();
        let torques = controller
            .compute(&model, &[0.0], &[0.0], &[2.0])
            .unwrap();
        assert!((torques[0] - 2.0).abs() < 1e-12);
        let torques = controller
            .compute(&model, &[-0.5], &[0.0], &[0.0])
            .unwrap();
        assert!((torques[0] - 10.0).abs() < 1e-12, "clipped to ctrlrange");
        assert!(controller.compute(&model, &[f64::NAN], &[0.0], &[0.0]).is_err());
        let mut bad = PostureConfig::default();
        bad.leg_kp = -1.0;
        assert!(PostureController::new(&model, bad).is_err());
    }
}
