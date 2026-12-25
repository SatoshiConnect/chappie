//! CHAPPIE Phase 5 balance and standing scenario runner.
//!
//! Runs automated MuJoCo scenarios against a standing scene built by
//! `tools/robotics/standing_scene.py`, writes a machine-readable JSON report
//! and returns a nonzero exit code when any acceptance check fails.
//!
//! Exit codes: 0 = all scenarios passed, 2 = at least one acceptance check
//! failed, 1 = usage / model / I/O error.

use chappie_joint_control::standing::{StandingConfig, StandingSystem, TickOutcome};
use chappie_joint_control::state_estimation::signed_margin;
use chappie_joint_control::supervisor::{StopCause, SupervisorStop};
use chappie_joint_control::ControlError;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

// Acceptance thresholds. Engineering limits derived from the measured
// standing baseline and documented in docs/robotics/phase5-balance.md; they are
// not manufacturer performance figures.
const STAND_MAX_TILT_DEG: f64 = 5.0;
const SHIFT_MAX_TILT_DEG: f64 = 6.0;
const DISTURB_MAX_PEAK_TILT_DEG: f64 = 8.0;
const DISTURB_RECOVERY_TILT_DEG: f64 = 4.0;
const DISTURB_RECOVERY_SPEED_MPS: f64 = 0.03;
const DISTURB_MAX_RECOVERY_S: f64 = 3.0;
const STAND_MAX_COM_ERROR_M: f64 = 0.03;
const STAND_MIN_SUPPORT_MARGIN_M: f64 = 0.005;
const STAND_MAX_TRACKING_ERROR_RAD: f64 = 0.15;
const STAND_MIN_CONTACT_FRACTION: f64 = 0.95;
const STAND_MIN_BASE_HEIGHT_M: f64 = 0.80;
const PASSIVE_MAX_DURATION_S: f64 = 8.0;
/// Lateral base force pulse used by Test F to produce a real fall (0.1 s).
const FAILURE_PUSH_FORCE_N: f64 = 80.0;

// Scenario definitions.
const STANDING_INDEPENDENT_S: f64 = 10.0;
const STANDING_SUPPORTED_S: f64 = 4.0;

#[derive(Debug, Clone)]
struct RunInfo {
    steps: u64,
    time_s: f64,
    stopped: bool,
    new_stop: Option<SupervisorStop>,
}

struct Options {
    values: HashMap<String, String>,
}

impl Options {
    fn parse() -> Result<Self, String> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut values = HashMap::new();
        let mut index = 0;
        while index < args.len() {
            let arg = &args[index];
            if !arg.starts_with("--") {
                return Err(format!("unexpected argument: {arg}"));
            }
            let key = arg.trim_start_matches("--").to_string();
            if let Some((name, value)) = key.split_once('=') {
                values.insert(name.to_string(), value.to_string());
                index += 1;
            } else if index + 1 < args.len() && !args[index + 1].starts_with("--") {
                values.insert(key, args[index + 1].clone());
                index += 2;
            } else {
                values.insert(key, "true".to_string());
                index += 1;
            }
        }
        Ok(Self { values })
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(|v| v.as_str())
    }

    fn required(&self, key: &str) -> Result<&str, String> {
        self.value(key)
            .ok_or_else(|| format!("missing required option --{key}"))
    }

    fn flag(&self, key: &str) -> bool {
        self.value(key) == Some("true")
    }
}

fn json_err(err: serde_json::Error) -> ControlError {
    ControlError::InvalidArgument(format!("report serialization failed: {err}"))
}

fn stop_json(stop: Option<&SupervisorStop>) -> Value {
    match stop {
        None => Value::Null,
        Some(stop) => serde_json::to_value(stop).unwrap_or(Value::Null),
    }
}

fn is_fall_stop(stop: &SupervisorStop) -> bool {
    matches!(stop.cause, StopCause::Fall { .. })
}

fn run_simple(sys: &mut StandingSystem, seconds: f64) -> Result<RunInfo, ControlError> {
    let steps = (seconds / sys.bridge.timestep_s).round().max(0.0) as u64;
    let mut info = RunInfo {
        steps: 0,
        time_s: sys.bridge.time_s(),
        stopped: sys.is_stopped(),
        new_stop: None,
    };
    for _ in 0..steps {
        let out = sys.tick()?;
        info.steps += 1;
        info.time_s = out.time_s;
        info.stopped = out.stopped;
        if out.new_stop.is_some() {
            info.new_stop = out.new_stop.clone();
        }
        if !out.stepped || out.stopped {
            break;
        }
    }
    Ok(info)
}

fn default_system(scene: &Path) -> Result<StandingSystem, ControlError> {
    StandingSystem::open(scene, StandingConfig::default())
}

