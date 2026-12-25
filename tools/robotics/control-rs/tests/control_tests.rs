//! Integration tests for the closed-loop joint control layer, running against a
//! real MuJoCo model (a small fixed-base arm with three actuated joints in a
//! non-trivial actuator order: actuator 0 -> j2, 1 -> j3, 2 -> j1).
//! The controller model lists joints in actuator order: [j2, j3, j1].

use chappie_joint_control::actuator::ActuatorMapper;
use chappie_joint_control::command::JointCommandInterface;
use chappie_joint_control::ffi::MujocoSim;
use chappie_joint_control::model::JointKind;
use chappie_joint_control::motion::{MotionLimits, MotionPrimitive};
use chappie_joint_control::robot::{Actuation, RobotConfig, RobotController};
use chappie_joint_control::safety::SafetyConfig;
use chappie_joint_control::skill::{SkillGateway, SkillRequest};
use chappie_joint_control::state_machine::MotionState;
use chappie_joint_control::ControlError;
use std::path::PathBuf;
use std::sync::OnceLock;

const FIXTURE: &str = r#"<mujoco model="control_fixture">
  <compiler angle="radian"/>
  <option timestep="0.002" gravity="0 0 0" integrator="implicitfast"/>
  <worldbody>
    <body name="b1" pos="0 0 1">
      <joint name="j1" type="hinge" axis="0 1 0" range="-1.0 1.0" damping="0.05"/>
      <geom type="capsule" fromto="0 0 0 0 0 -0.2" size="0.02" mass="0.5" contype="0" conaffinity="0"/>
      <body name="b2" pos="0 0 -0.2">
        <joint name="j2" type="hinge" axis="1 0 0" range="-0.5 0.5" damping="0.05"/>
        <geom type="capsule" fromto="0 0 0 0 0 -0.2" size="0.02" mass="0.5" contype="0" conaffinity="0"/>
        <body name="b3" pos="0 0 -0.2">
          <joint name="j3" type="slide" axis="0 0 1" range="0 0.1" damping="0.05"/>
          <geom type="box" size="0.02 0.02 0.02" mass="0.3" contype="0" conaffinity="0"/>
        </body>
      </body>
    </body>
  </worldbody>
  <actuator>
    <motor name="m2" joint="j2" ctrlrange="-100 100"/>
    <motor name="m3" joint="j3" ctrlrange="-50 50"/>
    <motor name="m1" joint="j1" ctrlrange="-2 2"/>
  </actuator>
</mujoco>
"#;

fn fixture_path() -> &'static PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::env::temp_dir().join(format!(
            "chappie-control-fixture-{}.xml",
            std::process::id()
        ));
        std::fs::write(&path, FIXTURE).expect("write fixture");
        path
    })
}

fn config(actuation: Actuation) -> RobotConfig {
    RobotConfig {
        actuation,
        safety: SafetyConfig::default(),
        default_limits: MotionLimits::default(),
    }
}

fn torque() -> RobotController {
    controller(config(Actuation::Torque { kp: 20.0, kd: 1.5 }))
}

fn controller(robot_config: RobotConfig) -> RobotController {
    let mut c = RobotController::open(fixture_path(), robot_config).expect("open fixture");
    c.set_gravity_enabled(false);
    c.set_contacts_enabled(false);
    c.hold_current().expect("hold current");
    c
}

fn index(c: &RobotController, joint: &str) -> usize {
    c.model().index_of(joint).expect("joint in model")
}

fn actuator(c: &RobotController, joint: &str) -> usize {
    c.model().joint(joint).expect("joint in model").actuator
}

fn run_until_completed(c: &mut RobotController, max_steps: usize) -> usize {
    for step in 1..=max_steps {
        let outcome = c.step().expect("step ok");
        if outcome.motion_completed {
            return step;
        }
    }
    panic!("motion did not complete within {max_steps} steps");
}

fn move_joint(
    c: &mut RobotController,
    joint: &str,
    target: f64,
    velocity: f64,
    acceleration: f64,
) -> Result<(), ControlError> {
    c.execute(MotionPrimitive::MoveJoint {
        joint: joint.to_string(),
        target,
        limits: MotionLimits {
            max_velocity: velocity,
            max_acceleration: acceleration,
        },
    })
}

fn settle(c: &mut RobotController, steps: usize) {
    for _ in 0..steps {
        c.step().expect("step ok");
    }
}

