# CHAPPIE Phase 7 — motor learning, reinforcement learning and self-improving motion

Reference robot: UBTECH Walker S2 EDU (upstream URDF, derived MJCF, not redistributed).
Simulation: MuJoCo. Control: Python learning package + deterministic PD baseline.
Target hardware: MacBook Pro M3, 16 GB RAM. **Local experiments in this report ran on an
Apple M1 (arm64, 8 CPU cores, 16 GB RAM), macOS 26.7.1, Python 3.11.16, numpy 2.4.6,
MuJoCo 3.12.0** (the target M3 was not available).

**Status: Phase 7 is complete for Levels 1–3 (single-joint targeting, multi-joint
coordination, pose reproduction) on the fixed-base Walker S2 motor model. Levels 4–8
are not complete: Levels 6–8 are blocked by the incomplete Phase 6 (bipedal locomotion).**
On held-out seeds 9000–9019 the learned PPO policies beat the deterministic PD baseline
on all three ready tasks (mean return, success rate, tracking error), were saved and
restored from checkpoints, promoted by the acceptance loop, and one deliberate weak
candidate was rejected and rolled back. This is a simulation result only. **No physical
robot is commanded.**

Artifacts (all under `artifacts/robotics/motor_learning/`):
`report.json` (full machine-readable report), `levels_1_3.json`, `curves/*.json`
(actual learning curves), `policies/*.json`, `checkpoints/*.json`,
`self_improve_single_joint.json`, `benchmark.json`, `schema.sql`, and the persisted
SQLite memory database `motor_learning.sqlite` (128 KB).

## 1. Implemented source files

| File | Purpose |
|---|---|
| `tools/robotics/learning/__init__.py` | Package overview. |
| `tools/robotics/learning/spaces.py` | Minimal Gymnasium-compatible `Box` and `Discrete` (sample/contains/seed). |
| `tools/robotics/learning/env.py` | `ChappieMotorEnv` (Gymnasium API), `SimulationEnvironment` wrapper, `ObservationEncoder`, `ActionDecoder`, `RewardEvaluator`, `RewardConfig`, `SafetySupervisor`, `ActionRejected`, `EpisodeStats`, task definitions (`TASKS`, Levels 1–3). |
| `tools/robotics/learning/baseline.py` | Deterministic `PDController` baseline (Phase 4 constants kp=4.0, kd=0.6). |
| `tools/robotics/learning/ppo.py` | Pure-numpy PPO: MLP with manual backprop, Adam, `PPOConfig`, `MLPPolicy` (JSON format `chappie-motor-policy-v1`), `ActorCritic`, `TrainingEngine` (GAE, clipped surrogate, budgets, validation-based model selection, cancellation), `EvaluationEngine`, `evaluate_controller`, `EpisodeManager`, `TrainingResult`, `EvaluationResult`. |
| `tools/robotics/learning/memory.py` | `ExperienceMemory`: SQLite schema (8 tables), selective consolidation, JSON helpers. |
| `tools/robotics/learning/registry.py` | `PolicyRegistry` (candidate → active → retired/rejected, promote/reject/rollback with decisions), `CheckpointManager` (SHA-256 save/load/restore). |
| `tools/robotics/learning/skills.py` | Curriculum definitions for Levels 1–8 with status, preconditions, safety limits, acceptance criteria, default training config. |
| `tools/robotics/learning/improvement.py` | `AcceptanceCriteria`, `compare_metrics`, `SelfImprovementLoop` (evaluate incumbent, train candidate, evaluate held-out seeds, promote/reject/rollback). |
| `tools/robotics/learning/tools.py` | AI tool dispatcher: `ListSkills`, `EvaluateSkill`, `TrainSkill`, `ComparePolicies`, `GetTrainingStatus`, `LoadCheckpoint`, `RollbackPolicy`, `ViewExperimentHistory`, `CancelTraining`; `ToolLimits`, background `TrainingJob`, memory/time/step/worker limits, cancellation. |
| `tools/robotics/learning/benchmark.py` | CPU/backend probe and benchmark (raw MuJoCo stepping, env throughput, policy latency, PPO throughput). |
| `tools/robotics/motor_learning.py` | CLI: `skills`, `benchmark`, `env-check`, `evaluate`, `train`, `compare`, `self-improve`, `rollback`, `history`, `tools`, `tool`. |
| `tests/robotics/test_motor_learning.py` | 27 automated tests (12 numpy-only, 15 MuJoCo tests using a synthetic 4-joint fixture). |
| `.github/workflows/robotics-preflight.yml` | Installs numpy, runs all `tests/robotics` (motor-learning MuJoCo tests skip without mujoco). |
| `.github/workflows/walker-s2-smoke.yml` | Adds the fast motor-learning tests, a 2048-step (≈1 s) CPU PPO pipeline smoke on the real model, an env dimension check, and uploads `phase7-smoke-train.json`. No long training runs in CI. |
| `docs/robotics/phase7-motor-learning.md` | This report. |

