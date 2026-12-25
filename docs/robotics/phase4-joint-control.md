# CHAPPIE Phase 4 — closed-loop joint control and digital body control

Reference robot: UBTECH Walker S2 EDU Gripper (derived MJCF, not redistributed).
Simulation engine: MuJoCo (validated on 3.12.0 locally; CI installs the current
`mujoco` Python wheel). Control language: Rust (crate `chappie-joint-control` in
`tools/robotics/control-rs`).

This phase validates **single-joint tracking on a fixed-base robot with gravity
and contacts disabled**. It does not validate balance, contact, standing or
walking. No physical robot is controlled.

## 1. Control architecture

```
AI agent / task planner JSON
        │
        ▼  SkillGateway (src/skill.rs)
Validated skill (joint names, finiteness, joint limits, motion limits)
        │
        ▼  RobotController (src/robot.rs)
JointCommandInterface → validation
PositionController    → bounded torque command  (or position setpoint)
MujocoSim             → mj_step (C shim, dlopen libmujoco)
JointStateReader      → measured q, qdot, actuator force
JointLimitGuard / VelocityMonitor / instability check / EmergencyStop
TelemetryRecorder     → sample per control tick + metrics
```

| Module | File | Responsibility |
|---|---|---|
| JointStateReader | `src/feedback.rs` | Read `qpos`, `qvel`, actuator force in model order |
| JointCommandInterface | `src/command.rs`, `src/error.rs` | Reject unknown joint names, non-finite values, out-of-range targets; all-or-nothing batches |
| PositionController | `src/controller.rs` | `u = kp·(target − q) − kd·q̇`, clipped to the actuator `ctrlrange` |
| VelocityMonitor | `src/safety.rs` | Per-joint peak velocity and optional overspeed events |
| JointLimitGuard | `src/safety.rs` | Counts measured positions outside joint limits (tolerance 1e-3) |
| ActuatorMapper | `src/actuator.rs` | Maps actuators to joints, limits and actuator ranges (actuator order) |
| MotionStateMachine | `src/state_machine.rs` | Idle, Holding, Moving, Stopping, EmergencyStopped, Fault; E-stop/fault need Reset |
| EmergencyStop | `src/safety.rs` | Latched stop: zero torque (or measured-position hold), refuses new commands until Reset |
| SimulationReset | `RobotController::reset` | Resets MuJoCo state, targets, telemetry counters, safety latches |
| TelemetryRecorder | `src/telemetry.rs` | Per-tick `(time, position, velocity, target, command)`, metrics, repeatability |
| Motion primitives | `src/motion.rs`, `src/robot.rs` | HoldPosition, MoveJoint, MoveJointGroup, InterpolatePose, ReturnToNeutral, StopMotion, ResetSimulation with trapezoidal v/a limits |
| FFI | `src/ffi.rs`, `csrc/chappie_ctrl.c`, `build.rs` | `dlopen` libmujoco at runtime; compile-time default path from MuJoCo headers |

### Control loop (one tick, `RobotController::step`)

1. Read state (position, velocity, actuator force).
2. Instability check (non-finite or `|state| > max_abs_state`) → latch E-stop, Fault, return error.
3. Advance the active trajectory setpoint, if any.
4. If stopped/faulted: command zero torque (or hold measured position for position actuators).
   Otherwise compute the PD torque and clip to the actuator `ctrlrange`.
5. Write control, `mj_step`.
6. Read feedback, run JointLimitGuard and VelocityMonitor.
7. Record telemetry for the tracked joint.
8. On trajectory completion: Moving → Holding.

### Actuation modes

- `Torque { kp, kd }` — used for the benchmark; requires a **motor**-actuated MJCF.
- `Position` — writes targets to MuJoCo **position** actuators; used only as the
  built-in baseline comparison.

## 2. Derived models (`tools/robotics/actuate_urdf.py`)

New options (defaults unchanged, so earlier workflow output is unchanged):

- `--actuator position|motor` — position actuators (wiring-test gain `kp`) or
  torque motors bounded by the URDF `limit effort`.
- `--fixed-base` — removes the free joint (joint-isolation bench only).
- `--fallback-torque-limit` (default `20.0` N·m) — bound for joints whose URDF
  effort is `0` (the four gripper joints). This is a **software bench bound**,
  not a manufacturer value; the report JSON records `source`
  (`urdf_effort` or `software_fallback`) per joint.

