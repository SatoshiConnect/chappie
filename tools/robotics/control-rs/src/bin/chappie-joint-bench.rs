//! Joint performance benchmark for the Walker S2 reference model.
//!
//! Compares the Rust PD torque controller (motor-actuated fixed-base MJCF)
//! against MuJoCo's built-in position actuators (kp = 1.0 wiring-test MJCF)
//! on a step response of representative joints.
//!
//! Bench conditions: fixed base, gravity and contacts configurable (defaults:
//! gravity off, contacts off) so that the measurement isolates joint tracking.
//! This is NOT a balance, contact or walking test.

use chappie_joint_control::model::JointKind;
use chappie_joint_control::motion::MotionLimits;
use chappie_joint_control::robot::{Actuation, RobotConfig, RobotController};
use chappie_joint_control::safety::SafetyConfig;
use chappie_joint_control::telemetry::{repeatability, TelemetrySample, TrialMetrics};
use chappie_joint_control::ControlError;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;

const DEFAULT_JOINTS: &[&str] = &[
    "L_elbow_roll_joint",
    "R_elbow_roll_joint",
    "L_shoulder_pitch_joint",
    "R_shoulder_pitch_joint",
    "L_knee_pitch_joint",
    "R_knee_pitch_joint",
    "L_ankle_pitch_joint",
    "R_ankle_pitch_joint",
    "left_R_gripper_joint",
    "left_L_gripper_joint",
    "right_R_gripper_joint",
    "right_L_gripper_joint",
];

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

    fn float(&self, key: &str, default: f64) -> Result<f64, String> {
        match self.value(key) {
            None => Ok(default),
            Some(raw) => raw
                .parse::<f64>()
                .map_err(|_| format!("--{key} must be a number, got {raw:?}")),
        }
    }

    fn uint(&self, key: &str, default: usize) -> Result<usize, String> {
        match self.value(key) {
            None => Ok(default),
            Some(raw) => raw
                .parse::<usize>()
                .map_err(|_| format!("--{key} must be a non-negative integer, got {raw:?}")),
        }
    }

    fn on_off(&self, key: &str, default: bool) -> Result<bool, String> {
        match self.value(key) {
            None => Ok(default),
            Some("on") => Ok(true),
            Some("off") => Ok(false),
            Some(other) => Err(format!("--{key} must be on or off, got {other:?}")),
        }
    }
}

fn choose_target(
    kind: JointKind,
    limited: bool,
    lower: f64,
    upper: f64,
    initial: f64,
    offset_hinge: f64,
    offset_slide: f64,
) -> Result<f64, String> {
    let magnitude = match kind {
        JointKind::Revolute => offset_hinge,
        JointKind::Slide => offset_slide,
    };
    if !magnitude.is_finite() || magnitude <= 0.0 {
        return Err("step offset must be finite and positive".into());
    }
    let mut target = initial + magnitude;
    if limited {
        let room_up = upper - initial;
        let room_down = initial - lower;
        let direction = if room_up >= room_down { 1.0 } else { -1.0 };
        let room = if direction > 0.0 { room_up } else { room_down };
        if room <= 1e-6 {
            return Err(format!("joint has no room to move from {initial}"));
        }
        target = initial + direction * magnitude.min(room - 1e-4);
        target = target.clamp(lower + 1e-6, upper - 1e-6);
    }
    if (target - initial).abs() < 1e-9 {
        return Err("target coincides with the initial position".into());
    }
    Ok(target)
}

struct JointTrials {
    metrics: Vec<TrialMetrics>,
    repeatability: chappie_joint_control::telemetry::Repeatability,
    trajectory: Vec<TelemetrySample>,
}

fn run_trials(
    controller: &mut RobotController,
    joint: &str,
    target: f64,
    initial: f64,
    steps: usize,
    repeats: usize,
) -> Result<JointTrials, ControlError> {
    let mut metrics = Vec::new();
    let mut finals = Vec::new();
    let mut errors = Vec::new();
    let mut trajectory = Vec::new();
    for _ in 0..repeats {
        controller.reset()?;
        controller.track_joint(joint)?;
        controller.hold_current()?;
        let saturated_before = controller.tracked_saturated_samples();
        let violations_before = controller.limit_violations();
        let velocity_before = controller.velocity_events();
        controller.move_targets_immediate(&[(joint.to_string(), target)])?;
        for _ in 0..steps {
            match controller.step() {
                Ok(_) => {}
                Err(ControlError::Instability(message)) => {
                    eprintln!("instability during {joint}: {message}");
                    break;
                }
                Err(other) => {
                    eprintln!("step error during {joint}: {other}");
                    break;
                }
            }
        }
        let saturated = controller.tracked_saturated_samples() - saturated_before;
        let violations = controller.limit_violations() - violations_before;
        let velocity = controller.velocity_events() - velocity_before;
        let recorder = controller.telemetry().expect("telemetry tracked");
        let m = recorder.compute_metrics(initial, target, violations, velocity, saturated);
        finals.push(m.final_position);
        errors.push(m.final_error);
        trajectory = recorder.samples.clone();
        metrics.push(m);
    }
    Ok(JointTrials {
        repeatability: repeatability(&finals, &errors),
        metrics,
        trajectory,
    })
}