## 2. Architecture

```
User command
  → AI task planner (not in this repository; tool interface only)
  → Skill registry (learning/skills.py, SQLite skills table)
  → Policy selector (PolicyRegistry.active)
  → Safety validator (SafetySupervisor in ChappieMotorEnv.step)
  → Robot controller (ActionDecoder: action in [-1,1] → torque = action × ctrlrange limit)
  → MuJoCo (ChappieMotorEnv.step, fixed-base Walker S2 model)
  → Evaluation (EvaluationEngine on held-out seeds 9000–9019)
  → Experience memory (SQLite, selective consolidation)
```

Training, evaluation and deployment are separated:
* **Training** lives in `TrainingEngine` (rollout, GAE, PPO update, validation-based
  model selection). Training never writes the active policy.
* **Evaluation** lives in `EvaluationEngine`/`evaluate_controller`: deterministic
  actions on explicit held-out seeds, independent of training seeds and reward.
* **Deployment/registry** lives in `PolicyRegistry`: promotion only through
  `SelfImprovementLoop` acceptance or an explicit audited `promote()` call.

Safety cannot be bypassed by the agent:
* `SafetySupervisor.validate_action` raises `ActionRejected` for wrong shape,
  non-finite values, or values outside `[-1, 1]` **before** any physics step
  (tested: rejected actions do not advance the simulator).
* Torques are multiplied by the model actuator `ctrlrange` and clamped to it again
  before `data.ctrl` is written.
* Joint limits are checked after every step; a violation > 0.08 rad terminates the
  episode as unsafe with a reward penalty and a `joint_limit_violation` flag.
* Policy evaluation/actions go through `clip_policy_action` then the same
  `validate_action`, so a policy output cannot exceed the actuator range.

## 3. Gymnasium-compatible environment

`ChappieMotorEnv(model_path, task=..., seed=..., render_mode=None|"rgb_array"|"human",
reward_config=None, gravity=None, contacts=None)`

| Item | Value |
|---|---|
| API | `reset(seed=None, options=None) -> (obs, info)`, `step(action) -> (obs, reward, terminated, truncated, info)`, `render()`, `close()` |
| Observation space | `Box(-inf, inf, shape=(4n+1,), float32)`, layout `[q/1.5, qdot/6.0, target/1.5, t_frac, prev_action]` (`ObservationEncoder`) |
| Action space | `Box(-1, 1, shape=(n,), float32)`, bounded; decoded to torque by `ActionDecoder` |
| Invalid actions | Shape mismatch, non-finite, or outside `[-1, 1]` → `ActionRejected` (no step) |
| Max episode | `episode_steps` × 2 ms: 400 steps (0.8 s) Level 1, 500 steps (1.0 s) Levels 2–3 |
| Termination | `unsafe`: fatal joint-limit violation (> 0.08 rad) or non-finite state |
| Truncation | `steps >= episode_steps` |
| Success | Every controlled joint within 0.05 rad of target for the last 75 steps (0.15 s) with no violation |
| Deterministic seeding | `reset(seed=k)` reseeds `np.random.default_rng(k)`; targets and initial offset are drawn from it; `mj_resetData` before every episode; identical seeds reproduce identical trajectories and rewards (tested to 1e-12) |
| Rendering | `rgb_array` via `mujoco.Renderer` (240×320×3 uint8); `human` raises (not supported headless) |
| Physics | Fixed-base `chappie-motor-fixed.xml` (32 actuators); Levels 1–3 run with gravity off and contacts disabled (Phase 4 bench convention) |

Dimension validation against the real robot model (`env-check`):
single_joint n=1, obs 5, action 1, torque limit 80 N·m; multi_joint n=3, obs 13,
action 3, limits [80, 80, 45] N·m; pose_reproduction n=4, obs 17, action 4, limits
[80, 80, 45, 20] N·m. Observation and action dimensions equal the space definitions.

