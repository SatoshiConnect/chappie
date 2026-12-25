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

pub mod actuator;
pub mod command;
pub mod controller;
pub mod error;
pub mod feedback;
pub mod ffi;
pub mod model;
pub mod motion;
pub mod robot;
pub mod safety;
pub mod skill;
pub mod state_machine;
pub mod telemetry;

pub use error::ControlError;
pub use model::{JointKind, JointSpec, RobotModel};
pub use robot::{Actuation, RobotConfig, RobotController, StepOutcome};