fn tilt_deg(state: &chappie_joint_control::state_estimation::RobotState) -> f64 {
    state.base.tilt_rad().to_degrees()
}

fn com_speed(state: &chappie_joint_control::state_estimation::RobotState) -> f64 {
    (state.com.vel[0].powi(2) + state.com.vel[1].powi(2) + state.com.vel[2].powi(2)).sqrt()
}

// ---------------------------------------------------------------------------
// Objective 1: physical robot model validation
// ---------------------------------------------------------------------------
fn scenario_model(scene: &Path) -> Result<(Value, bool), ControlError> {
    let mut sys = default_system(scene)?;
    let initial_contacts = sys.last_contacts.clone();
    // At the exact keyframe the soles touch z = 0 with zero penetration; some
    // MuJoCo versions emit no contact point until the first step, so measure
    // foot contact after a short zero-torque settle (10 ms = 5 steps for a
    // 0.002 s timestep).
    sys.set_active_control(false);
    for _ in 0..5 {
        let out = sys.tick()?;
        if !out.stepped {
            break;
        }
    }
    let settled_contacts = sys.last_contacts.clone();
    let settle_time_s = sys.bridge.time_s();
    sys.reset()?;
    let state = &sys.last_state;
    let contacts = &settled_contacts;
    let model = &sys.bridge.model;
    let dims = sys.bridge.sim().dims();

    let mut joint_limits = Vec::new();
    let mut all_limited = true;
    for spec in model.joints() {
        if !spec.limited || !spec.ctrl_limited || !(spec.lower < spec.upper) || !(spec.ctrl_lower < spec.ctrl_upper) {
            all_limited = false;
        }
        joint_limits.push(json!({
            "joint": spec.name,
            "lower_rad": spec.lower,
            "upper_rad": spec.upper,
            "torque_limit_nm": spec.torque_limit(),
        }));
    }

    let polygon_area = if state.support_polygon.len() >= 3 {
        let n = state.support_polygon.len();
        let mut sum = 0.0;
        for i in 0..n {
            let a = state.support_polygon[i];
            let b = state.support_polygon[(i + 1) % n];
            sum += a[0] * b[1] - b[0] * a[1];
        }
        (sum * 0.5).abs()
    } else {
        0.0
    };

    let checks = json!({
        "keyframe_present": sys.bridge.sim().has_keyframe("stand"),
        "free_base_present": dims.njnt > 0 && dims.nq > 7,
        "actuators_present": dims.nu > 0 && dims.nu == model.len(),
        "all_joints_limited": all_limited,
        "positive_mass": sys.bridge.total_mass_kg > 0.0,
        "earth_gravity": (sys.bridge.gravity[2] + 9.81).abs() < 1e-6,
        "configured_timestep": (sys.bridge.timestep_s - 0.002).abs() < 1e-12,
        "floor_present": sys.bridge.floor_geom.is_some(),
        "steady_lower_timestep": sys.bridge.timestep_s <= 0.002,
        "support_polygon_valid": state.support_polygon.len() >= 4 && polygon_area > 0.01,
        "com_inside_support": state.support_margin > STAND_MIN_SUPPORT_MARGIN_M,
        "foot_contact_present": contacts.any_active()
            && contacts.non_foot_ground_contacts == 0
            && initial_contacts.non_foot_ground_contacts == 0,
        "initial_state_finite": state.is_finite(),
    });
    let passed = checks
        .as_object()
        .map(|m| m.values().all(|v| v == &Value::Bool(true)))
        .unwrap_or(false);

    let value = json!({
        "mujoco_version": sys.bridge.mujoco_version(),
        "nq": dims.nq,
        "nv": dims.nv,
        "nu": dims.nu,
        "njnt": dims.njnt,
        "nbody": dims.nbody,
        "total_mass_kg": sys.bridge.total_mass_kg,
        "weight_n": sys.bridge.weight_n,
        "gravity_mps2": sys.bridge.gravity,
        "timestep_s": sys.bridge.timestep_s,
        "keyframe": sys.bridge.keyframe,
        "base_position_m": state.base.pos,
        "base_quaternion_wxyz": state.base.quat,
        "com_position_m": state.com.pos,
        "foot_support_polygon_xy": state.support_polygon,
        "support_polygon_area_m2": polygon_area,
        "support_margin_m": state.support_margin,
        "initial_foot_contacts": initial_contacts,
        "foot_contacts_after_settle": contacts,
        "settle_time_s": settle_time_s,
        "joint_limits": joint_limits,
        "assumptions": [
            "Scene derived from the upstream Walker S2 URDF with motor actuators; URDF effort limits are used where nonzero, 20 N*m software fallback for zero-effort gripper joints.",
            "Standing height is computed from the URDF leg chain and the foot sole meshes; the lowest foot sole touches z = 0 at the keyframe.",
            "Four self-collision pairs that overlap in the zero pose are excluded (see docs/robotics/phase5-balance.md).",
            "Sensor noise, actuator dynamics (bandwidth, backlash, delay) and compliance are not modelled; MuJoCo is the only physics authority.",
            "Foot contact is checked after a 10 ms zero-torque settle from the keyframe: the soles touch z = 0 with zero penetration, so a MuJoCo version may emit no contact point at the exact keyframe.",
            "Contact friction and solver settings are the MuJoCo defaults with elliptic cone, impratio 10, implicitfast 2 ms timestep; this is not a validated contact model of the physical robot."
        ],
        "checks": checks,
        "passed": passed,
    });
    Ok((value, passed))
}