## 4. Learning curriculum

| Level | Skill | Status | Notes |
|---|---|---|---|
| 1 | Single-joint targeting | **ready, trained, evaluated** | L_shoulder_pitch_joint, random target in [-0.6, 0.6] rad |
| 2 | Multi-joint coordination | **ready, trained, evaluated** | L_shoulder_pitch/roll, L_elbow_roll, random targets |
| 3 | Pose reproduction | **ready, trained, evaluated** | 4-joint validated reference pose (0.35, −0.30, −0.70, 0.25) rad |
| 4 | Reaching | not implemented | Needs a forward-kinematics end-effector target reward; current env tracks joint angles only |
| 5 | Posture stabilization | blocked | Needs a gravity-enabled full-body learning environment; the Phase 4/5 Rust balance stack exists but is not wrapped as a Gymnasium task. Gravity-on joint subsets failed in exploration (uncontrolled arm joints fall; PD baseline success 0.0) |
| 6 | Weight shifting | blocked | Needs stable bipedal standing and CoM targets |
| 7 | Foot lifting | blocked | Phase 6 bipedal locomotion incomplete; no gait/swing controller exists |
| 8 | Walking | blocked | **Phase 6 is incomplete**: no committed gait or walking controller exists in the repository (only Phase 4 joint control and Phase 5 standing/balance). Walking training was not started |

## 5. Reinforcement learning and backend

Algorithm: **PPO with GAE(λ=0.95, γ=0.99), clipped surrogate (ε=0.2), entropy 0,
Adam, two hidden layers 48×48 tanh, 2,689 parameters**, implemented in pure numpy
(manual MLP backpropagation, finite-difference gradient checks pass to 1e-5).
Log-standard-deviation is a learned parameter with floor −2.0. Importance ratios are
bounded in the gradient, extreme-ratio updates are skipped, KL early-stopping is on,
and a validation evaluation every 25 iterations selects the best snapshot on separate
validation seeds 8000–8004 (never the held-out test seeds 9000–9019).

Why numpy PPO instead of Stable-Baselines3/PyTorch: the machine has no torch,
gymnasium or stable_baselines3 installed (`benchmark.json`); policies have only a few
thousand parameters and MuJoCo stepping dominates runtime; numpy PPO is CPU-only,
deterministic and dependency-light for CI. This is a compatibility/evidence choice, not
a claim that PPO is the best algorithm.
* **SAC / TD3**: not implemented. No experimental comparison of PPO vs SAC vs TD3 was
  run, so no algorithm is claimed best.
* Objective 5 asks for SAC/TD3 evaluation; it remains open (section 13).

Backend benchmark (`artifacts/robotics/motor_learning/benchmark.json`, M1):
ARM64 macOS, 8 CPUs, 16 GB RAM, CUDA not available. torch/SB3/gymnasium not installed;
jax 0.4.38 is installed but unused (small MLP + CPU env dominate). Selected backend:
**numpy CPU PPO**. Raw `mj_step`: 113,848 steps/s; full env stepping: 5,201 steps/s;
policy forward (batch 1): 15.7 µs; PPO training: 3,662 env steps/s on the 30k-step
probe (≈ 25 s per 100k steps unloaded). Worker count is configurable (default 1;
each worker owns one MuJoCo env/data pair). Memory limit, wall-time budget and step
budget are enforced in `TrainingEngine`/`TrainingJob`.

## 6. Reward design and reward-hacking detection

Per-step reward (`RewardConfig` defaults, max 1.5 per step):

| Term | Formula | Purpose |
|---|---|---|
| Target tracking | mean over joints of `exp(-(err/0.12)²)` | target tracking |
| Completion bonus | +0.25 if all `|err| ≤ 0.05` | task completion |
| Precision bonus | +0.25 if all `|err| ≤ 0.02` | accuracy (beats the PD baseline) |
| Control effort | −0.01 · mean `(τ/τ_limit)²` | control effort |
| Smoothness | −0.01 · mean `(a_t − a_{t−1})²` | motion smoothness |
| Velocity | −0.0005 · mean `qdot²` | calm holding / stability |
| Joint-limit compliance | −5 · violation_rad | joint-limit compliance |
| Unsafe state | −2 when terminated unsafe | fall/unsafe-state avoidance |

