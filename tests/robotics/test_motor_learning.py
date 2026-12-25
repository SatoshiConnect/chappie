"""Phase 7 motor-learning regression tests (fast; no long training).

Tests that need MuJoCo use a tiny synthetic 4-joint MJCF fixture and are skipped
when mujoco is not installed, so the static preflight job only needs numpy.
"""
import json
import os
import shutil
import sys
import tempfile
import time
import unittest

import numpy as np

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.path.insert(0, os.path.join(ROOT, "tools", "robotics"))

from learning.spaces import Box, Discrete  # noqa: E402
from learning.env import (ObservationEncoder, ActionDecoder, RewardEvaluator,  # noqa: E402
                          RewardConfig, SafetySupervisor, TASKS, TaskConfig)
from learning.ppo import (MLP, MLPPolicy, PPOConfig, TrainingEngine, EvaluationEngine,  # noqa: E402
                          ActorCritic, MLPPolicy as Policy)
from learning.memory import ExperienceMemory  # noqa: E402
from learning.registry import PolicyRegistry, CheckpointManager, RegistryError  # noqa: E402
from learning.improvement import AcceptanceCriteria, compare_metrics  # noqa: E402
from learning.skills import list_skills, get_skill, ready_skills  # noqa: E402
from learning.tools import MotorLearningTools, ToolLimits  # noqa: E402

try:
    import mujoco  # noqa: F401
    HAS_MUJOCO = True
except ImportError:
    HAS_MUJOCO = False

# Synthetic 4-joint chain using the Walker S2 joint names used by Levels 1-3.
SYNTHETIC_MJCF = """<mujoco model="chappie_motor_test">
  <compiler angle="radian"/>
  <option timestep="0.002" gravity="0 0 0"/>
  <worldbody>
    <body name="base">
      <body name="link1">
        <joint name="L_shoulder_pitch_joint" type="hinge" axis="0 1 0" range="-1.5 1.5" damping="0.2"/>
        <geom type="capsule" size="0.03" fromto="0 0 0 0 0 0.2"/>
        <inertial pos="0 0 0.1" mass="1.0" diaginertia="0.01 0.01 0.01"/>
        <body name="link2" pos="0 0 0.2">
          <joint name="L_shoulder_roll_joint" type="hinge" axis="1 0 0" range="-1.5 1.5" damping="0.2"/>
          <geom type="capsule" size="0.03" fromto="0 0 0 0 0 0.2"/>
          <inertial pos="0 0 0.1" mass="1.0" diaginertia="0.01 0.01 0.01"/>
          <body name="link3" pos="0 0 0.2">
            <joint name="L_elbow_roll_joint" type="hinge" axis="1 0 0" range="-1.5 1.5" damping="0.2"/>
            <geom type="capsule" size="0.03" fromto="0 0 0 0 0 0.2"/>
            <inertial pos="0 0 0.1" mass="1.0" diaginertia="0.01 0.01 0.01"/>
            <body name="link4" pos="0 0 0.2">
              <joint name="L_wrist_pitch_joint" type="hinge" axis="0 1 0" range="-1.5 1.5" damping="0.2"/>
              <geom type="capsule" size="0.03" fromto="0 0 0 0 0 0.1"/>
              <inertial pos="0 0 0.05" mass="0.5" diaginertia="0.005 0.005 0.005"/>
            </body>
          </body>
        </body>
      </body>
    </body>
  </worldbody>
  <actuator>
    <motor name="m1" joint="L_shoulder_pitch_joint" ctrlrange="-20 20"/>
    <motor name="m2" joint="L_shoulder_roll_joint" ctrlrange="-20 20"/>
    <motor name="m3" joint="L_elbow_roll_joint" ctrlrange="-20 20"/>
    <motor name="m4" joint="L_wrist_pitch_joint" ctrlrange="-10 10"/>
  </actuator>
</mujoco>
"""


def write_synthetic_model(directory):
    path = os.path.join(directory, "synthetic_motor.xml")
    with open(path, "w") as fh:
        fh.write(SYNTHETIC_MJCF)
    return path


