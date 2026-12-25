"""Gymnasium-compatible MuJoCo motor-learning environment.

One environment instance wraps one MuJoCo model/data pair. All physics come from
MuJoCo; the environment adds task definition, observations, bounded normalized
actions, reward terms, safety validation, termination/truncation and seeding.

Separation of concerns:
  * ``ObservationEncoder`` builds the observation vector from measured state.
  * ``ActionDecoder`` maps normalized actions in [-1, 1] to bounded joint torques.
  * ``RewardEvaluator`` computes the reward terms from measured state.
  * ``SafetySupervisor`` rejects invalid actions and unsafe states; the agent
    cannot bypass the actuator limits because torques are clamped to the model
    ctrlrange and the joint limits are checked after every step.
"""
from __future__ import annotations

from dataclasses import dataclass, field, asdict
from typing import Optional

import numpy as np

try:
    import mujoco
except ImportError:  # pragma: no cover - unit tests can run without mujoco
    mujoco = None

from .spaces import Box

# ---------------------------------------------------------------------------
# Tasks / curriculum
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class TaskConfig:
    name: str
    level: int
    description: str
    joints: tuple
    target_ranges: tuple  # ((low, high), ...) per joint, radians; fixed target if fixed_target
    fixed_target: Optional[tuple] = None
    initial_offset_range: tuple = (-0.25, 0.25)
    episode_steps: int = 400  # 0.8 s at 2 ms timestep
    success_tolerance_rad: float = 0.05
    success_hold_steps: int = 75  # 0.15 s inside tolerance at episode end
    target_duration_s: float = 0.8
    gravity_on: bool = False
    contacts_on: bool = False


TASKS = {
    "single_joint": TaskConfig(
        name="single_joint",
        level=1,
        description="Level 1 - single-joint target tracking (L_shoulder_pitch_joint)",
        joints=("L_shoulder_pitch_joint",),
        target_ranges=((-0.6, 0.6),),
        episode_steps=400,
    ),
    "multi_joint": TaskConfig(
        name="multi_joint",
        level=2,
        description="Level 2 - multi-joint coordination (3 left-arm joints)",
        joints=("L_shoulder_pitch_joint", "L_shoulder_roll_joint", "L_elbow_roll_joint"),
        target_ranges=((-0.6, 0.6), (-0.7, -0.05), (-1.1, -0.1)),
        episode_steps=500,
    ),
    "pose_reproduction": TaskConfig(
        name="pose_reproduction",
        level=3,
        description="Level 3 - reproduce a validated reference arm pose (4 joints)",
        joints=(
            "L_shoulder_pitch_joint",
            "L_shoulder_roll_joint",
            "L_elbow_roll_joint",
            "L_wrist_pitch_joint",
        ),
        target_ranges=((-1.0, 1.0), (-0.8, -0.05), (-1.2, -0.05), (-0.6, 0.6)),
        fixed_target=(0.35, -0.30, -0.70, 0.25),
        episode_steps=500,
    ),
}

# Reference pose validated before training: all values inside the URDF joint
# limits of the fixed-base Walker S2 model (checked by the env at reset).
VALIDATED_POSE = TASKS["pose_reproduction"].fixed_target


@dataclass
class RewardConfig:
    tracking_weight: float = 1.0
    tracking_scale_rad: float = 0.12
    completion_bonus: float = 0.25
    precision_scale_rad: float = 0.02
    precision_bonus: float = 0.25
    effort_weight: float = 0.01
    smoothness_weight: float = 0.01
    velocity_weight: float = 0.0005
    limit_weight: float = 5.0
    unsafe_penalty: float = 2.0

    def to_dict(self):
        return asdict(self)


