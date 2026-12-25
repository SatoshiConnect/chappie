"""Deterministic PD baseline controller.

The baseline is the fixed-gain joint PD controller documented for the Walker S2
joint bench (Phase 4): ``tau = kp * (q_ref - q) - kd * qdot``. It runs on the
same environment and receives the same observations as the learned policy.

Two variants are reported:
  * ``PDController(gravity_compensation=False)`` - the plain Phase 4 PD;
  * ``PDController(gravity_compensation=True)``  - PD plus the model bias
    (gravity) torque ``qfrc_bias`` for the controlled joints. This is the
    stronger baseline used for the promotion comparison, so an improvement is
    not just a gravity-compensation effect.
"""
from __future__ import annotations

import numpy as np

from .env import ObservationEncoder


class PDController:
    def __init__(self, encoder: ObservationEncoder, task, joint_lower, joint_upper,
                 gravity_compensation: bool = True, kp: float = 4.0, kd: float = 0.6):
        self.encoder = encoder
        self.task = task
        self.joint_lower = np.asarray(joint_lower, dtype=np.float64)
        self.joint_upper = np.asarray(joint_upper, dtype=np.float64)
        self.gravity_compensation = bool(gravity_compensation)
        self.kp = float(kp)
        self.kd = float(kd)

    def reset(self):
        pass

    def act(self, obs, env=None) -> np.ndarray:
        """Return a normalized action in [-1, 1].

        Decodes q, qdot and target from the observation layout
        [q/Q_SCALE, qdot/QDOT_SCALE, target/Q_SCALE, t_frac, prev_action].
        """
        obs = np.asarray(obs, dtype=np.float64)
        n = len(self.task.joints)
        q = obs[0:n] * ObservationEncoder.Q_SCALE
        qdot = obs[n:2 * n] * ObservationEncoder.QDOT_SCALE
        target = obs[2 * n:3 * n] * ObservationEncoder.Q_SCALE
        torque = self.kp * (target - q) - self.kd * qdot
        if self.gravity_compensation and env is not None:
            bias = env.bias_torques()
            torque = torque + bias
        limits = env.torque_limits if env is not None else np.ones(n)
        return np.clip(torque / limits, -1.0, 1.0)