# ---------------------------------------------------------------------------
# 1. Spaces, encoder, decoder, reward (no MuJoCo)
# ---------------------------------------------------------------------------
class TestSpacesAndReward(unittest.TestCase):
    def test_box_and_discrete(self):
        box = Box(-1.0, 1.0, shape=(3,), dtype=np.float32)
        self.assertTrue(box.contains(np.zeros(3)))
        self.assertFalse(box.contains(np.array([2.0, 0.0, 0.0])))
        box.seed(3)
        s1 = box.sample()
        box.seed(3)
        s2 = box.sample()
        np.testing.assert_array_equal(s1, s2)
        self.assertEqual(s1.shape, (3,))
        d = Discrete(5)
        d.seed(1)
        self.assertIn(int(d.sample()), range(5))
        self.assertTrue(d.contains(4))
        self.assertFalse(d.contains(5))

    def test_observation_encoder_dimension(self):
        for n in (1, 3, 4):
            enc = ObservationEncoder(n)
            self.assertEqual(enc.dim, 4 * n + 1)
            vec = enc.encode(np.zeros(n), np.zeros(n), np.ones(n), 0.5, np.zeros(n))
            self.assertEqual(vec.shape, (4 * n + 1,))
            self.assertTrue(np.all(np.isfinite(vec)))

    def test_action_decoder_is_bounded(self):
        dec = ActionDecoder([20.0, 10.0])
        np.testing.assert_allclose(dec.decode(np.array([1.0, -0.5])), [20.0, -5.0])

    def test_reward_calculation_terms(self):
        cfg = RewardConfig()
        ev = RewardEvaluator(cfg)
        reward, terms = ev.compute(
            error=np.zeros(2), qdot=np.zeros(2), action=np.zeros(2), prev_action=np.zeros(2),
            torques=np.zeros(2), torque_limits=np.array([20.0, 20.0]),
            limit_violation=0.0, tolerance=0.05, unsafe=False)
        self.assertAlmostEqual(terms["tracking"], 1.0)
        self.assertAlmostEqual(terms["completion"], cfg.completion_bonus)
        self.assertAlmostEqual(terms["precision"], cfg.precision_bonus)
        self.assertAlmostEqual(reward, 1.0 + cfg.completion_bonus + cfg.precision_bonus)

        reward2, terms2 = ev.compute(
            error=np.array([0.03, 0.0]), qdot=np.zeros(2), action=np.array([1.0, 0.0]),
            prev_action=np.zeros(2), torques=np.array([20.0, 0.0]),
            torque_limits=np.array([20.0, 20.0]), limit_violation=0.05, tolerance=0.05,
            unsafe=True)
        expected_tracking = 0.5 * (np.exp(-(0.03 / cfg.tracking_scale_rad) ** 2) + 1.0)
        self.assertAlmostEqual(terms2["tracking"], expected_tracking, places=6)
        self.assertAlmostEqual(terms2["completion"], cfg.completion_bonus)  # inside 0.05
        self.assertAlmostEqual(terms2["precision"], 0.0)
        self.assertAlmostEqual(terms2["effort"], -cfg.effort_weight * 0.5)
        self.assertAlmostEqual(terms2["smoothness"], -cfg.smoothness_weight * 0.5)
        self.assertAlmostEqual(terms2["limit"], -cfg.limit_weight * 0.05)
        self.assertAlmostEqual(terms2["unsafe"], -cfg.unsafe_penalty)
        self.assertAlmostEqual(reward2, sum(terms2.values()), places=9)

    def test_safety_supervisor_action_validation(self):
        sup = SafetySupervisor(2, [-1.0, -1.0], [1.0, 1.0])
        np.testing.assert_allclose(sup.validate_action([1.0, -1.0]), [1.0, -1.0])
        from learning.env import ActionRejected
        for bad in (np.array([np.nan, 0.0]), np.array([0.0, np.inf]),
                    np.array([1.5, 0.0]), np.zeros(3), "abc"):
            with self.assertRaises(ActionRejected):
                sup.validate_action(bad)
        self.assertGreaterEqual(sup.rejected_actions, 5)
        state = sup.check_state([1.2, 0.0], [0.0, 0.0])
        self.assertGreater(state["limit_violation_rad"], 0.0)
        self.assertTrue(state["fatal_limit_violation"])
        nonfinite = sup.check_state([np.nan, 0.0], [0.0, 0.0])
        self.assertFalse(nonfinite["finite"])

    def test_skills_curriculum(self):
        skills = list_skills()
        self.assertEqual([s["level"] for s in skills], list(range(1, 9)))
        self.assertEqual(ready_skills(), ["single_joint", "multi_joint", "pose_reproduction"])
        self.assertEqual(get_skill("walking")["status"], "blocked")
        for blocked in ("weight_shifting", "foot_lifting", "walking"):
            self.assertEqual(get_skill(blocked)["status"], "blocked")
            self.assertTrue(get_skill(blocked)["blocked_reason"])


