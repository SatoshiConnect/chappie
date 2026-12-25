//! Joint command interface. Every target goes through name, finiteness and
//! joint-limit validation before it can reach the controller.

use crate::error::ControlError;
use crate::model::RobotModel;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JointCommand {
    pub joint: String,
    pub target: f64,
}

pub struct JointCommandInterface;

impl JointCommandInterface {
    /// Validate one absolute joint target. Returns the model index.
    pub fn validate_target(model: &RobotModel, joint: &str, target: f64) -> Result<usize, ControlError> {
        if !target.is_finite() {
            return Err(ControlError::NotFinite {
                joint: joint.to_string(),
                value: target,
            });
        }
        let index = model
            .index_of(joint)
            .ok_or_else(|| ControlError::UnknownJoint(joint.to_string()))?;
        let spec = model.joint_at(index);
        if !spec.contains(target) {
            return Err(ControlError::OutOfRange {
                joint: joint.to_string(),
                value: target,
                lower: spec.lower,
                upper: spec.upper,
            });
        }
        Ok(index)
    }

    /// Validate a list of absolute targets. Rejects the whole batch on error.
    pub fn validate_targets(
        model: &RobotModel,
        commands: &[(String, f64)],
    ) -> Result<Vec<(usize, f64)>, ControlError> {
        commands
            .iter()
            .map(|(joint, target)| Self::validate_target(model, joint, *target).map(|i| (i, *target)))
            .collect()
    }

    /// Merge validated targets into a full target vector (other joints keep
    /// their current target).
    pub fn apply(
        model: &RobotModel,
        base: &mut [f64],
        targets: &BTreeMap<String, f64>,
    ) -> Result<usize, ControlError> {
        for (joint, target) in targets {
            let index = Self::validate_target(model, joint, *target)?;
            base[index] = *target;
        }
        Ok(targets.len())
    }
}
