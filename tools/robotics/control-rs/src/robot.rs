//! The closed-loop robot controller: reads feedback, validates commands,
//! computes bounded commands, steps MuJoCo, checks safety and records telemetry.

use crate::command::JointCommandInterface;
use crate::controller::{Gains, PositionController};
use crate::error::ControlError;
use crate::feedback::{check_measured_state, JointState, JointStateReader};
use crate::ffi::MujocoSim;
use crate::model::RobotModel;
use crate::motion::{MotionLimits, MotionPrimitive, PlannedMotion, TrapezoidProfile};
use crate::safety::{
    EmergencyStop, JointLimitGuard, LimitViolation, SafetyConfig, VelocityEvent, VelocityMonitor,
};
use crate::skill::{SkillGateway, SkillRequest};
use crate::state_machine::{Event, MotionState, MotionStateMachine};
use crate::telemetry::{TelemetryRecorder, TelemetrySample};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// How the controller drives the MuJoCo actuators.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Actuation {
    /// Rust PD controller writes torque commands (requires motor actuators).
    Torque { kp: f64, kd: f64 },
    /// Rust controller writes position setpoints to MuJoCo position actuators
    /// (baseline comparison only; MuJoCo then applies its own gain).
    Position,
}

#[derive(Debug, Clone)]
pub struct RobotConfig {
    pub actuation: Actuation,
    pub safety: SafetyConfig,
    pub default_limits: MotionLimits,
}

