"""SQLite experience memory with selective consolidation.

Entities (tables):
  experiments    one training/evaluation run (config, seed, model, status)
  skills         curriculum skill definitions (level, task, status)
  policies       registered policy versions (baseline / learned), status
  checkpoints    saved policy files with SHA-256 and metrics
  evaluations    held-out evaluation summaries per policy and skill
  episodes       retained episode summaries (not raw simulation frames)
  failure_events compact record of every failed episode (always kept)
  decisions      promotion / rejection / rollback audit trail

Selective consolidation: an evaluation stores aggregate statistics and a small
representative set of episodes (best K, worst K and all failures). All other
episode rows are pruned; every failure still leaves a compact ``failure_events``
row. Raw simulation frames are never stored.
"""
from __future__ import annotations

import json
import sqlite3
import threading
import time
from typing import Optional

SCHEMA = """
PRAGMA journal_mode=WAL;
PRAGMA foreign_keys=ON;

CREATE TABLE IF NOT EXISTS experiments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    skill TEXT,
    task TEXT,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    seed INTEGER,
    model_path TEXT,
    git_commit TEXT,
    config_json TEXT,
    summary_json TEXT,
    wall_time_s REAL,
    created_at REAL NOT NULL
);

CREATE TABLE IF NOT EXISTS skills (
    name TEXT PRIMARY KEY,
    level INTEGER NOT NULL,
    task TEXT,
    status TEXT NOT NULL,
    description TEXT,
    joints_json TEXT,
    criteria_json TEXT,
    created_at REAL NOT NULL,
    updated_at REAL NOT NULL
);

CREATE TABLE IF NOT EXISTS policies (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    policy_key TEXT UNIQUE NOT NULL,
    skill TEXT NOT NULL,
    kind TEXT NOT NULL,
    version INTEGER NOT NULL,
    status TEXT NOT NULL,
    path TEXT,
    sha256 TEXT,
    obs_dim INTEGER,
    action_dim INTEGER,
    hidden_json TEXT,
    parent_key TEXT,
    notes TEXT,
    created_at REAL NOT NULL,
    updated_at REAL NOT NULL
);

CREATE TABLE IF NOT EXISTS checkpoints (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    checkpoint_key TEXT UNIQUE NOT NULL,
    policy_key TEXT,
    skill TEXT,
    step INTEGER,
    path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    metrics_json TEXT,
    created_at REAL NOT NULL
);

CREATE TABLE IF NOT EXISTS evaluations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    policy_key TEXT NOT NULL,
    skill TEXT NOT NULL,
    experiment_id INTEGER,
    task TEXT,
    seeds_json TEXT,
    metrics_json TEXT,
    passed INTEGER NOT NULL,
    created_at REAL NOT NULL
);

CREATE TABLE IF NOT EXISTS episodes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    evaluation_id INTEGER,
    experiment_id INTEGER,
    policy_key TEXT,
    skill TEXT,
    seed INTEGER,
    return_value REAL,
    success INTEGER,
    mean_abs_error REAL,
    final_abs_error REAL,
    time_in_band_s REAL,
    effort_rms REAL,
    limit_violations INTEGER,
    steps INTEGER,
    hack_flags_json TEXT,
    retained INTEGER NOT NULL DEFAULT 1,
    retention_reason TEXT,
    created_at REAL NOT NULL
);

CREATE TABLE IF NOT EXISTS failure_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    experiment_id INTEGER,
    evaluation_id INTEGER,
    policy_key TEXT,
    skill TEXT,
    seed INTEGER,
    kind TEXT NOT NULL,
    detail TEXT,
    return_value REAL,
    created_at REAL NOT NULL
);

CREATE TABLE IF NOT EXISTS decisions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    skill TEXT NOT NULL,
    decision TEXT NOT NULL,
    from_policy TEXT,
    to_policy TEXT,
    reason TEXT,
    metrics_json TEXT,
    created_at REAL NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_eval_policy ON evaluations(policy_key, skill);
CREATE INDEX IF NOT EXISTS idx_episodes_eval ON episodes(evaluation_id);
CREATE INDEX IF NOT EXISTS idx_policies_skill ON policies(skill, status);
CREATE INDEX IF NOT EXISTS idx_failure_skill ON failure_events(skill);
"""