// ---------------------------------------------------------------------------
// Test A: passive gravity (zero torque, no stabilization)
// ---------------------------------------------------------------------------
fn scenario_passive(scene: &Path) -> Result<(Value, bool), ControlError> {
    let mut sys = default_system(scene)?;
    sys.set_active_control(false);
    let run = run_simple(&mut sys, PASSIVE_MAX_DURATION_S)?;
    let metrics = sys.metrics();
    let stop = sys.supervisor.stop().cloned();
    let fall_time = stop.as_ref().map(|s| s.time_s);
    let detected = stop.is_some() && stop.as_ref().map(is_fall_stop).unwrap_or(false);
    let reason = stop.as_ref().map(|s| s.reason.clone());
    let passed = detected
        && fall_time.unwrap_or(PASSIVE_MAX_DURATION_S) < PASSIVE_MAX_DURATION_S
        && metrics.nonfinite_samples == 0
        && metrics.final_state_finite;
    let checks = json!({
        "fall_detected": detected,
        "fall_within_window": fall_time.unwrap_or(PASSIVE_MAX_DURATION_S) < PASSIVE_MAX_DURATION_S,
        "state_finite": metrics.nonfinite_samples == 0 && metrics.final_state_finite,
    });
    let value = json!({
        "description": "Robot released from the standing keyframe with zero actuator torque (no active stabilization).",
        "active_control": false,
        "steps": run.steps,
        "fall_detected": detected,
        "fall_reason": reason,
        "fall_time_s": fall_time,
        "stop_event": stop_json(stop.as_ref()),
        "metrics": metrics,
        "checks": checks,
        "passed": passed,
    });
    Ok((value, passed))
}

// ---------------------------------------------------------------------------
// Test B / Test C: standing with the controller (4 s / 10 s autonomous)
// ---------------------------------------------------------------------------
fn scenario_standing(scene: &Path, seconds: f64, description: &str) -> Result<(Value, bool), ControlError> {
    let mut sys = default_system(scene)?;
    let run = run_simple(&mut sys, seconds)?;
    let metrics = sys.metrics();
    let stop = sys.supervisor.stop().cloned();
    let checks = json!({
        "full_duration_reached": metrics.duration_s >= seconds - 1e-6,
        "no_fall_or_stop": stop.is_none() && !run.stopped,
        "max_tilt_within_limit": metrics.max_tilt_deg <= STAND_MAX_TILT_DEG,
        "final_com_error_within_limit": metrics.final_com_error_m <= STAND_MAX_COM_ERROR_M,
        "com_inside_support": metrics.final_support_margin_m > STAND_MIN_SUPPORT_MARGIN_M,
        "support_margin_positive_all_run": metrics.min_support_margin_m > 0.0,
        "both_feet_in_contact": metrics.final_left_contact && metrics.final_right_contact,
        "foot_contact_held": metrics.both_contacts_fraction >= STAND_MIN_CONTACT_FRACTION,
        "joint_tracking_within_limit": metrics.max_tracking_error_rad <= STAND_MAX_TRACKING_ERROR_RAD,
        "base_height_ok": metrics.min_base_height_m >= STAND_MIN_BASE_HEIGHT_M,
        "state_finite": metrics.nonfinite_samples == 0 && metrics.final_state_finite,
        "no_fall_events": metrics.fall_events == 0,
    });
    let passed = checks
        .as_object()
        .map(|m| m.values().all(|v| v == &Value::Bool(true)))
        .unwrap_or(false);
    let value = json!({
        "description": description,
        "target_duration_s": seconds,
        "steps": run.steps,
        "standing_duration_s": metrics.duration_s,
        "stopped": run.stopped,
        "stop_event": stop_json(stop.as_ref()),
        "metrics": metrics,
        "checks": checks,
        "passed": passed,
    });
    Ok((value, passed))
}

