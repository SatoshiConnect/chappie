"""Lightweight PPO (actor-critic MLP) in numpy + training/evaluation engines.

Why numpy instead of PyTorch / Stable-Baselines3: the target machine is an
Apple Silicon laptop with 16 GB RAM and no CUDA; the installed Python
environment has numpy and MuJoCo only (no torch, gymnasium or SB3). The
policies here are tiny MLPs (a few thousand parameters) and MuJoCo stepping
dominates runtime, so a plain numpy MLP with manual backpropagation gives a
CPU-only, dependency-light, fully deterministic training stack. All algorithms
are standard PPO with GAE, clipped surrogate objective and Adam.
"""
from __future__ import annotations

import json
import time
from dataclasses import dataclass, field, asdict
from typing import Callable, Optional

import numpy as np

from .env import ChappieMotorEnv, TaskConfig


class TrainingCancelled(Exception):
    """Raised when a training job is cancelled through the callback."""


class BudgetExceeded(Exception):
    """Raised internally when a resource budget (steps/seconds) is reached."""


# ---------------------------------------------------------------------------
# MLP with manual backpropagation
# ---------------------------------------------------------------------------

class MLP:
    def __init__(self, sizes, rng, out_gain: float = 1.0):
        self.sizes = list(sizes)
        self.params = []
        for i in range(len(sizes) - 1):
            fan_in, fan_out = sizes[i], sizes[i + 1]
            gain = out_gain if i == len(sizes) - 2 else np.sqrt(2.0)
            W = rng.normal(0.0, gain / np.sqrt(fan_in), size=(fan_out, fan_in))
            b = np.zeros(fan_out)
            self.params.append([W, b])

    def forward(self, x, cache: bool = False):
        activations = [x]
        h = x
        for i, (W, b) in enumerate(self.params):
            z = h @ W.T + b
            h = np.tanh(z) if i < len(self.params) - 1 else z
            activations.append(h)
        if cache:
            return h, activations
        return h

    def backward(self, activations, grad_out):
        grads = [[None, None] for _ in self.params]
        g = grad_out
        for i in range(len(self.params) - 1, -1, -1):
            W, b = self.params[i]
            prev = activations[i]
            grads[i][0] = g.T @ prev
            grads[i][1] = g.sum(axis=0)
            if i > 0:
                g = g @ W
                g = g * (1.0 - prev * prev)
        return grads


class Adam:
    def __init__(self, params, lr=3e-4, beta1=0.9, beta2=0.999, eps=1e-8):
        self.params = params
        self.lr = lr
        self.beta1, self.beta2, self.eps = beta1, beta2, eps
        self.t = 0
        self.m = [[np.zeros_like(p) for p in layer] for layer in params]
        self.v = [[np.zeros_like(p) for p in layer] for layer in params]

    def step(self, grads, max_norm=0.5):
        for layer in grads:
            for g in layer:
                if not np.all(np.isfinite(g)):
                    return
        self.t += 1
        norm_sq = 0.0
        for layer in grads:
            for g in layer:
                norm_sq += float(np.sum(g * g))
        norm = np.sqrt(norm_sq)
        scale = min(1.0, max_norm / (norm + 1e-12))
        for li, layer in enumerate(self.params):
            for pi in range(len(layer)):
                p = layer[pi]
                g = grads[li][pi] * scale
                self.m[li][pi] = self.beta1 * self.m[li][pi] + (1 - self.beta1) * g
                self.v[li][pi] = self.beta2 * self.v[li][pi] + (1 - self.beta2) * g * g
                mhat = self.m[li][pi] / (1 - self.beta1 ** self.t)
                vhat = self.v[li][pi] / (1 - self.beta2 ** self.t)
                p -= self.lr * mhat / (np.sqrt(vhat) + self.eps)


def _add_grads(dst, src):
    for i, layer in enumerate(src):
        for j, g in enumerate(layer):
            dst[i][j] += g


