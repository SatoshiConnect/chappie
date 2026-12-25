//! SimulationBridge: owns the MuJoCo scene (MujocoSim), the robot model and
//! the deterministic keyframe reset used by every Phase 5 scenario.
//!
//! The bridge is the only place that steps physics. It is deliberately
//! separate from the controllers and from any task/AI layer.

use crate::error::ControlError;
use crate::ffi::{MujocoSim, WALKER_BASE_BODY};
use crate::model::RobotModel;
use std::path::Path;

pub struct SimulationBridge {
    sim: MujocoSim,
    pub model: RobotModel,
    pub keyframe: String,
    pub total_mass_kg: f64,
    pub weight_n: f64,
    pub gravity: [f64; 3],
    pub timestep_s: f64,
    pub base_body: usize,
    pub floor_geom: Option<usize>,
}

impl SimulationBridge {
    pub fn open(scene: &Path, keyframe: &str) -> Result<Self, ControlError> {
        let mut sim = MujocoSim::open(scene)?;
        if !sim.has_keyframe(keyframe) {
            return Err(ControlError::InvalidArgument(format!(
                "scene {} has no keyframe {keyframe:?}; build it with tools/robotics/standing_scene.py",
                scene.display()
            )));
        }
        let model = RobotModel::from_sim(&sim)?;
        let gravity = sim.gravity();
        if !(gravity[2] < 0.0 && gravity.iter().all(|v| v.is_finite())) {
            return Err(ControlError::InvalidArgument(format!(
                "scene gravity must point down, got {gravity:?}"
            )));
        }
        let total_mass_kg = sim.total_mass();
        if !(total_mass_kg.is_finite() && total_mass_kg > 0.0) {
            return Err(ControlError::InvalidArgument(format!(
                "scene has invalid total mass {total_mass_kg}"
            )));
        }
        let base_body = sim.body_id(WALKER_BASE_BODY).ok_or_else(|| {
            ControlError::InvalidArgument(format!("base body {WALKER_BASE_BODY:?} not found in scene"))
        })?;
        for name in ["L_ankle_roll_link", "R_ankle_roll_link"] {
            if sim.body_id(name).is_none() {
                return Err(ControlError::InvalidArgument(format!(
                    "foot body {name:?} not found in scene"
                )));
            }
        }
        let floor_geom = sim.geom_id("floor");
        let timestep_s = sim.timestep();
        if !sim.reset_keyframe(keyframe) {
            return Err(ControlError::InvalidArgument(format!(
                "keyframe {keyframe:?} could not be applied"
            )));
        }
        let nu = sim.dims().nu;
        sim.write_ctrl(&vec![0.0; nu]);
        sim.refresh();
        Ok(Self {
            sim,
            model,
            keyframe: keyframe.to_string(),
            total_mass_kg,
            weight_n: total_mass_kg * (-gravity[2]),
            gravity,
            timestep_s,
            base_body,
            floor_geom,
        })
    }

    pub fn mujoco_version(&self) -> String {
        MujocoSim::version()
    }

    /// Deterministic reset to the standing keyframe: MuJoCo data, applied
    /// forces and control inputs return to the keyframe state (time = 0).
    pub fn reset(&mut self) -> Result<(), ControlError> {
        if !self.sim.reset_keyframe(&self.keyframe) {
            return Err(ControlError::InvalidArgument(format!(
                "keyframe {:?} could not be applied",
                self.keyframe
            )));
        }
        let nu = self.sim.dims().nu;
        self.sim.write_ctrl(&vec![0.0; nu]);
        self.sim.clear_applied();
        self.sim.refresh();
        Ok(())
    }

    pub fn write_ctrl(&mut self, ctrl: &[f64]) {
        self.sim.write_ctrl(ctrl);
    }

    /// One physics step followed by a refresh of derived quantities
    /// (mj_forward + mj_subtreeVel) so state estimation reads current data.
    pub fn step(&mut self) {
        self.sim.step();
        self.sim.refresh();
    }

    pub fn sim(&self) -> &MujocoSim {
        &self.sim
    }

    pub fn sim_mut(&mut self) -> &mut MujocoSim {
        &mut self.sim
    }

    pub fn time_s(&self) -> f64 {
        self.sim.time()
    }
}