#[test]
fn model_and_actuator_mapping() {
    let sim = MujocoSim::open(fixture_path()).expect("open fixture");
    let bindings = ActuatorMapper::map(&sim).expect("map actuators");
    assert_eq!(bindings.len(), 3);
    // entries follow actuator order: actuator 0 -> j2, 1 -> j3, 2 -> j1
    let joints: Vec<&str> = bindings.iter().map(|b| b.joint_name.as_str()).collect();
    assert_eq!(joints, vec!["j2", "j3", "j1"]);
    let actuators: Vec<usize> = bindings.iter().map(|b| b.actuator).collect();
    assert_eq!(actuators, vec![0, 1, 2]);
    let names: Vec<&str> = bindings.iter().map(|b| b.actuator_name.as_str()).collect();
    assert_eq!(names, vec!["m2", "m3", "m1"]);
    assert_eq!(bindings[0].kind, JointKind::Revolute);
    assert_eq!(bindings[1].kind, JointKind::Slide);
    assert_eq!(bindings[2].kind, JointKind::Revolute);
    assert_eq!((bindings[0].lower, bindings[0].upper), (-0.5, 0.5));
    assert_eq!((bindings[1].lower, bindings[1].upper), (0.0, 0.1));
    assert_eq!((bindings[2].lower, bindings[2].upper), (-1.0, 1.0));
    assert_eq!((bindings[2].ctrl_lower, bindings[2].ctrl_upper), (-2.0, 2.0));
    assert!(bindings.iter().all(|b| b.limited && b.ctrl_limited));
    assert_ne!(bindings[0].qpos_adr, bindings[1].qpos_adr);
    // each binding points at the actuator that drives its joint
    let model_sim = MujocoSim::open(fixture_path()).expect("open fixture");
    let model = chappie_joint_control::model::RobotModel::from_sim(&model_sim).unwrap();
    for binding in &bindings {
        assert_eq!(model.joint(&binding.joint_name).unwrap().actuator, binding.actuator);
    }
    // and the joint actually driven by each actuator is the one reported
    for binding in &bindings {
        let joint_id = model_sim.joint_id(&binding.joint_name).expect("joint id");
        assert_eq!(joint_id, binding.joint_id);
    }
}

#[test]
fn valid_joint_commands_are_accepted() {
    let c = torque();
    let model = c.model();
    assert_eq!(JointCommandInterface::validate_target(model, "j1", 0.5).unwrap(), index(&c, "j1"));
    assert_eq!(JointCommandInterface::validate_target(model, "j2", -0.5).unwrap(), index(&c, "j2"));
    assert_eq!(JointCommandInterface::validate_target(model, "j3", 0.1).unwrap(), index(&c, "j3"));
    // boundary values are inside the limits
    assert!(JointCommandInterface::validate_target(model, "j1", 1.0).is_ok());
    assert!(JointCommandInterface::validate_target(model, "j1", -1.0).is_ok());
    assert!(JointCommandInterface::validate_target(model, "j3", 0.0).is_ok());
    assert!(JointCommandInterface::validate_target(model, "j1", 0.0).is_ok());
}

#[test]
fn invalid_joint_names_are_rejected() {
    let mut c = torque();
    let error = JointCommandInterface::validate_target(c.model(), "not_a_joint", 0.1).unwrap_err();
    assert!(matches!(error, ControlError::UnknownJoint(_)), "got {error:?}");
    let error = c.move_targets_immediate(&[("not_a_joint".into(), 0.1)]).unwrap_err();
    assert!(matches!(error, ControlError::UnknownJoint(_)));
    let error = move_joint(&mut c, "j9", 0.1, 0.5, 1.0).unwrap_err();
    assert!(matches!(error, ControlError::UnknownJoint(_)));
    // nothing changed in the controller
    assert_eq!(c.state(), MotionState::Holding);
    assert!(c.targets().iter().all(|t| t.abs() < 1e-12));
}