## 3. Benchmark definition and acceptance thresholds

Command: `chappie-joint-bench` (`src/bin/chappie-joint-bench.rs`).

- Model: Walker S2 EDU Gripper, fixed base, **gravity off, contacts off**
  (`--gravity on|off`, `--contacts on|off` to change).
- Conditions: timestep 0.002 s, 2000 steps (4.0 s) per trial, 3 repeats.
- Step: ±0.05 rad on revolute joints (direction chosen toward the larger limit
  room), ±0.01 m on gripper slide joints.
- PD gains: `kp = 4.0`, `kd = 0.6` (chosen from a local uniform-gain sweep:
  `kd ≥ 0.9` destabilises the lightest joints — elbow yaw, wrist roll — at
  dt = 0.002 s; `kp = 4, kd = 0.6` is the highest tested uniform gain with zero
  limit violations).
- Baseline: the same derived model with MuJoCo `position` actuators
  (`kp = 1.0`, wiring-test gain, untuned), same step and conditions, 1 run.

Acceptance thresholds are **engineering bench limits**, not manufacturer specs:

| Metric | Threshold |
|---|---|
| Final tracking error | ≤ 0.01 rad (revolute), ≤ 0.001 m (slide) |
| Settling time | ≤ 4.0 s inside a ±5 % of step band (floor 0.001 unit) |
| Overshoot | ≤ 50 % of step |
| Response time | ≤ 0.1 s to reach 5 % of step |
| Joint-limit violations | 0 |
| Non-finite samples | 0 |
| Saturated samples (tracked joint) | 0 |
| Repeatability | std-dev of final position and range of final error ≤ 1e-9 |

The process exits non-zero when any joint fails a threshold.

### Measured results — local run (MuJoCo 3.12.0, Apple Silicon)

Torque PD (`kp = 4.0`, `kd = 0.6`): **12 / 12 joints pass**.

| Joint | Step | Final error | Settling (s) | Overshoot | Response (s) | Peak vel | Repeat std |
|---|---|---|---|---|---|---|---|
| `L_ankle_pitch_joint` | 0.050 rad | 0.00001 | 0.436 | 0.00004 | 0.014 | 0.285 | 0.0e+00 |
| `L_elbow_roll_joint` | 0.050 rad | 0.00020 | 1.724 | 0.00301 | 0.018 | 0.214 | 0.0e+00 |
| `L_knee_pitch_joint` | 0.050 rad | 0.00168 | 3.202 | 0.00596 | 0.018 | 0.225 | 0.0e+00 |
| `L_shoulder_pitch_joint` | 0.050 rad | 0.00066 | 3.746 | 0.01472 | 0.044 | 0.084 | 0.0e+00 |
| `R_ankle_pitch_joint` | 0.050 rad | 0.00001 | 0.436 | 0.00004 | 0.014 | 0.286 | 0.0e+00 |
| `R_elbow_roll_joint` | 0.050 rad | 0.00014 | 1.736 | 0.00300 | 0.018 | 0.214 | 0.0e+00 |
| `R_knee_pitch_joint` | 0.050 rad | 0.00132 | 3.294 | 0.00585 | 0.018 | 0.223 | 0.0e+00 |
| `R_shoulder_pitch_joint` | 0.050 rad | 0.00034 | 3.780 | 0.01483 | 0.046 | 0.084 | 0.0e+00 |
| `left_L_gripper_joint` | 0.010 m | 0.00000 | 0.312 | 0.00000 | 0.022 | 0.052 | 0.0e+00 |
| `left_R_gripper_joint` | 0.010 m | 0.00000 | 0.312 | 0.00000 | 0.022 | 0.052 | 0.0e+00 |
| `right_L_gripper_joint` | 0.010 m | 0.00000 | 0.312 | 0.00000 | 0.022 | 0.052 | 0.0e+00 |
| `right_R_gripper_joint` | 0.010 m | 0.00000 | 0.312 | 0.00000 | 0.022 | 0.052 | 0.0e+00 |

Worst values across all joints and repeats: final error 0.00168 rad, settling
3.780 s, overshoot 0.01483 rad, response 0.046 s, peak velocity 0.286 rad/s,
0 limit violations, 0 non-finite samples, 0 saturated samples, repeat std 0.

