#!/usr/bin/env python3
"""Reproducible MuJoCo smoke test for a local Walker S2 URDF.

Requires: pip install mujoco
Usage: python3 tools/robotics/mujoco_smoke.py path/to/robot.urdf --steps 1000
The script intentionally does NOT claim stable standing or walking.
"""
import argparse
import json
import math
import pathlib
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("urdf", type=pathlib.Path)
    parser.add_argument("--steps", type=int, default=1000)
    parser.add_argument("--dt", type=float, default=0.002)
    parser.add_argument("--report", type=pathlib.Path)
    args = parser.parse_args()
    if args.steps < 1 or not (0 < args.dt <= 0.02):
        parser.error("steps must be positive and dt must be within (0, 0.02]")
    if not args.urdf.is_file():
        parser.error(f"URDF not found: {args.urdf}")
    try:
        import mujoco
    except ImportError:
        parser.error("Install MuJoCo first: python3 -m pip install mujoco")
    report = {"source": str(args.urdf), "steps_requested": args.steps,
              "timestep": args.dt, "status": "failed", "warnings": []}
    try:
        model = mujoco.MjModel.from_xml_path(str(args.urdf.resolve()))
        model.opt.timestep = args.dt
        data = mujoco.MjData(model)
        report.update(nbody=model.nbody, njnt=model.njnt, nq=model.nq,
                      nv=model.nv, nu=model.nu, initial_time=data.time)
        # Gravity and contact checks require a proper ground plane and a
        # physically meaningful initial pose. This is only a load/step test.
        for i in range(args.steps):
            mujoco.mj_step(model, data)
            if not (math.isfinite(data.time) and
                    all(math.isfinite(float(x)) for x in data.qpos) and
                    all(math.isfinite(float(x)) for x in data.qvel)):
                raise ValueError(f"Non-finite state at step {i + 1}")
        report.update(status="passed", steps_completed=args.steps,
                      final_time=float(data.time),
                      note="Load/step passed only; balance, contacts, limits, and locomotion NOT validated")
    except Exception as exc:
        report["error"] = str(exc)
    result = json.dumps(report, indent=2, ensure_ascii=False)
    print(result)
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(result + "\n", encoding="utf-8")
    return 0 if report["status"] == "passed" else 1


if __name__ == "__main__":
    sys.exit(main())