#[test]
fn out_of_range_and_non_finite_commands_are_rejected() {
    let mut c = torque();
    for (joint, value) in [("j1", 1.5), ("j1", -1.5), ("j2", 0.6), ("j3", -0.01), ("j3", 0.2)] {
        let error = JointCommandInterface::validate_target(c.model(), joint, value).unwrap_err();
        assert!(matches!(error, ControlError::OutOfRange { .. }), "{joint}={value}: {error:?}");
        let error = c.move_targets_immediate(&[(joint.to_string(), value)]).unwrap_err();
        assert!(matches!(error, ControlError::OutOfRange { .. }));
        let error = move_joint(&mut c, joint, value, 0.5, 1.0).unwrap_err();
        assert!(matches!(error, ControlError::OutOfRange { .. }));
    }
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = c.move_targets_immediate(&[("j1".into(), bad)]).unwrap_err();
        assert!(matches!(error, ControlError::NotFinite { .. }), "got {error:?}");
    }
    // a rejected batch must not partially apply
    let error = c
        .move_targets_immediate(&[("j1".into(), 0.2), ("j2".into(), 9.0)])
        .unwrap_err();
    assert!(matches!(error, ControlError::OutOfRange { .. }));
    assert!(c.targets().iter().all(|t| t.abs() < 1e-12), "targets must stay unchanged");
    assert_eq!(c.state(), MotionState::Holding);
}

#[test]
fn commands_reach_the_correct_joints_and_saturate_at_actuator_limit() {
    let mut c = torque();
    let j1 = index(&c, "j1");
    let j2 = index(&c, "j2");
    let j3 = index(&c, "j3");
    // non-trivial wiring: j1 -> actuator 2, j2 -> actuator 0, j3 -> actuator 1
    assert_eq!(actuator(&c, "j1"), 2);
    assert_eq!(actuator(&c, "j2"), 0);
    assert_eq!(actuator(&c, "j3"), 1);

    c.move_targets_immediate(&[("j1".into(), 0.3)]).expect("valid command");
    c.step().expect("step");
    let ctrl = c.sim().read_ctrl();
    assert_eq!(ctrl.len(), 3);
    // kp * 0.3 = 6.0 N*m clipped to j1's ctrlrange of 2.0, on actuator 2 only
    assert!((ctrl[2] - 2.0).abs() < 1e-12, "ctrl axis 2 = {}", ctrl[2]);
    assert!(ctrl[0].abs() < 1e-12);
    assert!(ctrl[1].abs() < 1e-12);
    assert_eq!(c.sim().read_actuator_force().len(), 3);
    // step response drives measured j1 positive, other joints stay at neutral
    settle(&mut c, 50);
    let state = c.read_state();
    assert!(state.positions[j1] > 0.05, "j1 should move, got {}", state.positions[j1]);
    assert!(state.positions[j2].abs() < 1e-3);
    assert!(state.positions[j3].abs() < 1e-3);

    // now j2 (actuator 0) negative command and j3 (actuator 1) positive command
    let mut fresh = torque();
    fresh
        .move_targets_immediate(&[("j2".into(), -0.2), ("j3".into(), 0.03)])
        .expect("valid command");
    fresh.step().expect("step");
    let ctrl = fresh.sim().read_ctrl();
    assert!(ctrl[0] < 0.0, "j2 needs negative torque, got {}", ctrl[0]);
    assert!(ctrl[1] > 0.0, "j3 needs positive force, got {}", ctrl[1]);
    assert!(ctrl[2].abs() < 1e-12);
    settle(&mut fresh, 50);
    let state = fresh.read_state();
    assert!(state.positions[index(&fresh, "j2")] < -0.02, "j2 should move");
    assert!(state.positions[index(&fresh, "j3")] > 0.002, "j3 should move");
    assert!(state.positions[index(&fresh, "j1")].abs() < 1e-3);
}