@dataclass
class PPOConfig:
    seed: int = 7
    total_steps: int = 60000
    rollout_steps: int = 512
    workers: int = 1
    gamma: float = 0.99
    gae_lambda: float = 0.95
    clip: float = 0.2
    lr: float = 1e-3
    epochs: int = 8
    minibatch: int = 64
    ent_coef: float = 0.003
    vf_coef: float = 0.5
    max_grad_norm: float = 0.5
    hidden: tuple = (64, 64)
    log_std_init: float = -1.5
    max_seconds: Optional[float] = None
    target_kl: float = 0.03
    anneal_lr: bool = True
    validation_every: int = 25
    validation_seeds: tuple = (8000, 8001, 8002, 8003, 8004)

    def to_dict(self):
        d = asdict(self)
        d["hidden"] = list(self.hidden)
        d["validation_seeds"] = list(self.validation_seeds)
        return d


class MLPPolicy:
    """Serializable actor policy (mean action; clipped to [-1, 1])."""

    def __init__(self, obs_dim: int, action_dim: int, hidden=(64, 64), seed: int = 0,
                 actor: Optional[MLP] = None, log_std: Optional[np.ndarray] = None):
        if actor is None:
            rng = np.random.default_rng(seed)
            actor = MLP([obs_dim, *hidden, action_dim], rng, out_gain=0.01)
        self.actor = actor
        self.log_std = log_std if log_std is not None else np.full(action_dim, -0.5)
        self.obs_dim = obs_dim
        self.action_dim = action_dim
        self.hidden = tuple(hidden)

    def mean_action(self, obs) -> np.ndarray:
        return self.actor.forward(np.atleast_2d(np.asarray(obs, dtype=np.float64)))[0]

    def act(self, obs, deterministic: bool = True, rng=None) -> np.ndarray:
        mean = self.mean_action(obs)
        if deterministic:
            return np.clip(mean, -1.0, 1.0)
        std = np.exp(self.log_std)
        return np.clip(mean + std * rng.normal(size=mean.shape), -1.0, 1.0)

    def act_batch(self, obs_batch, rng, deterministic: bool = False):
        mean = self.actor.forward(np.asarray(obs_batch, dtype=np.float64))
        std = np.exp(self.log_std)
        if deterministic:
            actions = np.clip(mean, -1.0, 1.0)
        else:
            actions = np.clip(mean + std * rng.normal(size=mean.shape), -1.0, 1.0)
        return actions, mean, std

    def to_dict(self) -> dict:
        return {
            "format": "chappie-motor-policy-v1",
            "obs_dim": self.obs_dim,
            "action_dim": self.action_dim,
            "hidden": list(self.hidden),
            "log_std": self.log_std.tolist(),
            "actor": [
                {"W": W.tolist(), "b": b.tolist()} for W, b in self.actor.params
            ],
        }

    @classmethod
    def from_dict(cls, data: dict):
        if data.get("format") != "chappie-motor-policy-v1":
            raise ValueError("unsupported policy format")
        actor = MLP([data["obs_dim"], *data["hidden"], data["action_dim"]],
                    np.random.default_rng(0))
        for layer, saved in zip(actor.params, data["actor"]):
            layer[0] = np.asarray(saved["W"], dtype=np.float64)
            layer[1] = np.asarray(saved["b"], dtype=np.float64)
        return cls(
            obs_dim=data["obs_dim"], action_dim=data["action_dim"],
            hidden=tuple(data["hidden"]), actor=actor,
            log_std=np.asarray(data["log_std"], dtype=np.float64),
        )

    def save(self, path):
        with open(path, "w") as fh:
            json.dump(self.to_dict(), fh)

    @classmethod
    def load(cls, path):
        with open(path) as fh:
            return cls.from_dict(json.load(fh))


