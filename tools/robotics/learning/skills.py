"""Motor-skill curriculum: definitions, preconditions, limits, criteria.

Status values:
  ready          trained and evaluated in this phase (Phase 7)
  blocked        physics / controller prerequisite is missing
  not_implemented  prerequisites exist but this phase did not build the task
"""
from __future__ import annotations

SKILLS = {
    "single_joint": {
        "name": "single_joint",
        "level": 1,
        "title": "Single-Joint Targeting",
        "task": "single_joint",
        "status": "ready",
        "description": "Move L_shoulder_pitch_joint to a random target in [-0.6, 0.6] rad.",
        "joints": ["L_shoulder_pitch_joint"],
        "episode_steps": 400,
        "physics": "fixed-base Walker S2 motor model, gravity off, contacts off (Phase 4 bench convention)",
        "preconditions": [
            "Phase 4 fixed-base motor model generated (chappie-motor-fixed.xml, 32 actuators)",
            "MuJoCo model loads with joint limits and torque ctrlrange",
            "Deterministic PD baseline evaluates on held-out seeds 9000-9019",
        ],
        "safety": {
            "action_bounds": [-1.0, 1.0],
            "torque_mapping": "torque = action * actuator ctrlrange limit, clamped to ctrlrange",
            "joint_limit_violation_fatal_rad": 0.08,
            "reject_nonfinite": True,
        },
        "criteria": {
            "success_tolerance_rad": 0.05,
            "success_hold_steps": 75,
            "eval_success_rate_min": 0.9,
            "limit_violations_max": 0,
            "hack_flags_allowed": [],
            "promotion_margin_return": 1.0,
        },
        "default_train": {"total_steps": 100000, "rollout_steps": 2048, "lr": 5e-4,
                          "epochs": 6, "minibatch": 256, "hidden": [48, 48], "seed": 5,
                          "log_std_init": -1.5, "ent_coef": 0.0},
    },
    "multi_joint": {
        "name": "multi_joint",
        "level": 2,
        "title": "Multi-Joint Coordination",
        "task": "multi_joint",
        "status": "ready",
        "description": "Coordinate three left-arm joints to random targets.",
        "joints": ["L_shoulder_pitch_joint", "L_shoulder_roll_joint", "L_elbow_roll_joint"],
        "episode_steps": 500,
        "physics": "fixed-base Walker S2 motor model, gravity off, contacts off",
        "preconditions": [
            "Level 1 skill passes acceptance",
            "Three-joint observation/action space validated against the model",
        ],
        "safety": {
            "action_bounds": [-1.0, 1.0],
            "torque_mapping": "torque = action * actuator ctrlrange limit, clamped to ctrlrange",
            "joint_limit_violation_fatal_rad": 0.08,
            "reject_nonfinite": True,
        },
        "criteria": {
            "success_tolerance_rad": 0.05,
            "success_hold_steps": 75,
            "eval_success_rate_min": 0.9,
            "limit_violations_max": 0,
            "hack_flags_allowed": [],
            "promotion_margin_return": 1.0,
        },
        "default_train": {"total_steps": 800000, "rollout_steps": 2048, "lr": 5e-4,
                          "epochs": 6, "minibatch": 256, "hidden": [48, 48], "seed": 5,
                          "log_std_init": -1.5, "ent_coef": 0.0},
    },
    "pose_reproduction": {
        "name": "pose_reproduction",
        "level": 3,
        "title": "Pose Reproduction",
        "task": "pose_reproduction",
        "status": "ready",
        "description": "Reproduce a validated four-joint reference arm pose from a perturbed start.",
        "joints": ["L_shoulder_pitch_joint", "L_shoulder_roll_joint",
                   "L_elbow_roll_joint", "L_wrist_pitch_joint"],
        "episode_steps": 500,
        "physics": "fixed-base Walker S2 motor model, gravity off, contacts off",
        "preconditions": [
            "Reference pose inside URDF joint limits (validated by env reset)",
            "Levels 1-2 infrastructure passes acceptance",
        ],
        "reference_pose_rad": [0.35, -0.30, -0.70, 0.25],
        "safety": {
            "action_bounds": [-1.0, 1.0],
            "torque_mapping": "torque = action * actuator ctrlrange limit, clamped to ctrlrange",
            "joint_limit_violation_fatal_rad": 0.08,
            "reject_nonfinite": True,
        },
        "criteria": {
            "success_tolerance_rad": 0.05,
            "success_hold_steps": 75,
            "eval_success_rate_min": 0.9,
            "limit_violations_max": 0,
            "hack_flags_allowed": [],
            "promotion_margin_return": 1.0,
        },
        "default_train": {"total_steps": 800000, "rollout_steps": 2048, "lr": 5e-4,
                          "epochs": 6, "minibatch": 256, "hidden": [48, 48], "seed": 5,
                          "log_std_init": -1.5, "ent_coef": 0.0},
    },
    "reaching": {
        "name": "reaching",
        "level": 4,
        "title": "Reaching",
        "task": None,
        "status": "not_implemented",
        "description": "Move an end effector toward a reachable target.",
        "joints": [],
        "blocked_reason": (
            "Needs an end-effector position task with forward-kinematics reward (arm chain "
            "with wrist/gripper targets) inside the learning environment; the current env "
            "only tracks joint angles. Not built in Phase 7."
        ),
        "preconditions": ["Levels 1-3 pass", "FK-based Cartesian target reward"],
        "safety": {"reject_nonfinite": True},
        "criteria": {"eval_success_rate_min": 0.9, "limit_violations_max": 0},
        "default_train": {},
    },
    "posture_stabilization": {
        "name": "posture_stabilization",
        "level": 5,
        "title": "Posture Stabilization",
        "task": None,
        "status": "blocked",
        "description": "Maintain a stable full-body standing posture.",
        "joints": [],
        "blocked_reason": (
            "Requires a gravity-enabled full-body learning environment. The Phase 4/5 "
            "standing stack (Rust balance controller) exists but is not wrapped as a "
            "Gymnasium task; gravity-on joint subsets fail with unlocked arm joints "
            "(measured in Phase 7 exploration: PD baseline success 0.0)."
        ),
        "preconditions": ["Gravity-enabled full-body env", "Phase 5 balance controller bridge"],
        "safety": {"reject_nonfinite": True},
        "criteria": {"eval_success_rate_min": 0.9, "limit_violations_max": 0},
        "default_train": {},
    },
    "weight_shifting": {
        "name": "weight_shifting",
        "level": 6,
        "title": "Weight Shifting",
        "task": None,
        "status": "blocked",
        "description": "Move the center of mass in a controlled way.",
        "joints": [],
        "blocked_reason": "Requires stable bipedal standing plus center-of-mass targets; blocked by missing Phase 6 locomotion prerequisites.",
        "preconditions": ["Level 5 posture stabilization", "Contact/force sensing in RL env"],
        "safety": {"reject_nonfinite": True},
        "criteria": {"eval_success_rate_min": 0.9, "limit_violations_max": 0},
        "default_train": {},
    },
    "foot_lifting": {
        "name": "foot_lifting",
        "level": 7,
        "title": "Foot Lifting",
        "task": None,
        "status": "blocked",
        "description": "Lift and reposition one foot.",
        "joints": [],
        "blocked_reason": "Phase 6 bipedal locomotion was not completed or committed; no gait controller or validated swing-leg dynamics exist.",
        "preconditions": ["Phase 6 completed walking controller", "Phase 5 balance verified"],
        "safety": {"reject_nonfinite": True},
        "criteria": {"eval_success_rate_min": 0.9, "limit_violations_max": 0},
        "default_train": {},
    },
    "walking": {
        "name": "walking",
        "level": 8,
        "title": "Walking",
        "task": None,
        "status": "blocked",
        "description": "Learn or improve bipedal locomotion.",
        "joints": [],
        "blocked_reason": (
            "Phase 6 (Bipedal Locomotion) is incomplete: the repository contains Phase 4 "
            "joint control and Phase 5 standing/balance, but no committed gait or walking "
            "controller. Advanced locomotion training is not started."
        ),
        "preconditions": ["Phase 6 walking controller", "Phase 5 balance verified",
                          "Full-body gravity/contacts RL environment"],
        "safety": {"reject_nonfinite": True},
        "criteria": {"eval_success_rate_min": 0.9, "limit_violations_max": 0},
        "default_train": {},
    },
}


def list_skills() -> list:
    return [dict(v, name=k) for k, v in sorted(SKILLS.items(), key=lambda kv: kv[1]["level"])]


def get_skill(name: str) -> dict:
    if name not in SKILLS:
        raise KeyError(f"unknown skill {name!r}; available: {sorted(SKILLS)}")
    return dict(SKILLS[name], name=name)


def ready_skills() -> list:
    return [k for k, v in sorted(SKILLS.items(), key=lambda kv: kv[1]["level"])
            if v["status"] == "ready"]
