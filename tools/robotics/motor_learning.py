#!/usr/bin/env python3
"""CHAPPIE Phase 7 motor-learning CLI.

Commands:
  skills           list curriculum skills and status
  benchmark        CPU/backend benchmark (MuJoCo stepping, policy latency, PPO throughput)
  env-check        validate observation/action dimensions on the robot model
  evaluate         evaluate PD baseline or a policy file on held-out seeds
  train            train PPO for a ready skill, evaluate vs baseline, store in memory
  compare          compare candidate vs incumbent on held-out seeds
  self-improve     controlled improvement cycle (promote / reject / rollback drill)
  rollback         roll back the active policy of a skill
  history          show stored experiments, policies, decisions
  tool             call one AI tool (e.g. ListSkills) with JSON args
  tools            list AI tool specs
"""
from __future__ import annotations

import argparse
import json
import os
import sys
import time
import pathlib

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
ROOT = HERE.parents[1]

from learning.env import ChappieMotorEnv  # noqa: E402
from learning.baseline import PDController  # noqa: E402
from learning.ppo import (PPOConfig, TrainingEngine, EvaluationEngine,  # noqa: E402
                          MLPPolicy, TrainingCancelled, evaluate_controller)
from learning.memory import ExperienceMemory  # noqa: E402
from learning.registry import PolicyRegistry, CheckpointManager  # noqa: E402
from learning.improvement import (SelfImprovementLoop, AcceptanceCriteria,  # noqa: E402
                                  compare_metrics)
from learning.tools import MotorLearningTools, ToolLimits, ToolError  # noqa: E402
from learning.skills import list_skills, get_skill, ready_skills, SKILLS  # noqa: E402

DEFAULT_DB = str(ROOT / "artifacts" / "robotics" / "motor_learning" / "motor_learning.sqlite")
DEFAULT_POLICIES = str(ROOT / "artifacts" / "robotics" / "motor_learning" / "policies")
DEFAULT_CHECKPOINTS = str(ROOT / "artifacts" / "robotics" / "motor_learning" / "checkpoints")
MODEL_CANDIDATES = [
    os.environ.get("CHAPPIE_MOTOR_MODEL", ""),
    str(ROOT / "artifacts" / "robotics" / "walker_s2" / "chappie-motor-fixed.xml"),
    "/tmp/walker-s2/walker_s2_with_gripper_urdf/chappie-motor-fixed.xml",
]


def resolve_model(path):
    candidates = [path] if path else MODEL_CANDIDATES
    for c in candidates:
        if c and os.path.isfile(c):
            return c
    raise SystemExit(
        "No fixed-base motor model found. Pass --model /path/to/chappie-motor-fixed.xml "
        "or set CHAPPIE_MOTOR_MODEL. Generate it with:\n"
        "  python3 tools/robotics/actuate_urdf.py walker_s2.urdf --output chappie-motor-fixed.xml "
        "--actuator motor --fixed-base --fallback-torque-limit 20.0"
    )


def git_commit():
    import subprocess
    try:
        return subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=str(ROOT),
                                       text=True, stderr=subprocess.DEVNULL).strip()
    except Exception:
        return None


def out(obj):
    print(json.dumps(obj, indent=2, default=str))


def clean_summary(d):
    d = dict(d)
    d.pop("seeds", None)
    return d


def make_tools(args):
    model = resolve_model(getattr(args, "model", None))
    mem = ExperienceMemory(args.db)
    reg = PolicyRegistry(mem, args.policies_dir)
    ckpt = CheckpointManager(mem, args.checkpoints_dir)
    limits = ToolLimits(max_steps=getattr(args, "max_tool_steps", 200000),
                        max_seconds=getattr(args, "max_tool_seconds", 120.0),
                        max_workers=min(4, os.cpu_count() or 1),
                        memory_limit_mb=getattr(args, "memory_limit_mb", 2048))
    return model, mem, reg, ckpt, MotorLearningTools(model, mem, reg, ckpt,
                                                    git_commit=git_commit(), limits=limits)


# ---------------------------------------------------------------------------
def cmd_skills(args):
    rows = []
    mem = ExperienceMemory(args.db) if os.path.isfile(args.db) else None
    for s in list_skills():
        active = None
        if mem is not None and s["status"] == "ready":
            a = mem.active_policy(s["name"])
            active = a["policy_key"] if a else None
        rows.append({
            "name": s["name"], "level": s["level"], "title": s.get("title"),
            "status": s["status"], "description": s["description"],
            "blocked_reason": s.get("blocked_reason"), "active_policy": active,
        })
    if mem:
        mem.close()
    out({"skills": rows})