def _dumps(obj) -> str:
    return json.dumps(obj, sort_keys=True, default=_json_default)


def _json_default(obj):
    try:
        import numpy as np
        if isinstance(obj, (np.floating, np.integer)):
            return obj.item()
        if isinstance(obj, np.ndarray):
            return obj.tolist()
    except ImportError:  # pragma: no cover
        pass
    raise TypeError(f"not JSON serializable: {type(obj)}")


def _loads(text, default=None):
    if text is None:
        return default
    return json.loads(text)


class ExperienceMemory:
    """Thread-safe SQLite store for experiments, policies and experience."""

    def __init__(self, path: str = ":memory:"):
        self.path = str(path)
        self._lock = threading.RLock()
        self._conn = sqlite3.connect(self.path, check_same_thread=False)
        self._conn.row_factory = sqlite3.Row
        with self._lock:
            self._conn.executescript(SCHEMA)
            self._conn.commit()

    def close(self):
        with self._lock:
            self._conn.close()

    def schema(self) -> list:
        with self._lock:
            rows = self._conn.execute(
                "SELECT name, sql FROM sqlite_master WHERE type='table' ORDER BY name"
            ).fetchall()
        return [{"table": r["name"], "sql": r["sql"]} for r in rows]

    # -- skills ------------------------------------------------------------
    def upsert_skill(self, name: str, level: int, task: str, status: str,
                     description: str = "", joints=None, criteria=None):
        now = time.time()
        with self._lock:
            self._conn.execute(
                """INSERT INTO skills(name, level, task, status, description, joints_json,
                       criteria_json, created_at, updated_at)
                   VALUES(?,?,?,?,?,?,?,?,?)
                   ON CONFLICT(name) DO UPDATE SET level=excluded.level, task=excluded.task,
                       status=excluded.status, description=excluded.description,
                       joints_json=excluded.joints_json, criteria_json=excluded.criteria_json,
                       updated_at=excluded.updated_at""",
                (name, int(level), task, status, description, _dumps(joints or []),
                 _dumps(criteria or {}), now, now),
            )
            self._conn.commit()

    def list_skills(self) -> list:
        with self._lock:
            rows = self._conn.execute("SELECT * FROM skills ORDER BY level, name").fetchall()
        out = []
        for r in rows:
            d = dict(r)
            d["joints"] = _loads(d.pop("joints_json"), [])
            d["criteria"] = _loads(d.pop("criteria_json"), {})
            out.append(d)
        return out

    # -- experiments -------------------------------------------------------
    def add_experiment(self, name: str, kind: str, status: str = "running",
                       skill: Optional[str] = None, task: Optional[str] = None,
                       seed: Optional[int] = None, model_path: Optional[str] = None,
                       git_commit: Optional[str] = None, config: Optional[dict] = None,
                       summary: Optional[dict] = None, wall_time_s: Optional[float] = None) -> int:
        with self._lock:
            cur = self._conn.execute(
                """INSERT INTO experiments(name, skill, task, kind, status, seed, model_path,
                       git_commit, config_json, summary_json, wall_time_s, created_at)
                   VALUES(?,?,?,?,?,?,?,?,?,?,?,?)""",
                (name, skill, task, kind, status, seed, model_path, git_commit,
                 _dumps(config or {}), _dumps(summary or {}), wall_time_s, time.time()),
            )
            self._conn.commit()
            return int(cur.lastrowid)

    def finish_experiment(self, experiment_id: int, status: str, summary: Optional[dict] = None,
                          wall_time_s: Optional[float] = None):
        with self._lock:
            self._conn.execute(
                "UPDATE experiments SET status=?, summary_json=?, wall_time_s=? WHERE id=?",
                (status, _dumps(summary or {}), wall_time_s, int(experiment_id)),
            )
            self._conn.commit()

    def get_experiment(self, experiment_id: int) -> Optional[dict]:
        with self._lock:
            row = self._conn.execute("SELECT * FROM experiments WHERE id=?",
                                     (int(experiment_id),)).fetchone()
        if row is None:
            return None
        d = dict(row)
        d["config"] = _loads(d.pop("config_json"), {})
        d["summary"] = _loads(d.pop("summary_json"), {})
        return d

    def list_experiments(self, skill: Optional[str] = None, limit: int = 50) -> list:
        with self._lock:
            if skill:
                rows = self._conn.execute(
                    "SELECT * FROM experiments WHERE skill=? ORDER BY id DESC LIMIT ?",
                    (skill, int(limit))).fetchall()
            else:
                rows = self._conn.execute(
                    "SELECT * FROM experiments ORDER BY id DESC LIMIT ?", (int(limit),)).fetchall()
        out = []
        for r in rows:
            d = dict(r)
            d["config"] = _loads(d.pop("config_json"), {})
            d["summary"] = _loads(d.pop("summary_json"), {})
            out.append(d)
        return out

    # -- policies ----------------------------------------------------------
    def _next_version(self, skill: str) -> int:
        row = self._conn.execute(
            "SELECT COALESCE(MAX(version), 0) AS v FROM policies WHERE skill=?", (skill,)).fetchone()
        return int(row["v"]) + 1

    def register_policy(self, policy_key: str, skill: str, kind: str, status: str,
                        path: Optional[str] = None, sha256: Optional[str] = None,
                        obs_dim: Optional[int] = None, action_dim: Optional[int] = None,
                        hidden=None, parent_key: Optional[str] = None, notes: str = "",
                        version: Optional[int] = None) -> dict:
        now = time.time()
        with self._lock:
            existing = self._conn.execute(
                "SELECT * FROM policies WHERE policy_key=?", (policy_key,)).fetchone()
            if existing is not None:
                return self._policy_row(existing)
            if version is None:
                version = self._next_version(skill)
            self._conn.execute(
                """INSERT INTO policies(policy_key, skill, kind, version, status, path, sha256,
                       obs_dim, action_dim, hidden_json, parent_key, notes, created_at, updated_at)
                   VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)""",
                (policy_key, skill, kind, int(version), status, path, sha256,
                 obs_dim, action_dim, _dumps(hidden or []), parent_key, notes, now, now),
            )
            self._conn.commit()
            row = self._conn.execute("SELECT * FROM policies WHERE policy_key=?",
                                     (policy_key,)).fetchone()
        return self._policy_row(row)

    @staticmethod
    def _policy_row(row) -> dict:
        d = dict(row)
        d["hidden"] = _loads(d.pop("hidden_json"), [])
        return d

    def get_policy(self, policy_key: str) -> Optional[dict]:
        with self._lock:
            row = self._conn.execute("SELECT * FROM policies WHERE policy_key=?",
                                     (policy_key,)).fetchone()
        return self._policy_row(row) if row is not None else None

    def list_policies(self, skill: Optional[str] = None, status: Optional[str] = None) -> list:
        q = "SELECT * FROM policies"
        args, clauses = [], []
        if skill:
            clauses.append("skill=?")
            args.append(skill)
        if status:
            clauses.append("status=?")
            args.append(status)
        if clauses:
            q += " WHERE " + " AND ".join(clauses)
        q += " ORDER BY id DESC"
        with self._lock:
            rows = self._conn.execute(q, args).fetchall()
        return [self._policy_row(r) for r in rows]

    def active_policy(self, skill: str) -> Optional[dict]:
        with self._lock:
            row = self._conn.execute(
                "SELECT * FROM policies WHERE skill=? AND status='active' ORDER BY id DESC LIMIT 1",
                (skill,)).fetchone()
        return self._policy_row(row) if row is not None else None

    def previous_policy(self, skill: str, exclude_key: str) -> Optional[dict]:
        """Most recent retired policy for a skill (rollback target)."""
        with self._lock:
            row = self._conn.execute(
                """SELECT * FROM policies WHERE skill=? AND status='retired'
                   AND policy_key != ? ORDER BY updated_at DESC, id DESC LIMIT 1""",
                (skill, exclude_key)).fetchone()
        return self._policy_row(row) if row is not None else None

    def set_policy_status(self, policy_key: str, status: str, notes: Optional[str] = None):
        with self._lock:
            if notes is None:
                self._conn.execute(
                    "UPDATE policies SET status=?, updated_at=? WHERE policy_key=?",
                    (status, time.time(), policy_key))
            else:
                self._conn.execute(
                    "UPDATE policies SET status=?, notes=?, updated_at=? WHERE policy_key=?",
                    (status, notes, time.time(), policy_key))
            self._conn.commit()

    def record_decision(self, skill: str, decision: str, from_policy: Optional[str],
                        to_policy: Optional[str], reason: str, metrics=None) -> int:
        with self._lock:
            cur = self._conn.execute(
                """INSERT INTO decisions(skill, decision, from_policy, to_policy, reason,
                       metrics_json, created_at) VALUES(?,?,?,?,?,?,?)""",
                (skill, decision, from_policy, to_policy, reason, _dumps(metrics or {}),
                 time.time()),
            )
            self._conn.commit()
            return int(cur.lastrowid)

    def list_decisions(self, skill: Optional[str] = None, limit: int = 100) -> list:
        with self._lock:
            if skill:
                rows = self._conn.execute(
                    "SELECT * FROM decisions WHERE skill=? ORDER BY id DESC LIMIT ?",
                    (skill, int(limit))).fetchall()
            else:
                rows = self._conn.execute(
                    "SELECT * FROM decisions ORDER BY id DESC LIMIT ?", (int(limit),)).fetchall()
        out = []
        for r in rows:
            d = dict(r)
            d["metrics"] = _loads(d.pop("metrics_json"), {})
            out.append(d)
        return out

    # -- checkpoints -------------------------------------------------------
    def add_checkpoint(self, checkpoint_key: str, path: str, sha256: str,
                       policy_key: Optional[str] = None, skill: Optional[str] = None,
                       step: Optional[int] = None, metrics: Optional[dict] = None) -> dict:
        with self._lock:
            self._conn.execute(
                """INSERT INTO checkpoints(checkpoint_key, policy_key, skill, step, path,
                       sha256, metrics_json, created_at) VALUES(?,?,?,?,?,?,?,?)""",
                (checkpoint_key, policy_key, skill, step, path, sha256,
                 _dumps(metrics or {}), time.time()),
            )
            self._conn.commit()
            row = self._conn.execute("SELECT * FROM checkpoints WHERE checkpoint_key=?",
                                     (checkpoint_key,)).fetchone()
        return self._checkpoint_row(row)

    @staticmethod
    def _checkpoint_row(row) -> dict:
        d = dict(row)
        d["metrics"] = _loads(d.pop("metrics_json"), {})
        return d

    def update_checkpoint(self, checkpoint_key: str, metrics=None, policy_key=None):
        with self._lock:
            if metrics is not None:
                self._conn.execute("UPDATE checkpoints SET metrics_json=? WHERE checkpoint_key=?",
                                   (_dumps(metrics), checkpoint_key))
            if policy_key is not None:
                self._conn.execute("UPDATE checkpoints SET policy_key=? WHERE checkpoint_key=?",
                                   (policy_key, checkpoint_key))
            self._conn.commit()

    def get_checkpoint(self, checkpoint_key: str) -> Optional[dict]:
        with self._lock:
            row = self._conn.execute("SELECT * FROM checkpoints WHERE checkpoint_key=?",
                                     (checkpoint_key,)).fetchone()
        return self._checkpoint_row(row) if row is not None else None

    def list_checkpoints(self, skill: Optional[str] = None, limit: int = 50) -> list:
        with self._lock:
            if skill:
                rows = self._conn.execute(
                    "SELECT * FROM checkpoints WHERE skill=? ORDER BY id DESC LIMIT ?",
                    (skill, int(limit))).fetchall()
            else:
                rows = self._conn.execute(
                    "SELECT * FROM checkpoints ORDER BY id DESC LIMIT ?", (int(limit),)).fetchall()
        return [self._checkpoint_row(r) for r in rows]

    # -- evaluations and selective episode storage -------------------------
    def record_evaluation(self, policy_key: str, skill: str, task: str, seeds,
                          metrics: dict, passed: bool, experiment_id: Optional[int] = None,
                          episodes: Optional[list] = None, keep_top: int = 5,
                          keep_bottom: int = 5, keep_all_failures: bool = True) -> dict:
        """Store an evaluation summary plus a selectively consolidated episode set.

        ``episodes`` is a list of dicts (EvalEpisode.to_dict()). Only aggregate
        metrics, the best ``keep_top`` and worst ``keep_bottom`` episodes and
        all failing episodes are retained; every failure also creates a compact
        ``failure_events`` row.
        """
        now = time.time()
        with self._lock:
            cur = self._conn.execute(
                """INSERT INTO evaluations(policy_key, skill, experiment_id, task, seeds_json,
                       metrics_json, passed, created_at) VALUES(?,?,?,?,?,?,?,?)""",
                (policy_key, skill, experiment_id, task, _dumps(list(seeds)),
                 _dumps(metrics), 1 if passed else 0, now),
            )
            eval_id = int(cur.lastrowid)
            episodes = episodes or []
            retained, pruned, failures = [], 0, 0
            if episodes:
                order = sorted(range(len(episodes)),
                               key=lambda i: float(episodes[i].get("return", 0.0)))
                keep_idx = set(order[:keep_bottom]) | set(order[-keep_top:]) if keep_top > 0 else set(order)
                for rank, i in enumerate(order):
                    ep = episodes[i]
                    failed = (not ep.get("success", False)) or ep.get("limit_violations", 0) > 0 \
                        or bool(ep.get("hack_flags"))
                    reason = []
                    if i in keep_idx:
                        reason.append("top" if i in order[-keep_top:] else "bottom")
                    if failed:
                        failures += 1
                        pkind = "hack_flag" if ep.get("hack_flags") else (
                            "limit_violation" if ep.get("limit_violations", 0) > 0 else "task_failure")
                        self._conn.execute(
                            """INSERT INTO failure_events(experiment_id, evaluation_id, policy_key,
                                   skill, seed, kind, detail, return_value, created_at)
                               VALUES(?,?,?,?,?,?,?,?,?)""",
                            (experiment_id, eval_id, policy_key, skill, ep.get("seed"), pkind,
                             _dumps({"hack_flags": ep.get("hack_flags", []),
                                     "limit_violations": ep.get("limit_violations", 0),
                                     "mean_abs_error": ep.get("mean_abs_error"),
                                     "final_abs_error": ep.get("final_abs_error")}),
                             ep.get("return"), now),
                        )
                        if keep_all_failures:
                            reason.append("failure")
                    if reason:
                        self._conn.execute(
                            """INSERT INTO episodes(evaluation_id, experiment_id, policy_key, skill,
                                   seed, return_value, success, mean_abs_error, final_abs_error,
                                   time_in_band_s, effort_rms, limit_violations, steps,
                                   hack_flags_json, retained, retention_reason, created_at)
                               VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,1,?,?)""",
                            (eval_id, experiment_id, policy_key, skill, ep.get("seed"),
                             ep.get("return"), 1 if ep.get("success") else 0,
                             ep.get("mean_abs_error"), ep.get("final_abs_error"),
                             ep.get("time_in_band_s"), ep.get("effort_rms"),
                             ep.get("limit_violations", 0), ep.get("steps"),
                             _dumps(ep.get("hack_flags", [])), ",".join(reason), now),
                        )
                        retained.append(ep.get("seed"))
                    else:
                        pruned += 1
            metrics_out = dict(metrics)
            metrics_out["memory_consolidation"] = {
                "episodes_total": len(episodes),
                "episodes_retained": len(retained),
                "episodes_pruned": pruned,
                "failures_recorded": failures,
                "keep_top": keep_top,
                "keep_bottom": keep_bottom,
            }
            self._conn.execute("UPDATE evaluations SET metrics_json=? WHERE id=?",
                               (_dumps(metrics_out), eval_id))
            self._conn.commit()
        return {"evaluation_id": eval_id, "episodes_total": len(episodes),
                "episodes_retained": len(retained), "episodes_pruned": pruned,
                "failures_recorded": failures}

    def get_evaluation(self, evaluation_id: int) -> Optional[dict]:
        with self._lock:
            row = self._conn.execute("SELECT * FROM evaluations WHERE id=?",
                                     (int(evaluation_id),)).fetchone()
        if row is None:
            return None
        d = dict(row)
        d["seeds"] = _loads(d.pop("seeds_json"), [])
        d["metrics"] = _loads(d.pop("metrics_json"), {})
        d["passed"] = bool(d["passed"])
        return d

    def list_evaluations(self, skill: Optional[str] = None, policy_key: Optional[str] = None,
                         limit: int = 50) -> list:
        clauses, args = [], []
        if skill:
            clauses.append("skill=?")
            args.append(skill)
        if policy_key:
            clauses.append("policy_key=?")
            args.append(policy_key)
        q = "SELECT * FROM evaluations"
        if clauses:
            q += " WHERE " + " AND ".join(clauses)
        q += " ORDER BY id DESC LIMIT ?"
        args.append(int(limit))
        with self._lock:
            rows = self._conn.execute(q, args).fetchall()
        out = []
        for r in rows:
            d = dict(r)
            d["seeds"] = _loads(d.pop("seeds_json"), [])
            d["metrics"] = _loads(d.pop("metrics_json"), {})
            d["passed"] = bool(d["passed"])
            out.append(d)
        return out

    def list_episodes(self, evaluation_id: Optional[int] = None, skill: Optional[str] = None,
                      limit: int = 200) -> list:
        clauses, args = [], []
        if evaluation_id is not None:
            clauses.append("evaluation_id=?")
            args.append(int(evaluation_id))
        if skill:
            clauses.append("skill=?")
            args.append(skill)
        q = "SELECT * FROM episodes"
        if clauses:
            q += " WHERE " + " AND ".join(clauses)
        q += " ORDER BY id LIMIT ?"
        args.append(int(limit))
        with self._lock:
            rows = self._conn.execute(q, args).fetchall()
        out = []
        for r in rows:
            d = dict(r)
            d["hack_flags"] = _loads(d.pop("hack_flags_json"), [])
            out.append(d)
        return out

    def list_failure_events(self, skill: Optional[str] = None, limit: int = 200) -> list:
        with self._lock:
            if skill:
                rows = self._conn.execute(
                    "SELECT * FROM failure_events WHERE skill=? ORDER BY id DESC LIMIT ?",
                    (skill, int(limit))).fetchall()
            else:
                rows = self._conn.execute(
                    "SELECT * FROM failure_events ORDER BY id DESC LIMIT ?",
                    (int(limit),)).fetchall()
        out = []
        for r in rows:
            d = dict(r)
            d["detail"] = _loads(d.pop("detail"), {})
            out.append(d)
        return out

    def history(self, skill: Optional[str] = None, limit: int = 50) -> dict:
        return {
            "skill": skill,
            "skills": self.list_skills(),
            "policies": self.list_policies(skill=skill),
            "evaluations": self.list_evaluations(skill=skill, limit=limit),
            "experiments": self.list_experiments(skill=skill, limit=limit),
            "decisions": self.list_decisions(skill=skill, limit=limit),
            "checkpoints": self.list_checkpoints(skill=skill, limit=limit),
            "failure_count": len(self.list_failure_events(skill=skill, limit=10000)),
        }

    def counts(self) -> dict:
        tables = ["experiments", "skills", "policies", "checkpoints", "evaluations",
                  "episodes", "failure_events", "decisions"]
        with self._lock:
            return {t: int(self._conn.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0])
                    for t in tables}
