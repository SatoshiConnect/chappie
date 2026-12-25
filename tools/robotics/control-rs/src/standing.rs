//! StandingSystem: the whole-body standing loop built from the Phase 5
//! modules. One tick is:
//!
//!   state estimate + contacts
//!     -> posture PD + gravity compensation (PostureController)
//!     -> ankle-strategy balance torque (BalanceController)
//!     -> joint torque clip to actuator ctrlrange
//!     -> SimulationBridge step + refresh
//!     -> state estimate + contacts
//!     -> metrics (StabilityMonitor) + safety (SafetySupervisor)
//!
//! The supervisor is latched: when it triggers, the bridge receives zero
//! torque and the loop refuses to step further until `reset()`.
//! With `active_control = false` the loop writes zero torque every tick, which
//! is the passive-gravity baseline (Test A).

use crate::balance::{BalanceConfig, BalanceController, BalanceOutput};
use crate::bridge::SimulationBridge;
use crate::contacts::{ContactMonitor, ContactState};
use crate::error::ControlError;
use crate::fall::FallDetectorConfig;
use crate::posture::{PostureConfig, PostureController};
use crate::state_estimation::{RobotState, RobotStateEstimator};
use crate::stability::{BalanceMetrics, StabilityMonitor};
use crate::supervisor::{SafetySupervisor, SupervisorStop};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const STAND_KEYFRAME: &str = "stand";
pub const BASE_BODY: &str = "base_link";
pub const LEFT_FOOT_BODY: &str = "L_ankle_roll_link";
pub const RIGHT_FOOT_BODY: &str = "R_ankle_roll_link";
pub const FLOOR_GEOM: &str = "floor";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct StandingConfig {
    pub posture: PostureConfig,
    pub balance: BalanceConfig,
    pub fall: FallDetectorConfig,
    /// Foot is active above this vertical contact force, N.
    pub contact_threshold_n: f64,
}