Baseline comparison (same step, same conditions):

| Joint | Torque PD final err | Position kp=1 final err | Position settling (s) | Position overshoot |
|---|---|---|---|---|
| `L_elbow_roll_joint` | 0.00020 | 0.01116 | not settled | 0.02396 |
| `R_elbow_roll_joint` | 0.00014 | 0.00586 | not settled | 0.02310 |
| `L_shoulder_pitch_joint` | 0.00066 | 0.00450 | not settled | 0.03079 |
| `R_shoulder_pitch_joint` | 0.00034 | 0.00439 | not settled | 0.03083 |
| `L_knee_pitch_joint` | 0.00168 | 0.02025 | not settled | 0.04718 |
| `R_knee_pitch_joint` | 0.00132 | 0.02290 | not settled | 0.04850 |
| `L_ankle_pitch_joint` | 0.00001 | 0.03448 | not settled | 0.04940 |
| `R_ankle_pitch_joint` | 0.00001 | 0.03160 | not settled | 0.04883 |
| `left_R_gripper_joint` | 0.00000 | 0.00295 | not settled | 0.00923 |
| `left_L_gripper_joint` | 0.00000 | 0.00296 | not settled | 0.00923 |
| `right_R_gripper_joint` | 0.00000 | 0.00291 | not settled | 0.00926 |
| `right_L_gripper_joint` | 0.00000 | 0.00292 | not settled | 0.00926 |

The untuned `kp = 1.0` position actuator does not settle inside the 5 % band
within 4 s on any joint and overshoots by up to ~0.05 rad (100 % of the step on
the ankles). The Rust PD controller has the smaller final error on all 12
joints. Note that the 5 % settling band is the criterion that keeps the
coupled slow tail of the knee/shoulder joints (whole robot held by the same
uniform PD gains) inside 4 s; with a 2 % band the two knees do not settle in
4 s at these gains.

### Why these gains, and what was observed

- Higher uniform gains were swept locally (`kp` 4–16, `kd` 0.3–0.9). With
  `kd ≥ 0.9` the lightest joints (elbow yaw, wrist roll, gripper) go unstable
  and hit their joint limits because the velocity feedback is explicit at
  dt = 0.002 s. `kp = 6..8` slows the coupled shoulder/elbow modes.
- Inertia-scaled and effort-scaled per-joint gains were also tried: diagonal
  inertia scaling collapses the arm (light intermediate joints cannot hold the
  heavy links); effort-scaled gains fix the knees but not the elbows. The
  uniform `kp = 4, kd = 0.6` is therefore kept as the simple baseline.
- These are bench-specific findings; no manufacturer gain specification exists.

## 4. Validated skill flow

`chappie-joint-ctl` (`src/bin/chappie-joint-ctl.rs`) implements the required
flow: **skill JSON → SkillGateway → RobotController → MuJoCo → sensor feedback
→ telemetry**. The AI agent has no other entry point: every skill passes
`SkillGateway::validate` (joint names, finiteness, joint limits, duration,
motion limits; a skill may be stricter than the controller defaults but never
looser). A rejected skill never reaches MuJoCo and does not consume a step.

Example skills: `tools/robotics/control-rs/examples/walker-s2-skills.json`
(accepted) and `walker-s2-invalid-skills.json` (six invalid requests).

Local result on the fixed-base Walker S2 model (`--actuator torque --kp 4 --kd 0.6 --steps 6000`,
gravity off, contacts off; artifacts in `artifacts/robotics/`):

- Accepted run (`walker-s2-skill-run.json`, exit 0): `move_joint` L elbow → −0.05
  measured −0.04997; `move_joint_group` L knee −0.05 / R elbow −0.03 measured
  −0.04991 / −0.02998; `interpolate_pose` left R gripper +0.01 m / R ankle
  +0.05 rad measured 0.01 / 0.05; `hold_position`, `return_to_neutral`,
  `reset_simulation` ok; 0 limit violations; 6000 telemetry samples for the
  tracked joint.
- Invalid run (`walker-s2-skill-rejections.json`, exit 1, expected): all six
  rejected with a specific error — out-of-range target, unknown joint, motion
  limit above the controller limit, group with one out-of-range joint, duration
  shorter than the motion limits allow, unknown skill variant. No simulator
  step was executed for any rejected skill.

## 5. Automated tests

