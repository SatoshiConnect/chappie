//! RobotStateEstimator: separates directly measured MuJoCo quantities from
//! derived estimates and produces one `RobotState` per control tick.
//!
//! Directly measured (read from MuJoCo `mjData`, no model assumption):
//! - base position and orientation quaternion (`qpos[0..7]` of the free joint)
//! - base linear velocity (`qvel[0..3]`) and world angular velocity (`cvel`)
//! - joint positions, velocities and actuator forces
//! - whole-robot center of mass position and velocity (`subtree_com`,
//!   `subtree_linvel` of the root)
//! - floor contacts and contact forces (see `ContactMonitor`)
//!
//! Estimated / derived:
//! - roll, pitch, yaw of the base from the measured quaternion
//! - COM linear acceleration by finite difference of the measured COM velocity
//! - support polygon: convex hull of the foot geom footprints projected on the
//!   ground (foot geom AABBs transformed by the current geom poses)
//! - support margin: signed distance from the COM projection to the support
//!   polygon boundary (positive inside)
//! - ZMP estimate (linear inverted pendulum): `zmp = com_xy - (h/g) * com_acc_xy`
//!   clamped to the support polygon; flagged valid only while the COM
//!   projection is inside the support polygon and the COM is above the ground.
//! - CoP measured from contact forces (in `ContactMonitor`, compared against
//!   the ZMP estimate in `StabilityMonitor`).

use crate::error::ControlError;
use crate::ffi::MujocoSim;
use crate::model::RobotModel;

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct BaseState {
    /// Base position in world, m (measured).
    pub pos: [f64; 3],
    /// Base orientation quaternion (w, x, y, z) in world (measured).
    pub quat: [f64; 4],
    /// Base origin linear velocity in world, m/s (measured).
    pub lin_vel: [f64; 3],
    /// Base angular velocity in world, rad/s (measured).
    pub ang_vel: [f64; 3],
    /// Base roll (rad, estimated from quaternion).
    pub roll: f64,
    /// Base pitch (rad, estimated from quaternion; positive = top toward +x).
    pub pitch: f64,
    /// Base yaw (rad, estimated from quaternion).
    pub yaw: f64,
}