// ---------------------------------------------------------------------------
// Test D: weight shifting (COM target moved inside the support polygon)
// ---------------------------------------------------------------------------
fn scenario_shift(scene: &Path) -> Result<(Value, bool), ControlError> {
    let targets: [(&str, f64, f64); 4] = [
        ("baseline", 0.0, 0.0),
        ("forward", 0.04, 0.0),
        ("backward", -0.015, 0.0),
        ("lateral_left", 0.0, 0.08),
    ];
    let mut results: Vec<Value> = Vec::new();
    let mut baseline_com = [0.0; 2];
    let mut all_sub_ok = true;
    let mut achieved: HashMap<&str, [f64; 2]> = HashMap::new();
    for (name, dx, dy) in targets {
        let mut sys = default_system(scene)?;
        run_simple(&mut sys, 1.0)?;
        if !sys.is_stopped() {
            sys.set_com_target(dx, dy)?;
            run_simple(&mut sys, 5.0)?;
        }
        let state = &sys.last_state;
        let metrics = sys.metrics();
        let target = sys.balance.reference();
        let achieved_com = [state.com.pos[0], state.com.pos[1]];
        let error_to_target =
            ((achieved_com[0] - target[0]).powi(2) + (achieved_com[1] - target[1]).powi(2)).sqrt();
        let target_margin = signed_margin(&state.support_polygon, target);
        let stop = sys.supervisor.stop().cloned();
        let ok = stop.is_none()
            && metrics.max_tilt_deg <= SHIFT_MAX_TILT_DEG
            && metrics.final_support_margin_m > STAND_MIN_SUPPORT_MARGIN_M
            && target_margin > 0.0
            && metrics.final_left_contact
            && metrics.final_right_contact
            && metrics.final_state_finite;
        all_sub_ok &= ok;
        achieved.insert(name, achieved_com);
        if name == "baseline" {
            baseline_com = achieved_com;
        }
        results.push(json!({
            "name": name,
            "offset_m": [dx, dy],
            "target_com_xy": target,
            "achieved_com_xy": achieved_com,
            "error_to_target_m": error_to_target,
            "target_support_margin_m": target_margin,
            "support_polygon_xy": state.support_polygon,
            "max_tilt_deg": metrics.max_tilt_deg,
            "final_support_margin_m": metrics.final_support_margin_m,
            "both_feet_in_contact": metrics.final_left_contact && metrics.final_right_contact,
            "stopped": stop.is_some(),
            "stop_event": stop_json(stop.as_ref()),
            "passed": ok,
        }));
    }
    let forward_dx = achieved.get("forward").map(|c| c[0] - baseline_com[0]).unwrap_or(0.0);
    let backward_dx = achieved.get("backward").map(|c| c[0] - baseline_com[0]).unwrap_or(0.0);
    let lateral_dy = achieved.get("lateral_left").map(|c| c[1] - baseline_com[1]).unwrap_or(0.0);
    let checks = json!({
        "all_targets_stable": all_sub_ok,
        "forward_shift_demonstrated": forward_dx >= 0.03,
        "backward_shift_demonstrated": backward_dx <= -0.005,
        "lateral_shift_demonstrated": lateral_dy >= 0.025,
    });
    let passed = all_sub_ok
        && checks["forward_shift_demonstrated"] == Value::Bool(true)
        && checks["backward_shift_demonstrated"] == Value::Bool(true)
        && checks["lateral_shift_demonstrated"] == Value::Bool(true);
    let value = json!({
        "description": "COM reference shifted inside the support polygon (1 s hold at home, then 5 s at the shifted reference).",
        "baseline_com_xy": baseline_com,
        "achieved_forward_dx_m": forward_dx,
        "achieved_backward_dx_m": backward_dx,
        "achieved_lateral_dy_m": lateral_dy,
        "results": results,
        "checks": checks,
        "passed": passed,
    });
    Ok((value, passed))
}

// ---------------------------------------------------------------------------
// Test E: small disturbances (external force pulse on the floating base)
// ---------------------------------------------------------------------------
struct DisturbanceCase {
    name: &'static str,
    dof: usize,
    force_n: f64,
    duration_s: f64,
}