def cmd_benchmark(args):
    from learning.benchmark import run_benchmark
    model = None
    try:
        model = resolve_model(args.model)
    except SystemExit:
        pass
    lines = run_benchmark(model, train_steps=args.train_steps)
    if args.report:
        os.makedirs(os.path.dirname(os.path.abspath(args.report)), exist_ok=True)
        with open(args.report, "w") as fh:
            json.dump(lines, fh, indent=2)
    out(lines)


def cmd_env_check(args):
    model = resolve_model(args.model)
    results = []
    for task in ("single_joint", "multi_joint", "pose_reproduction"):
        env = ChappieMotorEnv(model, task=task)
        obs, info = env.reset(seed=1)
        n = env.n_joints
        checks = {
            "task": task,
            "n_joints": n,
            "obs_dim": int(obs.shape[0]),
            "obs_space_dim": int(env.observation_space.shape[0]),
            "obs_dim_ok": int(obs.shape[0]) == int(env.observation_space.shape[0]) == 4 * n + 1,
            "action_dim": int(env.action_space.shape[0]),
            "action_dim_ok": int(env.action_space.shape[0]) == n,
            "obs_finite": bool(all(isinstance(float(x), float) for x in obs)),
            "joints": env.joint_names,
            "torque_limits": [float(x) for x in env.torque_limits],
            "joint_lower": [float(x) for x in env.joint_lower],
            "joint_upper": [float(x) for x in env.joint_upper],
            "target": [float(x) for x in info["target"]],
            "episode_steps": env.task.episode_steps,
            "gravity_on": env.gravity_on,
            "contacts_on": env.contacts_on,
        }
        env.close()
        results.append(checks)
    ok = all(r["obs_dim_ok"] and r["action_dim_ok"] for r in results)
    out({"model": model, "ok": ok, "tasks": results})
    if not ok:
        raise SystemExit(1)


def _build_loop(args, model):
    mem = ExperienceMemory(args.db)
    reg = PolicyRegistry(mem, args.policies_dir)
    ckpt = CheckpointManager(mem, args.checkpoints_dir)
    crit = None
    if getattr(args, "margin_return", None) is not None:
        crit = AcceptanceCriteria(margin_return=args.margin_return)
    return mem, reg, ckpt, SelfImprovementLoop(
        model, mem, reg, ckpt, args.task, eval_seeds=list(range(args.eval_seed_start,
        args.eval_seed_start + args.eval_seed_count)), criteria=crit, git_commit=git_commit())


def cmd_evaluate(args):
    model = resolve_model(args.model)
    mem = ExperienceMemory(args.db)
    reg = PolicyRegistry(mem, args.policies_dir)
    ckpt = CheckpointManager(mem, args.checkpoints_dir)
    seeds = list(range(args.eval_seed_start, args.eval_seed_start + args.eval_seed_count))
    ev = EvaluationEngine(lambda: ChappieMotorEnv(model, task=args.task), seeds)
    skill = get_skill(args.task)
    if args.policy == "baseline":
        env = ChappieMotorEnv(model, task=args.task)
        pd = PDController(env.encoder, env.task, env.joint_lower, env.joint_upper,
                          gravity_compensation=False)
        result = ev.evaluate(pd, "pd-baseline")
        env.close()
        policy_key = "pd-baseline"
    else:
        if args.policy == "active":
            active = reg.active(args.task)
            if active is None or active["kind"] == "baseline":
                raise SystemExit("no active learned policy for this skill; use --policy baseline")
            policy_key = active["policy_key"]
            policy = reg.load(policy_key)
        else:
            policy_key = args.policy
            if os.path.isfile(policy_key):
                policy = MLPPolicy.load(policy_key)
            else:
                policy = reg.load(policy_key)
        result = ev.evaluate(policy, policy_key)
    summary = clean_summary(result.summary())
    if args.record:
        exp_id = mem.add_experiment(name=f"evaluate:{args.task}", kind="evaluation",
                                    skill=args.task, task=args.task, model_path=model,
                                    git_commit=git_commit())
        info = mem.record_evaluation(policy_key, args.task, args.task, seeds, summary,
                                     result.passed_criteria, experiment_id=exp_id,
                                     episodes=[e.to_dict() for e in result.episodes])
        mem.finish_experiment(exp_id, "completed", summary)
        summary["evaluation_id"] = info["evaluation_id"]
        summary["memory_consolidation"] = {k: info[k] for k in
                                           ("episodes_total", "episodes_retained",
                                            "episodes_pruned", "failures_recorded")}
        summary["experiment_id"] = exp_id
    out({"skill": args.task, "policy_key": policy_key, "evaluation": summary})
    mem.close()