# ---------------------------------------------------------------------------
# 2. PPO math and policy serialization (no MuJoCo)
# ---------------------------------------------------------------------------
class TestPPO(unittest.TestCase):
    def test_mlp_backward_matches_finite_difference(self):
        rng = np.random.default_rng(0)
        mlp = MLP([3, 5, 2], rng)
        x = rng.normal(size=(4, 3))
        g_out = rng.normal(size=(4, 2))
        out, cache = mlp.forward(x, cache=True)
        grads = mlp.backward(cache, g_out)
        eps = 1e-6
        for li, (W, b) in enumerate(mlp.params):
            for arr, gi in ((W, grads[li][0]), (b, grads[li][1])):
                for idx in np.ndindex(arr.shape):
                    old = arr[idx]
                    arr[idx] = old + eps
                    lp = float(np.sum(mlp.forward(x) * g_out))
                    arr[idx] = old - eps
                    lm = float(np.sum(mlp.forward(x) * g_out))
                    arr[idx] = old
                    num = (lp - lm) / (2 * eps)
                    self.assertAlmostEqual(num, gi[idx], places=5)

    def test_ppo_policy_and_log_std_gradients(self):
        rng = np.random.default_rng(1)
        obs = rng.normal(size=(5, 4))
        actions = rng.normal(size=(5, 2)) * 0.3
        adv = rng.normal(size=5)
        cfg = PPOConfig(hidden=(6,), clip=0.2)
        ac = ActorCritic(4, 2, cfg, 1)
        mean, cache = ac.policy.actor.forward(obs, cache=True)
        log_std = ac.log_std.copy()
        std = np.exp(log_std)
        inv = 1.0 / std
        diff = (actions - mean) * inv
        old_logp = -0.5 * np.sum(diff * diff, axis=1) - np.sum(log_std) \
            - 0.5 * 2 * np.log(2 * np.pi)

        def loss_from_mean(m):
            d = (actions - m) * inv
            lp = -0.5 * np.sum(d * d, axis=1) - np.sum(log_std) - 0.5 * 2 * np.log(2 * np.pi)
            r = np.exp(np.clip(lp - old_logp, -10, 10))
            return float(-np.mean(np.minimum(r * adv, np.clip(r, 0.8, 1.2) * adv)))

        def loss_from_logstd(ls):
            st = np.exp(ls)
            d = (actions - mean) / st
            lp = -0.5 * np.sum(d * d, axis=1) - np.sum(ls) - 0.5 * 2 * np.log(2 * np.pi)
            r = np.exp(np.clip(lp - old_logp, -10, 10))
            return float(-np.mean(np.minimum(r * adv, np.clip(r, 0.8, 1.2) * adv)))

        ratio = np.exp(old_logp - old_logp)
        surr1 = ratio * adv
        surr2 = np.clip(ratio, 0.8, 1.2) * adv
        active = surr1 <= surr2
        d_logp = np.zeros(5)
        d_logp[active] = -adv[active] * ratio[active] / 5
        d_mean = d_logp[:, None] * diff * inv
        grads = ac.policy.actor.backward(cache, d_mean)
        eps = 1e-6
        for li, (W, b) in enumerate(ac.policy.actor.params):
            for arr, gi in ((W, grads[li][0]), (b, grads[li][1])):
                for idx in np.ndindex(arr.shape):
                    old = arr[idx]
                    arr[idx] = old + eps
                    lp = loss_from_mean(ac.policy.actor.forward(obs))
                    arr[idx] = old - eps
                    lm = loss_from_mean(ac.policy.actor.forward(obs))
                    arr[idx] = old
                    self.assertAlmostEqual((lp - lm) / (2 * eps), gi[idx], places=5)
        d_logstd = np.sum(d_logp[:, None] * (diff * diff - 1.0), axis=0)
        for j in range(2):
            ls = log_std.copy()
            ls[j] += eps
            lp = loss_from_logstd(ls)
            ls[j] -= 2 * eps
            lm = loss_from_logstd(ls)
            self.assertAlmostEqual((lp - lm) / (2 * eps), d_logstd[j], places=5)

    def test_policy_serialization_roundtrip(self):
        rng = np.random.default_rng(2)
        policy = MLPPolicy(9, 3, hidden=(8, 8), seed=4)
        policy.log_std = np.array([-1.0, -1.5, -2.0])
        obs = rng.normal(size=(5, 9))
        a = policy.act_batch(obs, rng, deterministic=True)[0]
        data = json.loads(json.dumps(policy.to_dict()))
        restored = MLPPolicy.from_dict(data)
        np.testing.assert_allclose(a, restored.act_batch(obs, rng, deterministic=True)[0])
        np.testing.assert_allclose(policy.log_std, restored.log_std)
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "p.json")
            policy.save(path)
            loaded = MLPPolicy.load(path)
            np.testing.assert_allclose(a, loaded.act_batch(obs, rng, deterministic=True)[0])
        with self.assertRaises(ValueError):
            MLPPolicy.from_dict({"format": "bad"})


# ---------------------------------------------------------------------------
# 3. SQLite experience memory, registry, checkpoint manager (no MuJoCo)
# ---------------------------------------------------------------------------
def _fake_episodes(n=20, failures=8):
    eps = []
    for i in range(n):
        success = i >= failures
        eps.append({
            "seed": 9000 + i, "return": float(400 + i), "success": success,
            "steps": 400, "mean_abs_error": 0.03 if success else 0.2,
            "final_abs_error": 0.01 if success else 0.3, "time_in_band_s": 0.6,
            "effort_rms": 0.01, "smoothness": 0.0,
            "limit_violations": 0 if success else 2, "nonfinite": 0,
            "saturated_fraction": 0.0,
            "hack_flags": ["joint_limit_violation"] if (not success and i == 0) else [],
        })
    return eps