fn scenario_disturbance(scene: &Path) -> Result<(Value, bool), ControlError> {
    let cases = [
        DisturbanceCase { name: "push_x_positive", dof: 0, force_n: 60.0, duration_s: 0.1 },
        DisturbanceCase { name: "push_x_negative", dof: 0, force_n: -30.0, duration_s: 0.1 },
        DisturbanceCase { name: "push_y_positive", dof: 1, force_n: 30.0, duration_s: 0.1 },
    ];
    let mut results = Vec::new();
    let mut all_ok = true;
    for case in cases {
        let mut sys = default_system(scene)?;
        // let the initial standing transient settle before the push
        run_simple(&mut sys, 3.0)?;
        if sys.is_stopped() {
            all_ok = false;
            results.push(json!({"name": case.name, "passed": false, "stop_event": stop_json(sys.supervisor.stop())}));
            continue;
        }
        let steps = (case.duration_s / sys.bridge.timestep_s).round() as u64;
        let t_start = sys.bridge.time_s();
        let mut peak_post_tilt = 0.0f64;
        let mut recovery_s: Option<f64> = None;
        for _ in 0..steps {
            sys.set_disturbance(case.dof, case.force_n);
            let out = sys.tick()?;
            peak_post_tilt = peak_post_tilt.max(tilt_deg(&sys.last_state));
            if !out.stepped || out.stopped {
                break;
            }
        }
        sys.clear_disturbance();
        // after the pulse: 3 s observation window (or until stopped)
        let post_steps = (3.0 / sys.bridge.timestep_s).round() as u64;
        let min_settle_ticks = (0.15 / sys.bridge.timestep_s).round() as u64;
        for tick in 0..post_steps {
            if sys.is_stopped() {
                break;
            }
            let out = sys.tick()?;
            let time_s = out.time_s;
            let tilt = tilt_deg(&sys.last_state);
            let speed = com_speed(&sys.last_state);
            peak_post_tilt = peak_post_tilt.max(tilt);
            if recovery_s.is_none()
                && tick >= min_settle_ticks
                && tilt <= DISTURB_RECOVERY_TILT_DEG
                && speed <= DISTURB_RECOVERY_SPEED_MPS
            {
                recovery_s = Some(time_s - t_start);
            }
            if !out.stepped || out.stopped {
                break;
            }
        }
        let metrics = sys.metrics();
        let state = &sys.last_state;
        let stop = sys.supervisor.stop().cloned();
        let final_tilt = tilt_deg(state);
        let ok = stop.is_none()
            && peak_post_tilt <= DISTURB_MAX_PEAK_TILT_DEG
            && recovery_s.map(|t| t <= DISTURB_MAX_RECOVERY_S).unwrap_or(false)
            && final_tilt <= STAND_MAX_TILT_DEG
            && metrics.final_com_error_m <= STAND_MAX_COM_ERROR_M
            && metrics.final_left_contact
            && metrics.final_right_contact
            && metrics.nonfinite_samples == 0
            && metrics.final_state_finite;
        all_ok &= ok;
        results.push(json!({
            "name": case.name,
            "dof": case.dof,
            "force_n": case.force_n,
            "pulse_duration_s": case.duration_s,
            "pulse_start_time_s": t_start,
            "peak_post_tilt_deg": peak_post_tilt,
            "recovery_time_s": recovery_s,
            "final_tilt_deg": final_tilt,
            "final_com_error_m": metrics.final_com_error_m,
            "final_com_xy": [state.com.pos[0], state.com.pos[1]],
            "final_support_margin_m": metrics.final_support_margin_m,
            "both_feet_in_contact": metrics.final_left_contact && metrics.final_right_contact,
            "stopped": stop.is_some(),
            "stop_event": stop_json(stop.as_ref()),
            "metrics": metrics,
            "passed": ok,
        }));
    }
    let value = json!({
        "description": "0.1 s horizontal force pulse applied to the floating base after 3 s of standing; recovery = first sample (>= 0.15 s after pulse start) with tilt <= 4 deg and COM speed <= 0.03 m/s.",
        "recovery_definition": {
            "tilt_limit_deg": DISTURB_RECOVERY_TILT_DEG,
            "com_speed_limit_mps": DISTURB_RECOVERY_SPEED_MPS,
            "min_settle_after_pulse_s": 0.15,
        },
        "results": results,
        "all_recovered": all_ok,
        "passed": all_ok,
    });
    Ok((value, all_ok))
}

