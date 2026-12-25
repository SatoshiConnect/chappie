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
}

impl Drop for MujocoSim {
    fn drop(&mut self) {
        unsafe { chp_close(self.handle) };
    }
}