fn dedupe(messages: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for message in messages {
        if !out.contains(&message) {
            out.push(message);
        }
    }
    out
}

fn evaluate(
    kind: JointKind,
    step: f64,
    metrics: &[TrialMetrics],
    rep: &chappie_joint_control::telemetry::Repeatability,
    limits: &Value,
) -> Vec<String> {
    let err_limit = match kind {
        JointKind::Revolute => limits["final_error_max_revolute"].as_f64().unwrap(),
        JointKind::Slide => limits["final_error_max_slide"].as_f64().unwrap(),
    };
    let settle_max = limits["settling_time_max_s"].as_f64().unwrap();
    let overshoot_max = limits["overshoot_max_fraction_of_step"].as_f64().unwrap();
    let response_max = limits["response_time_max_s"].as_f64().unwrap();
    let std_max = limits["repeatability_std_dev_max"].as_f64().unwrap();
    let mut failures = Vec::new();
    for m in metrics {
        if !(m.final_error <= err_limit) {
            failures.push(format!("final_error {:.5} > {:.5}", m.final_error, err_limit));
        }
        match m.settling_time_s {
            Some(t) if t <= settle_max + 1e-9 => {}
            Some(t) => failures.push(format!("settling_time {t:.3} s > {settle_max:.3} s")),
            None => failures.push("not settled within the error band".into()),
        }
        if m.overshoot > overshoot_max * step + 1e-12 {
            failures.push(format!(
                "overshoot {:.5} > {:.5} (50% of step)",
                m.overshoot,
                overshoot_max * step
            ));
        }
        match m.response_time_s {
            Some(t) if t <= response_max + 1e-9 => {}
            Some(t) => failures.push(format!("response_time {t:.3} s > {response_max:.3} s")),
            None => failures.push("no measurable response".into()),
        }
        if m.limit_violations > 0 {
            failures.push(format!("{} joint-limit violations", m.limit_violations));
        }
        if m.nonfinite_samples > 0 {
            failures.push(format!("{} non-finite samples", m.nonfinite_samples));
        }
        if m.saturated_samples > 0 {
            failures.push(format!("{} saturated samples", m.saturated_samples));
        }
    }
    if !(rep.std_dev_final_position <= std_max) {
        failures.push(format!(
            "repeatability std-dev {:.3e} > {std_max:e}",
            rep.std_dev_final_position
        ));
    }
    if !(rep.range_final_error <= std_max) {
        failures.push(format!(
            "repeatability error range {:.3e} > {std_max:e}",
            rep.range_final_error
        ));
    }
    dedupe(failures)
}