class TestMemoryAndRegistry(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="chappie-p7-test-")
        self.db = os.path.join(self.tmp, "memory.sqlite")

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_sqlite_schema_and_persistence(self):
        mem = ExperienceMemory(self.db)
        tables = {row["table"] for row in mem.schema()}
        self.assertTrue({"experiments", "episodes", "policies", "skills", "evaluations",
                         "checkpoints", "failure_events", "decisions"}.issubset(tables))
        mem.upsert_skill("single_joint", 1, "single_joint", "ready", "d", ["j"], {"k": 1})
        exp_id = mem.add_experiment("train", "training", status="running", skill="single_joint",
                                    seed=5, config={"lr": 5e-4})
        mem.finish_experiment(exp_id, "completed", {"ok": True}, wall_time_s=1.5)
        info = mem.record_evaluation("p1", "single_joint", "single_joint", [9000, 9001],
                                     {"mean_return": 450.0}, True, experiment_id=exp_id,
                                     episodes=_fake_episodes(20, 8), keep_top=2, keep_bottom=2)
        self.assertEqual(info["episodes_total"], 20)
        failures = 8
        # kept: top 2 (successes) + bottom 2 (failures) + all remaining failures
        self.assertEqual(info["failures_recorded"], failures)
        self.assertEqual(info["episodes_retained"], 2 + failures)
        self.assertEqual(info["episodes_pruned"], 20 - (2 + failures))
        mem.close()

        # persistence after reopen
        mem2 = ExperienceMemory(self.db)
        self.assertEqual(mem2.counts()["evaluations"], 1)
        self.assertEqual(mem2.counts()["episodes"], 2 + failures)
        self.assertEqual(mem2.counts()["failure_events"], failures)
        ev = mem2.list_evaluations(skill="single_joint")[0]
        self.assertEqual(ev["metrics"]["memory_consolidation"]["episodes_pruned"], 10)
        self.assertEqual(len(mem2.list_skills()), 1)
        self.assertEqual(mem2.get_experiment(exp_id)["status"], "completed")
        mem2.close()

    def test_policy_lifecycle_promote_reject_rollback(self):
        mem = ExperienceMemory(self.db)
        reg = PolicyRegistry(mem, os.path.join(self.tmp, "policies"))
        ckpt = CheckpointManager(mem, os.path.join(self.tmp, "checkpoints"))
        base = reg.register_baseline("single_joint")
        self.assertEqual(base["status"], "active")
        self.assertEqual(mem.active_policy("single_joint")["policy_key"], base["policy_key"])

        policy = MLPPolicy(5, 1, hidden=(4,), seed=3)
        cand = reg.register_candidate("single_joint", policy, parent_key=base["policy_key"])
        self.assertEqual(cand["status"], "candidate")
        self.assertTrue(reg.verify(cand))
        loaded = reg.load(cand["policy_key"])
        self.assertEqual(loaded.obs_dim, 5)
        saved_ckpt = ckpt.save("single_joint", policy, step=100, metrics={"x": 1},
                               policy_key=cand["policy_key"])
        loaded_ckpt, rec = ckpt.load(saved_ckpt["checkpoint_key"])
        self.assertEqual(rec["sha256"], saved_ckpt["sha256"])
        self.assertEqual(loaded_ckpt.obs_dim, 5)
        self.assertEqual(ckpt.latest("single_joint")["checkpoint_key"], saved_ckpt["checkpoint_key"])

        # rejected candidate stays non-active and writes a decision
        rejected = reg.register_candidate("single_joint", MLPPolicy(5, 1, hidden=(4,), seed=4))
        reg.reject(rejected["policy_key"], "regressed return", {"return_delta": -10.0})
        self.assertEqual(mem.get_policy(rejected["policy_key"])["status"], "rejected")
        self.assertEqual(mem.active_policy("single_joint")["policy_key"], base["policy_key"])

        # promote candidate -> baseline retired, decision recorded
        reg.promote(cand["policy_key"], "beats baseline on held-out seeds", {"return_delta": 50.0})
        self.assertEqual(mem.active_policy("single_joint")["policy_key"], cand["policy_key"])
        self.assertEqual(mem.get_policy(base["policy_key"])["status"], "retired")

        # rollback restores previous active policy
        rb = reg.rollback("single_joint", "test rollback")
        self.assertEqual(rb["from"], cand["policy_key"])
        self.assertEqual(rb["to"], base["policy_key"])
        self.assertEqual(mem.active_policy("single_joint")["policy_key"], base["policy_key"])
        self.assertEqual(mem.get_policy(cand["policy_key"])["status"], "retired")
        decisions = [d["decision"] for d in mem.list_decisions("single_joint", limit=10)]
        self.assertIn("rejected", decisions)
        self.assertIn("promoted", decisions)
        self.assertIn("rolled_back", decisions)

        # tamper detection on policy file and checkpoint file
        with open(cand["path"], "a") as fh:
            fh.write(" ")
        self.assertFalse(reg.verify(mem.get_policy(cand["policy_key"])))
        with self.assertRaises(RegistryError):
            reg.load(cand["policy_key"])
        with open(saved_ckpt["path"], "a") as fh:
            fh.write(" ")
        with self.assertRaises(RegistryError):
            ckpt.load(saved_ckpt["checkpoint_key"])
        mem.close()

    def test_compare_metrics_rejects_regressions_and_hackers(self):
        incumbent = {"mean_return": 500.0, "success_rate": 0.95, "mean_abs_error": 0.03,
                     "limit_violations": 0, "nonfinite": 0, "hack_flags": [],
                     "passed_criteria": True}
        good = dict(incumbent, mean_return=560.0, success_rate=1.0, mean_abs_error=0.014)
        res = compare_metrics(incumbent, good, AcceptanceCriteria(margin_return=1.0))
        self.assertTrue(res["accepted"])
        self.assertGreater(res["return_delta"], 0)

        # lower return rejected even if success rate is equal
        res = compare_metrics(incumbent, dict(good, mean_return=499.0))
        self.assertFalse(res["accepted"])
        self.assertIn("return_improved", res["failed_checks"])
        # return inside margin rejected
        res = compare_metrics(incumbent, dict(good, mean_return=500.5))
        self.assertFalse(res["accepted"])
        # lower success rate rejected
        res = compare_metrics(incumbent, dict(good, success_rate=0.9))
        self.assertFalse(res["accepted"])
        self.assertIn("success_rate_not_lower", res["failed_checks"])
        # worse tracking error rejected
        res = compare_metrics(incumbent, dict(good, mean_abs_error=0.05))
        self.assertFalse(res["accepted"])
        self.assertIn("mean_error_not_worse", res["failed_checks"])
        # limit violation rejected
        res = compare_metrics(incumbent, dict(good, limit_violations=3))
        self.assertFalse(res["accepted"])
        self.assertIn("zero_limit_violations", res["failed_checks"])
        # reward hacking flag rejected even with higher return
        res = compare_metrics(incumbent, dict(good, hack_flags=["persistent_action_saturation"]))
        self.assertFalse(res["accepted"])
        self.assertIn("no_hack_flags", res["failed_checks"])
        # non-finite state rejected
        res = compare_metrics(incumbent, dict(good, nonfinite=1))
        self.assertFalse(res["accepted"])
        # candidate failing own criteria rejected
        res = compare_metrics(incumbent, dict(good, passed_criteria=False))
        self.assertFalse(res["accepted"])
        self.assertIn("candidate_passed_own_criteria", res["failed_checks"])
        # training reward is not part of the comparison inputs at all
        res = compare_metrics(incumbent, dict(good, train_mean_return=1e9, train_success_rate=0.0))
        self.assertTrue(res["accepted"])


