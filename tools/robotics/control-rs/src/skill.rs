//! Validated skill gateway. An AI agent or task planner sends a `SkillRequest`
//! (JSON or struct); nothing reaches the controller before it passes joint-name,
//! finiteness and joint-limit validation here.

use crate::command::JointCommandInterface;
use crate::error::ControlError;
use crate::model::RobotModel;
use crate::motion::{MotionLimits, MotionPrimitive};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn ordered(map: &BTreeMap<String, f64>) -> Vec<(String, f64)> {
    map.iter().map(|(joint, value)| (joint.clone(), *value)).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "skill", rename_all = "snake_case")]
pub enum SkillRequest {
    HoldPosition {
        #[serde(default)]
        targets: BTreeMap<String, f64>,
    },
    MoveJoint {
        joint: String,
        target: f64,
        #[serde(default)]
        max_velocity: Option<f64>,
        #[serde(default)]
        max_acceleration: Option<f64>,
    },
    MoveJointGroup {
        targets: BTreeMap<String, f64>,
        #[serde(default)]
        max_velocity: Option<f64>,
        #[serde(default)]
        max_acceleration: Option<f64>,
    },
    InterpolatePose {
        pose: BTreeMap<String, f64>,
        duration_s: f64,
        #[serde(default)]
        max_velocity: Option<f64>,
        #[serde(default)]
        max_acceleration: Option<f64>,
    },
    ReturnToNeutral {},
    StopMotion {},
    ResetSimulation {},
}

#[derive(Debug, Clone)]
pub struct ValidatedSkill {
    pub primitive: MotionPrimitive,
    pub validated_targets: usize,
}

pub struct SkillGateway;

impl SkillGateway {
    /// Skill limits may be stricter than the controller defaults, never looser.
    fn limits(
        defaults: &MotionLimits,
        max_velocity: Option<f64>,
        max_acceleration: Option<f64>,
    ) -> Result<MotionLimits, ControlError> {
        defaults.validate()?;
        let max_velocity = max_velocity.unwrap_or(defaults.max_velocity);
        let max_acceleration = max_acceleration.unwrap_or(defaults.max_acceleration);
        if !max_velocity.is_finite()
            || !max_acceleration.is_finite()
            || max_velocity <= 0.0
            || max_acceleration <= 0.0
        {
            return Err(ControlError::InvalidArgument(
                "skill motion limits must be finite and positive".into(),
            ));
        }
        if max_velocity > defaults.max_velocity + 1e-12 {
            return Err(ControlError::InvalidArgument(format!(
                "requested max_velocity {max_velocity} exceeds controller limit {}",
                defaults.max_velocity
            )));
        }
        if max_acceleration > defaults.max_acceleration + 1e-12 {
            return Err(ControlError::InvalidArgument(format!(
                "requested max_acceleration {max_acceleration} exceeds controller limit {}",
                defaults.max_acceleration
            )));
        }
        Ok(MotionLimits {
            max_velocity,
            max_acceleration,
        })
    }

    fn validate_targets(
        model: &RobotModel,
        targets: &BTreeMap<String, f64>,
    ) -> Result<usize, ControlError> {
        for (joint, value) in targets {
            JointCommandInterface::validate_target(model, joint, *value)?;
        }
        Ok(targets.len())
    }

    pub fn validate(
        model: &RobotModel,
        request: SkillRequest,
        defaults: &MotionLimits,
    ) -> Result<ValidatedSkill, ControlError> {
        defaults.validate()?;
        match request {
            SkillRequest::HoldPosition { targets } => {
                let count = Self::validate_targets(model, &targets)?;
                Ok(ValidatedSkill {
                    primitive: MotionPrimitive::HoldPosition {
                        targets: ordered(&targets),
                    },
                    validated_targets: count,
                })
            }
            SkillRequest::MoveJoint {
                joint,
                target,
                max_velocity,
                max_acceleration,
            } => {
                JointCommandInterface::validate_target(model, &joint, target)?;
                let limits = Self::limits(defaults, max_velocity, max_acceleration)?;
                Ok(ValidatedSkill {
                    primitive: MotionPrimitive::MoveJoint {
                        joint,
                        target,
                        limits,
                    },
                    validated_targets: 1,
                })
            }
            SkillRequest::MoveJointGroup {
                targets,
                max_velocity,
                max_acceleration,
            } => {
                let count = Self::validate_targets(model, &targets)?;
                let limits = Self::limits(defaults, max_velocity, max_acceleration)?;
                Ok(ValidatedSkill {
                    primitive: MotionPrimitive::MoveJointGroup {
                        targets: ordered(&targets),
                        limits,
                    },
                    validated_targets: count,
                })
            }
            SkillRequest::InterpolatePose {
                pose,
                duration_s,
                max_velocity,
                max_acceleration,
            } => {
                let count = Self::validate_targets(model, &pose)?;
                let limits = Self::limits(defaults, max_velocity, max_acceleration)?;
                if !duration_s.is_finite() || duration_s <= 0.0 {
                    return Err(ControlError::InvalidArgument(format!(
                        "duration_s must be finite and positive, got {duration_s}"
                    )));
                }
                Ok(ValidatedSkill {
                    primitive: MotionPrimitive::InterpolatePose {
                        pose: ordered(&pose),
                        duration_s,
                        limits,
                    },
                    validated_targets: count,
                })
            }
            SkillRequest::ReturnToNeutral {} => Ok(ValidatedSkill {
                primitive: MotionPrimitive::ReturnToNeutral {
                    limits: *defaults,
                },
                validated_targets: 0,
            }),
            SkillRequest::StopMotion {} => Ok(ValidatedSkill {
                primitive: MotionPrimitive::StopMotion,
                validated_targets: 0,
            }),
            SkillRequest::ResetSimulation {} => Ok(ValidatedSkill {
                primitive: MotionPrimitive::ResetSimulation,
                validated_targets: 0,
            }),
        }
    }

    pub fn parse_and_validate(
        model: &RobotModel,
        json: &str,
        defaults: &MotionLimits,
    ) -> Result<ValidatedSkill, ControlError> {
        let request: SkillRequest = serde_json::from_str(json)
            .map_err(|err| ControlError::InvalidArgument(format!("invalid skill JSON: {err}")))?;
        Self::validate(model, request, defaults)
    }
}
