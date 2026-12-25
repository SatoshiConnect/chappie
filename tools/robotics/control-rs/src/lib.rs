//! CHAPPIE Phase 4 closed-loop joint control.
//!
//! Layering (each module is usable on its own):
//! - `ffi` / `actuator` / `model`: validated Rust interface to MuJoCo.
//! - `feedback`: joint state reader (position, velocity, actuator force).
//! - `command`: joint command interface with name and limit validation.
//! - `controller`: proportional-derivative position controller.
//! - `safety`: joint limit guard, velocity monitor, emergency stop, instability detector.
//! - `state_machine`: motion state machine.
//! - `motion`: smooth motion primitives with velocity and acceleration limits.
//! - `telemetry`: trajectory recorder and tracking metrics.
//! - `robot`: the controller loop that connects control, MuJoCo, feedback and telemetry.
//! - `skill`: validated skill gateway (the only path for AI/task requests).
//!
//! Phase 5 balance and standing (whole-body control):
//! - `bridge`: SimulationBridge over MuJoCo with deterministic keyframe reset.
//! - `state_estimation`: RobotStateEstimator (measured vs estimated state).
//! - `contacts`: ContactMonitor (foot contacts and measured CoP).
//! - `posture`: PostureController (per-joint PD + gravity compensation).
//! - `balance`: BalanceController (LIPM ankle-strategy CoP control).
//! - `stability`: StabilityMonitor (balance metrics).
//! - `fall`: FallDetector (tilt, height, contact, velocity, divergence).
//! - `supervisor`: SafetySupervisor (latched emergency stop + fall detection).
//! - `standing`: StandingSystem (the whole-body standing control loop).

pub mod actuator;
pub mod balance;
pub mod bridge;
pub mod command;
pub mod contacts;
pub mod controller;
pub mod error;
pub mod fall;
pub mod feedback;
pub mod ffi;
pub mod model;
pub mod motion;
pub mod posture;
pub mod robot;
pub mod safety;
pub mod skill;
pub mod stability;
pub mod standing;
pub mod state_estimation;
pub mod state_machine;
pub mod supervisor;
pub mod telemetry;

pub use error::ControlError;
pub use model::{JointKind, JointSpec, RobotModel};
pub use robot::{Actuation, RobotConfig, RobotController, StepOutcome};
