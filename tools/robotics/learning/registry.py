"""Policy registry and checkpoint manager.

The registry owns policy versions and their lifecycle:
  candidate -> active (promoted) -> retired (superseded or rolled back)
  candidate -> rejected (failed acceptance)
Rollback restores the most recent retired policy to active and moves the
current active policy to retired. Every transition writes a decision row.
"""
from __future__ import annotations

import hashlib
import json
import os
import shutil
import time
from typing import Optional

from .memory import ExperienceMemory
from .ppo import MLPPolicy


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


class RegistryError(Exception):
    """Invalid policy lifecycle operation."""


class PolicyRegistry:
    def __init__(self, memory: ExperienceMemory, policies_dir: str):
        self.memory = memory
        self.policies_dir = os.path.abspath(policies_dir)
        os.makedirs(self.policies_dir, exist_ok=True)

    # -- registration -----------------------------------------------------
    def register_baseline(self, skill: str, notes: str = "deterministic PD baseline") -> dict:
        key = f"{skill}:pd-baseline"
        return self.memory.register_policy(
            key, skill, kind="baseline", status="active", path=None, sha256=None,
            notes=notes, version=1,
        )

    def register_candidate(self, skill: str, policy: MLPPolicy, parent_key: Optional[str] = None,
                           notes: str = "", tag: Optional[str] = None) -> dict:
        """Write a policy file to the registry directory and record it as candidate."""
        existing = self.memory.list_policies(skill=skill)
        version = max([int(p["version"]) for p in existing] + [0]) + 1
        stamp = time.strftime("%Y%m%dT%H%M%S")
        suffix = f"-{tag}" if tag else ""
        policy_key = f"{skill}:ppo-v{version}-{stamp}{suffix}"
        path = os.path.join(self.policies_dir, policy_key.replace(":", "_").replace("/", "_") + ".json")
        policy.save(path)
        digest = sha256_file(path)
        return self.memory.register_policy(
            policy_key, skill, kind="learned", status="candidate", path=path, sha256=digest,
            obs_dim=policy.obs_dim, action_dim=policy.action_dim, hidden=list(policy.hidden),
            parent_key=parent_key, notes=notes, version=version,
        )

    def verify(self, policy_record: dict) -> bool:
        path = policy_record.get("path")
        digest = policy_record.get("sha256")
        if not path or not digest:
            return False
        if not os.path.isfile(path):
            return False
        return sha256_file(path) == digest

    def load(self, policy_key: str) -> MLPPolicy:
        rec = self.memory.get_policy(policy_key)
        if rec is None:
            raise RegistryError(f"unknown policy {policy_key!r}")
        if rec["kind"] == "baseline" or not rec["path"]:
            raise RegistryError(f"policy {policy_key!r} has no serialized weights (baseline)")
        if not self.verify(rec):
            raise RegistryError(f"checkpoint integrity check failed for {policy_key!r}")
        return MLPPolicy.load(rec["path"])

    # -- lifecycle --------------------------------------------------------
    def promote(self, policy_key: str, reason: str, metrics: Optional[dict] = None) -> dict:
        rec = self.memory.get_policy(policy_key)
        if rec is None:
            raise RegistryError(f"unknown policy {policy_key!r}")
        if rec["kind"] != "learned":
            raise RegistryError("only learned policies can be promoted")
        if not self.verify(rec):
            raise RegistryError(f"policy {policy_key!r} failed file integrity verification")
        if rec["status"] == "active":
            return rec
        incumbent = self.memory.active_policy(rec["skill"])
        if incumbent is not None and incumbent["policy_key"] != policy_key:
            self.memory.set_policy_status(incumbent["policy_key"], "retired")
        self.memory.set_policy_status(policy_key, "active")
        self.memory.record_decision(
            rec["skill"], "promoted",
            from_policy=incumbent["policy_key"] if incumbent else None,
            to_policy=policy_key, reason=reason, metrics=metrics or {},
        )
        return self.memory.get_policy(policy_key)

    def reject(self, policy_key: str, reason: str, metrics: Optional[dict] = None) -> dict:
        rec = self.memory.get_policy(policy_key)
        if rec is None:
            raise RegistryError(f"unknown policy {policy_key!r}")
        if rec["status"] == "active":
            raise RegistryError("cannot reject the active policy; roll back instead")
        self.memory.set_policy_status(policy_key, "rejected", notes=reason)
        self.memory.record_decision(
            rec["skill"], "rejected",
            from_policy=self._active_key(rec["skill"]), to_policy=policy_key,
            reason=reason, metrics=metrics or {},
        )
        return self.memory.get_policy(policy_key)

    def _active_key(self, skill: str) -> Optional[str]:
        active = self.memory.active_policy(skill)
        return active["policy_key"] if active else None

    def rollback(self, skill: str, reason: str = "manual rollback") -> dict:
        current = self.memory.active_policy(skill)
        if current is None:
            raise RegistryError(f"no active policy for skill {skill!r}")
        target = self.memory.previous_policy(skill, exclude_key=current["policy_key"])
        if target is None:
            raise RegistryError(f"no previous policy to roll back to for skill {skill!r}")
        self.memory.set_policy_status(current["policy_key"], "retired")
        self.memory.set_policy_status(target["policy_key"], "active")
        self.memory.record_decision(
            skill, "rolled_back", from_policy=current["policy_key"],
            to_policy=target["policy_key"], reason=reason,
        )
        return {"skill": skill, "from": current["policy_key"], "to": target["policy_key"]}

    def active(self, skill: str) -> Optional[dict]:
        return self.memory.active_policy(skill)