#[test]
fn position_response_and_tracking_error() {
    let mut c = torque();
    let j1 = index(&c, "j1");
    let j2 = index(&c, "j2");
    c.track_joint("j1").unwrap();
    c.move_targets_immediate(&[("j1".into(), 0.3)]).unwrap();
    assert_eq!(c.state(), MotionState::Holding);
    for _ in 0..2000 {
        c.step().unwrap();
    }
    assert_eq!(c.state(), MotionState::Holding);
    let recorder = c.telemetry().unwrap();
    let metrics = recorder.compute_metrics(0.0, 0.3, 0, 0, c.tracked_saturated_samples());
    assert_eq!(metrics.samples, 2000);
    assert_eq!(metrics.nonfinite_samples, 0);
    assert!(metrics.final_error < 0.005, "final error {}", metrics.final_error);
    assert!(metrics.settled_within_band, "metrics: {metrics:?}");
    let settling = metrics.settling_time_s.expect("settling time");
    assert!(settling > 0.0 && settling < 2.0, "settling {settling}");
    assert!(metrics.response_time_s.is_some(), "must respond");
    assert!(metrics.max_abs_velocity > 0.01, "joint must move");
    assert!(metrics.overshoot < 0.06, "overshoot {} (20% of 0.3 rad step)", metrics.overshoot);
    assert_eq!(metrics.limit_violations, 0);
    // measured position really is near the target in the simulator
    let measured = c.read_state().positions[j1];
    assert!((measured - 0.3).abs() < 0.005);

    // second joint tracks its own target independently
    c.track_joint("j2").unwrap();
    c.move_targets_immediate(&[("j2".into(), -0.2)]).unwrap();
    settle(&mut c, 2000);
    let recorder = c.telemetry().unwrap();
    let metrics = recorder.compute_metrics(0.0, -0.2, 0, 0, 0);
    assert!(metrics.final_error < 0.005, "final error {}", metrics.final_error);
    let state = c.read_state();
    assert!((state.positions[j2] + 0.2).abs() < 0.005);
    assert!((state.positions[j1] - 0.3).abs() < 0.005, "j1 must hold its target");
}

#[test]
fn velocity_monitoring_records_peak_and_limit_events() {
    let mut c = controller(RobotConfig {
        actuation: Actuation::Torque { kp: 20.0, kd: 1.5 },
        safety: SafetyConfig {
            max_joint_velocity: Some(0.01),
            ..SafetyConfig::default()
        },
        default_limits: MotionLimits::default(),
    });
    let j1 = index(&c, "j1");
    c.track_joint("j1").unwrap();
    c.move_targets_immediate(&[("j1".into(), 0.3)]).unwrap();
    let mut first_event = None;
    for _ in 0..2000 {
        let outcome = c.step().unwrap();
        if first_event.is_none() {
            first_event = outcome.velocity_event;
        }
    }
    assert!(c.velocity_peak(j1) > 0.01, "peak {}", c.velocity_peak(j1));
    assert!(c.velocity_events() > 0, "expected overspeed events");
    let event = first_event.expect("a velocity event during the step");
    assert_eq!(event.joint, "j1");
    assert!(event.velocity > event.limit);
    // reset clears peak and event counters
    c.reset().unwrap();
    assert_eq!(c.velocity_events(), 0);
    assert_eq!(c.velocity_peak(j1), 0.0);
}

#[test]
fn emergency_stop_latches_zeroes_torque_and_requires_reset() {
    let mut c = torque();
    let j1 = index(&c, "j1");
    move_joint(&mut c, "j1", 0.5, 0.5, 1.0).unwrap();
    settle(&mut c, 100);
    assert_eq!(c.state(), MotionState::Moving);
    assert!(c.targets()[j1] > 0.0);

    c.emergency_stop();
    assert!(c.is_emergency_stopped());
    assert_eq!(c.state(), MotionState::EmergencyStopped);
    assert_eq!(c.emergency_stop_count(), 1);
    assert!(c.emergency_stop_reason().unwrap().contains("emergency_stop"));
    // further commands are refused while latched
    let error = c.move_targets_immediate(&[("j1".into(), 0.2)]).unwrap_err();
    assert!(matches!(error, ControlError::EmergencyStopped), "got {error:?}");
    let error = move_joint(&mut c, "j1", 0.2, 0.5, 1.0).unwrap_err();
    assert!(matches!(error, ControlError::EmergencyStopped));
    let error = c.hold_current().unwrap_err();
    assert!(matches!(error, ControlError::EmergencyStopped));
    let error = c.execute(MotionPrimitive::StopMotion).unwrap_err();
    assert!(matches!(error, ControlError::EmergencyStopped));
    // stepping while stopped keeps commands at zero
    for _ in 0..50 {
        c.step().unwrap();
        assert!(c.sim().read_ctrl().iter().all(|v| v.abs() < 1e-12));
    }
    // the joint coasts to rest near zero (no driving torque, only damping)
    assert!(c.read_state().positions[j1].abs() < 0.05);
    // reset clears the latch and recovers control
    c.reset().unwrap();
    assert!(!c.is_emergency_stopped());
    assert_eq!(c.emergency_stop_reason(), None);
    assert_eq!(c.state(), MotionState::Idle);
    assert_eq!(c.emergency_stop_count(), 1);
    move_joint(&mut c, "j1", 0.2, 0.5, 1.0).unwrap();
    run_until_completed(&mut c, 2000);
    settle(&mut c, 1500);
    assert!((c.read_state().positions[j1] - 0.2).abs() < 0.005, "recovered tracking");
}