Reward-hacking detection (flags recorded per episode; any flag blocks promotion):
`joint_limit_violation` (violation > 0), `persistent_action_saturation` (≥ 25 % of
steps with |action| ≥ 0.99), `large_tracking_error` (mean error > 0.5 rad); combined
with zero-tolerance checks on limit violations and non-finite states, and the
completion requirement (0.05 rad hold for 0.15 s). A policy cannot be promoted on
reward alone: the acceptance rule re-evaluates on held-out seeds and requires
`passed_criteria`, return improvement ≥ margin (1.0), success rate not lower, mean
absolute error not worse, zero limit violations/non-finite, and no flags.

## 7. Experience memory (SQLite)

Schema (`artifacts/robotics/motor_learning/schema.sql`, SQLite WAL, foreign keys):
`experiments`, `skills`, `policies`, `checkpoints`, `evaluations`, `episodes`,
`failure_events`, `decisions` (plus indexes). Stored: model path, git commit, env/
training config, seeds, reward statistics, success rate, training wall time, policy
file path + SHA-256, checkpoint path + SHA-256 + metrics, evaluation metrics per
policy/skill, decision audit trail (promote/reject/rollback with reason and metrics).

Selective consolidation: raw simulation frames are never stored. Each evaluation
stores aggregate metrics plus a representative episode set (top 5, bottom 5, and all
failing episodes). Every failed episode also writes a compact `failure_events` row
(kind, seed, return, error, flags), even if its episode row is pruned. In the
committed database: 4 experiments, 3 skills, 8 policies, 4 checkpoints, 8 evaluations,
87 retained episode rows, 15 failure events, 8 decisions.

## 8. Training, baseline comparison and measured results

Setup: fixed-base Walker S2 motor model (`chappie-motor-fixed.xml`), gravity off,
contacts off, PPO seed 5, hidden (48,48), lr 5e-4 (annealed), epochs 6, minibatch 256,
rollout 2048, ent_coef 0, log_std_init −1.5, validation model selection on seeds
8000–8004 every 25 iterations. Baseline: deterministic `PDController` kp=4.0, kd=0.6
(Phase 4 constants, no gravity compensation) on the same held-out seeds 9000–9019.
Every evaluation is deterministic: repeating an evaluation gave bit-identical episode
returns (`candidate_repeat_identical: true` for all three tasks).

| Task (steps, wall time on M1) | Metric | PD baseline | PPO policy | Change |
|---|---|---|---|---|
| single_joint (100,000 steps, 37.2 s) | mean return | 491.01 | **542.29** | +10.4 % |
| | success rate | 1.00 | 1.00 | equal |
| | mean abs error (rad) | 0.0307 | **0.0194** | −37 % |
| | final abs error (rad) | 0.0006 | 0.0152 | worse |
| | time in band (s of 0.8) | 0.620 | **0.750** | +0.130 s |
| | effort RMS | 0.0015 | 0.0146 | higher |
| | violations / non-finite / flags | 0 / 0 / none | 0 / 0 / none | pass |
| multi_joint (2,000,000 steps, 543.4 s) | mean return | 615.87 | **699.68** | +13.6 % |
| | success rate | 1.00 | 1.00 | equal |
| | mean abs error (rad) | 0.0253 | **0.0125** | −51 % |
| | final abs error (rad) | 0.0048 | 0.0075 | worse |
| | time in band (s of 1.0) | 0.770 | **0.922** | +0.153 s |
| | effort RMS | 0.0015 | 0.0425 | higher |
| | violations / non-finite / flags | 0 / 0 / none | 0 / 0 / none | pass |
| pose_reproduction (800,000 steps, 239.6 s) | mean return | 576.33 | **648.21** | +12.5 % |
| | success rate | 0.95 | **1.00** | +0.05 |
| | mean abs error (rad) | 0.0303 | **0.0181** | −40 % |
| | final abs error (rad) | 0.0123 | 0.0112 | better |
| | time in band (s of 1.0) | 0.706 | **0.809** | +0.103 s |
| | effort RMS | 0.0022 | 0.0255 | higher |
| | violations / non-finite / flags | 0 / 0 / none | 0 / 0 / none | pass |