// ---------------------------------------------------------------------------
// Test F: failure detection (control loss and a push that causes a fall)
// ---------------------------------------------------------------------------
fn scenario_failure(scene: &Path) -> Result<(Value, bool), ControlError> {
    // (a) control loss after 1 s of standing
    let mut sys = default_system(scene)?;
    run_simple(&mut sys, 1.0)?;
    sys.set_active_control(false);
    let run = run_simple(&mut sys, PASSIVE_MAX_DURATION_S)?;
    let stop = sys.supervisor.stop().cloned();
    let metrics = sys.metrics();
    let detected = stop.is_some() && stop.as_ref().map(is_fall_stop).unwrap_or(false);
    let fall_time = stop.as_ref().map(|s| s.time_s);
    let control_loss_ok = detected
        && fall_time.map(|t| t > 1.0 && t < PASSIVE_MAX_DURATION_S).unwrap_or(false)
        && metrics.nonfinite_samples == 0
        && metrics.final_state_finite;
    let control_loss = json!({
        "description": "Standing controller active for 1 s, then all actuator torque set to zero; the fall detector must stop the simulation.",
        "steps": run.steps,
        "fall_detected": detected,
        "fall_time_s": fall_time,
        "stop_event": stop_json(stop.as_ref()),
        "metrics": metrics,
        "passed": control_loss_ok,
    });

    // (b) lateral push strong enough to cause a fall
    let mut sys = default_system(scene)?;
    run_simple(&mut sys, 1.0)?;
    let steps = (0.1 / sys.bridge.timestep_s).round() as u64;
    for _ in 0..steps {
        if sys.is_stopped() {
            break;
        }
        sys.set_disturbance(1, FAILURE_PUSH_FORCE_N);
        let out = sys.tick()?;
        if !out.stepped || out.stopped {
            break;
        }
    }
    sys.clear_disturbance();
    if !sys.is_stopped() {
        run_simple(&mut sys, PASSIVE_MAX_DURATION_S)?;
    }
    let stop = sys.supervisor.stop().cloned();
    let metrics = sys.metrics();
    let detected = stop.is_some() && stop.as_ref().map(is_fall_stop).unwrap_or(false);
    let fall_time = stop.as_ref().map(|s| s.time_s);
    let push_ok = detected
        && fall_time.map(|t| t > 1.1 && t < 1.0 + 0.1 + PASSIVE_MAX_DURATION_S).unwrap_or(false)
        && metrics.nonfinite_samples == 0
        && metrics.final_state_finite;
    let push_fall = json!({
        "description": "80 N lateral force pulse (0.1 s) on the base after 1 s of standing; the fall detector must stop the simulation.",
        "fall_detected": detected,
        "fall_time_s": fall_time,
        "stop_event": stop_json(stop.as_ref()),
        "metrics": metrics,
        "passed": push_ok,
    });

    let passed = control_loss_ok && push_ok;
    let value = json!({
        "control_loss": control_loss,
        "push_to_fall": push_fall,
        "checks": {
            "control_loss_detected": control_loss_ok,
            "push_fall_detected": push_ok,
        },
        "passed": passed,
    });
    Ok((value, passed))
}

// ---------------------------------------------------------------------------
// Emergency stop, reset and recovery
// ---------------------------------------------------------------------------
fn scenario_estop(scene: &Path) -> Result<(Value, bool), ControlError> {
    let mut sys = default_system(scene)?;
    let initial = sys.last_state.clone();
    run_simple(&mut sys, 0.5)?;
    let stop = sys.emergency_stop("operator emergency stop test");
    let time_before = sys.bridge.time_s();
    let tick_a: TickOutcome = sys.tick()?;
    let tick_b: TickOutcome = sys.tick()?;
    let zero_torque = |out: &TickOutcome| out.torques.iter().all(|t| t.abs() < 1e-12);
    let checks_estop = json!({
        "stop_recorded": sys.is_stopped() && stop.reason == "emergency_stop: operator emergency stop test",
        "estop_latched": sys.supervisor.estop_latched(),
        "no_stepping_after_stop": !tick_a.stepped && !tick_b.stepped,
        "zero_torque_after_stop": zero_torque(&tick_a) && zero_torque(&tick_b),
        "simulation_time_frozen": (sys.bridge.time_s() - time_before).abs() < 1e-12,
        "ctrl_zero_written": sys.bridge.sim().read_ctrl().iter().all(|v| v.abs() < 1e-12),
    });
    let estop_ok = checks_estop
        .as_object()
        .map(|m| m.values().all(|v| v == &Value::Bool(true)))
        .unwrap_or(false);

    // reset and recovery
    sys.reset()?;
    let reset_state = sys.last_state.clone();
    let base_diff = (reset_state.base.pos[0] - initial.base.pos[0])
        .abs()
        .max((reset_state.base.pos[1] - initial.base.pos[1]).abs())
        .max((reset_state.base.pos[2] - initial.base.pos[2]).abs());
    let com_diff = (reset_state.com.pos[0] - initial.com.pos[0])
        .abs()
        .max((reset_state.com.pos[1] - initial.com.pos[1]).abs())
        .max((reset_state.com.pos[2] - initial.com.pos[2]).abs());
    let reset_ok = sys.bridge.time_s().abs() < 1e-12
        && !sys.is_stopped()
        && !sys.supervisor.estop_latched()
        && base_diff < 1e-9
        && com_diff < 1e-9
        && reset_state.is_finite();
    let run = run_simple(&mut sys, 2.0)?;
    let metrics = sys.metrics();
    let recovery_ok = !run.stopped
        && metrics.duration_s >= 2.0 - 1e-6
        && metrics.max_tilt_deg <= STAND_MAX_TILT_DEG
        && metrics.final_left_contact
        && metrics.final_right_contact
        && metrics.nonfinite_samples == 0
        && metrics.final_state_finite;
    let checks = json!({
        "estop_checks": checks_estop,
        "reset_time_zero": sys.bridge.time_s() - 2.0 < 1e-6,
        "reset_state_matches_keyframe": base_diff < 1e-9 && com_diff < 1e-9,
        "estop_cleared_after_reset": !sys.supervisor.estop_latched(),
        "recovery_standing_stable": recovery_ok,
    });
    let passed = estop_ok && reset_ok && recovery_ok;
    let value = json!({
        "description": "Emergency stop latches, zeroes torque and freezes stepping; reset restores the exact standing keyframe and clears the latch; standing then recovers for 2 s.",
        "emergency_stop": stop_json(Some(&stop)),
        "time_at_estop_s": time_before,
        "reset_base_diff_m": base_diff,
        "reset_com_diff_m": com_diff,
        "recovery_metrics": metrics,
        "checks": checks,
        "passed": passed,
    });
    Ok((value, passed))
}

