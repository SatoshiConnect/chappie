"""Self-improvement loop: evaluate incumbent, train candidate, promote or reject.

Promotion rule: a candidate is promoted only when it passes its own task criteria
(zero safety violations, no reward-hacking flags, success rate threshold) AND it
beats the current active policy on held-out evaluation seeds. Training reward is
recorded but never used for promotion.
"""
from __future__ import annotations

import time
from dataclasses import dataclass, asdict
from typing import Callable, Optional

import numpy as np

from .env import ChappieMotorEnv
from .baseline import PDController
from .ppo import PPOConfig, TrainingEngine, EvaluationEngine, EvaluationResult
from .memory import ExperienceMemory
from .registry import PolicyRegistry, CheckpointManager
from .skills import get_skill

DEFAULT_EVAL_SEEDS = list(range(9000, 9020))


@dataclass
class AcceptanceCriteria:
    margin_return: float = 1.0          # candidate mean return must exceed incumbent by this
    error_tolerance_rad: float = 0.0    # candidate mean_abs_error must not exceed incumbent by more
    require_passed_criteria: bool = True
    require_zero_limit_violations: bool = True
    require_zero_nonfinite: bool = True
    require_no_hack_flags: bool = True
    require_success_not_lower: bool = True

    def to_dict(self):
        return asdict(self)


def compare_metrics(incumbent: dict, candidate: dict,
                    criteria: Optional[AcceptanceCriteria] = None) -> dict:
    """Compare held-out evaluation summaries. Returns acceptance dict."""
    c = criteria or AcceptanceCriteria()
    checks = {}
    checks["candidate_passed_own_criteria"] = (not c.require_passed_criteria) or bool(
        candidate.get("passed_criteria", False))
    checks["return_improved"] = bool(
        candidate.get("mean_return", -1e9) >= incumbent.get("mean_return", 0.0) + c.margin_return)
    checks["success_rate_not_lower"] = (not c.require_success_not_lower) or bool(
        candidate.get("success_rate", 0.0) >= incumbent.get("success_rate", 0.0) - 1e-12)
    checks["mean_error_not_worse"] = bool(
        candidate.get("mean_abs_error", 1e9)
        <= incumbent.get("mean_abs_error", 1e9) + c.error_tolerance_rad)
    checks["zero_limit_violations"] = (not c.require_zero_limit_violations) or bool(
        candidate.get("limit_violations", 0) == 0)
    checks["zero_nonfinite"] = (not c.require_zero_nonfinite) or bool(
        candidate.get("nonfinite", 0) == 0)
    checks["no_hack_flags"] = (not c.require_no_hack_flags) or bool(
        not candidate.get("hack_flags"))
    failed = [k for k, ok in checks.items() if not ok]
    return {
        "accepted": len(failed) == 0,
        "checks": checks,
        "failed_checks": failed,
        "return_delta": float(candidate.get("mean_return", 0.0) - incumbent.get("mean_return", 0.0)),
        "success_rate_delta": float(candidate.get("success_rate", 0.0)
                                    - incumbent.get("success_rate", 0.0)),
        "mean_abs_error_delta": float(candidate.get("mean_abs_error", 0.0)
                                      - incumbent.get("mean_abs_error", 0.0)),
    }


def _summarize(evaluation: EvaluationResult) -> dict:
    d = evaluation.summary()
    d.pop("seeds", None)
    return d