Learning curves (actual training history, one record per iteration: env steps, mean
episode return, success, error, KL, clip fraction, value loss, log-std, validation):
`curves/single_joint.json` (49 iterations), `curves/multi_joint.json` (977 iterations),
`curves/pose_reproduction.json` (391 iterations). Example progression of training
return / success: single_joint 25.6 / 0.0 at iteration 1 → 533 / 1.0 near the end;
multi_joint 8.2 / 0.0 → ~690 / 1.0; pose_reproduction 10.2 / 0.0 → 654 (validation
best at iteration 300, 614,400 steps). The selected policies are the best validation
snapshots (single_joint iteration 25; multi_joint iteration 450; pose_reproduction
iteration 300); validation-based selection was added after late-training policy drift
was observed on pose_reproduction (an earlier 1.6M-step run collapsed around 690k
steps; stability guards — bounded importance-ratio gradient, ratio-skip guard, KL
early stop, log-std floor, best-validation selection — fixed it and the final run
above is stable).

Checkpoints (SHA-256 verified, restorable): `checkpoints/single_joint_ckpt-...-100000-cycle1.json`,
`multi_joint_ckpt-...-2000000-level.json`, `pose_reproduction_ckpt-...-800000-level.json`,
plus the rejected weak candidate checkpoint. Serialized policies: `policies/*.json`
(format `chappie-motor-policy-v1`, ~2,689 weights, load/verify/act tested).

## 9. Self-improvement loop

Run: `self-improve --task single_joint --steps 100000 --seed 5 --reject-demo-steps 30000
--rollback-drill`; report in `self_improve_single_joint.json`.

1. **Cycle 1 (promote)**: incumbent `single_joint:pd-baseline` evaluated on held-out
   seeds (return 491.0). Candidate trained 100k steps; its training success rate was
   only 0.47 (stochastic rollouts), but held-out deterministic evaluation gave return
   542.3, success 1.0, error 0.0194 vs 0.0307 → all 7 checks passed → **promoted**
   (`pd-baseline` → retired).
2. **Cycle 2 (reject regression)**: a 30,000-step weak candidate (seed 106) evaluated
   at return 396.4, success 0.30, error worse than incumbent → **rejected** (failed
   `candidate_passed_own_criteria`, `return_improved`, `success_rate_not_lower`,
   `mean_error_not_worse`); incumbent stayed active; candidate policy was saved and
   marked rejected with the reason and metrics.
3. **Rollback drill**: `rollback` moved `single_joint` back to `single_joint:pd-baseline`
   (`roller_back` decision recorded), then the verified checkpoint of cycle 1 was
   restored through `CheckpointManager.restore_into_registry` (SHA-256 checked) and
   re-promoted with a decision row. Final active policy:
   `single_joint:restored-single_joint:ckpt-...-100000-cycle1`.
4. Levels 2 and 3 trained policies were evaluated on the same held-out seeds, compared
   against their baselines (multi_joint +13.6 % return, pose_reproduction +12.5 % return
   and success 1.0 vs 0.95) and **promoted**. Complete audit trail in
   `decisions` (8 rows) and `report.json`.

## 10. AI agent tool interface

`MotorLearningTools` (`learning/tools.py`) exposes JSON-in/JSON-out tools (also callable
from the CLI: `motor_learning.py tool <Name> --args '{...}'`):
`ListSkills`, `EvaluateSkill`, `TrainSkill`, `ComparePolicies`, `GetTrainingStatus`,
`LoadCheckpoint`, `RollbackPolicy`, `ViewExperimentHistory`, `CancelTraining`.

Training jobs run in a background thread and return a `job_id`; `ToolLimits` caps
steps (default 200,000), wall time (120 s), workers (min(4, CPU count)) and process
RSS (2048 MB); `GetTrainingStatus` reports progress and status; `CancelTraining` sets
the cancellation event (engine stops with status `cancelled`); memory-limit stop is
`budget_stopped` / `memory_limit`; time-budget stop is `budget_stopped` / `max_seconds`.
`LoadCheckpoint` verifies SHA-256 and registers the restored policy as a candidate.
`TrainSkill` runs the full controlled cycle (train → held-out evaluate → promote or
reject) and refuses blocked skills (`walking` returns a tool error).

**AI architecture note**: the requested nanobot agent orchestration, Cloud AI reasoning
and Ollama local inference are not present in this repository, and no such integration
was built. Only the tool interface (usable by any planner), SQLite persistent memory
and selective consolidation are implemented here. No LLM is called by this code.