class ActorCritic:
    def __init__(self, obs_dim: int, action_dim: int, cfg: PPOConfig, seed: int):
        rng = np.random.default_rng(seed)
        self.policy = MLPPolicy(obs_dim, action_dim, cfg.hidden, seed=seed)
        self.policy.log_std = np.full(action_dim, cfg.log_std_init)
        self.critic = MLP([obs_dim, *cfg.hidden, 1], rng, out_gain=1.0)
        self.log_std = self.policy.log_std

    def value(self, obs_batch) -> np.ndarray:
        return self.critic.forward(np.asarray(obs_batch, dtype=np.float64)).reshape(-1)


@dataclass
class EvalEpisode:
    seed: int
    return_: float
    success: bool
    steps: int
    mean_abs_error: float
    final_abs_error: float
    time_in_band_s: float
    effort_rms: float
    smoothness: float
    limit_violations: int
    nonfinite: int
    saturated_fraction: float
    hack_flags: list = field(default_factory=list)

    def to_dict(self):
        d = asdict(self)
        d["return"] = d.pop("return_")
        return d


@dataclass
class EvaluationResult:
    policy_id: str
    task: str
    seeds: list
    episodes: list
    mean_return: float
    std_return: float
    success_rate: float
    mean_abs_error: float
    final_abs_error: float
    mean_time_in_band_s: float
    mean_effort_rms: float
    limit_violations: int
    nonfinite: int
    hack_flags: list
    passed_criteria: bool

    def summary(self) -> dict:
        return {
            "policy_id": self.policy_id,
            "task": self.task,
            "episodes": len(self.episodes),
            "seeds": list(self.seeds),
            "mean_return": self.mean_return,
            "std_return": self.std_return,
            "success_rate": self.success_rate,
            "mean_abs_error": self.mean_abs_error,
            "final_abs_error": self.final_abs_error,
            "mean_time_in_band_s": self.mean_time_in_band_s,
            "mean_effort_rms": self.mean_effort_rms,
            "limit_violations": self.limit_violations,
            "nonfinite": self.nonfinite,
            "hack_flags": self.hack_flags,
            "passed_criteria": self.passed_criteria,
        }

    def as_dict(self):
        d = self.summary()
        d["episode_details"] = [e.to_dict() for e in self.episodes]
        return d


class TrainingResult:
    def __init__(self, policy: MLPPolicy, policy_dict: dict, config: PPOConfig,
                 history: list, episodes: list, total_steps: int, wall_time_s: float,
                 status: str, stop_reason: str, best_validation=None):
        self.policy = policy
        self.policy_dict = policy_dict
        self.config = config
        self.history = history
        self.episodes = episodes
        self.total_steps = total_steps
        self.wall_time_s = wall_time_s
        self.status = status
        self.stop_reason = stop_reason
        self.best_validation = best_validation

    def summary(self) -> dict:
        succ = [e["success"] for e in self.episodes]
        rets = [e["total_reward"] for e in self.episodes]
        return {
            "status": self.status,
            "stop_reason": self.stop_reason,
            "total_steps": self.total_steps,
            "iterations": len(self.history),
            "episodes": len(self.episodes),
            "train_mean_return": float(np.mean(rets)) if rets else 0.0,
            "train_success_rate": float(np.mean(succ)) if succ else 0.0,
            "wall_time_s": self.wall_time_s,
            "best_validation": self.best_validation,
            "config": self.config.to_dict(),
        }