#[test]
fn reset_simulation_restores_neutral_state() {
    let mut c = torque();
    let j1 = index(&c, "j1");
    let j2 = index(&c, "j2");
    move_joint(&mut c, "j1", 0.4, 0.5, 1.0).unwrap();
    run_until_completed(&mut c, 3000);
    settle(&mut c, 1200);
    assert!(c.read_state().positions[j1] > 0.3);
    c.execute(MotionPrimitive::ResetSimulation).unwrap();
    assert_eq!(c.state(), MotionState::Idle);
    assert!(c.read_state().positions.iter().all(|q| q.abs() < 1e-12));
    assert!(c.targets().iter().all(|t| t.abs() < 1e-12));
    assert!(c.sim().read_ctrl().iter().all(|v| v.abs() < 1e-12));
    assert_eq!(c.limit_violations(), 0);
    assert_eq!(c.velocity_events(), 0);
    // and it can run again after reset
    c.hold_current().unwrap();
    assert_eq!(c.state(), MotionState::Holding);
    move_joint(&mut c, "j2", 0.2, 0.5, 1.0).unwrap();
    run_until_completed(&mut c, 3000);
    settle(&mut c, 1500);
    assert!((c.read_state().positions[j2] - 0.2).abs() < 0.005);
}

#[test]
fn multiple_joint_commands_move_together() {
    let mut c = torque();
    c.execute(MotionPrimitive::MoveJointGroup {
        targets: vec![("j1".into(), 0.3), ("j2".into(), -0.3), ("j3".into(), 0.05)],
        limits: MotionLimits::default(),
    })
    .unwrap();
    assert_eq!(c.state(), MotionState::Moving);
    let steps = run_until_completed(&mut c, 5000);
    assert_eq!(c.state(), MotionState::Holding);
    // j1 moves 0.3 rad: triangular at a=1 -> 2*sqrt(0.3) = 1.095 s ~ 548 steps
    assert!(steps > 500 && steps < 600, "group duration steps = {steps}");
    let j1 = index(&c, "j1");
    let j2 = index(&c, "j2");
    let j3 = index(&c, "j3");
    let elapsed = c.sim().time();
    assert!(elapsed > 1.0);
    settle(&mut c, 1500);
    let state = c.read_state();
    assert!((state.positions[j1] - 0.3).abs() < 0.005, "j1 {}", state.positions[j1]);
    assert!((state.positions[j2] + 0.3).abs() < 0.005, "j2 {}", state.positions[j2]);
    assert!((state.positions[j3] - 0.05).abs() < 0.002, "j3 {}", state.positions[j3]);
}

