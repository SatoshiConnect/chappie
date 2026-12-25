//! Safe Rust wrapper around the small C shim (`csrc/chappie_ctrl.c`).
//! The shim loads libmujoco with dlopen; Rust never touches MuJoCo structs.

use crate::error::ControlError;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int};
use std::path::Path;

#[repr(C)]
pub struct ChpCtrl {
    _private: [u8; 0],
}

extern "C" {
    fn chp_open(xml_path: *const c_char, err: *mut c_char, err_cap: c_int) -> *mut ChpCtrl;
    fn chp_close(c: *mut ChpCtrl);
    fn chp_version() -> *const c_char;
    fn chp_dims(c: *mut ChpCtrl, out: *mut c_int);
    fn chp_joint_id(c: *mut ChpCtrl, name: *const c_char) -> c_int;
    fn chp_joint_name(c: *mut ChpCtrl, j: c_int) -> *const c_char;
    fn chp_joint_info(
        c: *mut ChpCtrl,
        j: c_int,
        jtype: *mut c_int,
        qposadr: *mut c_int,
        dofadr: *mut c_int,
        limited: *mut c_int,
        range2: *mut c_double,
    ) -> c_int;
    fn chp_actuator_name(c: *mut ChpCtrl, a: c_int) -> *const c_char;
    fn chp_actuator_joint(c: *mut ChpCtrl, a: c_int) -> c_int;
    fn chp_actuator_ctrlrange(
        c: *mut ChpCtrl,
        a: c_int,
        limited: *mut c_int,
        lo: *mut c_double,
        hi: *mut c_double,
    ) -> c_int;
    fn chp_get_qpos(c: *mut ChpCtrl, dst: *mut c_double);
    fn chp_get_qvel(c: *mut ChpCtrl, dst: *mut c_double);
    fn chp_get_ctrl(c: *mut ChpCtrl, dst: *mut c_double);
    fn chp_get_actuator_force(c: *mut ChpCtrl, dst: *mut c_double);
    fn chp_set_ctrl(c: *mut ChpCtrl, src: *const c_double);
    fn chp_set_qpos(c: *mut ChpCtrl, src: *const c_double);
    fn chp_set_qvel(c: *mut ChpCtrl, src: *const c_double);
    fn chp_reset(c: *mut ChpCtrl);
    fn chp_forward(c: *mut ChpCtrl);
    fn chp_step(c: *mut ChpCtrl);
    fn chp_time(c: *mut ChpCtrl) -> c_double;
    fn chp_set_gravity(c: *mut ChpCtrl, gx: c_double, gy: c_double, gz: c_double);
    fn chp_get_gravity(c: *mut ChpCtrl, out: *mut c_double);
    fn chp_set_contacts_enabled(c: *mut ChpCtrl, enabled: c_int);
    fn chp_set_timestep(c: *mut ChpCtrl, dt: c_double);
    fn chp_get_timestep(c: *mut ChpCtrl) -> c_double;
    // Phase 5 balance / standing extensions
    fn chp_keyframe_id(c: *mut ChpCtrl, name: *const c_char) -> c_int;
    fn chp_reset_keyframe(c: *mut ChpCtrl, name: *const c_char) -> c_int;
    fn chp_refresh(c: *mut ChpCtrl);
    fn chp_get_qfrc_bias(c: *mut ChpCtrl, dst: *mut c_double);
    fn chp_set_applied(c: *mut ChpCtrl, dof: c_int, value: c_double);
    fn chp_clear_applied(c: *mut ChpCtrl);
    fn chp_total_mass(c: *mut ChpCtrl) -> c_double;
    fn chp_body_id(c: *mut ChpCtrl, name: *const c_char) -> c_int;
    fn chp_body_name(c: *mut ChpCtrl, body: c_int) -> *const c_char;
    fn chp_geom_id(c: *mut ChpCtrl, name: *const c_char) -> c_int;
    fn chp_geom_name(c: *mut ChpCtrl, geom: c_int) -> *const c_char;
    fn chp_ngeom(c: *mut ChpCtrl) -> c_int;
    fn chp_geom_body(c: *mut ChpCtrl, geom: c_int) -> c_int;
    fn chp_geom_type(c: *mut ChpCtrl, geom: c_int) -> c_int;
    fn chp_geom_aabb(c: *mut ChpCtrl, geom: c_int, out6: *mut c_double) -> c_int;
    fn chp_geom_pose(c: *mut ChpCtrl, geom: c_int, pos3: *mut c_double, mat9: *mut c_double) -> c_int;
    fn chp_ncon(c: *mut ChpCtrl) -> c_int;
    fn chp_contact(
        c: *mut ChpCtrl,
        index: c_int,
        geom1: *mut c_int,
        geom2: *mut c_int,
        pos3: *mut c_double,
        dist: *mut c_double,
        frame9: *mut c_double,
    ) -> c_int;
    fn chp_contact_force(c: *mut ChpCtrl, index: c_int, f6: *mut c_double) -> c_int;
    fn chp_subtree_root(c: *mut ChpCtrl, com3: *mut c_double, vel3: *mut c_double);
    fn chp_body_cvel(c: *mut ChpCtrl, body: c_int, out6: *mut c_double) -> c_int;
    fn chp_joint_anchor(c: *mut ChpCtrl, joint: c_int, out3: *mut c_double) -> c_int;
}

