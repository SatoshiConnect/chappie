#!/usr/bin/env python3
"""Generate an actuated MuJoCo MJCF from a source URDF without editing it.

MuJoCo imports URDF joint topology but does not automatically create actuators.
This tool creates an MJCF via MuJoCo's own save_last_xml and appends position
actuators for hinge/slide joints. It is a control-wiring test, NOT a tuned robot
controller. Default gains are intentionally low and must be validated.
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
    args = p.parse_args()
    if args.kp <= 0:
        p.error("--kp must be positive")
    try:
        import mujoco
    except ImportError:
        p.error("Install mujoco first")
    model = mujoco.MjModel.from_xml_path(str(args.urdf.resolve()))
    args.output.parent.mkdir(parents=True, exist_ok=True)
    mujoco.mj_saveLastXML(str(args.output), model)
    tree = ET.parse(args.output)
    root = tree.getroot()
    actuators = root.find("actuator")
    if actuators is None:
        actuators = ET.SubElement(root, "actuator")
    added = []
    for j in range(model.njnt):
        typ = int(model.jnt_type[j])
        if typ not in (int(mujoco.mjtJoint.mjJNT_HINGE), int(mujoco.mjtJoint.mjJNT_SLIDE)):
            continue
        name = mujoco.mj_id2name(model, mujoco.mjtObj.mjOBJ_JOINT, j)
        if not name:
            continue
        # Range-limited joints use their native position limits; no invented limits.
        a = ET.SubElement(actuators, "position", {
            "name": f"chappie_pos_{j}",
            "joint": name,
            "kp": str(args.kp),
        })
        added.append(name)
    tree.write(args.output, encoding="unicode", xml_declaration=True)
    loaded = mujoco.MjModel.from_xml_path(str(args.output.resolve()))
    report = {"source": str(args.urdf), "output": str(args.output),
              "source_nu": model.nu, "output_nu": loaded.nu,
              "actuated_joint_names": added, "kp": args.kp}
    print(json.dumps(report, indent=2))
    if loaded.nu != model.nu + len(added) or not added:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