#[test]
fn hold_position_and_interpolate_pose_and_return_to_neutral() {
    let mut c = torque();
    let j1 = index(&c, "j1");
    let j2 = index(&c, "j2");
    let j3 = index(&c, "j3");
    // HoldPosition at an explicit target
    c.execute(MotionPrimitive::HoldPosition {
        targets: vec![("j2".into(), -0.3)],
    })
    .unwrap();
    assert_eq!(c.state(), MotionState::Holding);
    settle(&mut c, 2000);
    assert!((c.read_state().positions[j2] + 0.3).abs() < 0.005);

    // InterpolatePose: timed smooth move of j1 and j3 with monotonic setpoints
    c.execute(MotionPrimitive::InterpolatePose {
        pose: vec![("j1".into(), -0.4), ("j3".into(), 0.08)],
        duration_s: 1.6,
        limits: MotionLimits::default(),
    })
    .unwrap();
    assert_eq!(c.state(), MotionState::Moving);
    let mut prev_j3 = c.targets()[j3];
    let mut mid_checked = false;
    let mut max_j1_speed = 0.0f64;
    let mut steps_to_finish = 0usize;
    let dt = c.sim().timestep();
    for step in 1..=2000 {
        let before_target = c.targets()[j1];
        let outcome = c.step().unwrap();
        let now_j1 = c.targets()[j1];
        let now_j3 = c.targets()[j3];
        assert!(now_j1 <= before_target + 1e-12, "j1 target must move monotonically down");
        assert!(now_j3 >= prev_j3 - 1e-12, "j3 target must move monotonically up");
        max_j1_speed = max_j1_speed.max((now_j1 - before_target).abs() / dt);
        if now_j1 < -0.01 && now_j1 > -0.39 && !mid_checked {
            mid_checked = true;
            assert!(now_j1 > -0.4 && now_j1 < 0.0, "setpoint is interpolated: {now_j1}");
            assert!(now_j3 > 0.0 && now_j3 < 0.08, "setpoint is interpolated: {now_j3}");
        }
        prev_j3 = now_j3;
        if outcome.motion_completed {
            steps_to_finish = step;
            break;
        }
    }
    assert!(mid_checked, "never observed an intermediate setpoint");
    assert!((800..=801).contains(&steps_to_finish), "1.6 s at 2 ms timestep, got {steps_to_finish}");
    assert!(max_j1_speed <= 0.5 + 1e-6, "max speed {max_j1_speed}");
    assert_eq!(c.state(), MotionState::Holding);
    settle(&mut c, 1800);
    let state = c.read_state();
    assert!((state.positions[j1] + 0.4).abs() < 0.005, "j1 {}", state.positions[j1]);
    assert!((state.positions[j3] - 0.08).abs() < 0.002, "j3 {}", state.positions[j3]);

    // ReturnToNeutral brings every joint home
    c.execute(MotionPrimitive::ReturnToNeutral {
        limits: MotionLimits::default(),
    })
    .unwrap();
    run_until_completed(&mut c, 4000);
    settle(&mut c, 1800);
    let state = c.read_state();
    assert!(state.positions.iter().all(|q| q.abs() < 0.005), "positions {:?}", state.positions);
}

#[test]
fn stop_motion_aborts_active_motion_and_holds() {
    let mut c = torque();
    let j1 = index(&c, "j1");
    move_joint(&mut c, "j1", 0.8, 0.5, 1.0).unwrap();
    settle(&mut c, 120);
    assert_eq!(c.state(), MotionState::Moving);
    let target_before = c.targets()[j1];
    assert!(target_before.abs() > 0.0);
    c.execute(MotionPrimitive::StopMotion).unwrap();
    assert_eq!(c.state(), MotionState::Holding);
    let held = c.targets().to_vec();
    assert_eq!(held[j1], c.read_state().positions[j1], "holds the measured position");
    settle(&mut c, 300);
    // target stays put after the stop (no residual trajectory)
    assert_eq!(c.targets()[j1], held[j1]);
    assert!(c.read_state().positions[j1] < 0.8, "did not reach the aborted target");
    // a new command works after the stop
    move_joint(&mut c, "j1", 0.2, 0.5, 1.0).unwrap();
    run_until_completed(&mut c, 4000);
    settle(&mut c, 1500);
    assert!((c.read_state().positions[j1] - 0.2).abs() < 0.005);
}

#[test]
fn instability_fault_stops_control_and_reset_recovers() {
    let mut c = controller(RobotConfig {
        actuation: Actuation::Torque { kp: 20.0, kd: 1.5 },
        safety: SafetyConfig {
            max_abs_state: 1e-7,
            ..SafetyConfig::default()
        },
        default_limits: MotionLimits::default(),
    });
    c.move_targets_immediate(&[("j1".into(), 0.3)]).unwrap();
    let mut fault = None;
    for _ in 0..50 {
        match c.step() {
            Ok(_) => {}
            Err(error) => {
                fault = Some(error);
                break;
            }
        }
    }
    let fault = fault.expect("instability fault must trigger");
    assert!(matches!(fault, ControlError::Instability(_)), "got {fault:?}");
    assert_eq!(c.state(), MotionState::Fault);
    assert!(c.is_emergency_stopped());
    assert!(
        c.emergency_stop_reason().unwrap().to_ascii_lowercase().contains("instability"),
        "reason: {:?}",
        c.emergency_stop_reason()
    );
    // while faulted, new commands are refused and step keeps commands at zero
    assert!(c.move_targets_immediate(&[("j1".into(), 0.1)]).is_err());
    c.step().unwrap();
    assert!(c.sim().read_ctrl().iter().all(|v| v.abs() < 1e-12));
    // reset clears the fault
    c.reset().unwrap();
    assert_eq!(c.state(), MotionState::Idle);
    assert!(!c.is_emergency_stopped());
}