/// MuJoCo joint type numbers (stable ABI): 0 free, 1 ball, 2 slide, 3 hinge.
pub const JOINT_FREE: i32 = 0;
pub const JOINT_BALL: i32 = 1;
pub const JOINT_SLIDE: i32 = 2;
pub const JOINT_HINGE: i32 = 3;

#[derive(Debug, Clone, Copy)]
pub struct Dims {
    pub nq: usize,
    pub nv: usize,
    pub nu: usize,
    pub njnt: usize,
    pub nbody: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct JointInfo {
    pub joint_type: i32,
    pub qpos_adr: usize,
    pub dof_adr: usize,
    pub limited: bool,
    pub lower: f64,
    pub upper: f64,
}

/// One MuJoCo model + data pair. All physics state lives in MuJoCo.
pub struct MujocoSim {
    handle: *mut ChpCtrl,
}

// The handle is only used from the thread that owns the controller.
unsafe impl Send for MujocoSim {}

impl MujocoSim {
    pub fn open(path: &Path) -> Result<Self, ControlError> {
        let path_str = path
            .to_str()
            .ok_or_else(|| ControlError::InvalidArgument(format!("non-UTF8 path: {path:?}")))?;
        let c_path = CString::new(path_str)
            .map_err(|_| ControlError::InvalidArgument("path contains NUL".into()))?;
        let mut err_buf = [0 as c_char; 2048];
        let handle = unsafe { chp_open(c_path.as_ptr(), err_buf.as_mut_ptr(), err_buf.len() as c_int) };
        if handle.is_null() {
            let msg = unsafe { CStr::from_ptr(err_buf.as_ptr()) }
                .to_string_lossy()
                .trim()
                .to_string();
            return Err(ControlError::ModelLoad(if msg.is_empty() {
                format!("MuJoCo could not load {}", path.display())
            } else {
                msg
            }));
        }
        Ok(Self { handle })
    }

    pub fn version() -> String {
        let ptr = unsafe { chp_version() };
        if ptr.is_null() {
            "unknown".into()
        } else {
            unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
        }
    }

    pub fn dims(&self) -> Dims {
        let mut out = [0 as c_int; 5];
        unsafe { chp_dims(self.handle, out.as_mut_ptr()) };
        Dims {
            nq: out[0].max(0) as usize,
            nv: out[1].max(0) as usize,
            nu: out[2].max(0) as usize,
            njnt: out[3].max(0) as usize,
            nbody: out[4].max(0) as usize,
        }
    }

    pub fn joint_id(&self, name: &str) -> Option<usize> {
        let c_name = CString::new(name).ok()?;
        let id = unsafe { chp_joint_id(self.handle, c_name.as_ptr()) };
        if id < 0 {
            None
        } else {
            Some(id as usize)
        }
    }