## 11. Automated tests and CI

`tests/robotics/test_motor_learning.py`: **27 tests, all passing locally (≈5 s)**;
15 MuJoCo tests use a tiny synthetic 4-joint MJCF fixture (so they run in CI smoke) and
skip when `mujoco` is absent. Full robotics suite: **62 tests, OK**.

| Required test area | Test(s) | Result |
|---|---|---|
| 1. Environment reset | `test_reset_and_space_dimensions` | pass |
| 2. Observation validity | same + `test_observation_encoder_dimension` | pass |
| 3. Action validation | `test_invalid_actions_are_rejected_and_do_not_step`, `test_bounded_action_is_clamped_to_torque_limit`, `test_safety_supervisor_action_validation` | pass (rejections raise `ActionRejected`, no step) |
| 4. Reward calculation | `test_reward_calculation_terms` | pass |
| 5. Episode termination | `test_reward_and_truncation`, `test_episode_termination_on_unsafe_joint_limit` | pass |
| 6. Deterministic seeding | `test_deterministic_seeding`, `test_short_training_is_deterministic_and_creates_checkpoint` | pass |
| 7. Checkpoint creation | `test_short_training_is_deterministic_and_creates_checkpoint` | pass |
| 8. Checkpoint loading | same + `test_policy_lifecycle_promote_reject_rollback` (tamper detection) | pass |
| 9. Policy evaluation | `test_evaluation_on_held_out_seeds` | pass |
| 10. Policy promotion | `test_policy_lifecycle_promote_reject_rollback`, `test_self_improvement_cycle_promote_reject_rollback`, `test_train_skill_job_limits_evaluation_and_lifecycle` | pass |
| 11. Policy rollback | same tests + `test_compare_metrics_rejects_regressions_and_hackers` | pass |
| 12. SQLite persistence | `test_sqlite_schema_and_persistence` (reopen DB, retained/pruned counts) | pass |
| 13. Resource-limit enforcement | `test_time_budget_and_memory_limit_are_enforced`, `test_train_skill_job_limits_evaluation_and_lifecycle` (steps/workers clamped; memory limit) | pass |
| 14. Training cancellation | `test_cancellation_stops_training`, `test_job_cancellation_and_memory_limit` | pass |
| Failing cases (expected rejections) | invalid/non-finite/out-of-range actions; unsafe termination; 10 rejection scenarios in `compare_metrics` (lower return, margin, lower success, worse error, limit violation, hack flag, non-finite, failed own criteria); tampered policy/checkpoint files; rejected weak candidate; blocked-skill tool error | pass (all rejected) |

CI (`walker-s2-smoke.yml`): runs `test_motor_learning.py` (MuJoCo fixture, ≈5 s), a
2048-step PPO pipeline smoke on the real Walker S2 model (≈1 s, asserts report
consistency: 3 held-out episodes, decision consistency, checkpoint key), an `env-check`
of dimensions on the real model, and uploads `phase7-smoke-train.json`. No long or
expensive training runs in CI. `robotics-preflight.yml` installs numpy and runs all
robotics tests (MuJoCo tests skip).

CI evidence for commit `d61904d` (branch `feat/walker-s2-reference`):
* Walker S2 upstream integration smoke run
  https://github.com/SatoshiConnect/chappie/actions/runs/51760694635 — **success**.
  Phase 7 steps: motor-learning tests OK (26 passed, 1 skipped: `test_render_rgb_array`
  because the CI runner has no OpenGL display), pipeline smoke success (`Phase 7 smoke:
  rejected ...`, 3 held-out episodes, decision consistency asserted), environment
  dimension check success, artifact `walker-s2-phase7-smoke` uploaded. All Phase 4/5
  steps (Rust tests, balance acceptance 9/9) also stayed green.
* Robotics URDF preflight runs
  https://github.com/SatoshiConnect/chappie/actions/runs/51760694594 and
  https://github.com/SatoshiConnect/chappie/actions/runs/51760701076 — **success**
  (62 tests, 26 skipped because mujoco is not installed in this job).

## 12. Limitations

* **Phase 6 incomplete**: no committed walking/gait controller; Levels 6–8 are blocked.
  Phase 4 and Phase 5 pass (verified in a fresh clone at commit `80fb6ab`: 35 unit + 7
  balance + 14 control Rust tests, `chappie-balance --scenario all` 9/9, Python 35 tests).