# ---------------------------------------------------------------------------
# 4. MuJoCo environment tests (synthetic 4-joint fixture)
# ---------------------------------------------------------------------------
@unittest.skipUnless(HAS_MUJOCO, "mujoco is not installed")
class TestEnvironment(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="chappie-p7-env-")
        cls.model_path = write_synthetic_model(cls.tmp)

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def _env(self, task="single_joint", **kw):
        from learning.env import ChappieMotorEnv
        return ChappieMotorEnv(self.model_path, task=task, **kw)

    def test_reset_and_space_dimensions(self):
        for task, n in (("single_joint", 1), ("multi_joint", 3), ("pose_reproduction", 4)):
            env = self._env(task)
            try:
                obs, info = env.reset(seed=7)
                self.assertEqual(obs.shape, env.observation_space.shape)
                self.assertEqual(obs.shape, (4 * n + 1,))
                self.assertTrue(env.observation_space.contains(obs))
                self.assertTrue(np.all(np.isfinite(obs)))
                self.assertEqual(env.action_space.shape, (n,))
                self.assertEqual(env.n_actuators, 4)
                self.assertEqual(len(info["target"]), n)
                self.assertTrue(np.all(info["target"] >= env.joint_lower))
                self.assertTrue(np.all(info["target"] <= env.joint_upper))
                self.assertFalse(env.gravity_on)
                self.assertFalse(env.contacts_on)
            finally:
                env.close()

    def test_invalid_actions_are_rejected_and_do_not_step(self):
        from learning.env import ActionRejected
        env = self._env("multi_joint")
        try:
            env.reset(seed=1)
            q0 = env._q().copy()
            for bad in (np.array([np.nan, 0.0, 0.0]), np.array([0.0, np.inf, 0.0]),
                        np.array([1.5, 0.0, 0.0]), np.array([0.1, 0.2]),
                        np.array([0.1, 0.2, 0.3, 0.4])):
                with self.assertRaises(ActionRejected):
                    env.step(bad)
            self.assertEqual(env._steps, 0)
            np.testing.assert_array_equal(env._q(), q0)
            self.assertGreaterEqual(env.safety.rejected_actions, 5)
        finally:
            env.close()

    def test_bounded_action_is_clamped_to_torque_limit(self):
        env = self._env("single_joint")
        try:
            env.reset(seed=1)
            obs, reward, term, trunc, info = env.step(np.array([1.0]))
            limit = env.torque_limits[0]
            self.assertAlmostEqual(info["torques"][0], limit)
            self.assertLessEqual(abs(info["torques"][0]), limit + 1e-9)
            self.assertTrue(np.isfinite(reward))
        finally:
            env.close()

    def test_reward_and_truncation(self):
        env = self._env("single_joint")
        try:
            env.reset(seed=3)
            total = 0.0
            steps = 0
            terminated = truncated = False
            while not (terminated or truncated):
                obs, reward, terminated, truncated, info = env.step(np.zeros(1))
                total += reward
                steps += 1
                self.assertTrue(np.isfinite(reward))
                if steps > 500:
                    self.fail("episode did not truncate")
            self.assertEqual(steps, env.task.episode_steps)
            self.assertFalse(terminated)
            self.assertTrue(truncated)
            ep = info["episode"]
            self.assertIn("mean_abs_error", ep)
            self.assertIn("hack_flags", ep)
            self.assertAlmostEqual(ep["total_reward"], total, places=6)
        finally:
            env.close()

    def test_episode_termination_on_unsafe_joint_limit(self):
        env = self._env("single_joint")
        try:
            env.reset(seed=2)
            env.data.qpos[env.qpos_adr[0]] = 1.75  # well outside the 1.5 rad limit
            obs, reward, terminated, truncated, info = env.step(np.zeros(1))
            self.assertTrue(terminated)
            self.assertFalse(truncated)
            self.assertGreater(info["limit_violation_rad"], 0.08)
            self.assertTrue(info["episode"]["unsafe"])
            self.assertIn("joint_limit_violation", info["episode"]["hack_flags"])
            self.assertLess(reward, 0.0)
            # stepping after episode end requires a reset
            with self.assertRaises(RuntimeError):
                env.step(np.zeros(1))
        finally:
            env.close()

    def test_deterministic_seeding(self):
        env = self._env("multi_joint")
        try:
            obs1, info1 = env.reset(seed=42)
            traj1 = []
            for _ in range(20):
                obs, r, term, trunc, info = env.step(np.array([0.1, -0.1, 0.05]))
                traj1.append((r, info["q"].copy()))
            obs2, info2 = env.reset(seed=42)
            np.testing.assert_array_equal(obs1, obs2)
            np.testing.assert_array_equal(info1["target"], info2["target"])
            for k in range(20):
                obs, r, term, trunc, info = env.step(np.array([0.1, -0.1, 0.05]))
                self.assertAlmostEqual(r, traj1[k][0], places=12)
                np.testing.assert_allclose(info["q"], traj1[k][1], rtol=0, atol=1e-12)
            # different seed gives different initial target/pose
            obs3, info3 = env.reset(seed=43)
            self.assertFalse(np.array_equal(info1["target"], info3["target"]))
        finally:
            env.close()

    def test_render_rgb_array(self):
        env = self._env("single_joint", render_mode="rgb_array")
        try:
            env.reset(seed=1)
            try:
                frame = env.render()
            except Exception as exc:  # headless GL backend not available
                self.skipTest(f"renderer unavailable: {exc}")
            self.assertEqual(frame.ndim, 3)
            self.assertEqual(frame.shape[2], 3)
            self.assertEqual(frame.dtype, np.uint8)
        finally:
            env.close()