impl Default for RobotConfig {
    fn default() -> Self {
        Self {
            actuation: Actuation::Torque { kp: 4.0, kd: 0.6 },
            safety: SafetyConfig::default(),
            default_limits: MotionLimits::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StepOutcome {
    pub time_s: f64,
    pub state: MotionState,
    pub motion_completed: bool,
    pub limit_violation: Option<LimitViolation>,
    pub velocity_event: Option<VelocityEvent>,
    pub saturated_joints: u64,
}

struct ActiveMotion {
    motion: PlannedMotion,
    t0: f64,
}

pub struct RobotController {
    model: RobotModel,
    sim: MujocoSim,
    config: RobotConfig,
    pd: Option<PositionController>,
    state_machine: MotionStateMachine,
    limit_guard: JointLimitGuard,
    velocity_monitor: VelocityMonitor,
    estop: EmergencyStop,
    targets: Vec<f64>,
    neutral: Vec<f64>,
    active: Option<ActiveMotion>,
    telemetry: Option<TelemetryRecorder>,
    tracked_saturated: u64,
    pub steps: u64,
    pub saturated_joint_steps: u64,
}

impl RobotController {
    pub fn open(xml_path: &Path, config: RobotConfig) -> Result<Self, ControlError> {
        let mut sim = MujocoSim::open(xml_path)?;
        let model = RobotModel::from_sim(&sim)?;
        sim.reset();
        let neutral = model.positions(&sim);
        let pd = match &config.actuation {
            Actuation::Torque { kp, kd } => {
                Some(PositionController::new(&model, Gains { kp: *kp, kd: *kd })?)
            }
            Actuation::Position => None,
        };
        let limit_guard = JointLimitGuard::new(config.safety.limit_tolerance);
        let velocity_monitor =
            VelocityMonitor::new(config.safety.max_joint_velocity, model.len());
        let targets = neutral.clone();
        Ok(Self {
            model,
            sim,
            config,
            pd,
            state_machine: MotionStateMachine::new(),
            limit_guard,
            velocity_monitor,
            estop: EmergencyStop::new(),
            targets,
            neutral,
            active: None,
            telemetry: None,
            tracked_saturated: 0,
            steps: 0,
            saturated_joint_steps: 0,
        })
    }

    pub fn model(&self) -> &RobotModel {
        &self.model
    }

    pub fn sim(&self) -> &MujocoSim {
        &self.sim
    }

    /// Direct access to simulation options (gravity, contacts, timestep).
    /// Control commands must still go through the controller methods.
    pub fn sim_mut(&mut self) -> &mut MujocoSim {
        &mut self.sim
    }

    pub fn config(&self) -> &RobotConfig {
        &self.config
    }

    pub fn state(&self) -> MotionState {
        self.state_machine.state()
    }

    pub fn state_history(&self) -> &[MotionState] {
        &self.state_machine.history
    }

    pub fn neutral_positions(&self) -> &[f64] {
        &self.neutral
    }

    pub fn targets(&self) -> &[f64] {
        &self.targets
    }

    pub fn telemetry(&self) -> Option<&TelemetryRecorder> {
        self.telemetry.as_ref()
    }

    pub fn limit_violations(&self) -> u64 {
        self.limit_guard.violations
    }

    pub fn velocity_events(&self) -> u64 {
        self.velocity_monitor.events
    }

    pub fn velocity_peak(&self, index: usize) -> f64 {
        self.velocity_monitor.peak(index)
    }

    pub fn emergency_stop_reason(&self) -> Option<&str> {
        self.estop.reason()
    }

    pub fn emergency_stop_count(&self) -> u64 {
        self.estop.triggers
    }

    pub fn is_emergency_stopped(&self) -> bool {
        self.estop.is_latched()
    }

    pub fn tracked_saturated_samples(&self) -> u64 {
        self.tracked_saturated
    }

    pub fn set_gravity_enabled(&mut self, enabled: bool) {
        self.sim
            .set_gravity(if enabled { [0.0, 0.0, -9.81] } else { [0.0, 0.0, 0.0] });
    }

    pub fn set_contacts_enabled(&mut self, enabled: bool) {
        self.sim.set_contacts_enabled(enabled);
    }

    pub fn read_state(&self) -> JointState {
        JointStateReader::read(&self.model, &self.sim)
    }

    fn ensure_active(&self) -> Result<(), ControlError> {
        if self.estop.is_latched()
            || matches!(
                self.state_machine.state(),
                MotionState::EmergencyStopped | MotionState::Fault
            )
        {
            return Err(ControlError::EmergencyStopped);
        }
        Ok(())
    }

    /// Track one joint for telemetry and metrics.
    pub fn track_joint(&mut self, joint: &str) -> Result<(), ControlError> {
        let spec = self.model.joint(joint)?;
        self.telemetry = Some(TelemetryRecorder::new(joint, spec.kind.unit()));
        self.tracked_saturated = 0;
        Ok(())
    }

    pub fn clear_telemetry(&mut self) {
        if let Some(rec) = &mut self.telemetry {
            rec.clear();
        }
        self.tracked_saturated = 0;
    }

    /// Hold the present measured position of every joint.
    pub fn hold_current(&mut self) -> Result<(), ControlError> {
        self.ensure_active()?;
        let state = self.read_state();
        self.targets = state.positions;
        self.active = None;
        self.state_machine.transition(Event::HoldRequested)?;
        Ok(())
    }

    fn prepare_motion(&mut self) -> Result<(), ControlError> {
        if self.state_machine.state() == MotionState::Stopping {
            self.state_machine.transition(Event::MoveCompleted)?;
        }
        self.state_machine.transition(Event::MoveStarted)?;
        Ok(())
    }

    /// Apply validated targets immediately (step-response bench and hold).
    /// Targets are absolute joint values; other joints keep their current target.
    pub fn move_targets_immediate(
        &mut self,
        commands: &[(String, f64)],
    ) -> Result<(), ControlError> {
        self.ensure_active()?;
        let validated = JointCommandInterface::validate_targets(&self.model, commands)?;
        let mut next = self.targets.clone();
        for (index, value) in validated {
            next[index] = value;
        }
        if self.state_machine.state() == MotionState::Stopping {
            self.state_machine.transition(Event::MoveCompleted)?;
        }
        self.targets = next;
        self.active = None;
        self.state_machine.transition(Event::MoveStarted)?;
        self.state_machine.transition(Event::MoveCompleted)?;
        Ok(())
    }

    /// Execute a validated motion primitive.
    pub fn execute(&mut self, primitive: MotionPrimitive) -> Result<(), ControlError> {
        match primitive {
            MotionPrimitive::ResetSimulation => self.reset(),
            MotionPrimitive::HoldPosition { targets } => {
                self.ensure_active()?;
                let start = self.read_state().positions;
                let mut next = start.clone();
                let map: BTreeMap<String, f64> = targets.into_iter().collect();
                JointCommandInterface::apply(&self.model, &mut next, &map)?;
                self.targets = next;
                self.active = None;
                self.state_machine.transition(Event::HoldRequested)?;
                Ok(())
            }
            MotionPrimitive::MoveJoint { joint, target, limits } => {
                self.plan_targets(&[(joint, target)], limits, None)
            }
            MotionPrimitive::MoveJointGroup { targets, limits } => {
                self.plan_targets(&targets, limits, None)
            }
            MotionPrimitive::InterpolatePose { pose, duration_s, limits } => {
                self.plan_targets(&pose, limits, Some(duration_s))
            }
            MotionPrimitive::ReturnToNeutral { limits } => {
                let targets: Vec<(String, f64)> = self
                    .model
                    .joints()
                    .iter()
                    .zip(self.neutral.iter())
                    .map(|(spec, value)| (spec.name.clone(), *value))
                    .collect();
                self.plan_targets(&targets, limits, None)
            }
            MotionPrimitive::StopMotion => self.stop_motion(),
        }
    }

    /// Validate and execute a skill request from an AI agent / task planner.
    pub fn execute_skill(&mut self, request: SkillRequest) -> Result<(), ControlError> {
        let validated =
            SkillGateway::validate(&self.model, request, &self.config.default_limits)?;
        self.execute(validated.primitive)
    }

    fn plan_targets(
        &mut self,
        commands: &[(String, f64)],
        limits: MotionLimits,
        fixed_duration: Option<f64>,
    ) -> Result<(), ControlError> {
        self.ensure_active()?;
        limits.validate()?;
        if let Some(duration) = fixed_duration {
            if !duration.is_finite() || duration <= 0.0 {
                return Err(ControlError::InvalidArgument(format!(
                    "duration must be finite and positive, got {duration}"
                )));
            }
        }
        let validated = JointCommandInterface::validate_targets(&self.model, commands)?;
        let start = self.read_state().positions;
        let mut profiles: Vec<Option<TrapezoidProfile>> = vec![None; self.model.len()];
        let mut max_duration = 0.0f64;
        for (index, target) in validated {
            let profile = match fixed_duration {
                Some(duration) => TrapezoidProfile::with_duration(start[index], target, limits, duration)
                    .map_err(|err| match err {
                        ControlError::InvalidArgument(msg) => ControlError::InvalidArgument(
                            format!("joint {}: {msg}", self.model.joint_at(index).name),
                        ),
                        other => other,
                    })?,
                None => TrapezoidProfile::new(start[index], target, limits)?,
            };
            max_duration = max_duration.max(profile.duration);
            profiles[index] = Some(profile);
        }
        let duration = fixed_duration.unwrap_or(max_duration);
        self.targets = start;
        if duration <= 0.0 {
            for (index, profile) in profiles.iter().enumerate() {
                if let Some(profile) = profile {
                    self.targets[index] = profile.target();
                }
            }
            self.active = None;
            self.prepare_motion()?;
            self.state_machine.transition(Event::MoveCompleted)?;
        } else {
            self.prepare_motion()?;
            self.active = Some(ActiveMotion {
                motion: PlannedMotion { profiles, duration },
                t0: self.sim.time(),
            });
        }
        Ok(())
    }

    /// Abort the active motion and hold the present measured position.
    pub fn stop_motion(&mut self) -> Result<(), ControlError> {
        self.ensure_active()?;
        let state = self.read_state();
        self.state_machine.transition(Event::StopRequested)?;
        self.active = None;
        self.targets = state.positions;
        self.state_machine.transition(Event::MoveCompleted)?;
        Ok(())
    }

    /// Latch the emergency stop and remove all commands (zero torque for motor
    /// actuators, measured-position hold for position actuators).
    pub fn emergency_stop(&mut self) {
        if self.estop.is_latched() {
            return;
        }
        self.estop.trigger("emergency_stop command");
        self.active = None;
        let state = self.read_state();
        self.targets = state.positions.clone();
        let nu = self.sim.dims().nu;
        let ctrl = match self.config.actuation {
            Actuation::Torque { .. } => vec![0.0; nu],
            Actuation::Position => self.ctrl_from_positions(&state.positions, nu),
        };
        self.sim.write_ctrl(&ctrl);
        let _ = self.state_machine.transition(Event::EStop);
    }

    fn ctrl_from_positions(&self, positions: &[f64], nu: usize) -> Vec<f64> {
        let mut ctrl = vec![0.0; nu];
        for (index, spec) in self.model.joints().iter().enumerate() {
            ctrl[spec.actuator] = positions[index];
        }
        ctrl
    }

    /// Reset MuJoCo state, targets, telemetry counters and safety latches.
    pub fn reset(&mut self) -> Result<(), ControlError> {
        self.sim.reset();
        let nu = self.sim.dims().nu;
        self.sim.write_ctrl(&vec![0.0; nu]);
        self.sim.forward();
        let q = self.model.positions(&self.sim);
        self.neutral = q.clone();
        self.targets = q;
        self.active = None;
        self.estop.clear();
        self.limit_guard.reset();
        self.velocity_monitor.reset();
        self.saturated_joint_steps = 0;
        self.steps = 0;
        self.tracked_saturated = 0;
        if let Some(rec) = &mut self.telemetry {
            rec.clear();
        }
        self.state_machine.transition(Event::Reset)?;
        Ok(())
    }

    /// Run one control tick:
    /// read state -> check instability -> advance setpoint -> compute bounded
    /// command -> apply -> step MuJoCo -> read state -> safety -> telemetry.
    pub fn step(&mut self) -> Result<StepOutcome, ControlError> {
        let dims = self.sim.dims();
        let state = JointStateReader::read(&self.model, &self.sim);
        if !self.estop.is_latched() {
            if let Err(err) =
                check_measured_state(&self.model, &state, self.config.safety.max_abs_state)
            {
            self.estop.trigger(err.to_string());
            self.active = None;
            self.targets = state.positions.clone();
            let stop = match self.config.actuation {
                Actuation::Torque { .. } => vec![0.0; dims.nu],
                Actuation::Position => self.ctrl_from_positions(&state.positions, dims.nu),
            };
            self.sim.write_ctrl(&stop);
            let _ = self.state_machine.transition(Event::Fault);
            return Err(err);
            }
        }

        let mut motion_completed = false;
        if let Some(active) = &self.active {
            let elapsed = self.sim.time() - active.t0;
            active.motion.setpoint(elapsed, &mut self.targets);
            if elapsed >= active.motion.duration - 1e-12 {
                motion_completed = true;
            }
        }

        let mut ctrl = vec![0.0; dims.nu];
        let mut saturated_joints = 0u64;
        if self.estop.is_latched() {
            ctrl = match self.config.actuation {
                Actuation::Torque { .. } => vec![0.0; dims.nu],
                Actuation::Position => self.ctrl_from_positions(&state.positions, dims.nu),
            };
        } else {
            match &self.config.actuation {
                Actuation::Torque { .. } => {
                    let pd = self
                        .pd
                        .as_ref()
                        .ok_or_else(|| ControlError::InvalidArgument("missing PD controller".into()))?;
                    let mut model_order = Vec::new();
                    let stats = pd.compute_torques(&self.model, &state, &self.targets, &mut model_order)?;
                    saturated_joints = stats.saturated_joints;
                    for (index, spec) in self.model.joints().iter().enumerate() {
                        ctrl[spec.actuator] = model_order[index];
                    }
                }
                Actuation::Position => {
                    ctrl = self.ctrl_from_positions(&self.targets, dims.nu);
                }
            }
        }

        self.sim.write_ctrl(&ctrl);
        self.sim.step();
        self.steps += 1;
        self.saturated_joint_steps += saturated_joints;

        let after = JointStateReader::read(&self.model, &self.sim);
        let limit_violation = self.limit_guard.observe(&self.model, &after);
        let velocity_event = self.velocity_monitor.observe(&self.model, &after);

        if let Some(rec) = &mut self.telemetry {
            if let Some(index) = self.model.index_of(&rec.joint) {
                let spec = self.model.joint_at(index);
                let command = ctrl[spec.actuator];
                let limit = spec.torque_limit();
                if matches!(self.config.actuation, Actuation::Torque { .. })
                    && limit.is_finite()
                    && command.abs() >= limit - 1e-12
                {
                    self.tracked_saturated += 1;
                }
                rec.record(TelemetrySample {
                    time_s: after.time_s,
                    position: after.positions[index],
                    velocity: after.velocities[index],
                    target: self.targets[index],
                    command,
                });
            }
        }

        if motion_completed {
            self.active = None;
            self.state_machine.transition(Event::MoveCompleted)?;
        }

        Ok(StepOutcome {
            time_s: after.time_s,
            state: self.state_machine.state(),
            motion_completed,
            limit_violation,
            velocity_event,
            saturated_joints,
        })
    }
}
