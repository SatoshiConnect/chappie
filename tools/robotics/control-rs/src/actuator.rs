//! Actuator -> joint mapping read from the loaded MuJoCo model.

use crate::error::ControlError;
use crate::ffi::{MujocoSim, JOINT_HINGE, JOINT_SLIDE};
use crate::model::JointKind;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct ActuatorBinding {
    pub actuator: usize,
    pub actuator_name: String,
    pub joint_id: usize,
    pub joint_name: String,
    pub kind: JointKind,
    pub qpos_adr: usize,
    pub dof_adr: usize,
    pub limited: bool,
    pub lower: f64,
    pub upper: f64,
    pub ctrl_limited: bool,
    pub ctrl_lower: f64,
    pub ctrl_upper: f64,
}

pub struct ActuatorMapper;

impl ActuatorMapper {
    /// Map every actuator to exactly one limited hinge/slide joint.
    /// Fails loudly on unbound actuators, duplicate bindings, unsupported joint
    /// types, or missing joint/actuator ranges.
    pub fn map(sim: &MujocoSim) -> Result<Vec<ActuatorBinding>, ControlError> {
        let dims = sim.dims();
        if dims.nu == 0 {
            return Err(ControlError::InvalidArgument(
                "model has no actuators; generate an actuated MJCF first".into(),
            ));
        }
        let mut bindings = Vec::with_capacity(dims.nu);
        let mut seen_joints = HashSet::new();
        for actuator in 0..dims.nu {
            let actuator_name = sim.actuator_name(actuator);
            let joint_id = sim.actuator_joint(actuator).ok_or_else(|| {
                ControlError::InvalidArgument(format!(
                    "actuator {actuator} ({actuator_name}) is not attached to a joint"
                ))
            })?;
            if !seen_joints.insert(joint_id) {
                return Err(ControlError::InvalidArgument(format!(
                    "joint {joint_id} is driven by more than one actuator"
                )));
            }
            let info = sim.joint_info(joint_id)?;
            let kind = match info.joint_type {
                JOINT_HINGE => JointKind::Revolute,
                JOINT_SLIDE => JointKind::Slide,
                other => {
                    return Err(ControlError::InvalidArgument(format!(
                        "actuator {actuator} ({actuator_name}) drives unsupported joint type {other}"
                    )));
                }
            };
            if info.limited && !(info.lower.is_finite() && info.upper.is_finite() && info.lower < info.upper)
            {
                return Err(ControlError::InvalidArgument(format!(
                    "joint {} has invalid limits [{}, {}]",
                    sim.joint_name(joint_id),
                    info.lower,
                    info.upper
                )));
            }
            let (ctrl_limited, ctrl_lower, ctrl_upper) = sim.actuator_ctrlrange(actuator);
            if ctrl_limited && !(ctrl_lower.is_finite() && ctrl_upper.is_finite() && ctrl_lower < ctrl_upper)
            {
                return Err(ControlError::InvalidArgument(format!(
                    "actuator {actuator_name} has invalid ctrlrange [{ctrl_lower}, {ctrl_upper}]"
                )));
            }
            bindings.push(ActuatorBinding {
                actuator,
                actuator_name,
                joint_id,
                joint_name: sim.joint_name(joint_id),
                kind,
                qpos_adr: info.qpos_adr,
                dof_adr: info.dof_adr,
                limited: info.limited,
                lower: info.lower,
                upper: info.upper,
                ctrl_limited,
                ctrl_lower,
                ctrl_upper,
            });
        }
        Ok(bindings)
    }
}
