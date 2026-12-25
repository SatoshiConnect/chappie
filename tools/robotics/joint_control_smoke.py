#!/usr/bin/env python3
"""Test position-actuator response in a derived MuJoCo robot model.

This is a joint-control integration test, not a standing or walking test.
Use a short, bounded joint target and verify measured movement and finite state.
"""
import argparse
import json
import math
import pathlib
import sys


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("mjcf", type=pathlib.Path)
    p.add_argument("--joint", default="L_elbow_roll_joint")
    p.add_argument("--offset", type=float, default=0.03)
    p.add_argument("--steps", type=int, default=500)
    p.add_argument("--minimum-response", type=float, default=0.00001)
    args = p.parse_args()
    if args.steps <= 0 or not math.isfinite(args.offset) or args.offset == 0:
        p.error("steps must be positive and offset finite/nonzero")
    import mujoco
    model = mujoco.MjModel.from_xml_path(str(args.mjcf.resolve()))
    data = mujoco.MjData(model)
    jid = mujoco.mj_name2id(model, mujoco.mjtObj.mjOBJ_JOINT, args.joint)
    if jid < 0:
        raise ValueError(f"Joint not found: {args.joint}")
    jtype = int(model.jnt_type[jid])
    if jtype not in (int(mujoco.mjtJoint.mjJNT_HINGE), int(mujoco.mjtJoint.mjJNT_SLIDE)):
        raise ValueError("Only hinge and slide joints supported")
    aid = -1
    for i in range(model.nu):
        if int(model.actuator_trnid[i, 0]) == jid:
            aid = i
            break
    if aid < 0:
        raise ValueError(f"No actuator for joint: {args.joint}")
    qidx = int(model.jnt_qposadr[jid])
    initial = float(data.qpos[qidx])
    target = initial + args.offset
    if bool(model.jnt_limited[jid]):
        lo, hi = [float(v) for v in model.jnt_range[jid]]
        target = max(lo, min(hi, target))
    if abs(target - initial) < 1e-8:
        raise ValueError("Target coincides with initial joint position after clipping")
    # Hold all position actuators at their initial joint coordinates to avoid
    # commanding unrelated joints toward arbitrary zero positions.
    for i in range(model.nu):
        ajid = int(model.actuator_trnid[i, 0])
        if ajid >= 0:
            data.ctrl[i] = float(data.qpos[int(model.jnt_qposadr[ajid])])
    data.ctrl[aid] = target
    max_response = 0.0
    for step in range(args.steps):
        mujoco.mj_step(model, data)
        position = float(data.qpos[qidx])
        if not math.isfinite(position) or not all(math.isfinite(float(x)) for x in data.qvel):
            raise ValueError(f"Non-finite state at step {step + 1}")
        max_response = max(max_response, abs(position - initial))
    final = float(data.qpos[qidx])
    result = {
        "joint": args.joint, "actuator_id": aid,
        "initial": initial, "target": target, "final": final,
        "final_error": abs(target - final), "maximum_response": max_response,
        "steps": args.steps,
        "status": "passed" if max_response >= args.minimum_response else "failed",
        "note": "Response observed only; target tracking quality and balance not certified",
    }
    print(json.dumps(result, indent=2))
    return 0 if result["status"] == "passed" else 1


if __name__ == "__main__":
    sys.exit(main())