    pub fn joint_name(&self, joint: usize) -> String {
        let ptr = unsafe { chp_joint_name(self.handle, joint as c_int) };
        if ptr.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
        }
    }

    pub fn joint_info(&self, joint: usize) -> Result<JointInfo, ControlError> {
        let mut jtype = 0;
        let mut qposadr = 0;
        let mut dofadr = 0;
        let mut limited = 0;
        let mut range2 = [0.0; 2];
        let ok = unsafe {
            chp_joint_info(
                self.handle,
                joint as c_int,
                &mut jtype,
                &mut qposadr,
                &mut dofadr,
                &mut limited,
                range2.as_mut_ptr(),
            )
        };
        if ok == 0 {
            return Err(ControlError::InvalidArgument(format!(
                "joint index {joint} out of range"
            )));
        }
        Ok(JointInfo {
            joint_type: jtype,
            qpos_adr: qposadr.max(0) as usize,
            dof_adr: dofadr.max(0) as usize,
            limited: limited != 0,
            lower: range2[0],
            upper: range2[1],
        })
    }

    pub fn actuator_name(&self, actuator: usize) -> String {
        let ptr = unsafe { chp_actuator_name(self.handle, actuator as c_int) };
        if ptr.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
        }
    }

    pub fn actuator_joint(&self, actuator: usize) -> Option<usize> {
        let id = unsafe { chp_actuator_joint(self.handle, actuator as c_int) };
        if id < 0 {
            None
        } else {
            Some(id as usize)
        }
    }

    pub fn actuator_ctrlrange(&self, actuator: usize) -> (bool, f64, f64) {
        let mut limited = 0;
        let mut lo = 0.0;
        let mut hi = 0.0;
        let ok = unsafe {
            chp_actuator_ctrlrange(self.handle, actuator as c_int, &mut limited, &mut lo, &mut hi)
        };
        if ok == 0 {
            (false, 0.0, 0.0)
        } else {
            (limited != 0, lo, hi)
        }
    }

    fn read_vec(&self, n: usize, f: unsafe extern "C" fn(*mut ChpCtrl, *mut c_double)) -> Vec<f64> {
        let mut out = vec![0.0; n];
        unsafe { f(self.handle, out.as_mut_ptr()) };
        out
    }

    fn write_vec(&mut self, values: &[f64], f: unsafe extern "C" fn(*mut ChpCtrl, *const c_double)) {
        unsafe { f(self.handle, values.as_ptr()) };
    }

    pub fn read_qpos(&self) -> Vec<f64> {
        let n = self.dims().nq;
        self.read_vec(n, chp_get_qpos)
    }

    pub fn read_qvel(&self) -> Vec<f64> {
        let n = self.dims().nv;
        self.read_vec(n, chp_get_qvel)
    }

    pub fn read_ctrl(&self) -> Vec<f64> {
        let n = self.dims().nu;
        self.read_vec(n, chp_get_ctrl)
    }

    pub fn read_actuator_force(&self) -> Vec<f64> {
        let n = self.dims().nu;
        self.read_vec(n, chp_get_actuator_force)
    }

    pub fn write_ctrl(&mut self, values: &[f64]) {
        debug_assert_eq!(values.len(), self.dims().nu);
        self.write_vec(values, chp_set_ctrl);
    }

    pub fn write_qpos(&mut self, values: &[f64]) {
        self.write_vec(values, chp_set_qpos);
    }

    pub fn write_qvel(&mut self, values: &[f64]) {
        self.write_vec(values, chp_set_qvel);
    }

    pub fn reset(&mut self) {
        unsafe { chp_reset(self.handle) };
    }

    pub fn forward(&mut self) {
        unsafe { chp_forward(self.handle) };
    }

    pub fn step(&mut self) {
        unsafe { chp_step(self.handle) };
    }

    pub fn time(&self) -> f64 {
        unsafe { chp_time(self.handle) }
    }

    pub fn set_gravity(&mut self, gravity: [f64; 3]) {
        unsafe { chp_set_gravity(self.handle, gravity[0], gravity[1], gravity[2]) };
    }

    pub fn gravity(&self) -> [f64; 3] {
        let mut out = [0.0; 3];
        unsafe { chp_get_gravity(self.handle, out.as_mut_ptr()) };
        out
    }

    pub fn set_contacts_enabled(&mut self, enabled: bool) {
        unsafe { chp_set_contacts_enabled(self.handle, if enabled { 1 } else { 0 }) };
    }

    pub fn set_timestep(&mut self, dt: f64) {
        unsafe { chp_set_timestep(self.handle, dt) };
    }

    pub fn timestep(&self) -> f64 {
        unsafe { chp_get_timestep(self.handle) }
    }

    fn c_string_to_string(ptr: *const c_char) -> String {
        if ptr.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
        }
    }

    /// True when the model contains a keyframe with this name.
    pub fn has_keyframe(&self, name: &str) -> bool {
        let Ok(c_name) = CString::new(name) else {
            return false;
        };
        unsafe { chp_keyframe_id(self.handle, c_name.as_ptr()) >= 0 }
    }

    /// Reset MuJoCo data to a named keyframe and refresh derived quantities.
    /// Returns false when the keyframe does not exist.
    pub fn reset_keyframe(&mut self, name: &str) -> bool {
        let Ok(c_name) = CString::new(name) else {
            return false;
        };
        unsafe { chp_reset_keyframe(self.handle, c_name.as_ptr()) != 0 }
    }

    /// Run mj_forward and mj_subtreeVel so derived state matches the current qpos/qvel.
    pub fn refresh(&mut self) {
        unsafe { chp_refresh(self.handle) }
    }

    /// Generalized bias force (gravity + Coriolis) per DoF.
    pub fn qfrc_bias(&self) -> Vec<f64> {
        let n = self.dims().nv;
        let mut out = vec![0.0; n];
        unsafe { chp_get_qfrc_bias(self.handle, out.as_mut_ptr()) };
        out
    }

    /// Set one generalized external force (dof index, N or N·m).
    pub fn set_applied(&mut self, dof: usize, value: f64) {
        unsafe { chp_set_applied(self.handle, dof as c_int, value) }
    }

    pub fn clear_applied(&mut self) {
        unsafe { chp_clear_applied(self.handle) }
    }

    pub fn total_mass(&self) -> f64 {
        unsafe { chp_total_mass(self.handle) }
    }

    pub fn body_id(&self, name: &str) -> Option<usize> {
        let c_name = CString::new(name).ok()?;
        let id = unsafe { chp_body_id(self.handle, c_name.as_ptr()) };
        if id < 0 {
            None
        } else {
            Some(id as usize)
        }
    }

    pub fn body_name(&self, body: usize) -> String {
        Self::c_string_to_string(unsafe { chp_body_name(self.handle, body as c_int) })
    }

    pub fn geom_id(&self, name: &str) -> Option<usize> {
        let c_name = CString::new(name).ok()?;
        let id = unsafe { chp_geom_id(self.handle, c_name.as_ptr()) };
        if id < 0 {
            None
        } else {
            Some(id as usize)
        }
    }

    pub fn geom_name(&self, geom: usize) -> String {
        Self::c_string_to_string(unsafe { chp_geom_name(self.handle, geom as c_int) })
    }

    pub fn ngeom(&self) -> usize {
        unsafe { chp_ngeom(self.handle) }.max(0) as usize
    }

    pub fn geom_body(&self, geom: usize) -> Option<usize> {
        let id = unsafe { chp_geom_body(self.handle, geom as c_int) };
        if id < 0 {
            None
        } else {
            Some(id as usize)
        }
    }

    pub fn geom_type(&self, geom: usize) -> i32 {
        unsafe { chp_geom_type(self.handle, geom as c_int) }
    }

    /// Local axis-aligned bounding box of a geom: (center, half-size).
    pub fn geom_aabb(&self, geom: usize) -> Option<([f64; 3], [f64; 3])> {
        let mut out = [0.0; 6];
        let ok = unsafe { chp_geom_aabb(self.handle, geom as c_int, out.as_mut_ptr()) };
        if ok == 0 {
            return None;
        }
        Some(([out[0], out[1], out[2]], [out[3], out[4], out[5]]))
    }

    /// Current world pose of a geom: (position, row-major rotation matrix).
    pub fn geom_pose(&self, geom: usize) -> Option<([f64; 3], [[f64; 3]; 3])> {
        let mut pos = [0.0; 3];
        let mut mat = [0.0; 9];
        let ok = unsafe {
            chp_geom_pose(self.handle, geom as c_int, pos.as_mut_ptr(), mat.as_mut_ptr())
        };
        if ok == 0 {
            return None;
        }
        Some((
            pos,
            [
                [mat[0], mat[1], mat[2]],
                [mat[3], mat[4], mat[5]],
                [mat[6], mat[7], mat[8]],
            ],
        ))
    }

    pub fn ncon(&self) -> usize {
        unsafe { chp_ncon(self.handle) }.max(0) as usize
    }

    pub fn contact(&self, index: usize) -> Option<ContactRaw> {
        let mut geom1 = -1;
        let mut geom2 = -1;
        let mut pos = [0.0; 3];
        let mut dist = 0.0;
        let mut frame = [0.0; 9];
        let ok = unsafe {
            chp_contact(
                self.handle,
                index as c_int,
                &mut geom1,
                &mut geom2,
                pos.as_mut_ptr(),
                &mut dist,
                frame.as_mut_ptr(),
            )
        };
        if ok == 0 {
            return None;
        }
        Some(ContactRaw {
            geom1: geom1 as usize,
            geom2: geom2 as usize,
            pos,
            dist,
            frame: [
                [frame[0], frame[1], frame[2]],
                [frame[3], frame[4], frame[5]],
                [frame[6], frame[7], frame[8]],
            ],
        })
    }

    pub fn contact_force(&self, index: usize) -> Option<[f64; 6]> {
        let mut f6 = [0.0; 6];
        let ok = unsafe { chp_contact_force(self.handle, index as c_int, f6.as_mut_ptr()) };
        if ok == 0 {
            None
        } else {
            Some(f6)
        }
    }

    /// Whole-robot center of mass and its linear velocity (world frame).
    pub fn subtree_root_com_vel(&self) -> ([f64; 3], [f64; 3]) {
        let mut com = [0.0; 3];
        let mut vel = [0.0; 3];
        unsafe { chp_subtree_root(self.handle, com.as_mut_ptr(), vel.as_mut_ptr()) };
        (com, vel)
    }

    /// World position of a joint anchor point (requires a fresh mj_forward).
    pub fn joint_anchor(&self, joint: usize) -> Option<[f64; 3]> {
        let mut out = [0.0; 3];
        let ok = unsafe { chp_joint_anchor(self.handle, joint as c_int, out.as_mut_ptr()) };
        if ok == 0 {
            None
        } else {
            Some(out)
        }
    }

    /// Body spatial velocity at its center of mass (world frame): [angular; linear].
    pub fn body_cvel(&self, body: usize) -> Option<[f64; 6]> {
        let mut out = [0.0; 6];
        let ok = unsafe { chp_body_cvel(self.handle, body as c_int, out.as_mut_ptr()) };
        if ok == 0 {
            None
        } else {
            Some(out)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ContactRaw {
    pub geom1: usize,
    pub geom2: usize,
    pub pos: [f64; 3],
    pub dist: f64,
    /// Rows are the contact frame axes (normal, tangent1, tangent2) in world.
    pub frame: [[f64; 3]; 3],
}

/// Minimum of the MuJoCo free-joint base body name used by the Walker S2 MJCF.
pub const WALKER_BASE_BODY: &str = "base_link";

impl Drop for MujocoSim {
    fn drop(&mut self) {
        unsafe { chp_close(self.handle) };
    }
}
