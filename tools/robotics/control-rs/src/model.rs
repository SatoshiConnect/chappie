//! Robot model seen by the control layer: one entry per actuated joint.

use crate::actuator::ActuatorMapper;
use crate::error::ControlError;
use crate::ffi::MujocoSim;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JointKind {
    Revolute,
    Slide,
}

impl JointKind {
    pub fn unit(&self) -> &'static str {
        match self {
            JointKind::Revolute => "rad",
            JointKind::Slide => "m",
        }
    }
}

#[derive(Debug, Clone)]
pub struct JointSpec {
    pub name: String,
    pub actuator: usize,
    pub actuator_name: String,
    pub joint_id: usize,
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

impl JointSpec {
    /// Symmetric command bound used by the torque controller: max |ctrlrange|.
    /// Returns `f64::INFINITY` when the actuator has no ctrlrange.
    pub fn torque_limit(&self) -> f64 {
        if self.ctrl_limited {
            self.ctrl_lower.abs().max(self.ctrl_upper.abs())
        } else {
            f64::INFINITY
        }
    }

    pub fn contains(&self, value: f64) -> bool {
        !self.limited || (value >= self.lower && value <= self.upper)
    }

    pub fn clamp(&self, value: f64) -> f64 {
        if self.limited {
            value.clamp(self.lower, self.upper)
        } else {
            value
        }
    }
}

#[derive(Debug, Clone)]
pub struct RobotModel {
    joints: Vec<JointSpec>,
}

impl RobotModel {
    pub fn from_sim(sim: &MujocoSim) -> Result<Self, ControlError> {
        let bindings = ActuatorMapper::map(sim)?;
        let joints = bindings
            .into_iter()
            .map(|b| JointSpec {
                name: b.joint_name,
                actuator: b.actuator,
                actuator_name: b.actuator_name,
                joint_id: b.joint_id,
                kind: b.kind,
                qpos_adr: b.qpos_adr,
                dof_adr: b.dof_adr,
                limited: b.limited,
                lower: b.lower,
                upper: b.upper,
                ctrl_limited: b.ctrl_limited,
                ctrl_lower: b.ctrl_lower,
                ctrl_upper: b.ctrl_upper,
            })
            .collect();
        Ok(Self { joints })
    }

    /// Build a model from explicit joint specs (unit tests without MuJoCo).
    pub fn from_joints(joints: Vec<JointSpec>) -> Self {
        Self { joints }
    }

    pub fn len(&self) -> usize {
        self.joints.len()
    }

    pub fn is_empty(&self) -> bool {
        self.joints.is_empty()
    }

    pub fn joints(&self) -> &[JointSpec] {
        &self.joints
    }

    pub fn joint_at(&self, index: usize) -> &JointSpec {
        &self.joints[index]
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|joint| joint.name == name)
    }

    pub fn joint(&self, name: &str) -> Result<&JointSpec, ControlError> {
        self.index_of(name)
            .map(|index| &self.joints[index])
            .ok_or_else(|| ControlError::UnknownJoint(name.to_string()))
    }

    pub fn actuator_indexes(&self) -> Vec<usize> {
        self.joints.iter().map(|j| j.actuator).collect()
    }

    /// Read the present joint positions from `sim` in model order.
    pub fn positions(&self, sim: &MujocoSim) -> Vec<f64> {
        let qpos = sim.read_qpos();
        self.joints.iter().map(|j| qpos[j.qpos_adr]).collect()
    }

    pub fn velocities(&self, sim: &MujocoSim) -> Vec<f64> {
        let qvel = sim.read_qvel();
        self.joints.iter().map(|j| qvel[j.dof_adr]).collect()
    }
}