- Rust unit tests (19, no MuJoCo): command validation, PD law and saturation,
  trapezoid profiles, safety guards, E-stop latch, state machine, telemetry
  metrics, repeatability.
- Rust integration tests (`tests/control_tests.rs`, 14, real MuJoCo model):
  model and actuator mapping (non-trivial actuator order), valid commands,
  invalid joint names, out-of-range/non-finite commands, actuator mapping and
  saturation, position response and tracking error, velocity monitoring,
  emergency stop and recovery, reset and recovery, multiple-joint commands,
  HoldPosition/InterpolatePose/ReturnToNeutral, StopMotion, instability fault
  and reset, validated skill gateway.
- Python tests (`tests/robotics/test_actuate_urdf.py`, 5, skip if MuJoCo is
  absent): default position output, `--kp`, `motor` + `fixed-base` limits and
  effort fallback, default fallback 20 N·m, free-joint removal.

CI (`walker-s2-smoke.yml`) runs all of the above on ubuntu-latest, runs the
benchmark (non-zero exit on threshold failure), runs the accepted and invalid
skill flows, and uploads the artifacts.

## 6. Run locally

```sh
# 1. Models (from the upstream Walker S2 URDF)
python3 tools/robotics/actuate_urdf.py external/WalkerS2-Model/walker_s2_with_gripper_urdf/walker_s2.urdf \
  --output /tmp/walker/chappie-motor-fixed.xml --actuator motor --fixed-base
python3 tools/robotics/actuate_urdf.py external/WalkerS2-Model/walker_s2_with_gripper_urdf/walker_s2.urdf \
  --output /tmp/walker/chappie-position-fixed.xml --actuator position --fixed-base --kp 1.0

# 2. Rust tests (build.rs finds MuJoCo headers via python3 import mujoco;
#    set MUJOCO_HOME or CHAPPIE_PYTHON if needed)
cd tools/robotics/control-rs && cargo test --release --locked
cd ../../..

# 3. Benchmark and skill runs
tools/robotics/control-rs/target/release/chappie-joint-bench \
  --mjcf-torque /tmp/walker/chappie-motor-fixed.xml \
  --mjcf-position /tmp/walker/chappie-position-fixed.xml \
  --report artifacts/robotics/walker-s2-joint-bench.json \
  --trajectory artifacts/walker-s2-joint-trajectories.json
tools/robotics/control-rs/target/release/chappie-joint-ctl \
  --mjcf /tmp/walker/chappie-motor-fixed.xml --actuator torque --kp 4 --kd 0.6 --steps 6000 \
  --track L_elbow_roll_joint \
  --report artifacts/robotics/walker-s2-skill-run.json \
  --skills-file tools/robotics/control-rs/examples/walker-s2-skills.json
```

## 7. Limitations

- Joint-isolation bench only: fixed base, gravity and contacts disabled. Balance,
  com/contact behaviour, standing and walking are **not** validated.
- Only 12 of the 32 actuated joints are benchmarked (the representative set
  required by the phase). The other 20 are held at neutral during the bench and
  are exercised by unit/integration tests only on the fixture model.
- Uniform PD gains are a baseline: coupled whole-body modes give a slow tail
  (shoulder settling 3.75–3.78 s, knee final error 0.0013–0.0017 rad at 4 s).
  Saturation threshold is 0 samples; the tested steps never reach torque limits,
  so saturation handling is covered by unit/fixture tests only (j1 fixture
  ctrlrange 2 N·m clips at kp·0.3 = 6 N·m).
- Gripper torque bound is a software fallback (URDF effort is 0); no
  manufacturer torque value exists in the model.
- C shim is compiled against MuJoCo headers from the Python wheel and `dlopen`s
  the matching shared library; a different MuJoCo release needs a rebuild and
  may change numerical results and thresholds.
- The skill gateway is an in-process Rust API/CLI; there is no network service,
  authentication or physical robot interface in this phase.
- CHAPPIE's existing platform runtime (local `main` workspace) is not part of
  this repository branch; integration there is not done in this phase.

## 8. Next phase

Phase 5 should extend the validated single-joint layer to gravity-on,
contact-enabled multi-joint pose control on the fixed base (static hold, pose
interpolation with real gravity loads), then free-base balance. That requires
measured gravity and contact behaviour, joint torque limits under load, and a
stability criterion for the floating base before any walking attempt.
