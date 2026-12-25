#!/usr/bin/env python3
"""Generate an actuated MuJoCo MJCF from a source URDF without editing it.

MuJoCo imports URDF joint topology but does not automatically create actuators.
This tool creates an MJCF via MuJoCo's own save_last_xml and appends actuators
for hinge/slide joints. Default output is position actuators with a low wiring
gain (kp = 1.0) copied from the earlier workflow; it is NOT a tuned controller.

Options:
  --actuator motor   torque actuators (motor) bounded by the URDF limit effort,
                     or by --fallback-torque-limit where the URDF effort is 0
                     (the gripper joints carry effort="0"). The fallback is a
                     software bench bound, not a manufacturer value.
  --fixed-base       remove the free joint so the base is welded to the world
                     (joint-isolation bench only; not a balance test).
"""
import argparse
import json
import pathlib
import sys
import xml.etree.ElementTree as ET


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("urdf", type=pathlib.Path)
    p.add_argument("--output", required=True, type=pathlib.Path)
    p.add_argument("--kp", type=float, default=1.0)
    p.add_argument("--actuator", choices=("position", "motor"), default="position")
    p.add_argument("--fixed-base", action="store_true")
    p.add_argument("--fallback-torque-limit", type=float, default=20.0)
    args = p.parse_args()
    if args.kp <= 0:
        p.error("--kp must be positive")
    if args.fallback_torque_limit <= 0:
        p.error("--fallback-torque-limit must be positive")
    try:
        import mujoco
    except ImportError:
        p.error("Install mujoco first")
    model = mujoco.MjModel.from_xml_path(str(args.urdf.resolve()))
    # URDF limit effort per joint (read from the source file, not guessed).
    source = ET.parse(args.urdf).getroot()
    urdf_effort = {}
    for joint in source.findall("joint"):
        limit = joint.find("limit")
        if limit is not None and limit.get("effort") is not None:
            urdf_effort[joint.get("name")] = float(limit.get("effort"))
    args.output.parent.mkdir(parents=True, exist_ok=True)
    mujoco.mj_saveLastXML(str(args.output), model)
    tree = ET.parse(args.output)
    root = tree.getroot()
    if args.fixed_base:
        for parent in list(root.iter()):
            for child in list(parent):
                if child.tag == "joint" and child.get("type") == "free":
                    parent.remove(child)
    actuators = root.find("actuator")
    if actuators is None:
        actuators = ET.SubElement(root, "actuator")
    added = []
    actuator_limits = []
    for j in range(model.njnt):
        typ = int(model.jnt_type[j])
        if typ not in (int(mujoco.mjtJoint.mjJNT_HINGE), int(mujoco.mjtJoint.mjJNT_SLIDE)):
            continue
        name = mujoco.mj_id2name(model, mujoco.mjtObj.mjOBJ_JOINT, j)
        if not name:
            continue
        if args.actuator == "position":
            # Range-limited joints use their native position limits; no invented limits.
            ET.SubElement(actuators, "position", {
                "name": f"chappie_pos_{j}",
                "joint": name,
                "kp": str(args.kp),
            })
        else:
            effort = float(urdf_effort.get(name, 0.0) or 0.0)
            if effort > 0:
                limit_nm, source_label = effort, "urdf_effort"
            else:
                limit_nm, source_label = args.fallback_torque_limit, "software_fallback"
            ET.SubElement(actuators, "motor", {
                "name": f"chappie_motor_{j}",
                "joint": name,
                "gear": "1",
                "ctrllimited": "true",
                "ctrlrange": f"-{limit_nm} {limit_nm}",
            })
            actuator_limits.append({"joint": name, "limit": limit_nm, "source": source_label})
        added.append(name)
    tree.write(args.output, encoding="unicode", xml_declaration=True)
    loaded = mujoco.MjModel.from_xml_path(str(args.output.resolve()))
    report = {"source": str(args.urdf), "output": str(args.output),
              "source_nu": model.nu, "output_nu": loaded.nu,
              "actuator": args.actuator, "fixed_base": bool(args.fixed_base),
              "actuated_joint_names": added}
    if args.actuator == "position":
        report["kp"] = args.kp
    else:
        report["actuator_limits"] = actuator_limits
    print(json.dumps(report, indent=2))
    if loaded.nu != model.nu + len(added) or not added:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