# ---------------------------------------------------------------------------
# 5. Training, evaluation, checkpoints, cancellation, resource limits
# ---------------------------------------------------------------------------
@unittest.skipUnless(HAS_MUJOCO, "mujoco is not installed")
class TestTrainingPipeline(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="chappie-p7-train-")
        cls.model_path = write_synthetic_model(cls.tmp)

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def _factory(self, task="single_joint"):
        from learning.env import ChappieMotorEnv
        return ChappieMotorEnv(self.model_path, task=task)

    def test_short_training_is_deterministic_and_creates_checkpoint(self):
        cfg = PPOConfig(seed=11, total_steps=1024, rollout_steps=512, workers=2,
                        epochs=2, minibatch=128, hidden=(8,), lr=1e-3)
        r1 = TrainingEngine(lambda: self._factory(), cfg).train()
        r2 = TrainingEngine(lambda: self._factory(), cfg).train()
        self.assertEqual(r1.status, "completed")
        self.assertGreater(len(r1.history), 0)
        self.assertTrue(np.isfinite(r1.history[-1]["mean_return"] or 0.0))
        for layer1, layer2 in zip(r1.policy.actor.params, r2.policy.actor.params):
            np.testing.assert_allclose(layer1[0], layer2[0], rtol=0, atol=1e-12)
            np.testing.assert_allclose(layer1[1], layer2[1], rtol=0, atol=1e-12)
        # checkpoint save/load with hash verification
        mem = ExperienceMemory(os.path.join(self.tmp, "t1.sqlite"))
        ckpt = CheckpointManager(mem, os.path.join(self.tmp, "ckpt"))
        rec = ckpt.save("single_joint", r1.policy, step=r1.total_steps,
                        metrics={"train_summary": r1.summary()})
        policy, loaded = ckpt.load(rec["checkpoint_key"])
        obs = np.zeros(5)
        np.testing.assert_allclose(policy.act(obs), r1.policy.act(obs))
        self.assertEqual(loaded["sha256"], rec["sha256"])
        mem.close()

    def test_evaluation_on_held_out_seeds(self):
        cfg = PPOConfig(seed=5, total_steps=512, rollout_steps=256, workers=1,
                        epochs=1, minibatch=128, hidden=(8,))
        train = TrainingEngine(lambda: self._factory(), cfg).train()
        ev = EvaluationEngine(lambda: self._factory(), eval_seeds=[101, 102, 103])
        result = ev.evaluate(train.policy, "candidate")
        self.assertEqual(len(result.episodes), 3)
        self.assertEqual([e.seed for e in result.episodes], [101, 102, 103])
        result2 = ev.evaluate(train.policy, "candidate")
        self.assertAlmostEqual(result.mean_return, result2.mean_return, places=12)
        self.assertEqual([e.return_ for e in result.episodes],
                         [e.return_ for e in result2.episodes])
        summary = result.summary()
        for key in ("mean_return", "success_rate", "mean_abs_error", "limit_violations",
                    "nonfinite", "hack_flags", "passed_criteria"):
            self.assertIn(key, summary)

    def test_cancellation_stops_training(self):
        calls = {"n": 0}

        def cancel_check():
            calls["n"] += 1
            return calls["n"] >= 1

        cfg = PPOConfig(seed=5, total_steps=100000, rollout_steps=256, workers=1,
                        epochs=1, minibatch=128, hidden=(8,))
        res = TrainingEngine(lambda: self._factory(), cfg, cancel_check=cancel_check).train()
        self.assertEqual(res.status, "cancelled")
        self.assertEqual(res.stop_reason, "cancelled")
        self.assertLess(res.total_steps, 100000)
        self.assertLessEqual(calls["n"], 2)

    def test_time_budget_and_memory_limit_are_enforced(self):
        cfg = PPOConfig(seed=5, total_steps=100000, rollout_steps=256, workers=1,
                        epochs=1, minibatch=128, hidden=(8,), max_seconds=1e-9)
        res = TrainingEngine(lambda: self._factory(), cfg).train()
        self.assertEqual(res.status, "budget_stopped")
        self.assertEqual(res.stop_reason, "max_seconds")
        self.assertLess(res.total_steps, 100000)

        calls = {"n": 0}

        def resource_check():
            calls["n"] += 1
            return "memory_limit" if calls["n"] >= 1 else None

        cfg2 = PPOConfig(seed=5, total_steps=100000, rollout_steps=256, workers=1,
                         epochs=1, minibatch=128, hidden=(8,))
        res2 = TrainingEngine(lambda: self._factory(), cfg2, resource_check=resource_check).train()
        self.assertEqual(res2.status, "budget_stopped")
        self.assertEqual(res2.stop_reason, "memory_limit")
        self.assertLess(res2.total_steps, 100000)

    def test_self_improvement_cycle_promote_reject_rollback(self):
        from learning.improvement import SelfImprovementLoop
        mem = ExperienceMemory(os.path.join(self.tmp, "loop.sqlite"))
        reg = PolicyRegistry(mem, os.path.join(self.tmp, "loop_policies"))
        ckpt = CheckpointManager(mem, os.path.join(self.tmp, "loop_ckpt"))
        loop = SelfImprovementLoop(self.model_path, mem, reg, ckpt, "single_joint",
                                   eval_seeds=[9000, 9001, 9002, 9003, 9004])
        # incumbent = PD baseline registered as active
        inc_result, inc_summary, inc_eval_id = loop.evaluate_baseline()
        self.assertIsNotNone(inc_eval_id)
        res = loop.run_cycle(total_steps=512, seed=3, workers=1,
                             config_overrides={"rollout_steps": 256, "epochs": 1,
                                               "minibatch": 128, "hidden": [8]})
        self.assertEqual(res["decision"], res["comparison"]["accepted"] and "promoted" or "rejected")
        self.assertEqual(res["incumbent_key"], "single_joint:pd-baseline")
        cand = mem.get_policy(res["candidate_key"])
        # candidate evaluated on held-out seeds and stored in memory
        evals = mem.list_evaluations(skill="single_joint", policy_key=res["candidate_key"])
        self.assertEqual(len(evals), 1)
        self.assertEqual(evals[0]["seeds"], [9000, 9001, 9002, 9003, 9004])
        decisions = [d["decision"] for d in mem.list_decisions("single_joint", limit=10)]
        self.assertIn("candidate_registered", decisions)
        # training reward never decides promotion: compare with training-independent rule
        self.assertEqual(res["comparison"]["accepted"],
                         all(res["comparison"]["checks"].values()))
        if res["decision"] == "promoted":
            self.assertEqual(cand["status"], "active")
            self.assertEqual(mem.active_policy("single_joint")["policy_key"], res["candidate_key"])
        else:
            self.assertEqual(cand["status"], "rejected")
            self.assertEqual(mem.active_policy("single_joint")["policy_key"],
                             "single_joint:pd-baseline")
            self.assertIn("rejected", decisions)
            # promote manually to exercise the rollback path, then roll back
            reg.promote(res["candidate_key"], "test promotion for rollback coverage",
                        {"note": "unit test"})
            self.assertEqual(mem.active_policy("single_joint")["policy_key"],
                             res["candidate_key"])
        rb = loop.rollback("test rollback")
        self.assertEqual(rb["to"], "single_joint:pd-baseline")
        self.assertEqual(mem.active_policy("single_joint")["policy_key"],
                         "single_joint:pd-baseline")
        self.assertIn("rolled_back",
                      [d["decision"] for d in mem.list_decisions("single_joint", limit=10)])
        mem.close()


