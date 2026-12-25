//! Validated skill runner:
//! AI agent / task planner JSON -> SkillGateway validation -> RobotController
//! -> MuJoCo -> sensor feedback -> telemetry.
//!
//! Example:
//!   chappie-joint-ctl --mjcf robot-motor-fixed.xml \
//!     --skills '[{"skill":"move_joint","joint":"L_elbow_roll_joint","target":-0.05}]'

use chappie_joint_control::motion::MotionLimits;
use chappie_joint_control::robot::{Actuation, RobotConfig, RobotController};
use chappie_joint_control::safety::SafetyConfig;
use chappie_joint_control::skill::SkillGateway;
use chappie_joint_control::state_machine::MotionState;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;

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
            Some(raw) => raw.parse::<f64>().map_err(|_| format!("--{key} must be a number")),
        }
    }
    fn uint(&self, key: &str, default: usize) -> Result<usize, String> {
        match self.value(key) {
            None => Ok(default),
            Some(raw) => raw.parse::<usize>().map_err(|_| format!("--{key} must be an integer")),
        }
    }
    fn on_off(&self, key: &str, default: bool) -> Result<bool, String> {
        match self.value(key) {
            None => Ok(default),
            Some("on") => Ok(true),
            Some("off") => Ok(false),
            Some(other) => Err(format!("--{key} must be on or off, got {other}")),
        }
    }
}

fn mentioned_joints(value: &Value) -> Vec<String> {
    let mut joints = Vec::new();
    match value.get("skill").and_then(|s| s.as_str()) {
        Some("move_joint") => {
            if let Some(joint) = value.get("joint").and_then(|j| j.as_str()) {
                joints.push(joint.to_string());
            }
        }
        Some("move_joint_group") => {
            if let Some(map) = value.get("targets").and_then(|t| t.as_object()) {
                joints.extend(map.keys().cloned());
            }
        }
        Some("interpolate_pose") => {
            if let Some(map) = value.get("pose").and_then(|t| t.as_object()) {
                joints.extend(map.keys().cloned());
            }
        }
        Some("hold_position") => {
            if let Some(map) = value.get("targets").and_then(|t| t.as_object()) {
                joints.extend(map.keys().cloned());
            }
        }
        _ => {}
    }
    joints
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
    let mjcf = options.value("mjcf").ok_or("--mjcf PATH is required")?;
    let actuation = match options.value("actuator").unwrap_or("torque") {
        "torque" => Actuation::Torque {
            kp: options.float("kp", 4.0)?,
            kd: options.float("kd", 0.6)?,
        },
        "position" => Actuation::Position,
        other => return Err(format!("--actuator must be torque or position, got {other}")),
    };
    let steps = options.uint("steps", 2000)?;
    let gravity = options.on_off("gravity", false)?;
    let contacts = options.on_off("contacts", false)?;
    let skills_raw = match (options.value("skills"), options.value("skills-file")) {
        (Some(raw), _) => raw.to_string(),
        (None, Some(path)) => std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read skills file {path}: {e}"))?,
        (None, None) => return Err("provide --skills JSON or --skills-file PATH".into()),
    };
    let document: Value = serde_json::from_str(&skills_raw)
        .map_err(|e| format!("invalid skills JSON: {e}"))?;
    let requests: Vec<Value> = match document {
        Value::Array(items) => items,
        other => vec![other],
    };
    if requests.is_empty() {
        return Err("no skill requests given".into());
    }

    let config = RobotConfig {
        actuation,
        safety: SafetyConfig::default(),
        default_limits: MotionLimits::default(),
    };
    let mut controller = RobotController::open(&PathBuf::from(mjcf), config)
        .map_err(|e| format!("cannot open model {mjcf}: {e}"))?;
    controller.set_gravity_enabled(gravity);
    controller.set_contacts_enabled(contacts);
    let defaults = controller.config().default_limits;
    let tracked = options.value("track").map(|s| s.to_string());
    if let Some(joint) = &tracked {
        controller
            .track_joint(joint)
            .map_err(|e| format!("track joint failed: {e}"))?;
    }

    let mut results = Vec::new();
    let mut all_ok = true;
    for (index, request) in requests.iter().enumerate() {
        let joints = mentioned_joints(request);
        let skill_name = request
            .get("skill")
            .and_then(|s| s.as_str())
            .unwrap_or("<missing>")
            .to_string();
        let request_json = serde_json::to_string(request).map_err(|e| e.to_string())?;
        let outcome = match SkillGateway::parse_and_validate(controller.model(), &request_json, &defaults) {
            Err(error) => {
                all_ok = false;
                json!({"index": index, "skill": skill_name, "status": "rejected", "error": error.to_string()})
            }
            Ok(validated) => match controller.execute(validated.primitive) {
                Err(error) => {
                    all_ok = false;
                    json!({"index": index, "skill": skill_name, "status": "rejected", "error": error.to_string()})
                }
                Ok(()) => {
                    let mut steps_run = 0usize;
                    let mut step_error: Option<String> = None;
                    let mut completed = false;
                    for _ in 0..steps {
                        match controller.step() {
                            Ok(step) => {
                                steps_run += 1;
                                if step.motion_completed {
                                    completed = true;
                                }
                            }
                            Err(error) => {
                                step_error = Some(error.to_string());
                                break;
                            }
                        }
                    }
                    if step_error.is_some() {
                        all_ok = false;
                    }
                    let state = controller.read_state();
                    let mut measured = serde_json::Map::new();
                    for joint in &joints {
                        if let Some(joint_index) = controller.model().index_of(joint) {
                            measured.insert(
                                joint.clone(),
                                json!({
                                    "measured": state.positions[joint_index],
                                    "target": controller.targets()[joint_index],
                                    "velocity": state.velocities[joint_index],
                                }),
                            );
                        }
                    }
                    json!({
                        "index": index,
                        "skill": skill_name,
                        "status": if step_error.is_some() { "error" } else { "ok" },
                        "error": step_error,
                        "validated_targets": validated.validated_targets,
                        "steps_run": steps_run,
                        "motion_completed": completed,
                        "motion_state": controller.state().as_str(),
                        "joints": measured,
                    })
                }
            },
        };
        results.push(outcome);
    }

    let telemetry = tracked.as_ref().map(|joint| {
        let recorder = controller.telemetry().expect("tracked telemetry");
        json!({
            "joint": joint,
            "samples": recorder.len(),
            "last_sample": recorder.samples.last(),
            "note": "feedback recorded every control tick; use chappie-joint-bench for step-response metrics"
        })
    });
    let report = json!({
        "format": "chappie.skill_run/v1",
        "flow": "skill JSON -> SkillGateway -> RobotController -> MuJoCo -> sensor feedback -> telemetry",
        "mujoco_version": chappie_joint_control::ffi::MujocoSim::version(),
        "model": mjcf,
        "conditions": {"gravity_enabled": gravity, "contacts_enabled": contacts, "steps_per_skill": steps},
        "joint_count": controller.model().len(),
        "results": results,
        "final_state": controller.state().as_str(),
        "emergency_stop_reason": controller.emergency_stop_reason(),
        "limit_violations": controller.limit_violations(),
        "telemetry": telemetry,
        "passed": all_ok && controller.state() != MotionState::EmergencyStopped && controller.state() != MotionState::Fault,
    });
    if let Some(path) = options.value("report") {
        let path = PathBuf::from(path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
            }
        }
        std::fs::write(&path, format!("{}\n", serde_json::to_string_pretty(&report).unwrap()))
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    let passed = report["passed"].as_bool().unwrap_or(false);
    println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    Ok(passed)
}