fn scenario_reset_recovery(scene: &Path) -> Result<(Value, bool), ControlError> {
    let mut sys = default_system(scene)?;
    let initial = sys.last_state.clone();
    // cause a fall with zero torque (passive), wait for the supervisor stop
    sys.set_active_control(false);
    run_simple(&mut sys, PASSIVE_MAX_DURATION_S)?;
    let fall_stop = sys.supervisor.stop().cloned();
    let fall_ok = fall_stop.is_some();
    // reset and stand again
    sys.reset()?;
    sys.set_active_control(true);
    let reset_state = sys.last_state.clone();
    let state_diff = (reset_state.base.pos[2] - initial.base.pos[2])
        .abs()
        .max((reset_state.com.pos[0] - initial.com.pos[0]).abs())
        .max((reset_state.com.pos[1] - initial.com.pos[1]).abs());
    let reset_ok = sys.bridge.time_s().abs() < 1e-12
        && !sys.is_stopped()
        && state_diff < 1e-9
        && reset_state.is_finite();
    let run = run_simple(&mut sys, 3.0)?;
    let metrics = sys.metrics();
    let recovery_ok = !run.stopped
        && metrics.duration_s >= 3.0 - 1e-6
        && metrics.max_tilt_deg <= STAND_MAX_TILT_DEG
        && metrics.final_com_error_m <= STAND_MAX_COM_ERROR_M
        && metrics.final_left_contact
        && metrics.final_right_contact
        && metrics.nonfinite_samples == 0
        && metrics.final_state_finite;
    let passed = fall_ok && reset_ok && recovery_ok;
    let value = json!({
        "description": "Passive fall triggers the supervisor; reset restores the exact standing keyframe; the standing controller then holds 3 s.",
        "fall_stop": stop_json(fall_stop.as_ref()),
        "reset_state_diff_m": state_diff,
        "recovery_metrics": metrics,
        "checks": {
            "fall_before_reset": fall_ok,
            "reset_restores_keyframe": reset_ok,
            "standing_after_reset": recovery_ok,
        },
        "passed": passed,
    });
    Ok((value, passed))
}

fn run_scenario(name: &str, scene: &Path) -> Result<(Value, bool), ControlError> {
    match name {
        "model" => scenario_model(scene),
        "passive" => scenario_passive(scene),
        "supported_standing" => scenario_standing(
            scene,
            STANDING_SUPPORTED_S,
            "Initial standing configuration held by the standing controller for 4 s (Test B).",
        ),
        "standing" => scenario_standing(
            scene,
            STANDING_INDEPENDENT_S,
            "Independent standing for 10 s under gravity with no external support, no hand or fixture contact, and no artificial stabilization forces (Test C).",
        ),
        "shift" => scenario_shift(scene),
        "disturbance" => scenario_disturbance(scene),
        "failure" => scenario_failure(scene),
        "estop" => scenario_estop(scene),
        "reset" => scenario_reset_recovery(scene),
        other => Err(ControlError::InvalidArgument(format!(
            "unknown scenario {other:?}; expected one of: model, passive, supported_standing, standing, shift, disturbance, failure, estop, reset, all"
        ))),
    }
}

fn scenario_key(name: &str) -> &'static str {
    match name {
        "model" => "model_validation",
        "passive" => "test_a_passive_gravity",
        "supported_standing" => "test_b_supported_standing",
        "standing" => "test_c_independent_standing",
        "shift" => "test_d_weight_shift",
        "disturbance" => "test_e_disturbance",
        "failure" => "test_f_failure_detection",
        "estop" => "emergency_stop",
        "reset" => "reset_and_recovery",
        _ => "unknown",
    }
}

