"""AI agent tool interface for the motor-learning system.

Tools (JSON in / JSON out):
  ListSkills
  EvaluateSkill
  TrainSkill
  ComparePolicies
  GetTrainingStatus
  LoadCheckpoint
  RollbackPolicy
  ViewExperimentHistory
  CancelTraining   (cancellation support for running jobs)

All training jobs run in a background thread, enforce resource limits
(steps, wall time, workers, process memory) and can be cancelled. The tool
layer never bypasses the SafetySupervisor: actions always go through the
environment's bounded action validation.
"""
from __future__ import annotations

import json
import os
import threading
import time
import uuid
from dataclasses import dataclass, asdict, field
from typing import Optional

from .memory import ExperienceMemory
from .registry import PolicyRegistry, CheckpointManager, RegistryError
from .improvement import (SelfImprovementLoop, AcceptanceCriteria, compare_metrics,
                          DEFAULT_EVAL_SEEDS)
from .skills import list_skills, get_skill

try:
    import resource
except ImportError:  # pragma: no cover - non-posix
    resource = None


class ToolError(Exception):
    """Invalid tool call or precondition failure."""


@dataclass
class ToolLimits:
    max_steps: int = 200000           # per TrainSkill call
    max_seconds: float = 120.0        # per TrainSkill call
    max_workers: int = 4
    memory_limit_mb: int = 2048       # stop a job if process RSS exceeds this
    eval_seeds_count: int = 20
    max_jobs_in_memory: int = 50

    def to_dict(self):
        return asdict(self)


def process_rss_mb() -> Optional[float]:
    if resource is None:
        return None
    usage = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    # macOS reports bytes; Linux reports kilobytes.
    import sys
    if sys.platform == "darwin":
        return usage / (1024.0 * 1024.0)
    return usage / 1024.0


@dataclass
class TrainingJob:
    job_id: str
    skill: str
    status: str = "queued"            # queued | running | completed | cancelled | budget_stopped | failed
    total_steps: int = 0
    max_steps: int = 0
    max_seconds: float = 0.0
    workers: int = 1
    memory_limit_mb: int = 0
    seed: Optional[int] = None
    created_at: float = field(default_factory=time.time)
    started_at: Optional[float] = None
    finished_at: Optional[float] = None
    progress: dict = field(default_factory=dict)
    result: Optional[dict] = None
    error: Optional[str] = None
    cancel_event: threading.Event = field(default_factory=threading.Event, repr=False)
    stop_reason: Optional[str] = None

    def public(self) -> dict:
        d = {
            "job_id": self.job_id, "skill": self.skill, "status": self.status,
            "total_steps": self.total_steps, "max_steps": self.max_steps,
            "max_seconds": self.max_seconds, "workers": self.workers,
            "memory_limit_mb": self.memory_limit_mb, "seed": self.seed,
            "created_at": self.created_at, "started_at": self.started_at,
            "finished_at": self.finished_at, "progress": self.progress,
            "result": self.result, "error": self.error, "stop_reason": self.stop_reason,
            "cancel_requested": bool(self.cancel_event.is_set()),
        }
        return d