class TrainingEngine:
    """PPO trainer with incrementality, determinism guards and budgets."""

    def __init__(self, env_factory: Callable[[], ChappieMotorEnv], config: PPOConfig,
                 progress_cb: Optional[Callable[[dict], None]] = None,
                 cancel_check: Optional[Callable[[], bool]] = None,
                 resource_check: Optional[Callable[[], Optional[str]]] = None):
        self.env_factory = env_factory
        self.config = config
        self.progress_cb = progress_cb
        self.cancel_check = cancel_check
        self.resource_check = resource_check

    def train(self) -> TrainingResult:
        cfg = self.config
        start = time.time()
        workers = max(1, int(cfg.workers))
        envs = [self.env_factory() for _ in range(workers)]
        obs_dim = envs[0].observation_space.shape[0]
        action_dim = envs[0].action_space.shape[0]
        rng = np.random.default_rng(cfg.seed)
        ac = ActorCritic(obs_dim, action_dim, cfg, cfg.seed)
        adam_actor = Adam(ac.policy.actor.params, lr=cfg.lr)
        adam_critic = Adam(ac.critic.params, lr=cfg.lr)
        log_std = ac.log_std

        seed_counter = [cfg.seed * 100003 + 17]
        def next_seed():
            seed_counter[0] += 1
            return seed_counter[0]

        obs = np.zeros((workers, obs_dim), dtype=np.float32)
        for w in range(workers):
            o, _ = envs[w].reset(seed=next_seed())
            obs[w] = o
        obs = obs.astype(np.float64)

        history = []
        episodes = []
        total_steps = 0
        status = "completed"
        stop_reason = "budget_reached"
        iteration = 0
        budget = cfg.total_steps
        validation_env = None
        best_score = None
        best_policy_dict = None
        best_validation = None
        try:
            while total_steps < budget:
                iteration += 1
                it_start = time.time()
                buf_obs, buf_act, buf_logp, buf_rew, buf_done, buf_val = [], [], [], [], [], []
                it_eps = []
                for t in range(cfg.rollout_steps):
                    actions, mean, std = ac.policy.act_batch(obs, rng, deterministic=False)
                    if not np.all(np.isfinite(actions)):
                        status, stop_reason = "failed_numerical", "non_finite_policy_action"
                        raise TrainingCancelled("non-finite policy action")
                    logp = self._logp(actions, mean, np.log(std))
                    values = ac.value(obs)
                    next_obs = np.zeros_like(obs)
                    rewards = np.zeros(workers)
                    dones = np.zeros(workers)
                    for w in range(workers):
                        o, r, terminated, truncated, info = envs[w].step(actions[w])
                        rewards[w] = r
                        if terminated or truncated:
                            st = info["episode"]
                            it_eps.append(st)
                            episodes.append(st)
                            dones[w] = 1.0
                            o, _ = envs[w].reset(seed=next_seed())
                        next_obs[w] = o
                    buf_obs.append(obs)
                    buf_act.append(actions)
                    buf_logp.append(logp)
                    buf_rew.append(rewards)
                    buf_done.append(dones)
                    buf_val.append(values)
                    obs = next_obs.astype(np.float64)
                    total_steps += workers
                    if total_steps >= budget:
                        break
                    if cfg.max_seconds is not None and time.time() - start > cfg.max_seconds:
                        status, stop_reason = "budget_stopped", "max_seconds"
                        break
                if len(buf_obs) == 0:
                    break
                # GAE
                T = len(buf_obs)
                last_values = ac.value(obs)
                advantages = np.zeros((T, workers))
                gae = np.zeros(workers)
                for t in reversed(range(T)):
                    next_val = last_values if t == T - 1 else buf_val[t + 1]
                    nonterm = 1.0 - buf_done[t]
                    delta = buf_rew[t] + cfg.gamma * next_val * nonterm - buf_val[t]
                    gae = delta + cfg.gamma * cfg.gae_lambda * nonterm * gae
                    advantages[t] = gae
                returns = advantages + np.asarray(buf_val)
                O = np.concatenate(buf_obs, axis=0)
                A = np.concatenate(buf_act, axis=0)
                LP = np.concatenate(buf_logp, axis=0)
                ADV = advantages.reshape(-1)
                RET = returns.reshape(-1)
                ADV = (ADV - ADV.mean()) / (ADV.std() + 1e-8)

                n = O.shape[0]
                diag_acc = {"approx_kl": 0.0, "clip_fraction": 0.0, "value_loss": 0.0,
                            "policy_loss": 0.0, "count": 0}
                lr_scale = progress_frac = min(1.0, total_steps / max(1, budget))
                if cfg.anneal_lr:
                    lr_now = cfg.lr * (1.0 - 0.9 * progress_frac)
                    adam_actor.lr = lr_now
                    adam_critic.lr = lr_now
                for _epoch in range(cfg.epochs):
                    perm = rng.permutation(n)
                    for start_i in range(0, n, cfg.minibatch):
                        idx = perm[start_i:start_i + cfg.minibatch]
                        loss_info = self._ppo_update(
                            ac, adam_actor, adam_critic, O[idx], A[idx], LP[idx],
                            ADV[idx], RET[idx], cfg, rng,
                        )
                        for k in ("approx_kl", "clip_fraction", "value_loss", "policy_loss"):
                            diag_acc[k] += loss_info[k]
                        diag_acc["count"] += 1
                    mean_kl = diag_acc["approx_kl"] / max(1, diag_acc["count"])
                    if cfg.target_kl > 0 and (mean_kl > cfg.target_kl * 1.5 or mean_kl < -0.05):
                        break
                cnt = max(1, diag_acc["count"])
                mean_ret = float(np.mean([e["total_reward"] for e in it_eps])) if it_eps else None
                mean_succ = float(np.mean([e["success"] for e in it_eps])) if it_eps else None
                mean_err = float(np.mean([e["mean_abs_error"] for e in it_eps])) if it_eps else None
                rec = {
                    "iteration": iteration,
                    "env_steps": total_steps,
                    "finished_episodes": len(it_eps),
                    "mean_return": mean_ret,
                    "mean_success": mean_succ,
                    "mean_abs_error": mean_err,
                    "approx_kl": diag_acc["approx_kl"] / cnt,
                    "clip_fraction": diag_acc["clip_fraction"] / cnt,
                    "value_loss": diag_acc["value_loss"] / cnt,
                    "policy_loss": diag_acc["policy_loss"] / cnt,
                    "log_std_mean": float(np.mean(ac.log_std)),
                    "action_abs_mean": float(np.mean(np.abs(A))),
                    "iteration_time_s": time.time() - it_start,
                }
                # Model selection on validation seeds (separate from the held-out
                # evaluation seeds): keep the policy with the best validation score.
                if cfg.validation_every > 0 and cfg.validation_seeds and \
                        iteration % cfg.validation_every == 0:
                    try:
                        if validation_env is None:
                            validation_env = self.env_factory()
                        val = evaluate_controller(validation_env, ac.policy,
                                                  list(cfg.validation_seeds), "validation",
                                                  success_threshold=0.9)
                        score = (val.success_rate, -val.mean_abs_error, val.mean_return)
                        improved = best_score is None or score > best_score
                        if improved:
                            best_score = score
                            best_policy_dict = ac.policy.to_dict()
                            best_validation = {
                                "iteration": iteration, "env_steps": total_steps,
                                "success_rate": val.success_rate,
                                "mean_abs_error": val.mean_abs_error,
                                "mean_return": val.mean_return,
                            }
                        rec["validation"] = {
                            "success_rate": val.success_rate,
                            "mean_abs_error": val.mean_abs_error,
                            "mean_return": val.mean_return,
                            "improved": bool(improved),
                        }
                    except Exception as exc:  # never break training on validation
                        rec["validation_error"] = str(exc)
                history.append(rec)
                if self.progress_cb is not None:
                    self.progress_cb(rec)
                if self.cancel_check is not None and self.cancel_check():
                    raise TrainingCancelled("training cancelled by request")
                if cfg.max_seconds is not None and time.time() - start > cfg.max_seconds:
                    status, stop_reason = "budget_stopped", "max_seconds"
                    break
                if self.resource_check is not None:
                    reason = self.resource_check()
                    if reason:
                        status, stop_reason = "budget_stopped", reason
                        break
                if total_steps >= budget:
                    stop_reason = "total_steps"
                    break
        except TrainingCancelled:
            status, stop_reason = "cancelled", "cancelled"
        for env in envs:
            env.close()
        if validation_env is not None:
            validation_env.close()
        wall = time.time() - start
        selected = MLPPolicy.from_dict(best_policy_dict) if best_policy_dict is not None \
            else ac.policy
        return TrainingResult(
            policy=selected, policy_dict=selected.to_dict(), config=cfg,
            history=history, episodes=episodes, total_steps=total_steps,
            wall_time_s=wall, status=status, stop_reason=stop_reason,
            best_validation=best_validation,
        )

    @staticmethod
    def _logp(actions, mean, log_std):
        std = np.exp(log_std)
        inv = 1.0 / std
        return -0.5 * np.sum(((actions - mean) * inv) ** 2, axis=1) - np.sum(log_std) \
            - 0.5 * actions.shape[1] * np.log(2.0 * np.pi)

    def _ppo_update(self, ac: ActorCritic, adam_actor: Adam, adam_critic: Adam,
                    obs, actions, old_logp, advantages, returns, cfg: PPOConfig, rng):
        N, d = actions.shape
        mean, act_cache = ac.policy.actor.forward(obs, cache=True)
        values, crit_cache = ac.critic.forward(obs, cache=True)
        values = values.reshape(-1)
        log_std = ac.log_std
        std = np.exp(log_std)
        inv_std = 1.0 / std
        diff = (actions - mean) * inv_std
        bounded_diff = np.clip(diff, -5.0, 5.0)
        logp = -0.5 * np.sum(bounded_diff * bounded_diff, axis=1) - np.sum(log_std) \
            - 0.5 * d * np.log(2.0 * np.pi)
        log_ratio = np.clip(logp - old_logp, -5.0, 5.0)
        ratio = np.exp(log_ratio)
        clipped = np.clip(ratio, 1.0 - cfg.clip, 1.0 + cfg.clip)
        surr1 = ratio * advantages
        surr2 = clipped * advantages
        use_unclipped = (surr1 <= surr2)
        # Stability guard: if the policy drifted so far that importance ratios
        # are extreme, skip this update instead of taking a destructive step.
        if (not np.all(np.isfinite(ratio))) or np.mean(np.abs(ratio - 1.0)) > 5.0:
            return {
                "policy_loss": float(-np.mean(np.minimum(surr1, surr2))),
                "approx_kl": float(np.mean(old_logp - logp)),
                "clip_fraction": 1.0,
                "value_loss": float(np.mean((values - returns) ** 2)),
                "skipped": True,
            }
        # gradient of -mean(min(surr1, surr2)); the min equals surr1 when the
        # ratio is unclipped, otherwise the surrogate is clipped (zero grad).
        # The ratio used in the gradient is bounded so a single bad batch can
        # not blow up the update.
        ratio_grad = np.clip(ratio, 0.5, 2.0)
        d_logp = np.zeros(N)
        d_logp[use_unclipped] = -advantages[use_unclipped] * ratio_grad[use_unclipped] / N
        d_logp = np.clip(d_logp, -1.0, 1.0)
        d_mean = d_logp[:, None] * bounded_diff * inv_std
        d_logstd = np.sum(d_logp[:, None] * (bounded_diff * bounded_diff - 1.0), axis=0) \
            - cfg.ent_coef
        d_logstd = np.clip(d_logstd, -1.0, 1.0)
        actor_grads = ac.policy.actor.backward(act_cache, d_mean)
        # critic
        d_v = (cfg.vf_coef * (values - returns) / N).reshape(-1, 1)
        critic_grads = ac.critic.backward(crit_cache, d_v)
        adam_actor.step(actor_grads, cfg.max_grad_norm)
        adam_critic.step(critic_grads, cfg.max_grad_norm)
        # log_std is a single vector parameter: gradient step on the same loss;
        # floor -2.0 keeps the Gaussian from collapsing (std >= 0.135).
        ac.log_std = np.clip(ac.log_std - cfg.lr * d_logstd, -2.0, 0.0)
        ac.policy.log_std = ac.log_std
        approx_kl = float(np.mean(old_logp - logp))
        return {
            "policy_loss": float(-np.mean(np.minimum(surr1, surr2))),
            "approx_kl": approx_kl,
            "clip_fraction": float(np.mean(np.abs(ratio - 1.0) > cfg.clip)),
            "value_loss": float(np.mean((values - returns) ** 2)),
        }