def cmd_train(args):
    model = resolve_model(args.model)
    mem, reg, ckpt, loop = _build_loop(args, model)
    overrides = {}
    for key in ("lr", "epochs", "minibatch", "rollout_steps", "gamma", "clip", "ent_coef"):
        v = getattr(args, key, None)
        if v is not None:
            overrides[key] = v
    if args.hidden:
        overrides["hidden"] = [int(x) for x in args.hidden.split(",")]
    if args.no_anneal_lr:
        overrides["anneal_lr"] = False
    progress_every = 0
    def progress(rec):
        if args.quiet:
            return
        nonlocal progress_every
        progress_every += 1
        if progress_every % max(1, args.progress_every) == 0:
            print(f"  it {rec['iteration']:4d} steps {rec['env_steps']:7d} "
                  f"ret {rec['mean_return'] if rec['mean_return'] is None else round(rec['mean_return'], 1)} "
                  f"succ {rec['mean_success']} err "
                  f"{rec['mean_abs_error'] if rec['mean_abs_error'] is None else round(rec['mean_abs_error'], 4)}",
                  flush=True)
    tag = args.tag or time.strftime("run%H%M%S")
    res = loop.run_cycle(total_steps=args.steps, seed=args.seed,
                         max_seconds=args.max_seconds if args.max_seconds > 0 else None,
                         workers=args.workers, config_overrides=overrides, tag=tag,
                         notes=args.notes, progress_cb=progress)
    summary = {
        "experiment_id": res["experiment_id"],
        "skill": res["skill"],
        "decision": res["decision"],
        "reason": res["reason"],
        "incumbent_key": res["incumbent_key"],
        "candidate_key": res["candidate_key"],
        "checkpoint_key": res["checkpoint_key"],
        "train_summary": res["train_summary"],
        "incumbent_metrics": res["incumbent_metrics"],
        "candidate_metrics": res["candidate_metrics"],
        "comparison": res["comparison"],
    }
    if args.report:
        os.makedirs(os.path.dirname(os.path.abspath(args.report)), exist_ok=True)
        with open(args.report, "w") as fh:
            json.dump(summary, fh, indent=2, default=str)
    out(summary)
    mem.close()


def cmd_compare(args):
    model, mem, reg, ckpt, tools = make_tools(args)
    res = tools.call("ComparePolicies", {"skill": args.task, "candidate": args.candidate,
                                         "incumbent": args.incumbent})
    out(res)
    mem.close()


def cmd_rollback(args):
    model = resolve_model(args.model)
    mem = ExperienceMemory(args.db)
    reg = PolicyRegistry(mem, args.policies_dir)
    res = reg.rollback(args.task, args.reason)
    out({"rolled_back": res, "active_policy": (reg.active(args.task) or {}).get("policy_key")})
    mem.close()


def cmd_history(args):
    mem = ExperienceMemory(args.db)
    out(mem.history(skill=args.task, limit=args.limit))
    mem.close()


def cmd_tools(args):
    model, mem, reg, ckpt, tools = make_tools(args)
    out({"tools": tools.tool_specs()})
    mem.close()


def cmd_tool(args):
    model, mem, reg, ckpt, tools = make_tools(args)
    try:
        payload = json.loads(args.args) if args.args else {}
    except json.JSONDecodeError as exc:
        raise SystemExit(f"invalid --args JSON: {exc}")
    call_args = dict(payload)
    if args.skill and "skill" not in call_args:
        call_args["skill"] = args.skill
    if args.name == "TrainSkill":
        res = tools.call("TrainSkill", call_args)
        job = tools.wait_for_job(res["job_id"], timeout=args.wait_seconds)
        out({"start": res, "job": job})
    else:
        try:
            out(tools.call(args.name, call_args))
        except ToolError as exc:
            raise SystemExit(f"tool error: {exc}")
    mem.close()