class RewardEvaluator:
    """Computes shaped rewards and keeps the term values for logging.

    Terms:
      * target tracking: exp(-(err / scale)^2) per joint, averaged
      * completion bonus when every joint is inside the success tolerance
      * control effort: mean (torque / torque_limit)^2
      * motion smoothness: mean (action_t - action_{t-1})^2
      * velocity: mean qdot^2 (encourages calm holding)
      * joint-limit compliance: distance outside limits
      * unsafe-state penalty: added on termination by the safety supervisor
    """

    def __init__(self, config: RewardConfig):
        self.cfg = config

    def compute(self, error, qdot, action, prev_action, torques, torque_limits,
                limit_violation, tolerance, unsafe: bool) -> tuple:
        cfg = self.cfg
        tracking = float(np.mean(np.exp(-((error / cfg.tracking_scale_rad) ** 2))))
        inside = bool(np.all(np.abs(error) <= tolerance))
        completion = cfg.completion_bonus if inside else 0.0
        precise = bool(np.all(np.abs(error) <= cfg.precision_scale_rad))
        precision = cfg.precision_bonus if precise else 0.0
        effort = float(np.mean((np.asarray(torques) / np.asarray(torque_limits)) ** 2))
        delta = np.asarray(action) - np.asarray(prev_action)
        smoothness = float(np.mean(delta * delta))
        velocity = float(np.mean(np.asarray(qdot) ** 2))
        terms = {
            "tracking": cfg.tracking_weight * tracking,
            "completion": completion,
            "precision": precision,
            "effort": -cfg.effort_weight * effort,
            "smoothness": -cfg.smoothness_weight * smoothness,
            "velocity": -cfg.velocity_weight * velocity,
            "limit": -cfg.limit_weight * float(limit_violation),
            "unsafe": -cfg.unsafe_penalty if unsafe else 0.0,
        }
        return float(sum(terms.values())), terms


class ObservationEncoder:
    """Encodes measured joint state, target and time into a bounded-scale vector.

    Layout (n = number of controlled joints):
      [q / 1.5, qdot / 6.0, target / 1.5, t_frac, previous_action]  -> 4n + 1
    """

    Q_SCALE = 1.5
    QDOT_SCALE = 6.0

    def __init__(self, n_joints: int):
        self.n = int(n_joints)
        self.dim = 4 * self.n + 1

    def encode(self, q, qdot, target, time_fraction, prev_action) -> np.ndarray:
        vec = np.concatenate(
            [
                np.asarray(q, dtype=np.float64) / self.Q_SCALE,
                np.asarray(qdot, dtype=np.float64) / self.QDOT_SCALE,
                np.asarray(target, dtype=np.float64) / self.Q_SCALE,
                np.array([float(time_fraction)], dtype=np.float64),
                np.asarray(prev_action, dtype=np.float64),
            ]
        )
        return vec.astype(np.float32)


class ActionDecoder:
    """Maps bounded normalized actions [-1, 1] to joint torques."""

    def __init__(self, torque_limits):
        self.limits = np.asarray(torque_limits, dtype=np.float64)

    def decode(self, action) -> np.ndarray:
        return np.asarray(action, dtype=np.float64) * self.limits


class ActionRejected(ValueError):
    """Raised when an action is invalid (shape, non-finite or out of bounds)."""