class MotorLearningTools:
    """Tool dispatcher for the AI agent (nanobot/cloud planner/Ollama interface)."""

    TOOL_NAMES = [
        "ListSkills", "EvaluateSkill", "TrainSkill", "ComparePolicies",
        "GetTrainingStatus", "LoadCheckpoint", "RollbackPolicy",
        "ViewExperimentHistory", "CancelTraining",
    ]

    def __init__(self, model_path: str, memory: ExperienceMemory, registry: PolicyRegistry,
                 checkpoints: CheckpointManager, git_commit: Optional[str] = None,
                 limits: Optional[ToolLimits] = None,
                 eval_seeds: Optional[list] = None):
        self.model_path = str(model_path)
        self.memory = memory
        self.registry = registry
        self.checkpoints = checkpoints
        self.git_commit = git_commit
        self.limits = limits or ToolLimits()
        base_seeds = list(eval_seeds) if eval_seeds is not None else list(DEFAULT_EVAL_SEEDS)
        self.eval_seeds = base_seeds[:self.limits.eval_seeds_count]
        self._jobs: dict = {}
        self._jobs_lock = threading.Lock()

    # -- specs ------------------------------------------------------------
    def tool_specs(self) -> list:
        return [
            {"name": "ListSkills", "description": "List curriculum skills with status and active policy.",
             "input_schema": {"type": "object", "properties": {}, "required": []}},
            {"name": "EvaluateSkill",
             "description": "Evaluate the active policy or PD baseline of a skill on held-out seeds.",
             "input_schema": {"type": "object", "properties": {
                 "skill": {"type": "string"},
                 "policy": {"type": "string", "description": "'active' (default), 'baseline', or a policy key"}},
                 "required": ["skill"]}},
            {"name": "TrainSkill",
             "description": "Train a PPO candidate within resource limits, evaluate on held-out seeds and promote/reject.",
             "input_schema": {"type": "object", "properties": {
                 "skill": {"type": "string"},
                 "total_steps": {"type": "integer"},
                 "max_seconds": {"type": "number"},
                 "workers": {"type": "integer"},
                 "seed": {"type": "integer"},
                 "config": {"type": "object"}},
                 "required": ["skill"]}},
            {"name": "ComparePolicies",
             "description": "Compare candidate and incumbent policy on held-out evaluation metrics.",
             "input_schema": {"type": "object", "properties": {
                 "skill": {"type": "string"},
                 "candidate": {"type": "string"},
                 "incumbent": {"type": "string", "description": "'active' (default) or policy key"}},
                 "required": ["skill", "candidate"]}},
            {"name": "GetTrainingStatus",
             "description": "Get status of one job or list all jobs.",
             "input_schema": {"type": "object", "properties": {"job_id": {"type": "string"}}, "required": []}},
            {"name": "LoadCheckpoint",
             "description": "Verify and load a checkpoint (or latest for a skill) and register it as a candidate.",
             "input_schema": {"type": "object", "properties": {
                 "checkpoint_key": {"type": "string"}, "skill": {"type": "string"}}, "required": []}},
            {"name": "RollbackPolicy",
             "description": "Roll back the active policy of a skill to its previous version.",
             "input_schema": {"type": "object", "properties": {
                 "skill": {"type": "string"}, "reason": {"type": "string"}}, "required": ["skill"]}},
            {"name": "ViewExperimentHistory",
             "description": "View stored experiments, policies, evaluations, decisions and failures.",
             "input_schema": {"type": "object", "properties": {
                 "skill": {"type": "string"}, "limit": {"type": "integer"}}, "required": []}},
            {"name": "CancelTraining",
             "description": "Request cancellation of a running training job.",
             "input_schema": {"type": "object", "properties": {"job_id": {"type": "string"}},
                              "required": ["job_id"]}},
        ]

    # -- dispatch ---------------------------------------------------------
    def call(self, name: str, args: Optional[dict] = None) -> dict:
        args = dict(args or {})
        handler = getattr(self, f"_tool_{name}", None)
        if handler is None:
            raise ToolError(f"unknown tool {name!r}; available: {self.TOOL_NAMES}")
        return handler(args)

    def _require_ready(self, skill_name: str) -> dict:
        try:
            skill = get_skill(skill_name)
        except KeyError as exc:
            raise ToolError(str(exc))
        if skill["status"] != "ready" or not skill.get("task"):
            raise ToolError(f"skill {skill_name!r} is {skill['status']}: "
                            f"{skill.get('blocked_reason', 'not trainable')}")
        return skill

    def _loop(self, skill_name: str) -> SelfImprovementLoop:
        return SelfImprovementLoop(
            self.model_path, self.memory, self.registry, self.checkpoints, skill_name,
            eval_seeds=self.eval_seeds, git_commit=self.git_commit,
        )

    # -- tools ------------------------------------------------------------
    def _tool_ListSkills(self, args: dict) -> dict:
        skills = []
        for s in list_skills():
            active = self.registry.active(s["name"]) if s["status"] == "ready" else None
            recent = (self.memory.list_evaluations(skill=s["name"], limit=1)
                      if s["status"] == "ready" else [])
            skills.append({
                "name": s["name"], "level": s["level"], "title": s.get("title"),
                "status": s["status"], "description": s["description"],
                "blocked_reason": s.get("blocked_reason"),
                "active_policy": active["policy_key"] if active else None,
                "last_evaluation": recent[0]["metrics"] if recent else None,
                "limits": self.limits.to_dict() if s["status"] == "ready" else None,
            })
        return {"skills": skills}

    def _tool_EvaluateSkill(self, args: dict) -> dict:
        skill_name = args.get("skill")
        if not skill_name:
            raise ToolError("EvaluateSkill requires 'skill'")
        self._require_ready(skill_name)
        loop = self._loop(skill_name)
        active = loop.ensure_baseline()
        policy = args.get("policy", "active")
        if policy == "active":
            key = active["policy_key"]
        elif policy == "baseline":
            key = f"{skill_name}:pd-baseline"
        else:
            key = policy
        exp_id = self.memory.add_experiment(
            name=f"evaluate:{skill_name}", kind="evaluation", skill=skill_name,
            task=loop.task, model_path=self.model_path, git_commit=self.git_commit)
        try:
            if key.endswith(":pd-baseline"):
                result, summary, eval_id = loop.evaluate_baseline(record=True, experiment_id=exp_id)
            else:
                result, summary = loop.evaluate_policy_key(key, experiment_id=exp_id)
            self.memory.finish_experiment(exp_id, "completed", summary)
        except Exception as exc:
            self.memory.finish_experiment(exp_id, "failed", {"error": str(exc)})
            raise
        return {"skill": skill_name, "policy_key": key, "experiment_id": exp_id,
                "evaluation": summary}

    def _tool_TrainSkill(self, args: dict) -> dict:
        skill_name = args.get("skill")
        if not skill_name:
            raise ToolError("TrainSkill requires 'skill'")
        self._require_ready(skill_name)
        lim = self.limits
        total_steps = int(args.get("total_steps", 100000))
        max_seconds = float(args.get("max_seconds", lim.max_seconds))
        workers = int(args.get("workers", 1))
        seed = args.get("seed")
        config = args.get("config") or {}
        # enforce resource limits; clamp to configured ceilings.
        total_steps = max(1, min(total_steps, lim.max_steps))
        max_seconds = max(0.1, min(max_seconds, lim.max_seconds))
        workers = max(1, min(workers, lim.max_workers))
        if not isinstance(config, dict):
            raise ToolError("config must be an object")
        if "total_steps" in config:
            config["total_steps"] = min(int(config["total_steps"]), lim.max_steps)
        if "max_seconds" in config:
            config["max_seconds"] = min(float(config["max_seconds"]), lim.max_seconds)
        if "workers" in config:
            config["workers"] = max(1, min(int(config["workers"]), lim.max_workers))
        job = TrainingJob(
            job_id="job-" + uuid.uuid4().hex[:12], skill=skill_name,
            total_steps=total_steps, max_steps=total_steps, max_seconds=max_seconds,
            workers=workers, memory_limit_mb=lim.memory_limit_mb, seed=seed,
        )
        with self._jobs_lock:
            self._jobs[job.job_id] = job
            if len(self._jobs) > lim.max_jobs_in_memory:
                for old_id in list(self._jobs)[:-lim.max_jobs_in_memory]:
                    old = self._jobs[old_id]
                    if old.status not in ("queued", "running"):
                        del self._jobs[old_id]

        def worker():
            job.status = "running"
            job.started_at = time.time()
            loop = self._loop(skill_name)

            def progress(rec):
                job.progress = {
                    "iteration": rec.get("iteration"),
                    "env_steps": rec.get("env_steps"),
                    "mean_return": rec.get("mean_return"),
                    "mean_success": rec.get("mean_success"),
                    "mean_abs_error": rec.get("mean_abs_error"),
                    "log_std_mean": rec.get("log_std_mean"),
                }

            def cancel_check():
                return job.cancel_event.is_set()

            def resource_check():
                rss = process_rss_mb()
                if rss is not None and rss > lim.memory_limit_mb:
                    job.stop_reason = f"memory_limit({lim.memory_limit_mb} MB)"
                    return "memory_limit"
                return None

            try:
                res = loop.run_cycle(
                    total_steps=total_steps, seed=seed, max_seconds=max_seconds,
                    workers=workers, config_overrides=config,
                    tag="ai-tool", notes="trained via TrainSkill tool",
                    progress_cb=progress, cancel_check=cancel_check,
                    resource_check=resource_check,
                )
                job.result = res
                job.status = res["train_summary"]["status"]
                if job.cancel_event.is_set():
                    job.stop_reason = "cancelled_by_request"
                elif res["train_summary"]["stop_reason"] in ("max_seconds", "memory_limit"):
                    job.stop_reason = res["train_summary"]["stop_reason"]
            except Exception as exc:  # keep job status observable
                job.status = "failed"
                job.error = f"{type(exc).__name__}: {exc}"
            finally:
                job.finished_at = time.time()

        thread = threading.Thread(target=worker, name=job.job_id, daemon=True)
        job._thread = thread  # type: ignore[attr-defined]
        thread.start()
        return {"job_id": job.job_id, "status": job.status, "skill": skill_name,
                "limits": {"total_steps": total_steps, "max_seconds": max_seconds,
                           "workers": workers, "memory_limit_mb": lim.memory_limit_mb}}

    def _tool_GetTrainingStatus(self, args: dict) -> dict:
        job_id = args.get("job_id")
        if job_id:
            job = self._jobs.get(job_id)
            if job is None:
                raise ToolError(f"unknown job_id {job_id!r}")
            return {"job": job.public()}
        with self._jobs_lock:
            jobs = [j.public() for j in self._jobs.values()]
        return {"jobs": jobs}

    def cancel_job(self, job_id: str) -> dict:
        job = self._jobs.get(job_id)
        if job is None:
            raise ToolError(f"unknown job_id {job_id!r}")
        job.cancel_event.set()
        return {"job_id": job_id, "cancel_requested": True, "status": job.status}

    def _tool_CancelTraining(self, args: dict) -> dict:
        job_id = args.get("job_id")
        if not job_id:
            raise ToolError("CancelTraining requires 'job_id'")
        return self.cancel_job(job_id)

    def wait_for_job(self, job_id: str, timeout: float = 60.0,
                     poll_interval: float = 0.05) -> dict:
        job = self._jobs.get(job_id)
        if job is None:
            raise ToolError(f"unknown job_id {job_id!r}")
        deadline = time.time() + timeout
        thread = getattr(job, "_thread", None)
        while thread is not None and thread.is_alive() and time.time() < deadline:
            thread.join(timeout=poll_interval)
        return job.public()

    def _tool_ComparePolicies(self, args: dict) -> dict:
        skill_name = args.get("skill")
        candidate = args.get("candidate")
        if not skill_name or not candidate:
            raise ToolError("ComparePolicies requires 'skill' and 'candidate'")
        self._require_ready(skill_name)
        loop = self._loop(skill_name)
        active = loop.ensure_baseline()
        incumbent_key = active["policy_key"] if args.get("incumbent", "active") == "active" \
            else args["incumbent"]

        def latest_metrics(key):
            rows = self.memory.list_evaluations(skill=skill_name, policy_key=key, limit=1)
            if rows:
                return rows[0]["metrics"]
            if key.endswith(":pd-baseline"):
                _, summary, _ = loop.evaluate_baseline(record=True)
                return summary
            _, summary = loop.evaluate_policy_key(key, record=True)
            return summary

        inc = latest_metrics(incumbent_key)
        cand = latest_metrics(candidate)
        crit = loop.criteria
        comparison = compare_metrics(inc, cand, crit)
        return {"skill": skill_name, "candidate": candidate, "incumbent": incumbent_key,
                "incumbent_metrics": inc, "candidate_metrics": cand,
                "comparison": comparison, "criteria": crit.to_dict()}

    def _tool_LoadCheckpoint(self, args: dict) -> dict:
        key = args.get("checkpoint_key")
        if not key:
            skill_name = args.get("skill")
            if not skill_name:
                raise ToolError("LoadCheckpoint requires 'checkpoint_key' or 'skill'")
            latest = self.checkpoints.latest(skill_name)
            if latest is None:
                raise ToolError(f"no checkpoints stored for skill {skill_name!r}")
            key = latest["checkpoint_key"]
        try:
            policy, rec = self.checkpoints.load(key)
            restored = self.checkpoints.restore_into_registry(key, notes="loaded via LoadCheckpoint tool")
        except RegistryError as exc:
            raise ToolError(str(exc))
        return {"checkpoint": rec, "policy_key": restored["record"]["policy_key"],
                "status": restored["record"]["status"],
                "obs_dim": policy.obs_dim, "action_dim": policy.action_dim,
                "verified_sha256": True}

    def _tool_RollbackPolicy(self, args: dict) -> dict:
        skill_name = args.get("skill")
        if not skill_name:
            raise ToolError("RollbackPolicy requires 'skill'")
        try:
            res = self.registry.rollback(skill_name, args.get("reason", "rollback via AI tool"))
        except RegistryError as exc:
            raise ToolError(str(exc))
        active = self.registry.active(skill_name)
        return {"rolled_back": res, "active_policy": active["policy_key"] if active else None}

    def _tool_ViewExperimentHistory(self, args: dict) -> dict:
        skill_name = args.get("skill")
        limit = int(args.get("limit", 20))
        hist = self.memory.history(skill=skill_name, limit=limit)
        return hist
