//! ContactMonitor: reads floor contacts from MuJoCo and builds foot contact
//! state plus a measured center of pressure (CoP) from the contact forces.
//!
//! MuJoCo contact force convention used here: `mj_contactForce` returns the
//! contact-frame force and `contact.frame` holds the contact axes in world
//! coordinates as a row-major rotation matrix. Rotating the force to world and
//! flipping the sign when the floor is geom1 gives the force the ground exerts
//! on the robot (the contact normal points from geom2 toward geom1). Normal
//! load uses the world z component so a tilted foot counts only its vertical
//! force. The CoP is the vertical-force-weighted mean of the contact points.

use crate::error::ControlError;
use crate::ffi::MujocoSim;

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct FootContactState {
    /// True when the foot carries at least `active_force_threshold_n`.
    pub active: bool,
    pub contact_count: usize,
    pub normal_force_n: f64,
    /// World x,y center of pressure of this foot (None when inactive).
    pub cop: Option<[f64; 2]>,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct ContactState {
    pub time_s: f64,
    pub left: FootContactState,
    pub right: FootContactState,
    /// Floor contacts from geoms that are not on a foot (body or hand touch).
    pub non_foot_ground_contacts: usize,
    pub total_contacts: usize,
    /// Total vertical ground force over foot contacts, N.
    pub vertical_force_n: f64,
    /// Combined foot CoP in world x,y (None when no foot contact force).
    pub cop_world: Option<[f64; 2]>,
}

impl ContactState {
    pub fn both_active(&self) -> bool {
        self.left.active && self.right.active
    }

    pub fn any_active(&self) -> bool {
        self.left.active || self.right.active
    }
}

#[derive(Debug, Clone, Copy)]
struct FootAccum {
    contacts: usize,
    force: f64,
    x_moment: f64,
    y_moment: f64,
}

impl FootAccum {
    fn new() -> Self {
        Self {
            contacts: 0,
            force: 0.0,
            x_moment: 0.0,
            y_moment: 0.0,
        }
    }

    fn finish(self, threshold: f64) -> FootContactState {
        let active = self.force >= threshold;
        FootContactState {
            active,
            contact_count: self.contacts,
            normal_force_n: self.force,
            cop: if active && self.force > 1e-9 {
                Some([self.x_moment / self.force, self.y_moment / self.force])
            } else {
                None
            },
        }
    }
}

pub struct ContactMonitor {
    floor_geom: usize,
    left_geoms: Vec<usize>,
    right_geoms: Vec<usize>,
    active_force_threshold_n: f64,
}

impl ContactMonitor {
    pub fn new(
        sim: &MujocoSim,
        floor_name: &str,
        left_foot_body: &str,
        right_foot_body: &str,
        active_force_threshold_n: f64,
    ) -> Result<Self, ControlError> {
        if !(active_force_threshold_n >= 0.0) {
            return Err(ControlError::InvalidArgument(format!(
                "contact threshold must be non-negative, got {active_force_threshold_n}"
            )));
        }
        let floor_geom = sim.geom_id(floor_name).ok_or_else(|| {
            ControlError::InvalidArgument(format!("floor geom {floor_name:?} not found in scene"))
        })?;
        let left_body = sim.body_id(left_foot_body).ok_or_else(|| {
            ControlError::InvalidArgument(format!("foot body {left_foot_body:?} not found"))
        })?;
        let right_body = sim.body_id(right_foot_body).ok_or_else(|| {
            ControlError::InvalidArgument(format!("foot body {right_foot_body:?} not found"))
        })?;
        let mut left_geoms = Vec::new();
        let mut right_geoms = Vec::new();
        for geom in 0..sim.ngeom() {
            match sim.geom_body(geom) {
                Some(body) if body == left_body => left_geoms.push(geom),
                Some(body) if body == right_body => right_geoms.push(geom),
                _ => {}
            }
        }
        if left_geoms.is_empty() || right_geoms.is_empty() {
            return Err(ControlError::InvalidArgument(
                "foot bodies carry no geoms; cannot monitor contacts".into(),
            ));
        }
        Ok(Self {
            floor_geom,
            left_geoms,
            right_geoms,
            active_force_threshold_n,
        })
    }

    pub fn read(&self, sim: &MujocoSim) -> ContactState {
        let mut left = FootAccum::new();
        let mut right = FootAccum::new();
        let mut non_foot_ground_contacts = 0usize;
        let total_contacts = sim.ncon();
        for index in 0..total_contacts {
            let Some(contact) = sim.contact(index) else {
                continue;
            };
            let (other, floor_is_first) = if contact.geom1 == self.floor_geom {
                (contact.geom2, true)
            } else if contact.geom2 == self.floor_geom {
                (contact.geom1, false)
            } else {
                continue;
            };
            let Some(force) = sim.contact_force(index) else {
                continue;
            };
            let mut world = [0.0; 3];
            for row in 0..3 {
                world[row] = contact.frame[row][0] * force[0]
                    + contact.frame[row][1] * force[1]
                    + contact.frame[row][2] * force[2];
            }
            if floor_is_first {
                for value in &mut world {
                    *value = -*value;
                }
            }
            let vertical = world[2];
            let target = if self.left_geoms.contains(&other) {
                &mut left
            } else if self.right_geoms.contains(&other) {
                &mut right
            } else {
                non_foot_ground_contacts += 1;
                continue;
            };
            target.contacts += 1;
            if vertical > 0.0 {
                target.force += vertical;
                target.x_moment += vertical * contact.pos[0];
                target.y_moment += vertical * contact.pos[1];
            }
        }
        let left_state = left.finish(self.active_force_threshold_n);
        let right_state = right.finish(self.active_force_threshold_n);
        let vertical_force_n = left_state.normal_force_n + right_state.normal_force_n;
        let cop_world = if vertical_force_n > 1e-9 {
            let mut sum = [0.0; 2];
            if let Some(cop) = left_state.cop {
                sum[0] += cop[0] * left_state.normal_force_n;
                sum[1] += cop[1] * left_state.normal_force_n;
            }
            if let Some(cop) = right_state.cop {
                sum[0] += cop[0] * right_state.normal_force_n;
                sum[1] += cop[1] * right_state.normal_force_n;
            }
            Some([sum[0] / vertical_force_n, sum[1] / vertical_force_n])
        } else {
            None
        };
        ContactState {
            time_s: sim.time(),
            left: left_state,
            right: right_state,
            non_foot_ground_contacts,
            total_contacts,
            vertical_force_n,
            cop_world,
        }
    }
}