impl BaseState {
    /// Base tilt used by the stability monitors: max(|roll|, |pitch|) in radians.
    pub fn tilt_rad(&self) -> f64 {
        self.roll.abs().max(self.pitch.abs())
    }
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct ComState {
    /// Whole-robot COM position in world, m (measured).
    pub pos: [f64; 3],
    /// Whole-robot COM linear velocity in world, m/s (measured).
    pub vel: [f64; 3],
    /// Whole-robot COM acceleration in world, m/s^2 (estimated by finite difference).
    pub acc_est: [f64; 3],
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RobotState {
    pub time_s: f64,
    pub base: BaseState,
    pub com: ComState,
    pub joint_positions: Vec<f64>,
    pub joint_velocities: Vec<f64>,
    pub actuator_forces: Vec<f64>,
    /// Support polygon in world x,y (counter-clockwise convex hull).
    pub support_polygon: Vec<[f64; 2]>,
    /// Signed distance from the COM ground projection to the support polygon
    /// boundary, m (positive = inside).
    pub support_margin: f64,
    /// COM projection on the ground plane, world x,y.
    pub com_projection: [f64; 2],
    /// ZMP estimate (LIPM) in world x,y before clamping.
    pub zmp_raw: [f64; 2],
    /// ZMP estimate clamped to the support polygon.
    pub zmp_estimate: [f64; 2],
    /// True when the estimate is physically supported (COM above ground and
    /// inside the support polygon).
    pub zmp_valid: bool,
}

impl RobotState {
    /// True when every estimated and measured number is finite.
    pub fn is_finite(&self) -> bool {
        let mut ok = self.time_s.is_finite()
            && self.base.pos.iter().all(|v| v.is_finite())
            && self.base.quat.iter().all(|v| v.is_finite())
            && self.base.lin_vel.iter().all(|v| v.is_finite())
            && self.base.ang_vel.iter().all(|v| v.is_finite())
            && self.base.roll.is_finite()
            && self.base.pitch.is_finite()
            && self.base.yaw.is_finite()
            && self.com.pos.iter().all(|v| v.is_finite())
            && self.com.vel.iter().all(|v| v.is_finite())
            && self.com.acc_est.iter().all(|v| v.is_finite())
            && self.support_margin.is_finite()
            && self.zmp_raw.iter().all(|v| v.is_finite())
            && self.zmp_estimate.iter().all(|v| v.is_finite());
        ok = ok
            && self.joint_positions.iter().all(|v| v.is_finite())
            && self.joint_velocities.iter().all(|v| v.is_finite())
            && self.actuator_forces.iter().all(|v| v.is_finite());
        ok
    }
}

#[derive(Debug, Clone)]
struct FootGeom {
    geom: usize,
    center: [f64; 3],
    half: [f64; 3],
}

pub struct RobotStateEstimator {
    model: RobotModel,
    foot_geoms: Vec<FootGeom>,
    base_body: usize,
    base_qpos_adr: usize,
    base_dof_adr: usize,
    gravity_z: f64,
    ground_z: f64,
    prev_com_vel: Option<[f64; 3]>,
    dt: f64,
}

impl RobotStateEstimator {
    pub fn new(
        sim: &MujocoSim,
        model: RobotModel,
        base_body_name: &str,
        left_foot_body: &str,
        right_foot_body: &str,
        gravity_z: f64,
    ) -> Result<Self, ControlError> {
        if !(gravity_z < 0.0 && gravity_z.is_finite()) {
            return Err(ControlError::InvalidArgument(format!(
                "gravity z must be negative and finite, got {gravity_z}"
            )));
        }
        let base_body = sim
            .body_id(base_body_name)
            .ok_or_else(|| ControlError::InvalidArgument(format!("base body {base_body_name:?} not found")))?;
        let left_body = sim.body_id(left_foot_body).ok_or_else(|| {
            ControlError::InvalidArgument(format!("foot body {left_foot_body:?} not found"))
        })?;
        let right_body = sim.body_id(right_foot_body).ok_or_else(|| {
            ControlError::InvalidArgument(format!("foot body {right_foot_body:?} not found"))
        })?;
        let mut foot_geoms = Vec::new();
        for geom in 0..sim.ngeom() {
            let Some(body) = sim.geom_body(geom) else {
                continue;
            };
            if body != left_body && body != right_body {
                continue;
            }
            let (center, half) = sim.geom_aabb(geom).ok_or_else(|| {
                ControlError::InvalidArgument(format!("no AABB for foot geom {geom}"))
            })?;
            foot_geoms.push(FootGeom { geom, center, half });
        }
        if foot_geoms.is_empty() {
            return Err(ControlError::InvalidArgument(
                "foot bodies carry no geoms; cannot build a support polygon".into(),
            ));
        }
        // base free joint: find the free joint on the base body
        let mut base_qpos_adr = None;
        let mut base_dof_adr = None;
        let dims = sim.dims();
        for joint in 0..dims.njnt {
            let info = sim.joint_info(joint)?;
            if info.joint_type == crate::ffi::JOINT_FREE {
                base_qpos_adr = Some(info.qpos_adr);
                base_dof_adr = Some(info.dof_adr);
                break;
            }
        }
        let (Some(base_qpos_adr), Some(base_dof_adr)) = (base_qpos_adr, base_dof_adr) else {
            return Err(ControlError::InvalidArgument(
                "scene has no free joint; a floating-base standing scene is required".into(),
            ));
        };
        Ok(Self {
            model,
            foot_geoms,
            base_body,
            base_qpos_adr,
            base_dof_adr,
            gravity_z,
            ground_z: 0.0,
            prev_com_vel: None,
            dt: sim.timestep(),
        })
    }

    pub fn reset(&mut self) {
        self.prev_com_vel = None;
    }

    pub fn support_polygon(&self, sim: &MujocoSim) -> Vec<[f64; 2]> {
        let mut points = Vec::with_capacity(self.foot_geoms.len() * 8);
        for foot in &self.foot_geoms {
            let Some((pos, rot)) = sim.geom_pose(foot.geom) else {
                continue;
            };
            for sx in [-1.0, 1.0] {
                for sy in [-1.0, 1.0] {
                    for sz in [-1.0, 1.0] {
                        let local = [
                            foot.center[0] + sx * foot.half[0],
                            foot.center[1] + sy * foot.half[1],
                            foot.center[2] + sz * foot.half[2],
                        ];
                        let mut world = [0.0; 3];
                        for row in 0..3 {
                            world[row] = rot[row][0] * local[0]
                                + rot[row][1] * local[1]
                                + rot[row][2] * local[2]
                                + pos[row];
                        }
                        points.push([world[0], world[1]]);
                    }
                }
            }
        }
        convex_hull(&points)
    }

    /// Read one state sample. The caller must have called `sim.refresh()`
    /// after the last `mj_step` so derived MuJoCo quantities are current.
    pub fn estimate(&mut self, sim: &MujocoSim) -> RobotState {
        let qpos = sim.read_qpos();
        let qvel = sim.read_qvel();
        let bias_dt = sim.timestep().max(1e-9);
        let _ = self.dt;
        let base_pos = [
            qpos[self.base_qpos_adr],
            qpos[self.base_qpos_adr + 1],
            qpos[self.base_qpos_adr + 2],
        ];
        let quat = [
            qpos[self.base_qpos_adr + 3],
            qpos[self.base_qpos_adr + 4],
            qpos[self.base_qpos_adr + 5],
            qpos[self.base_qpos_adr + 6],
        ];
        let (roll, pitch, yaw) = quat_to_rpy(quat);
        let lin_vel = [
            qvel[self.base_dof_adr],
            qvel[self.base_dof_adr + 1],
            qvel[self.base_dof_adr + 2],
        ];
        let ang_vel = sim
            .body_cvel(self.base_body)
            .map(|v| [v[0], v[1], v[2]])
            .unwrap_or([0.0; 3]);
        let (com_pos, com_vel) = sim.subtree_root_com_vel();
        let com_acc = match self.prev_com_vel {
            Some(prev) => [
                (com_vel[0] - prev[0]) / bias_dt,
                (com_vel[1] - prev[1]) / bias_dt,
                (com_vel[2] - prev[2]) / bias_dt,
            ],
            None => [0.0; 3],
        };
        self.prev_com_vel = Some(com_vel);

        let positions = self.model.positions(sim);
        let velocities = self.model.velocities(sim);
        let raw_force = sim.read_actuator_force();
        let actuator_forces = self
            .model
            .joints()
            .iter()
            .map(|spec| raw_force[spec.actuator])
            .collect();

        let polygon = self.support_polygon(sim);
        let com_projection = [com_pos[0], com_pos[1]];
        let support_margin = if polygon.len() >= 3 {
            signed_margin(&polygon, com_projection)
        } else {
            f64::NEG_INFINITY
        };
        let height = (com_pos[2] - self.ground_z).max(0.0);
        let zmp_raw = [
            com_pos[0] - height / (-self.gravity_z) * com_acc[0],
            com_pos[1] - height / (-self.gravity_z) * com_acc[1],
        ];
        let zmp_valid = support_margin > 0.0 && height > 0.2 && polygon.len() >= 3;
        let zmp_estimate = if polygon.len() >= 3 {
            clamp_to_polygon(&polygon, zmp_raw)
        } else {
            zmp_raw
        };
        RobotState {
            time_s: sim.time(),
            base: BaseState {
                pos: base_pos,
                quat,
                lin_vel,
                ang_vel,
                roll,
                pitch,
                yaw,
            },
            com: ComState {
                pos: com_pos,
                vel: com_vel,
                acc_est: com_acc,
            },
            joint_positions: positions,
            joint_velocities: velocities,
            actuator_forces,
            support_polygon: polygon,
            support_margin,
            com_projection,
            zmp_raw,
            zmp_estimate,
            zmp_valid,
        }
    }
}

/// Roll, pitch, yaw from a unit quaternion (w, x, y, z), ZYX convention.
pub fn quat_to_rpy(quat: [f64; 4]) -> (f64, f64, f64) {
    let [w, x, y, z] = quat;
    let roll = (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
    let pitch = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0).asin();
    let yaw = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z));
    (roll, pitch, yaw)
}