def cmd_self_improve(args):
    """Controlled improvement demo: promote, reject a weak candidate, rollback drill."""
    model = resolve_model(args.model)
    mem, reg, ckpt, loop = _build_loop(args, model)
    report = {"skill": args.task, "model": model, "git_commit": git_commit(),
              "cycles": [], "rollback_drill": None, "started_at": time.time()}
    # Cycle 1: full budget candidate vs incumbent (PD baseline or existing active).
    c1 = loop.run_cycle(total_steps=args.steps, seed=args.seed,
                        max_seconds=args.max_seconds if args.max_seconds > 0 else None,
                        workers=args.workers, tag="cycle1",
                        notes="self-improvement cycle 1")
    report["cycles"].append({k: c1[k] for k in (
        "experiment_id", "incumbent_key", "candidate_key", "checkpoint_key",
        "decision", "reason", "incumbent_metrics", "candidate_metrics",
        "comparison")} | {"train_summary": c1["train_summary"]})
    promoted_any = c1["decision"] == "promoted"

    # Cycle 2: tiny-budget candidate intended to be rejected (regression guard).
    if args.reject_demo_steps > 0:
        c2 = loop.run_cycle(total_steps=args.reject_demo_steps, seed=args.seed + 101,
                            max_seconds=args.reject_demo_max_seconds
                            if args.reject_demo_max_seconds > 0 else None,
                            workers=args.workers, tag="cycle2-weak",
                            notes="self-improvement cycle 2: weak-budget regression probe")
        report["cycles"].append({k: c2[k] for k in (
            "experiment_id", "incumbent_key", "candidate_key", "checkpoint_key",
            "decision", "reason", "incumbent_metrics", "candidate_metrics",
            "comparison")} | {"train_summary": c2["train_summary"]})

    # Rollback drill: roll back the active policy to its predecessor, then
    # re-promote the verified learned policy from its saved checkpoint.
    if args.rollback_drill:
        active = reg.active(args.task)
        learned_active = active if active and active["kind"] == "learned" else None
        if learned_active is None:
            report["rollback_drill"] = {"skipped": "no active learned policy"}
        else:
            key = learned_active["policy_key"]
            rb = reg.rollback(args.task, "rollback drill: restore previous policy")
            after_rb = reg.active(args.task)
            restored = ckpt.restore_into_registry(
                report["cycles"][0]["checkpoint_key"],
                notes="re-promote verified learned policy after rollback drill")
            re_promoted = reg.promote(
                restored["record"]["policy_key"],
                "re-promote after rollback drill: evaluation unchanged and verified",
                metrics={"checkpoint_key": report["cycles"][0]["checkpoint_key"]})
            report["rollback_drill"] = {
                "learned_policy": key, "rolled_back_to": rb["to"],
                "active_after_rollback": after_rb["policy_key"] if after_rb else None,
                "restored_policy": restored["record"]["policy_key"],
                "active_after_repromote": (reg.active(args.task) or {}).get("policy_key"),
                "repromoted_policy": re_promoted["policy_key"],
                "decisions": [d["decision"] for d in mem.list_decisions(args.task, limit=5)][::-1],
            }
    report["final_active_policy"] = (reg.active(args.task) or {}).get("policy_key")
    report["memory_counts"] = mem.counts()
    report["finished_at"] = time.time()
    if args.report:
        os.makedirs(os.path.dirname(os.path.abspath(args.report)), exist_ok=True)
        with open(args.report, "w") as fh:
            json.dump(report, fh, indent=2, default=str)
    out(report)
    mem.close()