def evaluate_controller(env: ChappieMotorEnv, controller, seeds, policy_id: str,
                        success_threshold: float = 0.9) -> EvaluationResult:
    """Deterministic evaluation on held-out seeds (policy or baseline)."""
    episodes = []
    for seed in seeds:
        obs, info = env.reset(seed=int(seed))
        if hasattr(controller, "reset"):
            controller.reset()
        total_reward = 0.0
        terminated = truncated = False
        info = {}
        t0 = time.time()
        while not (terminated or truncated):
            if hasattr(controller, "act"):
                try:
                    action = controller.act(obs, env)
                except TypeError:
                    action = controller.act(obs)
            else:
                action = controller(obs)
            action = env.safety.clip_policy_action(action)
            obs, reward, terminated, truncated, info = env.step(action)
            total_reward += reward
        st = info["episode"]
        episodes.append(EvalEpisode(
            seed=int(seed), return_=float(total_reward), success=bool(st["success"]),
            steps=int(st["steps"]), mean_abs_error=float(st["mean_abs_error"]),
            final_abs_error=float(st["final_abs_error"]),
            time_in_band_s=float(st["time_in_band_s"]),
            effort_rms=float(st["effort_rms"]), smoothness=float(st["smoothness"]),
            limit_violations=int(st["limit_violations"]), nonfinite=int(st["nonfinite"]),
            saturated_fraction=float(st["saturated_fraction"]),
            hack_flags=list(st["hack_flags"]),
        ))
    returns = np.array([e.return_ for e in episodes])
    flags = sorted({f for e in episodes for f in e.hack_flags})
    result = EvaluationResult(
        policy_id=policy_id, task=env.name, seeds=[int(s) for s in seeds],
        episodes=episodes, mean_return=float(returns.mean()), std_return=float(returns.std()),
        success_rate=float(np.mean([e.success for e in episodes])),
        mean_abs_error=float(np.mean([e.mean_abs_error for e in episodes])),
        final_abs_error=float(np.mean([e.final_abs_error for e in episodes])),
        mean_time_in_band_s=float(np.mean([e.time_in_band_s for e in episodes])),
        mean_effort_rms=float(np.mean([e.effort_rms for e in episodes])),
        limit_violations=int(sum(e.limit_violations for e in episodes)),
        nonfinite=int(sum(e.nonfinite for e in episodes)),
        hack_flags=flags,
        passed_criteria=bool(
            float(np.mean([e.success for e in episodes])) >= success_threshold
            and sum(e.limit_violations for e in episodes) == 0
            and sum(e.nonfinite for e in episodes) == 0
            and not flags
        ),
    )
    return result


class EvaluationEngine:
    """Evaluates policies/baselines on held-out deterministic seeds."""

    def __init__(self, env_factory: Callable[[], ChappieMotorEnv],
                 eval_seeds: Optional[list] = None, success_threshold: float = 0.9):
        self.env_factory = env_factory
        self.eval_seeds = list(eval_seeds) if eval_seeds is not None else list(range(9000, 9020))
        self.success_threshold = success_threshold

    def evaluate(self, controller, policy_id: str, seeds=None) -> EvaluationResult:
        env = self.env_factory()
        try:
            return evaluate_controller(env, controller, seeds or self.eval_seeds,
                                       policy_id, self.success_threshold)
        finally:
            env.close()


class EpisodeManager:
    """Tracks training/evaluation episode counters and deterministic seeds."""

    def __init__(self, base_seed: int = 7):
        self.base_seed = int(base_seed)
        self.train_counter = 0
        self.eval_counter = 0

    def next_train_seed(self) -> int:
        self.train_counter += 1
        return self.base_seed * 100003 + self.train_counter

    def next_eval_seed(self) -> int:
        self.eval_counter += 1
        return self.base_seed * 100003 + 500000 + self.eval_counter