/// Convex hull (counter-clockwise, no repeated first point) of 2D points.
pub fn convex_hull(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut pts: Vec<[f64; 2]> = points
        .iter()
        .copied()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .collect();
    pts.sort_by(|a, b| {
        a[0].partial_cmp(&b[0])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a[1].partial_cmp(&b[1]).unwrap_or(std::cmp::Ordering::Equal))
    });
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
    if pts.len() <= 2 {
        return pts;
    }
    fn cross(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    }
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], *p) <= 0.0 {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], *p) <= 0.0 {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Signed distance from a point to a convex CCW polygon boundary: positive
/// inside, negative outside.
pub fn signed_margin(polygon: &[[f64; 2]], point: [f64; 2]) -> f64 {
    let n = polygon.len();
    if n < 3 {
        return f64::NEG_INFINITY;
    }
    let mut margin = f64::INFINITY;
    for i in 0..n {
        let a = polygon[i];
        let b = polygon[(i + 1) % n];
        let ex = b[0] - a[0];
        let ey = b[1] - a[1];
        let length = (ex * ex + ey * ey).sqrt();
        if length < 1e-12 {
            continue;
        }
        // inward normal for a counter-clockwise polygon is (-ey, ex)
        let nx = -ey / length;
        let ny = ex / length;
        let distance = (point[0] - a[0]) * nx + (point[1] - a[1]) * ny;
        margin = margin.min(distance);
    }
    margin
}

/// Closest point of a convex polygon when `point` is outside; returns the
/// point unchanged when inside.
pub fn clamp_to_polygon(polygon: &[[f64; 2]], point: [f64; 2]) -> [f64; 2] {
    if polygon.len() < 3 || signed_margin(polygon, point) >= 0.0 {
        return point;
    }
    let n = polygon.len();
    let mut best = polygon[0];
    let mut best_d2 = f64::INFINITY;
    for i in 0..n {
        let a = polygon[i];
        let b = polygon[(i + 1) % n];
        let ex = b[0] - a[0];
        let ey = b[1] - a[1];
        let denom = ex * ex + ey * ey;
        let t = if denom > 1e-18 {
            (((point[0] - a[0]) * ex + (point[1] - a[1]) * ey) / denom).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let candidate = [a[0] + t * ex, a[1] + t * ey];
        let dx = candidate[0] - point[0];
        let dy = candidate[1] - point[1];
        let d2 = dx * dx + dy * dy;
        if d2 < best_d2 {
            best_d2 = d2;
            best = candidate;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpy_round_trip_known_quaternions() {
        let (roll, pitch, yaw) = quat_to_rpy([1.0, 0.0, 0.0, 0.0]);
        assert!(roll.abs() < 1e-12 && pitch.abs() < 1e-12 && yaw.abs() < 1e-12);
        // rotation about +y by +0.2 rad
        let (_, pitch, _) = quat_to_rpy([(0.1_f64).cos(), 0.0, (0.1_f64).sin(), 0.0]);
        assert!((pitch - 0.2).abs() < 1e-12);
        // rotation about +x by +0.3 rad
        let (roll, _, _) = quat_to_rpy([(0.15_f64).cos(), (0.15_f64).sin(), 0.0, 0.0]);
        assert!((roll - 0.3).abs() < 1e-12);
    }

    #[test]
    fn convex_hull_and_margin_of_a_rectangle() {
        let points = [
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
            [0.5, 0.5],
        ];
        let hull = convex_hull(&points);
        assert_eq!(hull.len(), 4);
        assert!((signed_margin(&hull, [0.5, 0.5]) - 0.5).abs() < 1e-12);
        assert!((signed_margin(&hull, [0.0, 0.5]) - 0.0).abs() < 1e-12);
        assert!((signed_margin(&hull, [1.5, 0.5]) + 0.5).abs() < 1e-12);
        assert_eq!(clamp_to_polygon(&hull, [0.5, 0.5]), [0.5, 0.5]);
        let clamped = clamp_to_polygon(&hull, [1.5, 0.5]);
        assert!((clamped[0] - 1.0).abs() < 1e-12 && (clamped[1] - 0.5).abs() < 1e-12);
    }
}