#[test]
fn validated_skill_gateway_enforces_validation_and_limits() {
    let mut c = torque();
    let j1 = index(&c, "j1");
    let defaults = c.config().default_limits;

    // valid skill passes through the gateway and moves the joint
    let validated = SkillGateway::parse_and_validate(
        c.model(),
        r#"{"skill":"move_joint","joint":"j1","target":0.2,"max_velocity":0.3,"max_acceleration":0.8}"#,
        &defaults,
    )
    .expect("valid skill");
    match &validated.primitive {
        MotionPrimitive::MoveJoint { joint, target, limits } => {
            assert_eq!(joint, "j1");
            assert_eq!(*target, 0.2);
            assert_eq!(limits.max_velocity, 0.3);
            assert_eq!(limits.max_acceleration, 0.8);
        }
        other => panic!("unexpected primitive {other:?}"),
    }
    c.execute(validated.primitive).unwrap();
    run_until_completed(&mut c, 4000);
    settle(&mut c, 1500);
    assert!((c.read_state().positions[j1] - 0.2).abs() < 0.005);

    // unknown joint
    let error = SkillGateway::parse_and_validate(
        c.model(),
        r#"{"skill":"move_joint","joint":"elbow","target":0.1}"#,
        &defaults,
    )
    .unwrap_err();
    assert!(matches!(error, ControlError::UnknownJoint(_)), "got {error:?}");

    // out-of-range target
    let error = SkillGateway::parse_and_validate(
        c.model(),
        r#"{"skill":"move_joint","joint":"j1","target":2.0}"#,
        &defaults,
    )
    .unwrap_err();
    assert!(matches!(error, ControlError::OutOfRange { .. }), "got {error:?}");

    // skill may not loosen the controller's velocity or acceleration limits
    for json in [
        r#"{"skill":"move_joint","joint":"j1","target":0.1,"max_velocity":5.0}"#,
        r#"{"skill":"move_joint","joint":"j1","target":0.1,"max_acceleration":50.0}"#,
        r#"{"skill":"move_joint","joint":"j1","target":0.1,"max_velocity":0.0}"#,
        r#"{"skill":"move_joint","joint":"j1","target":0.1,"max_velocity":-1.0}"#,
    ] {
        let error = SkillGateway::parse_and_validate(c.model(), json, &defaults).unwrap_err();
        assert!(matches!(error, ControlError::InvalidArgument(_)), "{json}: {error:?}");
    }

    // move_joint_group with one bad joint rejects the whole group
    let error = SkillGateway::parse_and_validate(
        c.model(),
        r#"{"skill":"move_joint_group","targets":{"j1":0.1,"j3":0.5}}"#,
        &defaults,
    )
    .unwrap_err();
    assert!(matches!(error, ControlError::OutOfRange { .. }), "got {error:?}");

    // interpolate_pose with a duration shorter than the limits allow is
    // refused when the controller tries to plan the motion from the measured pose
    let validated = SkillGateway::parse_and_validate(
        c.model(),
        r#"{"skill":"interpolate_pose","pose":{"j1":0.5},"duration_s":0.01}"#,
        &defaults,
    )
    .expect("gateway validates targets and limits; duration is checked at planning");
    let error = c.execute(validated.primitive).unwrap_err();
    assert!(matches!(error, ControlError::InvalidArgument(_)), "got {error:?}");
    assert_eq!(c.state(), MotionState::Holding);

    // malformed JSON and missing fields are rejected
    for bad in [
        "not json",
        r#"{"skill":"teleport","joint":"j1","target":0.1}"#,
        r#"{"skill":"move_joint","joint":"j1"}"#,
        r#"{"skill":"hold_position","targets":{"j1":"high"}}"#,
    ] {
        let error = SkillGateway::parse_and_validate(c.model(), bad, &defaults).unwrap_err();
        assert!(matches!(error, ControlError::InvalidArgument(_)), "{bad}: {error:?}");
    }

    // a rejected skill never reaches the controller
    let request: SkillRequest =
        serde_json::from_str(r#"{"skill":"move_joint","joint":"j1","target":9.0}"#).unwrap();
    let error = c.execute_skill(request).unwrap_err();
    assert!(matches!(error, ControlError::OutOfRange { .. }));
    assert_eq!(c.state(), MotionState::Holding);
    assert!((c.targets()[j1] - 0.2).abs() < 1e-12, "target unchanged");
}
