//! Proportional-derivative position controller.
//! Torque law: u = kp * (target - q) - kd * qdot, clipped to the actuator
//! command range read from the model. Gains are per joint.

use crate::error::ControlError;
use crate::feedback::JointState;
use crate::model::RobotModel;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Gains {
    pub kp: f64,
    pub kd: f64,
}

impl Gains {
    pub fn validate(&self) -> Result<(), ControlError> {
        if !self.kp.is_finite() || !self.kd.is_finite() || self.kp < 0.0 || self.kd < 0.0 {
            return Err(ControlError::InvalidArgument(format!(
                "invalid gains: kp={}, kd={}",
                self.kp, self.kd
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct ControllerStats {
    pub saturated_joints: u64,
    pub max_abs_torque: f64,
}

pub struct PositionController {
    gains: Vec<Gains>,
}

impl PositionController {
    pub fn new(model: &RobotModel, gains: Gains) -> Result<Self, ControlError> {
        gains.validate()?;
        Ok(Self {
            gains: vec![gains; model.len()],
        })
    }

    pub fn with_gains(gains: Vec<Gains>) -> Self {
        Self { gains }
    }

    pub fn gain(&self, index: usize) -> Gains {
        self.gains[index]
    }

    /// Compute bounded torque commands for every joint in model order.
    /// `out` is overwritten with one command per joint.
    pub fn compute_torques(
        &self,
        model: &RobotModel,
        state: &JointState,
        targets: &[f64],
        out: &mut Vec<f64>,
    ) -> Result<ControllerStats, ControlError> {
        out.clear();
        let mut stats = ControllerStats::default();
        for index in 0..model.len() {
            let spec = model.joint_at(index);
            let gains = self.gains[index];
            let torque = gains.kp * (targets[index] - state.positions[index])
                - gains.kd * state.velocities[index];
            if !torque.is_finite() {
                return Err(ControlError::Instability(format!(
                    "non-finite torque command for joint {}",
                    spec.name
                )));
            }
            let limit = spec.torque_limit();
            let bounded = if limit.is_finite() && torque.abs() > limit {
                stats.saturated_joints += 1;
                torque.clamp(-limit, limit)
            } else {
                torque
            };
            stats.max_abs_torque = stats.max_abs_torque.max(bounded.abs());
            out.push(bounded);
        }
        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::JointKind;
    use crate::model::JointSpec;

    fn spec(name: &str, actuator: usize) -> JointSpec {
        JointSpec {
            name: name.into(),
            actuator,
            actuator_name: format!("m{actuator}"),
            joint_id: actuator,
            kind: JointKind::Revolute,
            qpos_adr: actuator,
            dof_adr: actuator,
            limited: true,
            lower: -1.0,
            upper: 1.0,
            ctrl_limited: true,
            ctrl_lower: -10.0,
            ctrl_upper: 10.0,
        }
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
    fn torque_law_and_saturation() {
        let model = RobotModel::from_joints(vec![spec("j", 0)]);
        let controller = PositionController::new(&model, Gains { kp: 4.0, kd: 0.6 }).unwrap();
        let mut out = Vec::new();
        let stats = controller
            .compute_torques(&model, &state(0.0, 0.0), &[0.1], &mut out)
            .unwrap();
        assert!((out[0] - 0.4).abs() < 1e-12);
        assert_eq!(stats.saturated_joints, 0);

        let stats = controller
            .compute_torques(&model, &state(0.0, 0.0), &[100.0], &mut out)
            .unwrap();
        assert_eq!(out[0], 10.0);
        assert_eq!(stats.saturated_joints, 1);

        // derivative term opposes motion
        controller
            .compute_torques(&model, &state(0.1, 1.0), &[0.1], &mut out)
            .unwrap();
        assert!((out[0] + 0.6).abs() < 1e-12);
    }

    #[test]
    fn invalid_gains_rejected() {
        let model = RobotModel::from_joints(vec![spec("j", 0)]);
        assert!(PositionController::new(&model, Gains { kp: -1.0, kd: 0.0 }).is_err());
        assert!(PositionController::new(&model, Gains { kp: 1.0, kd: f64::NAN }).is_err());
    }
}