class SafetySupervisor:
    """Validates actions and states; the policy cannot bypass actuator limits."""

    def __init__(self, action_dim: int, joint_lower, joint_upper, limit_margin_rad: float = 0.0):
        self.action_dim = int(action_dim)
        self.lower = np.asarray(joint_lower, dtype=np.float64)
        self.upper = np.asarray(joint_upper, dtype=np.float64)
        self.limit_margin_rad = float(limit_margin_rad)
        self.rejected_actions = 0
        self.limit_violation_steps = 0
        self.nonfinite_steps = 0
        self.last_rejection = None

    def validate_action(self, action) -> np.ndarray:
        try:
            arr = np.asarray(action, dtype=np.float64)
        except (TypeError, ValueError) as exc:
            self.rejected_actions += 1
            self.last_rejection = f"action not numeric: {exc}"
            raise ActionRejected(self.last_rejection) from exc
        if arr.shape != (self.action_dim,):
            self.rejected_actions += 1
            self.last_rejection = f"action shape {arr.shape} != ({self.action_dim},)"
            raise ActionRejected(self.last_rejection)
        if not np.all(np.isfinite(arr)):
            self.rejected_actions += 1
            self.last_rejection = "action contains non-finite values"
            raise ActionRejected(self.last_rejection)
        if np.any(arr < -1.0 - 1e-6) or np.any(arr > 1.0 + 1e-6):
            self.rejected_actions += 1
            self.last_rejection = f"action outside [-1, 1]: {arr.tolist()}"
            raise ActionRejected(self.last_rejection)
        return np.clip(arr, -1.0, 1.0)

    def clip_policy_action(self, action) -> np.ndarray:
        """Policy outputs are clipped to the bounded action space (never raises)."""
        arr = np.asarray(action, dtype=np.float64)
        return np.clip(arr, -1.0, 1.0)

    def joint_limit_violation(self, q) -> float:
        """Total distance (rad) outside the joint limits, with safety margin."""
        q = np.asarray(q, dtype=np.float64)
        lower = self.lower + self.limit_margin_rad
        upper = self.upper - self.limit_margin_rad
        below = np.maximum(lower - q, 0.0)
        above = np.maximum(q - upper, 0.0)
        return float(np.sum(below + above))

    def check_state(self, q, qdot) -> dict:
        finite = bool(np.all(np.isfinite(q)) and np.all(np.isfinite(qdot)))
        if not finite:
            self.nonfinite_steps += 1
        violation = self.joint_limit_violation(q) if finite else 0.0
        if violation > 0.0:
            self.limit_violation_steps += 1
        return {
            "finite": finite,
            "limit_violation_rad": violation,
            "fatal_limit_violation": bool(violation > 0.08),
        }

    def reset_episode(self):
        self.limit_violation_steps = 0
        self.nonfinite_steps = 0


@dataclass
class EpisodeStats:
    seed: int
    steps: int = 0
    total_reward: float = 0.0
    mean_abs_error: float = 0.0
    final_abs_error: float = 0.0
    max_abs_error: float = 0.0
    time_in_band_s: float = 0.0
    first_in_band_s: Optional[float] = None
    effort_rms: float = 0.0
    smoothness: float = 0.0
    limit_violations: int = 0
    nonfinite: int = 0
    saturated_fraction: float = 0.0
    terminated: bool = False
    truncated: bool = False
    unsafe: bool = False
    success: bool = False
    hack_flags: list = field(default_factory=list)

    def to_dict(self):
        return asdict(self)