const ALL_SCENARIOS: &[&str] = &[
    "model",
    "passive",
    "supported_standing",
    "standing",
    "shift",
    "disturbance",
    "failure",
    "estop",
    "reset",
];

fn main() -> ExitCode {
    let options = match Options::parse() {
        Ok(options) => options,
        Err(err) => {
            eprintln!("chappie-balance: {err}");
            return ExitCode::from(1);
        }
    };
    if options.flag("help") {
        println!("usage: chappie-balance --scene <standing-scene.xml> --report <report.json> [--scenario <name|all>] [--verbose]");
        return ExitCode::SUCCESS;
    }
    let scene = match options.required("scene") {
        Ok(scene) => PathBuf::from(scene),
        Err(err) => {
            eprintln!("chappie-balance: {err}");
            return ExitCode::from(1);
        }
    };
    let report_path = match options.required("report") {
        Ok(path) => PathBuf::from(path),
        Err(err) => {
            eprintln!("chappie-balance: {err}");
            return ExitCode::from(1);
        }
    };
    let scenario = options.value("scenario").unwrap_or("all").to_string();
    let verbose = options.flag("verbose");
    let list: Vec<&str> = if scenario == "all" {
        ALL_SCENARIOS.to_vec()
    } else {
        vec![scenario.as_str()]
    };
    match run(list, &scene, &report_path, verbose) {
        Ok(passed) => {
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(err) => {
            eprintln!("chappie-balance: {err}");
            ExitCode::from(1)
        }
    }
}

fn run(list: Vec<&str>, scene: &Path, report_path: &Path, verbose: bool) -> Result<bool, ControlError> {
    let config = StandingConfig::default();
    let mut scenarios = Map::new();
    let mut failed: Vec<String> = Vec::new();
    let mut total = 0usize;
    for name in &list {
        let key = scenario_key(name);
        if key == "unknown" {
            return Err(ControlError::InvalidArgument(format!(
                "unknown scenario {name:?}; expected one of: {}",
                ALL_SCENARIOS.join(", ")
            )));
        }
        let (value, passed) = run_scenario(name, scene)?;
        total += 1;
        if !passed {
            failed.push(key.to_string());
        }
        if verbose {
            println!(
                "scenario {key}: {}",
                if passed { "PASS" } else { "FAIL" }
            );
        }
        scenarios.insert(key.to_string(), value);
    }
    let report = json!({
        "phase": "phase5-balance",
        "tool": "chappie-balance",
        "scene": scene.display().to_string(),
        "mujoco_version": chappie_joint_control::ffi::MujocoSim::version(),
        "controller_configuration": {
            "posture": config.posture,
            "balance": config.balance,
            "fall_detector": config.fall,
            "contact_threshold_n": config.contact_threshold_n,
            "active_control": "posture PD + gravity compensation (MuJoCo qfrc_bias) + LIPM ankle-strategy CoP torque; optional hip strategy disabled (gains 0)",
        },
        "acceptance_thresholds": {
            "standing_max_tilt_deg": STAND_MAX_TILT_DEG,
            "weight_shift_max_tilt_deg": SHIFT_MAX_TILT_DEG,
            "disturbance_peak_tilt_deg": DISTURB_MAX_PEAK_TILT_DEG,
            "disturbance_recovery_tilt_deg": DISTURB_RECOVERY_TILT_DEG,
            "disturbance_recovery_com_speed_mps": DISTURB_RECOVERY_SPEED_MPS,
            "disturbance_max_recovery_s": DISTURB_MAX_RECOVERY_S,
            "standing_max_com_error_m": STAND_MAX_COM_ERROR_M,
            "standing_min_support_margin_m": STAND_MIN_SUPPORT_MARGIN_M,
            "standing_max_tracking_error_rad": STAND_MAX_TRACKING_ERROR_RAD,
            "standing_min_both_contact_fraction": STAND_MIN_CONTACT_FRACTION,
            "standing_min_base_height_m": STAND_MIN_BASE_HEIGHT_M,
            "passive_fall_window_s": PASSIVE_MAX_DURATION_S,
        },
        "scenarios": Value::Object(scenarios),
        "summary": {
            "total": total,
            "passed_count": total - failed.len(),
            "failed": failed,
            "passed": failed.is_empty(),
        },
    });
    if let Some(parent) = report_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ControlError::Io(format!("cannot create {}: {e}", parent.display())))?;
    }
    let text = serde_json::to_string_pretty(&report).map_err(json_err)?;
    std::fs::write(report_path, format!("{text}\n"))
        .map_err(|e| ControlError::Io(format!("cannot write {}: {e}", report_path.display())))?;
    Ok(failed_is_empty(&report))
}

fn failed_is_empty(report: &Value) -> bool {
    report
        .pointer("/summary/passed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}