class SelfImprovementLoop:
    """Controlled improvement cycle for one skill in one environment task."""

    def __init__(self, model_path: str, memory: ExperienceMemory, registry: PolicyRegistry,
                 checkpoints: CheckpointManager, skill: str,
                 eval_seeds: Optional[list] = None,
                 criteria: Optional[AcceptanceCriteria] = None,
                 git_commit: Optional[str] = None):
        self.model_path = str(model_path)
        self.memory = memory
        self.registry = registry
        self.checkpoints = checkpoints
        self.skill = get_skill(skill)
        if self.skill["status"] != "ready" or not self.skill.get("task"):
            raise ValueError(f"skill {skill!r} is not trainable: {self.skill.get('blocked_reason')}")
        self.skill_name = skill
        self.task = self.skill["task"]
        self.eval_seeds = list(eval_seeds) if eval_seeds is not None else list(DEFAULT_EVAL_SEEDS)
        crit = dict(self.skill.get("criteria", {}))
        self.criteria = criteria or AcceptanceCriteria(
            margin_return=float(crit.get("promotion_margin_return", 1.0)),
            require_passed_criteria=True,
            require_zero_limit_violations=int(crit.get("limit_violations_max", 0)) == 0,
            require_no_hack_flags=not crit.get("hack_flags_allowed"),
        )
        self.git_commit = git_commit
        self.evaluator = EvaluationEngine(self.env_factory, self.eval_seeds,
                                          success_threshold=float(crit.get("eval_success_rate_min", 0.9)))
        self.memory.upsert_skill(
            skill, self.skill["level"], self.task, self.skill["status"],
            self.skill["description"], self.skill.get("joints", []), crit,
        )

    def env_factory(self) -> ChappieMotorEnv:
        return ChappieMotorEnv(self.model_path, task=self.task)

    def make_baseline(self, env: ChappieMotorEnv) -> PDController:
        return PDController(env.encoder, env.task, env.joint_lower, env.joint_upper,
                            gravity_compensation=False)

    def evaluate_baseline(self, record=True, experiment_id: Optional[int] = None) -> tuple:
        result = self.evaluator.evaluate(
            _BaselineFactory(self.env_factory, self.make_baseline), "pd-baseline")
        summary = _summarize(result)
        evaluation_id = None
        if record:
            info = self.memory.record_evaluation(
                "pd-baseline", self.skill_name, self.task, self.eval_seeds, summary,
                result.passed_criteria, experiment_id=experiment_id,
                episodes=[e.to_dict() for e in result.episodes],
            )
            evaluation_id = info["evaluation_id"]
        return result, summary, evaluation_id

    def evaluate_policy_key(self, policy_key: str, record=True,
                            experiment_id: Optional[int] = None,
                            episode_limit: Optional[int] = None):
        env = self.env_factory()
        try:
            pd = self.make_baseline(env)
            if policy_key.endswith(":pd-baseline"):
                controller = pd
            else:
                policy = self.registry.load(policy_key)
                controller = _PolicyController(policy)
            result = self.evaluator.evaluate(controller, policy_key)
        finally:
            env.close()
        summary = _summarize(result)
        if record:
            info = self.memory.record_evaluation(
                policy_key, self.skill_name, self.task, self.eval_seeds, summary,
                result.passed_criteria, experiment_id=experiment_id,
                episodes=[e.to_dict() for e in result.episodes], keep_top=5, keep_bottom=5,
            )
            if episode_limit is not None:
                pass
        else:
            info = {"evaluation_id": None}
        summary["evaluation_id"] = info["evaluation_id"]
        return result, summary

    def ensure_baseline(self) -> dict:
        active = self.registry.active(self.skill_name)
        if active is not None:
            return active
        return self.registry.register_baseline(self.skill_name)

    # -- main cycle -------------------------------------------------------
    def run_cycle(self, total_steps: Optional[int] = None, seed: Optional[int] = None,
                  max_seconds: Optional[float] = None, workers: int = 1,
                  config_overrides: Optional[dict] = None,
                  tag: Optional[str] = None, notes: str = "",
                  progress_cb: Optional[Callable[[dict], None]] = None,
                  cancel_check: Optional[Callable[[], bool]] = None,
                  resource_check: Optional[Callable[[], Optional[str]]] = None) -> dict:
        """Run one improvement cycle. Never promotes on training reward alone."""
        base_defaults = dict(self.skill.get("default_train", {}))
        overrides = dict(config_overrides or {})
        if total_steps is not None:
            overrides["total_steps"] = int(total_steps)
        if seed is not None:
            overrides["seed"] = int(seed)
        if max_seconds is not None:
            overrides["max_seconds"] = float(max_seconds)
        overrides["workers"] = int(max(1, workers))
        cfg_kwargs = dict(base_defaults)
        cfg_kwargs.update(overrides)
        if "hidden" in cfg_kwargs:
            cfg_kwargs["hidden"] = tuple(cfg_kwargs["hidden"])
        cfg = PPOConfig(**cfg_kwargs)

        incumbent = self.ensure_baseline()
        incumbent_key = incumbent["policy_key"]
        # 1-2. retrieve previous evaluations and evaluate current incumbent.
        previous = self.memory.list_evaluations(skill=self.skill_name, policy_key=incumbent_key, limit=1)
        incumbent_result, incumbent_summary = self.evaluate_policy_key(incumbent_key)
        previous_eval_id = previous[0]["id"] if previous else None

        # 3-4. select configuration and train candidate within budget.
        exp_id = self.memory.add_experiment(
            name=f"self-improve:{self.skill_name}", kind="training", skill=self.skill_name,
            task=self.task, seed=cfg.seed, model_path=self.model_path,
            git_commit=self.git_commit, config=cfg.to_dict(),
        )
        engine = TrainingEngine(self.env_factory, cfg, progress_cb=progress_cb,
                                cancel_check=cancel_check, resource_check=resource_check)
        train_result = engine.train()
        self.memory.finish_experiment(exp_id, train_result.status,
                                      train_result.summary(), train_result.wall_time_s)

        # 5. save candidate checkpoint and register as candidate policy.
        ckpt = self.checkpoints.save(self.skill_name, train_result.policy,
                                     step=train_result.total_steps,
                                     metrics={"train_summary": train_result.summary()},
                                     tag=tag)
        candidate = self.registry.register_candidate(
            self.skill_name, train_result.policy, parent_key=incumbent_key,
            notes=notes or f"trained {train_result.total_steps} steps, seed {cfg.seed}", tag=tag,
        )
        candidate_key = candidate["policy_key"]
        self.memory.record_decision(
            self.skill_name, "candidate_registered", from_policy=incumbent_key,
            to_policy=candidate_key, reason="candidate trained; pending held-out evaluation",
            metrics={"experiment_id": exp_id, "checkpoint_key": ckpt["checkpoint_key"]},
        )

        # 6. evaluate on held-out seeds.
        cand_result, cand_summary = self.evaluate_policy_key(
            candidate_key, experiment_id=exp_id)
        cand_summary["train_summary"] = train_result.summary()

        # update checkpoint metrics with evaluation.
        ckpt_metrics = {"train_summary": train_result.summary(), "evaluation": cand_summary}
        self.memory.update_checkpoint(ckpt["checkpoint_key"], metrics=ckpt_metrics)

        # 7-9. compare, promote or reject, record decision.
        if train_result.status != "completed":
            comparison = {"accepted": False, "checks": {}, "failed_checks": ["training_not_completed"],
                          "return_delta": 0.0}
            reason = f"candidate training ended with status {train_result.status} ({train_result.stop_reason})"
        else:
            comparison = compare_metrics(incumbent_summary, cand_summary, self.criteria)
            reason = ("passed held-out acceptance: " + ", ".join(
                k for k, v in comparison["checks"].items() if v)) if comparison["accepted"] else (
                "rejected: failed " + ", ".join(comparison["failed_checks"]))
        if comparison["accepted"]:
            self.memory.update_checkpoint(ckpt["checkpoint_key"], policy_key=candidate_key)
            self.registry.promote(candidate_key, reason, metrics=comparison)
            decision = "promoted"
        else:
            self.registry.reject(candidate_key, reason, metrics=comparison)
            decision = "rejected"
        return {
            "experiment_id": exp_id,
            "skill": self.skill_name,
            "incumbent_key": incumbent_key,
            "previous_evaluation_id": previous_eval_id,
            "candidate_key": candidate_key,
            "checkpoint_key": ckpt["checkpoint_key"],
            "train_summary": train_result.summary(),
            "incumbent_metrics": incumbent_summary,
            "candidate_metrics": cand_summary,
            "comparison": comparison,
            "decision": decision,
            "reason": reason,
        }

    def evaluate_active(self) -> tuple:
        active = self.ensure_baseline()
        return self.evaluate_policy_key(active["policy_key"])

    def rollback(self, reason: str = "manual rollback") -> dict:
        return self.registry.rollback(self.skill_name, reason)


class _BaselineFactory:
    """Controller adapter: builds a PD controller bound to the env passed to act."""

    def __init__(self, env_factory, make_baseline):
        self.env_factory = env_factory
        self.make_baseline = make_baseline
        self._controller = None

    def reset(self):
        self._controller = None

    def act(self, obs, env):
        if self._controller is None:
            self._controller = self.make_baseline(env)
        return self._controller.act(obs, env)


class _PolicyController:
    def __init__(self, policy):
        self.policy = policy

    def act(self, obs, env=None):
        return self.policy.act(obs, deterministic=True)
