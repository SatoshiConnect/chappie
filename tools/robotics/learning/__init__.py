"""CHAPPIE Phase 7 motor learning package.

Modules:
  env.py         Gymnasium-compatible MuJoCo environment, reward, safety
  baseline.py    deterministic PD baseline controller
  ppo.py         numpy PPO trainer, evaluation engine, policy serialization
  memory.py      SQLite experience memory (selective consolidation)
  registry.py    policy registry and checkpoint manager
  improvement.py self-improvement loop (promotion / rollback)
  tools.py       AI agent tool interface (ListSkills, TrainSkill, ...)
  benchmark.py   CPU backend benchmark and resource checks
"""