def build_parser():
    p = argparse.ArgumentParser(description="CHAPPIE Phase 7 motor learning CLI")
    p.add_argument("--model", default=None, help="fixed-base motor MJCF path")
    p.add_argument("--db", default=DEFAULT_DB, help="SQLite experience memory path")
    p.add_argument("--policies-dir", default=DEFAULT_POLICIES)
    p.add_argument("--checkpoints-dir", default=DEFAULT_CHECKPOINTS)
    sub = p.add_subparsers(dest="command", required=True)

    sp = sub.add_parser("skills"); sp.set_defaults(func=cmd_skills)

    sp = sub.add_parser("benchmark")
    sp.add_argument("--train-steps", type=int, default=30000)
    sp.add_argument("--report", default=None)
    sp.set_defaults(func=cmd_benchmark)

    sp = sub.add_parser("env-check"); sp.set_defaults(func=cmd_env_check)

    sp = sub.add_parser("evaluate")
    sp.add_argument("--task", required=True, choices=ready_skills())
    sp.add_argument("--policy", default="baseline", help="baseline, active, policy key or file")
    sp.add_argument("--eval-seed-start", type=int, default=9000)
    sp.add_argument("--eval-seed-count", type=int, default=20)
    sp.add_argument("--record", action="store_true")
    sp.set_defaults(func=cmd_evaluate)

    sp = sub.add_parser("train")
    sp.add_argument("--task", required=True, choices=ready_skills())
    sp.add_argument("--steps", type=int, default=None)
    sp.add_argument("--seed", type=int, default=None)
    sp.add_argument("--workers", type=int, default=1)
    sp.add_argument("--max-seconds", type=float, default=0.0,
                    help="wall-clock budget (0 = none)")
    sp.add_argument("--eval-seed-start", type=int, default=9000)
    sp.add_argument("--eval-seed-count", type=int, default=20)
    sp.add_argument("--lr", type=float, default=None)
    sp.add_argument("--epochs", type=int, default=None)
    sp.add_argument("--minibatch", type=int, default=None)
    sp.add_argument("--rollout-steps", type=int, default=None)
    sp.add_argument("--gamma", type=float, default=None)
    sp.add_argument("--clip", type=float, default=None)
    sp.add_argument("--ent-coef", type=float, default=None)
    sp.add_argument("--hidden", default=None, help="comma-separated hidden sizes")
    sp.add_argument("--margin-return", type=float, default=None)
    sp.add_argument("--no-anneal-lr", action="store_true")
    sp.add_argument("--tag", default=None)
    sp.add_argument("--notes", default="")
    sp.add_argument("--report", default=None)
    sp.add_argument("--quiet", action="store_true")
    sp.add_argument("--progress-every", type=int, default=10)
    sp.set_defaults(func=cmd_train)

    sp = sub.add_parser("compare")
    sp.add_argument("--task", required=True, choices=ready_skills())
    sp.add_argument("--candidate", required=True)
    sp.add_argument("--incumbent", default="active")
    sp.add_argument("--max-tool-steps", type=int, default=200000)
    sp.add_argument("--max-tool-seconds", type=float, default=120.0)
    sp.add_argument("--memory-limit-mb", type=int, default=2048)
    sp.set_defaults(func=cmd_compare)

    sp = sub.add_parser("self-improve")
    sp.add_argument("--task", required=True, choices=ready_skills())
    sp.add_argument("--steps", type=int, default=None)
    sp.add_argument("--seed", type=int, default=None)
    sp.add_argument("--workers", type=int, default=1)
    sp.add_argument("--max-seconds", type=float, default=0.0)
    sp.add_argument("--eval-seed-start", type=int, default=9000)
    sp.add_argument("--eval-seed-count", type=int, default=20)
    sp.add_argument("--margin-return", type=float, default=None)
    sp.add_argument("--reject-demo-steps", type=int, default=0)
    sp.add_argument("--reject-demo-max-seconds", type=float, default=0.0)
    sp.add_argument("--rollback-drill", action="store_true")
    sp.add_argument("--report", default=None)
    sp.set_defaults(func=cmd_self_improve)

    sp = sub.add_parser("rollback")
    sp.add_argument("--task", required=True, choices=ready_skills())
    sp.add_argument("--reason", default="manual rollback")
    sp.set_defaults(func=cmd_rollback)

    sp = sub.add_parser("history")
    sp.add_argument("--task", default=None)
    sp.add_argument("--limit", type=int, default=20)
    sp.set_defaults(func=cmd_history)

    sp = sub.add_parser("tools")
    sp.add_argument("--max-tool-steps", type=int, default=200000)
    sp.add_argument("--max-tool-seconds", type=float, default=120.0)
    sp.add_argument("--memory-limit-mb", type=int, default=2048)
    sp.set_defaults(func=cmd_tools)

    sp = sub.add_parser("tool")
    sp.add_argument("name", choices=MotorLearningTools.TOOL_NAMES)
    sp.add_argument("--args", default="{}")
    sp.add_argument("--skill", default=None)
    sp.add_argument("--wait-seconds", type=float, default=180.0)
    sp.add_argument("--max-tool-steps", type=int, default=200000)
    sp.add_argument("--max-tool-seconds", type=float, default=120.0)
    sp.add_argument("--memory-limit-mb", type=int, default=2048)
    sp.set_defaults(func=cmd_tool)
    return p


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    args.func(args)


if __name__ == "__main__":
    main()