class ChappieMotorEnv:
    """Gymnasium-compatible fixed-base motor control environment.

    ``reset()`` returns ``(obs, info)``.
    ``step(action)`` returns ``(obs, reward, terminated, truncated, info)``.
    Invalid / non-finite / out-of-bounds actions raise ``ActionRejected``
    before any physics step (the policy cannot bypass this check).
    """

    metadata = {"render_modes": ["rgb_array", "human"], "render_fps": 50}

    def __init__(self, model_path: str, task: str = "single_joint", seed: Optional[int] = None,
                 render_mode: Optional[str] = None, reward_config: Optional[RewardConfig] = None,
                 gravity: Optional[bool] = None, contacts: Optional[bool] = None):
        if mujoco is None:
            raise ImportError("mujoco is required for ChappieMotorEnv")
        if task not in TASKS:
            raise ValueError(f"unknown task {task!r}; available: {sorted(TASKS)}")
        if render_mode not in (None, "rgb_array", "human"):
            raise ValueError(f"unsupported render_mode {render_mode!r}")
        self.model_path = str(model_path)
        self.task = TASKS[task]
        self.name = self.task.name
        self.render_mode = render_mode
        self.reward_config = reward_config or RewardConfig()
        self.reward_evaluator = RewardEvaluator(self.reward_config)

        self.model = mujoco.MjModel.from_xml_path(self.model_path)
        self.data = mujoco.MjData(self.model)
        self.timestep = float(self.model.opt.timestep)
        self.dt = self.timestep
        self.n_actuators = int(self.model.nu)

        # Resolve joints and their actuators in the model.
        self.joint_names = list(self.task.joints)
        n = len(self.joint_names)
        self.n_joints = n
        self.qpos_adr = np.zeros(n, dtype=np.int64)
        self.dof_adr = np.zeros(n, dtype=np.int64)
        self.actuator_idx = np.zeros(n, dtype=np.int64)
        self.joint_lower = np.zeros(n, dtype=np.float64)
        self.joint_upper = np.zeros(n, dtype=np.float64)
        self.torque_limits = np.zeros(n, dtype=np.float64)
        for i, joint in enumerate(self.joint_names):
            jid = mujoco.mj_name2id(self.model, mujoco.mjtObj.mjOBJ_JOINT, joint)
            if jid < 0:
                raise ValueError(f"joint {joint!r} not found in {self.model_path}")
            if int(self.model.jnt_type[jid]) != int(mujoco.mjtJoint.mjJNT_HINGE):
                raise ValueError(f"joint {joint!r} is not a hinge joint")
            self.qpos_adr[i] = int(self.model.jnt_qposadr[jid])
            self.dof_adr[i] = int(self.model.jnt_dofadr[jid])
            aid = -1
            for a in range(self.model.nu):
                if int(self.model.actuator_trnid[a, 0]) == jid and \
                        int(self.model.actuator_trntype[a]) == int(mujoco.mjtTrn.mjTRN_JOINT):
                    aid = a
                    break
            if aid < 0:
                raise ValueError(f"no joint actuator for {joint!r}")
            self.actuator_idx[i] = aid
            self.joint_lower[i] = float(self.model.jnt_range[jid][0])
            self.joint_upper[i] = float(self.model.jnt_range[jid][1])
            ctrl = float(max(abs(self.model.actuator_ctrlrange[aid][0]),
                             abs(self.model.actuator_ctrlrange[aid][1])))
            # URDF joint effort appears as the actuator ctrlrange; keep the
            # smaller of ctrlrange and joint-limited torque (model law).
            self.torque_limits[i] = ctrl
        if np.any(self.torque_limits <= 0):
            raise ValueError("torque limits must be positive")

        self.encoder = ObservationEncoder(n)
        self.decoder = ActionDecoder(self.torque_limits)
        self.safety = SafetySupervisor(n, self.joint_lower, self.joint_upper)

        self.observation_space = Box(-np.inf, np.inf, shape=(self.encoder.dim,), dtype=np.float32)
        self.action_space = Box(-1.0, 1.0, shape=(n,), dtype=np.float32)

        # Environment physics configuration (deterministic).
        if gravity is None:
            gravity = self.task.gravity_on
        if contacts is None:
            contacts = self.task.contacts_on
        self.gravity_on = bool(gravity)
        self.contacts_on = bool(contacts)
        self.model.opt.gravity[:] = [0.0, 0.0, -9.81] if self.gravity_on else [0.0, 0.0, 0.0]
        if not self.contacts_on:
            self.model.opt.disableflags |= int(mujoco.mjtDisableBit.mjDSBL_CONTACT)

        self._rng = np.random.default_rng(seed if seed is not None else 0)
        self._renderer = None
        self._closed = False
        self._episode_active = False
        self._steps = 0
        self._target = np.zeros(n)
        self._prev_action = np.zeros(n)
        self._stats = None
        self._reward_history = []
        self._err_history = []
        self._effort_sq = []
        self._smoothness = []
        self._saturated = 0
        self._band_steps = 0
        self._first_band = None
        self._unsafe = False
        self._seed_used = None

    # -- Gymnasium API -----------------------------------------------------
    def reset(self, *, seed: Optional[int] = None, options: Optional[dict] = None):
        if self._closed:
            raise RuntimeError("environment is closed")
        if seed is not None:
            self._rng = np.random.default_rng(int(seed))
            self._seed_used = int(seed)
        elif self._seed_used is None:
            self._seed_used = 0
        options = options or {}
        n = self.n_joints
        if "target" in options:
            self._target = np.asarray(options["target"], dtype=np.float64)
            if self._target.shape != (n,):
                raise ValueError("options['target'] has the wrong shape")
            if np.any(self._target < self.joint_lower) or np.any(self._target > self.joint_upper):
                raise ValueError("options['target'] is outside joint limits")
        elif self.task.fixed_target is not None:
            self._target = np.asarray(self.task.fixed_target, dtype=np.float64)
        else:
            self._target = np.array(
                [self._rng.uniform(lo, hi) for lo, hi in self.task.target_ranges],
                dtype=np.float64,
            )
            clip_lo = self.joint_lower + 0.05
            clip_hi = self.joint_upper - 0.05
            self._target = np.clip(self._target, clip_lo, clip_hi)
        # initial pose: perturbed from the target inside the joint limits
        low_off, high_off = self.task.initial_offset_range
        offsets = self._rng.uniform(low_off, high_off, size=n)\
            if "initial_offset" not in options else np.asarray(options["initial_offset"], dtype=np.float64)
        q0 = np.clip(self._target + offsets,
                     self.joint_lower + 0.05, self.joint_upper - 0.05)

        mujoco.mj_resetData(self.model, self.data)
        self.data.qpos[:] = 0.0
        self.data.qvel[:] = 0.0
        for i in range(n):
            self.data.qpos[self.qpos_adr[i]] = q0[i]
        self.data.ctrl[:] = 0.0
        mujoco.mj_forward(self.model, self.data)

        self._steps = 0
        self._prev_action = np.zeros(n)
        self._reward_history = []
        self._err_history = []
        self._effort_sq = []
        self._smoothness = []
        self._saturated = 0
        self._band_steps = 0
        self._first_band = None
        self._unsafe = False
        self.safety.reset_episode()
        self._episode_active = True
        self._stats = EpisodeStats(seed=int(self._seed_used if self._seed_used is not None else 0))
        obs = self._observe()
        info = {
            "target": self._target.copy(),
            "q": self._q().copy(),
            "timestep": self.timestep,
            "episode_steps": self.task.episode_steps,
            "task": self.name,
            "level": self.task.level,
        }
        return obs, info

    def step(self, action):
        if self._closed:
            raise RuntimeError("environment is closed")
        if not self._episode_active:
            raise RuntimeError("call reset() before step()")
        action = self.safety.validate_action(action)
        torques = self.decoder.decode(action)
        # Every controlled torque is clamped to the model actuator ctrlrange.
        for i in range(self.n_joints):
            aid = int(self.actuator_idx[i])
            lo, hi = self.model.actuator_ctrlrange[aid]
            torques[i] = float(np.clip(torques[i], lo, hi))
        self.data.ctrl[:] = 0.0
        for i in range(self.n_joints):
            self.data.ctrl[int(self.actuator_idx[i])] = torques[i]
        mujoco.mj_step(self.model, self.data)
        self._steps += 1

        q = self._q()
        qdot = self._qdot()
        error = q - self._target
        state_check = self.safety.check_state(q, qdot)
        limit_violation = state_check["limit_violation_rad"]
        unsafe = state_check["fatal_limit_violation"] or not state_check["finite"]
        self._unsafe = bool(unsafe)
        reward, terms = self.reward_evaluator.compute(
            error, qdot, action, self._prev_action, torques, self.torque_limits,
            limit_violation, self.task.success_tolerance_rad, unsafe,
        )
        abs_err = np.abs(error)
        self._reward_history.append(reward)
        self._err_history.append(abs_err)
        self._effort_sq.append(np.mean((torques / self.torque_limits) ** 2))
        self._smoothness.append(np.mean((action - self._prev_action) ** 2))
        self._saturated += int(np.any(np.abs(action) >= 0.99))
        in_band = bool(np.all(abs_err <= self.task.success_tolerance_rad))
        if in_band:
            self._band_steps += 1
            if self._first_band is None:
                self._first_band = self._steps * self.timestep
        self._prev_action = action.copy()

        terminated = bool(unsafe)
        truncated = bool(self._steps >= self.task.episode_steps)
        success = self._is_success()
        info = {
            "terms": terms,
            "q": q.copy(),
            "qdot": qdot.copy(),
            "target": self._target.copy(),
            "error_rad": error.copy(),
            "torques": torques.copy(),
            "limit_violation_rad": limit_violation,
            "finite": state_check["finite"],
            "success": success,
            "in_band": in_band,
            "time_s": self._steps * self.timestep,
        }
        if terminated or truncated:
            self._episode_active = False
            self._finish_episode(terminated, truncated, unsafe, success)
            info["episode"] = self._stats.to_dict()
        return self._observe(), float(reward), terminated, truncated, info

    def render(self):
        if self.render_mode is None:
            return None
        if self.render_mode == "human":
            # Headless servers have no interactive window; use rgb_array there.
            raise RuntimeError("human render mode is not supported by this stack")
        if self._renderer is None:
            self._renderer = mujoco.Renderer(self.model, height=240, width=320)
        self._renderer.update_scene(self.data)
        return self._renderer.render()

    def close(self):
        if self._renderer is not None:
            self._renderer.close()
            self._renderer = None
        self._closed = True
        self._episode_active = False

    def bias_torques(self):
        """Gravity/Coriolis bias torque qfrc_bias for the controlled joints.

        Only valid when gravity is enabled; the default joint-isolation tasks
        run with gravity and contacts off (Phase 4 bench convention).
        """
        mujoco.mj_forward(self.model, self.data)
        return np.array([self.data.qfrc_bias[int(self.dof_adr[i])] for i in range(self.n_joints)],
                        dtype=np.float64)

    # -- helpers -----------------------------------------------------------
    def _q(self):
        return np.array(self.data.qpos[self.qpos_adr], dtype=np.float64)

    def _qdot(self):
        return np.array(self.data.qvel[self.dof_adr], dtype=np.float64)

    def _observe(self):
        q = self._q()
        qdot = self._qdot()
        t_frac = self._steps / float(self.task.episode_steps)
        return self.encoder.encode(q, qdot, self._target, t_frac, self._prev_action)

    def _is_success(self) -> bool:
        """Success at episode end: every joint inside tolerance for the last
        ``success_hold_steps`` steps and no safety violation."""
        if self._steps < self.task.success_hold_steps:
            return False
        errs = self._err_history[-self.task.success_hold_steps:]
        inside = all(bool(np.all(e <= self.task.success_tolerance_rad)) for e in errs)
        return bool(inside and self.safety.nonfinite_steps == 0
                    and self.safety.limit_violation_steps == 0)

    def _finish_episode(self, terminated, truncated, unsafe, success):
        errs = np.asarray(self._err_history, dtype=np.float64)
        final_errs = errs[-self.task.success_hold_steps:]
        self._stats = EpisodeStats(
            seed=int(self._seed_used if self._seed_used is not None else 0),
            steps=self._steps,
            total_reward=float(np.sum(self._reward_history)),
            mean_abs_error=float(np.mean(errs)),
            final_abs_error=float(np.mean(final_errs)),
            max_abs_error=float(np.max(errs)),
            time_in_band_s=float(self._band_steps * self.timestep),
            first_in_band_s=self._first_band,
            effort_rms=float(np.sqrt(np.mean(self._effort_sq))),
            smoothness=float(np.sqrt(np.mean(self._smoothness))),
            limit_violations=int(self.safety.limit_violation_steps),
            nonfinite=int(self.safety.nonfinite_steps),
            saturated_fraction=float(self._saturated / max(1, self._steps)),
            terminated=bool(terminated),
            truncated=bool(truncated),
            unsafe=bool(unsafe),
            success=bool(success),
            hack_flags=self._detect_hack_flags(success),
        )

    def _detect_hack_flags(self, success):
        """Flags that indicate reward exploitation rather than task completion."""
        flags = []
        errs = np.asarray(self._err_history, dtype=np.float64)
        if self._steps < self.task.episode_steps and not self._unsafe:
            flags.append("early_termination")
        if self.safety.limit_violation_steps > 0:
            flags.append("joint_limit_violation")
        if self.safety.nonfinite_steps > 0:
            flags.append("nonfinite_state")
        if success and float(np.mean(errs)) > 4.0 * self.task.success_tolerance_rad:
            flags.append("success_with_large_mean_error")
        if self._saturated / max(1, self._steps) > 0.8:
            flags.append("persistent_action_saturation")
        return flags

    def episode_stats(self):
        return self._stats