# ---------------------------------------------------------------------------
# 6. AI tool interface
# ---------------------------------------------------------------------------
@unittest.skipUnless(HAS_MUJOCO, "mujoco is not installed")
class TestTools(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="chappie-p7-tools-")
        cls.model_path = write_synthetic_model(cls.tmp)

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def _tools(self, limits=None):
        mem = ExperienceMemory(os.path.join(self.tmp, f"tools-{time.time_ns()}.sqlite"))
        reg = PolicyRegistry(mem, os.path.join(self.tmp, "policies"))
        ckpt = CheckpointManager(mem, os.path.join(self.tmp, "checkpoints"))
        tools = MotorLearningTools(self.model_path, mem, reg, ckpt,
                                   limits=limits or ToolLimits(
                                       max_steps=1024, max_seconds=10.0, max_workers=2,
                                       memory_limit_mb=4096, eval_seeds_count=3),
                                   eval_seeds=[9000, 9001, 9002])
        return mem, reg, ckpt, tools

    def test_tool_specs_and_list_skills(self):
        mem, reg, ckpt, tools = self._tools()
        specs = {t["name"] for t in tools.tool_specs()}
        expected = {"ListSkills", "EvaluateSkill", "TrainSkill", "ComparePolicies",
                    "GetTrainingStatus", "LoadCheckpoint", "RollbackPolicy",
                    "ViewExperimentHistory"}
        self.assertTrue(expected.issubset(specs))
        res = tools.call("ListSkills")
        self.assertEqual(len(res["skills"]), 8)
        statuses = {s["name"]: s["status"] for s in res["skills"]}
        self.assertEqual(statuses["single_joint"], "ready")
        self.assertEqual(statuses["walking"], "blocked")
        with self.assertRaises(Exception):
            tools.call("TrainSkill", {"skill": "walking"})
        with self.assertRaises(Exception):
            tools.call("NoSuchTool", {})
        mem.close()

    def test_train_skill_job_limits_evaluation_and_lifecycle(self):
        mem, reg, ckpt, tools = self._tools()
        start = tools.call("TrainSkill", {
            "skill": "single_joint", "total_steps": 999999999, "workers": 99,
            "seed": 3, "config": {"rollout_steps": 512, "epochs": 1, "minibatch": 128,
                                  "hidden": [8]},
        })
        # resource limits are clamped before the job starts
        self.assertEqual(start["limits"]["total_steps"], 1024)
        self.assertEqual(start["limits"]["workers"], 2)
        self.assertEqual(start["limits"]["max_seconds"], 10.0)
        job = tools.wait_for_job(start["job_id"], timeout=60)
        self.assertEqual(job["status"], "completed", job)
        self.assertIsNotNone(job["result"])
        res = job["result"]
        self.assertIn(res["decision"], ("promoted", "rejected"))
        self.assertLessEqual(job["progress"]["env_steps"], 1024)
        status = tools.call("GetTrainingStatus", {"job_id": start["job_id"]})
        self.assertEqual(status["job"]["status"], "completed")
        self.assertIn(start["job_id"], [j["job_id"] for j in tools.call("GetTrainingStatus")["jobs"]])

        # A short 1024-step candidate is normally rejected; promote it explicitly
        # so the evaluation/compare/rollback tools have a learned active policy.
        cand_key = res["candidate_key"]
        if res["decision"] != "promoted":
            reg.promote(cand_key, "test promote short candidate", res["comparison"])
        self.assertEqual(reg.active("single_joint")["policy_key"], cand_key)

        # evaluate active skill and baseline through tools
        ev = tools.call("EvaluateSkill", {"skill": "single_joint", "policy": "baseline"})
        self.assertEqual(ev["policy_key"], "single_joint:pd-baseline")
        self.assertIn("mean_return", ev["evaluation"])
        ev2 = tools.call("EvaluateSkill", {"skill": "single_joint"})
        self.assertEqual(ev2["policy_key"], cand_key)
        self.assertEqual(ev2["evaluation"]["episodes"], 3)

        # compare policies uses held-out evaluation summaries
        cmp_res = tools.call("ComparePolicies", {"skill": "single_joint",
                                                 "candidate": cand_key,
                                                 "incumbent": "single_joint:pd-baseline"})
        self.assertIn("comparison", cmp_res)
        self.assertEqual(cmp_res["comparison"]["accepted"],
                         all(cmp_res["comparison"]["checks"].values()))

        # checkpoint loading verifies hash and registers a candidate
        loaded = tools.call("LoadCheckpoint", {"skill": "single_joint"})
        self.assertTrue(loaded["verified_sha256"])
        self.assertEqual(loaded["status"], "candidate")
        self.assertIn(loaded["policy_key"], [p["policy_key"] for p in mem.list_policies()])

        # rollback policy restores baseline, then promote candidate for history
        rb = tools.call("RollbackPolicy", {"skill": "single_joint", "reason": "tool test"})
        self.assertEqual(rb["active_policy"], "single_joint:pd-baseline")
        hist = tools.call("ViewExperimentHistory", {"skill": "single_joint", "limit": 10})
        self.assertGreaterEqual(len(hist["evaluations"]), 2)
        self.assertGreaterEqual(len(hist["decisions"]), 1)
        self.assertGreaterEqual(len(hist["checkpoints"]), 1)
        mem.close()

    def test_job_cancellation_and_memory_limit(self):
        mem, reg, ckpt, tools = self._tools()
        start = tools.call("TrainSkill", {
            "skill": "single_joint", "total_steps": 1024, "workers": 1, "seed": 9,
            "config": {"rollout_steps": 1024, "epochs": 1, "minibatch": 128, "hidden": [8]},
        })
        cancel = tools.call("CancelTraining", {"job_id": start["job_id"]})
        self.assertTrue(cancel["cancel_requested"])
        job = tools.wait_for_job(start["job_id"], timeout=60)
        if job["result"] is not None and job["result"]["train_summary"]["status"] == "cancelled":
            self.assertEqual(job["status"], "cancelled")
            self.assertIn(job["result"]["decision"], ("promoted", "rejected"))
        else:
            # job finished before cancellation arrived; it must still be consistent
            self.assertIn(job["status"], ("completed",))
        # memory limit is enforced through resource_check: 1 MB is always exceeded
        mem_lim_tools = MotorLearningTools(
            self.model_path, mem, reg, ckpt,
            limits=ToolLimits(max_steps=1024, max_seconds=10.0, max_workers=1,
                              memory_limit_mb=1, eval_seeds_count=3),
            eval_seeds=[9000, 9001, 9002])
        start2 = mem_lim_tools.call("TrainSkill", {
            "skill": "single_joint", "total_steps": 1024, "workers": 1, "seed": 9,
            "config": {"rollout_steps": 256, "epochs": 1, "minibatch": 128, "hidden": [8]},
        })
        job2 = mem_lim_tools.wait_for_job(start2["job_id"], timeout=60)
        self.assertEqual(job2["status"], "budget_stopped")
        self.assertEqual(job2["result"]["train_summary"]["stop_reason"], "memory_limit")
        mem.close()


if __name__ == "__main__":
    unittest.main()
