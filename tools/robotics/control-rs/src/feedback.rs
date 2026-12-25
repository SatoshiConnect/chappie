//! Joint state reader: copies feedback out of MuJoCo into model-ordered vectors.

use crate::error::ControlError;
use crate::ffi::MujocoSim;
use crate::model::RobotModel;

#[derive(Debug, Clone)]
pub struct JointState {
    pub time_s: f64,
    /// Measured joint position per model entry (rad for revolute, m for slide).
    pub positions: Vec<f64>,
    /// Measured joint velocity per model entry (rad/s or m/s).
    pub velocities: Vec<f64>,
    /// Measured actuator force per model entry.
    pub actuator_forces: Vec<f64>,
    pub raw_qpos: Vec<f64>,
    pub raw_qvel: Vec<f64>,
}

pub struct JointStateReader;

impl JointStateReader {
    pub fn read(model: &RobotModel, sim: &MujocoSim) -> JointState {
        let raw_qpos = sim.read_qpos();
        let raw_qvel = sim.read_qvel();
        let raw_force = sim.read_actuator_force();
        let positions = model
            .joints()
            .iter()
            .map(|joint| raw_qpos[joint.qpos_adr])
            .collect();
        let velocities = model
            .joints()
            .iter()
            .map(|joint| raw_qvel[joint.dof_adr])
            .collect();
        let actuator_forces = model
            .joints()
            .iter()
            .map(|joint| raw_force[joint.actuator])
            .collect();
        JointState {
            time_s: sim.time(),
            positions,
            velocities,
            actuator_forces,
            raw_qpos,
            raw_qvel,
        }
    }
}

/// Report the first non-finite or out-of-bound measured value.
pub fn check_measured_state(
    model: &RobotModel,
    state: &JointState,
    max_abs: f64,
) -> Result<(), ControlError> {
    for (index, value) in state.positions.iter().enumerate() {
        let name = &model.joint_at(index).name;
        if !value.is_finite() {
            return Err(ControlError::Instability(format!(
                "non-finite position on joint {name}"
            )));
        }
        if value.abs() > max_abs {
            return Err(ControlError::Instability(format!(
                "position {value} on joint {name} exceeds {max_abs}"
            )));
        }
    }
    for (index, value) in state.velocities.iter().enumerate() {
        let name = &model.joint_at(index).name;
        if !value.is_finite() {
            return Err(ControlError::Instability(format!(
                "non-finite velocity on joint {name}"
            )));
        }
        if value.abs() > max_abs {
            return Err(ControlError::Instability(format!(
                "velocity {value} on joint {name} exceeds {max_abs}"
            )));
        }
    }
    for (index, value) in state.actuator_forces.iter().enumerate() {
        if !value.is_finite() {
            let name = &model.joint_at(index).name;
            return Err(ControlError::Instability(format!(
                "non-finite actuator force on joint {name}"
            )));
        }
    }
    Ok(())
}