class CheckpointManager:
    """Saves and restores policy checkpoints with SHA-256 verification."""

    def __init__(self, memory: ExperienceMemory, checkpoints_dir: str):
        self.memory = memory
        self.checkpoints_dir = os.path.abspath(checkpoints_dir)
        os.makedirs(self.checkpoints_dir, exist_ok=True)

    def save(self, skill: str, policy: MLPPolicy, step: Optional[int] = None,
             metrics: Optional[dict] = None, policy_key: Optional[str] = None,
             tag: Optional[str] = None) -> dict:
        stamp = time.strftime("%Y%m%dT%H%M%S")
        key = f"{skill}:ckpt-{stamp}-{step if step is not None else 0}" + (f"-{tag}" if tag else "")
        base = key.replace(":", "_").replace("/", "_")
        path = os.path.join(self.checkpoints_dir, base + ".json")
        n = 1
        while os.path.exists(path):
            n += 1
            path = os.path.join(self.checkpoints_dir, f"{base}-{n}.json")
            key = f"{key}-{n}"
        policy.save(path)
        digest = sha256_file(path)
        return self.memory.add_checkpoint(
            key, path, digest, policy_key=policy_key, skill=skill, step=step, metrics=metrics,
        )

    def load(self, checkpoint_key: str) -> tuple:
        """Return (policy, checkpoint_record). Raises RegistryError on hash mismatch."""
        rec = self.memory.get_checkpoint(checkpoint_key)
        if rec is None:
            raise RegistryError(f"unknown checkpoint {checkpoint_key!r}")
        if not os.path.isfile(rec["path"]):
            raise RegistryError(f"checkpoint file missing: {rec['path']}")
        if sha256_file(rec["path"]) != rec["sha256"]:
            raise RegistryError(f"checkpoint integrity check failed for {checkpoint_key!r}")
        return MLPPolicy.load(rec["path"]), rec

    def restore_into_registry(self, checkpoint_key: str, notes: str = "") -> dict:
        policy, rec = self.load(checkpoint_key)
        if not rec.get("skill"):
            raise RegistryError("checkpoint has no skill assigned")
        cand = self.memory.register_policy(
            f"{rec['skill']}:restored-{checkpoint_key}", rec["skill"], kind="learned",
            status="candidate", path=rec["path"], sha256=rec["sha256"],
            obs_dim=policy.obs_dim, action_dim=policy.action_dim, hidden=list(policy.hidden),
            notes=notes or f"restored from checkpoint {checkpoint_key}",
        )
        return {"policy": policy, "record": cand, "checkpoint": rec}

    def latest(self, skill: str) -> Optional[dict]:
        items = self.memory.list_checkpoints(skill=skill, limit=1)
        return items[0] if items else None