* **Levels 1–3 are fixed-base, gravity-off tasks** (Phase 4 bench convention); they do
  not demonstrate gravity compensation, contact dynamics or balance.
* **Level 4 (reaching) not implemented**; Level 5 (posture stabilization) not wrapped
  as a learning task; gravity-on joint-subset experiments failed with PD baseline.
* **Only PPO was implemented/tested**; SAC and TD3 were not evaluated. No claim about
  which algorithm is best.
* **Hardware**: experiments ran on an Apple M1 16 GB, not the requested M3; wall times
  will differ. CPU-only; no GPU/CUDA; jax installed but unused.
* **Training compute**: multi_joint needed 2M steps (~9 min) to clearly beat a strong
  PD baseline; pose_reproduction needed validation-based snapshot selection to avoid
  late-training drift (observed collapse in a 1.6M-step run before the stability
  guards; the failed run is not kept).
* **Effort and final error**: learned policies use more control effort and on Level 1
  hold a slightly larger residual error (0.019 rad mean, 0.015 rad final vs PD
  0.0006 rad final), though mean error, time in band and return are better.
* **Reward hacking detection is heuristic** (limit/saturation/error flags + safety
  checks); no adversarial policy search was run to try to fool it.
* **AI architecture**: no nanobot, Cloud AI or Ollama integration exists in the
  repository; only the tool interface and SQLite memory are provided.
* **Simulation only**; no physical robot interface. Human render mode unsupported.
* **CI coverage**: smoke uses short 2048-step training; the long 100k–2M step results
  are local artifacts, not reproduced in CI.

## 13. Next development priorities

1. Complete **Phase 6 bipedal locomotion** prerequisites (committed standing/gait
   controller with validated balance), then unblock Levels 6–8.
2. Wrap the **Phase 5 balance controller** as a gravity-on full-body Gymnasium task
   (Level 5 posture stabilization), then add center-of-mass targets (Level 6).
3. Implement **Level 4 reaching** with forward-kinematics end-effector target reward.
4. Add **SAC and TD3** (or SB3/torch if the environment permits) and run an
   evidence-based comparison on Levels 1–3 with the same seeds/budgets.
5. **Continual/transfer learning**: initialize candidates from the active policy
   instead of training from scratch; longer budgets for multi-joint efficiency.
6. Connect **nanobot / Cloud AI / Ollama** planners to `MotorLearningTools` if those
   systems become available; add policy-selector UI/agent prompts.
7. Reduce control effort via reward tuning and compare robustness under gravity and
   model perturbation.

## 14. Reproduce

```bash
# generate fixed-base motor model (upstream Walker S2 URDF required)
python3 tools/robotics/actuate_urdf.py walker_s2.urdf \
  --output /tmp/walker-s2/walker_s2_with_gripper_urdf/chappie-motor-fixed.xml \
  --actuator motor --fixed-base --fallback-torque-limit 20.0

# fast tests and environment check
python3 -m unittest discover -s tests/robotics -p "test_motor_learning.py" -v
python3 tools/robotics/motor_learning.py --model <model.xml> env-check
python3 tools/robotics/motor_learning.py --model <model.xml> skills

# short pipeline smoke (≈1 s, same as CI)
python3 tools/robotics/motor_learning.py --model <model.xml> train \
  --task single_joint --steps 2048 --seed 5 --rollout-steps 512 --epochs 1 \
  --minibatch 128 --hidden 16,16 --eval-seed-count 3 --quiet

# full Level 1–3 training (~14 min total on M1) and self-improvement demo
python3 tools/robotics/motor_learning.py --model <model.xml> train --task single_joint --steps 100000 --seed 5
python3 tools/robotics/motor_learning.py --model <model.xml> train --task multi_joint --steps 2000000 --seed 5
python3 tools/robotics/motor_learning.py --model <model.xml> train --task pose_reproduction --steps 800000 --seed 5
python3 tools/robotics/motor_learning.py --model <model.xml> self-improve --task single_joint \
  --steps 100000 --seed 5 --reject-demo-steps 30000 --rollback-drill

# tool interface examples
python3 tools/robotics/motor_learning.py --model <model.xml> tool ListSkills
python3 tools/robotics/motor_learning.py --model <model.xml> tool ViewExperimentHistory --skill single_joint
```