impl Default for StandingConfig {
    fn default() -> Self {
        Self {
            posture: PostureConfig::default(),
            balance: BalanceConfig::default(),
            fall: FallDetectorConfig::default(),
            contact_threshold_n: 1.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TickOutcome {
    pub time_s: f64,
    /// True when the bridge stepped physics in this tick.
    pub stepped: bool,
    /// True when the supervisor is latched after this tick.
    pub stopped: bool,
    /// The stop event created by this tick, if any.
    pub new_stop: Option<SupervisorStop>,
    /// Joint torques written in this tick (model order).
    pub torques: Vec<f64>,
    pub state_finite: bool,
}

pub struct StandingSystem {
    pub bridge: SimulationBridge,
    pub estimator: RobotStateEstimator,
    pub contacts: ContactMonitor,
    pub posture: PostureController,
    pub balance: BalanceController,
    pub stability: StabilityMonitor,
    pub supervisor: SafetySupervisor,
    pub config: StandingConfig,
    /// False = passive gravity baseline (zero torque every tick).
    pub active_control: bool,
    pub last_state: RobotState,
    pub last_contacts: ContactState,
    pub last_balance: BalanceOutput,
    pub last_torques: Vec<f64>,
    pub home_com: [f64; 2],
}

impl StandingSystem {
    pub fn open(scene: &Path, config: StandingConfig) -> Result<Self, ControlError> {
        if !(config.contact_threshold_n.is_finite() && config.contact_threshold_n >= 0.0) {
            return Err(ControlError::InvalidArgument(
                "contact_threshold_n must be finite and non-negative".into(),
            ));
        }
        let mut bridge = SimulationBridge::open(scene, STAND_KEYFRAME)?;
        let model = bridge.model.clone();
        let contacts = ContactMonitor::new(
            bridge.sim(),
            FLOOR_GEOM,
            LEFT_FOOT_BODY,
            RIGHT_FOOT_BODY,
            config.contact_threshold_n,
        )?;
        let mut estimator = RobotStateEstimator::new(
            bridge.sim(),
            model.clone(),
            BASE_BODY,
            LEFT_FOOT_BODY,
            RIGHT_FOOT_BODY,
            bridge.gravity[2],
        )?;
        let posture = PostureController::new(&model, config.posture)?;
        let supervisor = SafetySupervisor::new(config.fall)?;
        bridge.reset()?;
        estimator.reset();
        let state = estimator.estimate(bridge.sim());
        let contacts_state = contacts.read(bridge.sim());
        let ankle_joint = bridge
            .sim()
            .joint_id("L_ankle_pitch_joint")
            .ok_or_else(|| ControlError::UnknownJoint("L_ankle_pitch_joint".into()))?;
        let ankle_anchor = bridge.sim().joint_anchor(ankle_joint).ok_or_else(|| {
            ControlError::InvalidArgument("ankle joint anchor unavailable".into())
        })?;
        let com_height = state.com.pos[2] - ankle_anchor[2];
        let home_com = [state.com.pos[0], state.com.pos[1]];
        let balance = BalanceController::new(
            &model,
            config.balance,
            bridge.total_mass_kg,
            bridge.gravity[2],
            com_height,
            home_com,
        )?;
        let stability = StabilityMonitor::new(
            model.joints().iter().map(|j| j.name.clone()).collect(),
            home_com[0],
            home_com[1],
        );
        let last_balance = balance.compute(&state);
        Ok(Self {
            bridge,
            estimator,
            contacts,
            posture,
            balance,
            stability,
            supervisor,
            config,
            active_control: true,
            last_state: state,
            last_contacts: contacts_state,
            last_balance,
            last_torques: vec![0.0; model.len()],
            home_com,
        })
    }

    /// Deterministic reset: keyframe physics state, estimator history, COM
    /// target, metrics and the safety supervisor latch.
    pub fn reset(&mut self) -> Result<(), ControlError> {
        self.bridge.reset()?;
        self.estimator.reset();
        self.supervisor.reset();
        let state = self.estimator.estimate(self.bridge.sim());
        self.home_com = [state.com.pos[0], state.com.pos[1]];
        self.balance.set_home(self.home_com);
        self.stability
            .reset(self.home_com[0], self.home_com[1]);
        self.last_contacts = self.contacts.read(self.bridge.sim());
        self.last_balance = self.balance.compute(&state);
        self.last_torques = vec![0.0; self.bridge.model.len()];
        self.last_state = state;
        Ok(())
    }

    pub fn set_active_control(&mut self, active: bool) {
        self.active_control = active;
    }

    pub fn set_com_target(&mut self, offset_x: f64, offset_y: f64) -> Result<(), ControlError> {
        self.balance.set_com_target(offset_x, offset_y)?;
        let reference = self.balance.reference();
        self.stability.set_com_ref(reference[0], reference[1]);
        Ok(())
    }

    /// Apply one generalized external force to the robot (e.g. dof 0 = base x).
    pub fn set_disturbance(&mut self, dof: usize, force: f64) {
        self.bridge.sim_mut().set_applied(dof, force);
    }

    pub fn clear_disturbance(&mut self) {
        self.bridge.sim_mut().clear_applied();
    }

    /// Latch an emergency stop and write zero torque to all actuators.
    pub fn emergency_stop(&mut self, detail: &str) -> SupervisorStop {
        let time_s = self.bridge.time_s();
        let stop = self.supervisor.emergency_stop(time_s, detail);
        let zeros = vec![0.0; self.bridge.model.len()];
        self.write_zero_ctrl();
        self.last_torques = zeros;
        stop
    }

    fn write_zero_ctrl(&mut self) {
        let nu = self.bridge.sim().dims().nu;
        self.bridge.write_ctrl(&vec![0.0; nu]);
    }

    pub fn metrics(&self) -> BalanceMetrics {
        self.stability.snapshot()
    }

    pub fn is_stopped(&self) -> bool {
        self.supervisor.is_stopped()
    }

    fn bias_per_joint(&self) -> Vec<f64> {
        let bias = self.bridge.sim().qfrc_bias();
        self.bridge
            .model
            .joints()
            .iter()
            .map(|spec| bias[spec.dof_adr])
            .collect()
    }

    /// Run one control tick. See the module documentation for the sequence.
    pub fn tick(&mut self) -> Result<TickOutcome, ControlError> {
        let model = self.bridge.model.clone();
        let nu = self.bridge.sim().dims().nu;
        let n = model.len();
        if self.supervisor.is_stopped() {
            let zeros = vec![0.0; nu];
            self.bridge.write_ctrl(&zeros);
            return Ok(TickOutcome {
                time_s: self.last_state.time_s,
                stepped: false,
                stopped: true,
                new_stop: None,
                torques: vec![0.0; n],
                state_finite: self.last_state.is_finite(),
            });
        }

        let mut torques = if self.active_control {
            let bias = self.bias_per_joint();
            self.posture.compute(
                &model,
                &self.last_state.joint_positions,
                &self.last_state.joint_velocities,
                &bias,
            )?
        } else {
            vec![0.0; n]
        };
        let balance_output = self.balance.compute(&self.last_state);
        if self.active_control {
            self.balance
                .apply(&model, &self.last_state, &balance_output, &mut torques)?;
        }

        let mut ctrl = vec![0.0; nu];
        for (index, spec) in model.joints().iter().enumerate() {
            let torque = torques[index];
            if !torque.is_finite() {
                return Err(ControlError::Instability(format!(
                    "non-finite torque for joint {}",
                    spec.name
                )));
            }
            let limit = spec.torque_limit();
            let bounded = if limit.is_finite() {
                torque.clamp(-limit, limit)
            } else {
                torque
            };
            torques[index] = bounded;
            ctrl[spec.actuator] = bounded;
        }
        self.bridge.write_ctrl(&ctrl);
        self.bridge.step();

        let state = self.estimator.estimate(self.bridge.sim());
        let contacts = self.contacts.read(self.bridge.sim());
        self.stability.observe(
            &state,
            &contacts,
            &torques,
            self.posture.targets(),
        );
        let dt = self.bridge.timestep_s;
        let new_stop = self.supervisor.observe(&state, &contacts, dt);
        if new_stop.is_some() {
            // safe stop: remove all commands and do not step further
            self.write_zero_ctrl();
            self.stability.note_fall();
        }
        let stopped = self.supervisor.is_stopped();
        self.last_state = state;
        self.last_contacts = contacts;
        self.last_balance = balance_output;
        self.last_torques = torques;
        Ok(TickOutcome {
            time_s: self.last_state.time_s,
            stepped: true,
            stopped,
            new_stop,
            torques: self.last_torques.clone(),
            state_finite: self.last_state.is_finite(),
        })
    }
}