fn worst_metrics(metrics: &[TrialMetrics]) -> Value {
    let worst = |f: &dyn Fn(&TrialMetrics) -> f64| {
        metrics
            .iter()
            .map(f)
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let settling = if metrics.iter().any(|m| m.settling_time_s.is_none()) {
        Value::Null
    } else {
        json!(worst(&|m| m.settling_time_s.unwrap_or(f64::INFINITY)))
    };
    let response = if metrics.iter().any(|m| m.response_time_s.is_none()) {
        Value::Null
    } else {
        json!(worst(&|m| m.response_time_s.unwrap_or(f64::INFINITY)))
    };
    json!({
        "final_error": worst(&|m| m.final_error),
        "overshoot": worst(&|m| m.overshoot),
        "rms_error": worst(&|m| m.rms_error),
        "settling_time_s": settling,
        "response_time_s": response,
        "max_abs_velocity": worst(&|m| m.max_abs_velocity),
    })
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => {
            eprintln!("FAIL: {message}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<bool, String> {
    let options = Options::parse()?;
    let torque_model = options
        .value("mjcf-torque")
        .ok_or("--mjcf-torque PATH is required (fixed-base motor-actuated MJCF)")?;
    let position_model = options
        .value("mjcf-position")
        .ok_or("--mjcf-position PATH is required (fixed-base position-actuated MJCF)")?;
    let steps = options.uint("steps", 2000)?;
    let repeats = options.uint("repeats", 3)?;
    let kp = options.float("kp", 4.0)?;
    let kd = options.float("kd", 0.6)?;
    let offset_hinge = options.float("offset-hinge", 0.05)?;
    let offset_slide = options.float("offset-slide", 0.01)?;
    let gravity = options.on_off("gravity", false)?;
    let contacts = options.on_off("contacts", false)?;
    let report_path = options.value("report").map(PathBuf::from);
    let trajectory_path = options.value("trajectory").map(PathBuf::from);
    if steps == 0 || repeats == 0 {
        return Err("--steps and --repeats must be positive".into());
    }
    let joints: Vec<String> = match options.value("joints") {
        Some(raw) => raw
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        None => DEFAULT_JOINTS.iter().map(|s| s.to_string()).collect(),
    };
    if joints.is_empty() {
        return Err("no joints selected".into());
    }

    let limits_json = json!({
        "final_error_max_revolute": 0.01,
        "final_error_max_slide": 0.001,
        "settling_time_max_s": 4.0,
        "settling_band": "max(0.05 * |step|, 0.001) in the joint unit (5% settling band)",
        "overshoot_max_fraction_of_step": 0.5,
        "response_time_max_s": 0.1,
        "limit_violations_max": 0,
        "nonfinite_samples_max": 0,
        "saturated_samples_max": 0,
        "repeatability_std_dev_max": 1e-9,
        "note": "engineering acceptance limits for this bench (step response, fixed base, gravity/contacts off by default); not manufacturer specifications"
    });

    let base_config = RobotConfig {
        actuation: Actuation::Torque { kp, kd },
        safety: SafetyConfig::default(),
        default_limits: MotionLimits::default(),
    };
    let mut torque_controller = RobotController::open(&PathBuf::from(torque_model), base_config.clone())
        .map_err(|e| format!("cannot open torque model {torque_model}: {e}"))?;
    torque_controller.set_gravity_enabled(gravity);
    torque_controller.set_contacts_enabled(contacts);
    let dt = torque_controller.sim().timestep();

    let mut position_controller = RobotController::open(
        &PathBuf::from(position_model),
        RobotConfig {
            actuation: Actuation::Position,
            ..base_config
        },
    )
    .map_err(|e| format!("cannot open position model {position_model}: {e}"))?;
    position_controller.set_gravity_enabled(gravity);
    position_controller.set_contacts_enabled(contacts);

    let mut torque_report = serde_json::Map::new();
    let mut position_report = serde_json::Map::new();
    let mut comparison = Vec::new();
    let mut trajectory_json = serde_json::Map::new();
    let mut passed_joints = 0usize;
    let mut torque_worse_or_position_not_settled = 0usize;

    for joint in &joints {
        let spec = torque_controller
            .model()
            .joint(joint)
            .map_err(|e| format!("{e}"))?
            .clone();
        let initial = torque_controller.neutral_positions()[torque_controller
            .model()
            .index_of(joint)
            .unwrap()];
        let target = choose_target(
            spec.kind,
            spec.limited,
            spec.lower,
            spec.upper,
            initial,
            offset_hinge,
            offset_slide,
        )
        .map_err(|e| format!("{joint}: {e}"))?;
        let step = (target - initial).abs();

        let torque_trials = run_trials(&mut torque_controller, joint, target, initial, steps, repeats)
            .map_err(|e| format!("{joint} torque trial failed: {e}"))?;
        let position_trials =
            run_trials(&mut position_controller, joint, target, initial, steps, 1)
                .map_err(|e| format!("{joint} position trial failed: {e}"))?;

        let failures = evaluate(
            spec.kind,
            step,
            &torque_trials.metrics,
            &torque_trials.repeatability,
            &limits_json,
        );
        let passed = failures.is_empty();
        if passed {
            passed_joints += 1;
        }
        let torque_worst = worst_metrics(&torque_trials.metrics);
        let position_worst = worst_metrics(&position_trials.metrics);
        let torque_final_error = torque_worst["final_error"].as_f64().unwrap_or(f64::NAN);
        let position_final_error = position_worst["final_error"].as_f64().unwrap_or(f64::NAN);
        if torque_final_error > position_final_error {
            torque_worse_or_position_not_settled += 1;
        }
        comparison.push(json!({
            "joint": joint,
            "unit": spec.kind.unit(),
            "step": step,
            "target": target,
            "torque_final_error": torque_final_error,
            "position_final_error": position_final_error,
            "torque_settling_time_s": torque_worst["settling_time_s"],
            "position_settling_time_s": position_worst["settling_time_s"],
            "torque_overshoot": torque_worst["overshoot"],
            "position_overshoot": position_worst["overshoot"],
            "torque_smaller_final_error": torque_final_error <= position_final_error + 1e-12,
        }));
        torque_report.insert(
            joint.clone(),
            json!({
                "unit": spec.kind.unit(),
                "initial": initial,
                "target": target,
                "step": step,
                "actuator": spec.actuator,
                "actuator_range": [spec.ctrl_lower, spec.ctrl_upper],
                "joint_limits": if spec.limited { json!([spec.lower, spec.upper]) } else { Value::Null },
                "passed": passed,
                "failures": failures,
                "worst": torque_worst,
                "repeatability": torque_trials.repeatability,
                "repeats": torque_trials.metrics,
            }),
        );
        position_report.insert(
            joint.clone(),
            json!({
                "unit": spec.kind.unit(),
                "initial": initial,
                "target": target,
                "step": step,
                "worst": position_worst,
                "metrics": position_trials.metrics,
            }),
        );
        trajectory_json.insert(joint.clone(), json!(torque_trials.trajectory));
    }

    let total = joints.len();
    let torque_passed = passed_joints == total;
    let report = json!({
        "format": "chappie.joint_bench/v1",
        "mujoco_version": chappie_joint_control::ffi::MujocoSim::version(),
        "torque_model": torque_model,
        "position_model": position_model,
        "controller": {"type": "rust_pd_torque", "kp": kp, "kd": kd, "law": "u = kp*(target - q) - kd*qdot, clipped to actuator ctrlrange"},
        "baseline": {"type": "mujoco_position_actuator", "kp": 1.0, "note": "derived MJCF position actuator with wiring-test gain kp=1.0; no tuning"},
        "conditions": {
            "fixed_base": true,
            "gravity_enabled": gravity,
            "contacts_enabled": contacts,
            "timestep_s": dt,
            "steps": steps,
            "duration_s": steps as f64 * dt,
            "repeats": repeats,
            "offset_hinge": offset_hinge,
            "offset_slide": offset_slide,
            "note": "joint-isolation bench: base welded to world; gravity and contacts are disabled by default so the measurement isolates joint tracking. Balance and contact behaviour are NOT validated."
        },
        "thresholds": limits_json,
        "torque_controller": {
            "passed": torque_passed,
            "passed_joints": passed_joints,
            "total_joints": total,
            "worst": worst_metrics(
                &joints
                    .iter()
                    .filter_map(|joint| {
                        let entries = torque_report.get(joint)?["repeats"].as_array()?;
                        Some(entries.clone())
                    })
                    .flatten()
                    .filter_map(|value| serde_json::from_value::<TrialMetrics>(value).ok())
                    .collect::<Vec<_>>()
            ),
            "joints": Value::Object(torque_report),
        },
        "position_actuator_baseline": {
            "note": "MuJoCo position actuator kp=1.0, same conditions; run once per joint",
            "joints": Value::Object(position_report),
        },
        "comparison": {
            "joints": comparison,
            "torque_not_better_joint_count": torque_worse_or_position_not_settled,
        },
        "passed": torque_passed,
    });

    if let Some(path) = &report_path {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
            }
        }
        let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        std::fs::write(path, format!("{text}\n"))
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    if let Some(path) = &trajectory_path {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
            }
        }
        let document = json!({
            "format": "chappie.joint_trajectory/v1",
            "note": "complete recorded trajectory (every control tick at timestep_s) for the last repeat of each joint; torque controller",
            "timestep_s": dt,
            "joints": Value::Object(trajectory_json),
        });
        let text = serde_json::to_string(&document).map_err(|e| e.to_string())?;
        std::fs::write(path, format!("{text}\n"))
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }

    let summary = json!({
        "format": "chappie.joint_bench/v1",
        "passed": torque_passed,
        "passed_joints": passed_joints,
        "total_joints": total,
        "mujoco_version": report["mujoco_version"],
        "conditions": report["conditions"],
        "report": report_path.as_ref().map(|p| p.display().to_string()),
    });
    println!("{}", serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?);
    Ok(torque_passed)
}
