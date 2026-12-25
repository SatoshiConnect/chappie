"""CPU / acceleration benchmark for choosing the Phase 7 training backend."""
from __future__ import annotations

import json
import os
import platform
import sys
import time
from typing import Optional

import numpy as np

from .env import ChappieMotorEnv
from .ppo import PPOConfig, TrainingEngine, MLPPolicy

try:
    import mujoco
except ImportError:  # pragma: no cover
    mujoco = None


def _optional_import(name):
    try:
        mod = __import__(name)
        return {"available": True, "version": getattr(mod, "__version__", "unknown")}
    except Exception as exc:  # pragma: no cover - depends on host packages
        return {"available": False, "error": str(exc)}


def _memory_total_bytes():
    try:
        if sys.platform == "darwin":
            import subprocess
            out = subprocess.check_output(["sysctl", "-n", "hw.memsize"], text=True).strip()
            return int(out)
        with open("/proc/meminfo") as fh:
            for line in fh:
                if line.startswith("MemTotal:"):
                    return int(line.split()[1]) * 1024
    except Exception:  # pragma: no cover
        return None
    return None


def backend_probe() -> dict:
    """Detect available accelerators without assuming CUDA on macOS."""
    info = {
        "platform": platform.platform(),
        "system": platform.system(),
        "machine": platform.machine(),
        "processor": platform.processor(),
        "cpu_count": os.cpu_count(),
        "python": sys.version.split()[0],
        "numpy": np.__version__,
        "mujoco": getattr(mujoco, "__version__", None) if mujoco is not None else None,
        "memory_total_bytes": _memory_total_bytes(),
        "torch": _optional_import("torch"),
        "jax": _optional_import("jax"),
        "gymnasium": _optional_import("gymnasium"),
        "stable_baselines3": _optional_import("stable_baselines3"),
    }
    cuda_available = False
    if info["torch"]["available"]:  # pragma: no cover
        try:
            import torch
            cuda_available = bool(torch.cuda.is_available())
        except Exception:
            cuda_available = False
    info["cuda_available"] = cuda_available
    if info["jax"]["available"]:  # pragma: no cover
        try:
            import jax
            info["jax"]["devices"] = [str(d) for d in jax.devices()]
        except Exception as exc:
            info["jax"]["devices_error"] = str(exc)
    info["selected_backend"] = "numpy-cpu PPO"
    info["selection_reason"] = (
        "Policies are small MLPs (a few thousand parameters); MuJoCo stepping dominates "
        "wall time. numpy PPO runs on CPU without torch/SB3/CUDA and is deterministic. "
        "CUDA is not assumed on macOS; no GPU backend is used."
    )
    return info


def run_benchmark(model_path: Optional[str] = None, train_steps: int = 30000,
                  env_steps: int = 2000, task: str = "single_joint") -> dict:
    out = {"backend": backend_probe()}
    if model_path is None or mujoco is None:
        out["note"] = "model not provided or mujoco missing; backend probe only"
        return out
    env = ChappieMotorEnv(model_path, task=task)
    try:
        # raw MuJoCo stepping
        mujoco.mj_resetData(env.model, env.data)
        steps = max(200, env_steps)
        t0 = time.perf_counter()
        for _ in range(steps):
            mujoco.mj_step(env.model, env.data)
        out["raw_mj_step_steps_per_s"] = round(steps / (time.perf_counter() - t0), 1)
        # full env stepping with zero action
        obs, _ = env.reset(seed=1)
        zero = np.zeros(env.action_space.shape[0])
        t0 = time.perf_counter()
        for i in range(env_steps):
            obs, _, term, trunc, _ = env.step(zero)
            if term or trunc:
                env.reset(seed=1000 + i)
        out["env_steps_per_s"] = round(env_steps / (time.perf_counter() - t0), 1)
        out["env_observation_dim"] = int(env.observation_space.shape[0])
        out["env_action_dim"] = int(env.action_space.shape[0])
        # policy forward latency (batch 1)
        policy = MLPPolicy(int(env.observation_space.shape[0]),
                           int(env.action_space.shape[0]), hidden=(48, 48), seed=1)
        n = 2000
        t0 = time.perf_counter()
        for _ in range(n):
            policy.act(obs, deterministic=True)
        out["policy_forward_us"] = round((time.perf_counter() - t0) / n * 1e6, 1)
        out["policy_param_count"] = int(sum(p.size for layer in policy.actor.params for p in layer))
    finally:
        env.close()
    # small PPO pipeline throughput
    def factory():
        return ChappieMotorEnv(model_path, task=task)
    cfg = PPOConfig(seed=5, total_steps=train_steps, rollout_steps=2048, workers=1,
                    lr=5e-4, epochs=6, minibatch=256, ent_coef=0.0, hidden=(48, 48),
                    log_std_init=-1.5)
    t0 = time.perf_counter()
    result = TrainingEngine(factory, cfg).train()
    wall = time.perf_counter() - t0
    out["ppo_train_steps"] = result.total_steps
    out["ppo_train_wall_s"] = round(wall, 2)
    out["ppo_train_steps_per_s"] = round(result.total_steps / wall, 1)
    out["ppo_status"] = result.status
    return out


if __name__ == "__main__":  # pragma: no cover
    model = os.environ.get("CHAPPIE_MOTOR_MODEL")
    print(json.dumps(run_benchmark(model), indent=2))
