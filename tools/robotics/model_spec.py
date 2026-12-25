#!/usr/bin/env python3
"""Build a structured model specification from a URDF and compare it with MuJoCo.

Usage:
  python3 tools/robotics/model_spec.py robot.urdf
  python3 tools/robotics/model_spec.py robot.urdf --mjcf derived.xml --report spec.json

The parser uses stdlib only and never edits the source URDF. The MuJoCo
comparison is optional: it needs `import mujoco` and a model that MuJoCo can
load (for a URDF this means its mesh paths must resolve). Everything reported
comes from the file and the loaded model; no parameter is guessed or invented.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import pathlib
import sys
import xml.etree.ElementTree as ET

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from urdf_preflight import check  # noqa: E402

FORMAT = "chappie.urdf.model_spec/v1"
Q_DOF = {"fixed": 0, "floating": 7, "planar": 3, "revolute": 1, "continuous": 1, "prismatic": 1}
V_DOF = {"fixed": 0, "floating": 6, "planar": 3, "revolute": 1, "continuous": 1, "prismatic": 1}
ACTUATED_TYPES = ("revolute", "continuous", "prismatic")
URDF_TO_MUJOCO = {"floating": "free", "revolute": "hinge", "continuous": "hinge", "prismatic": "slide"}
# Stable MuJoCo joint type numbers: 0 free, 1 ball, 2 slide, 3 hinge.
MUJOCO_JOINT_TYPES = {0: "free", 1: "ball", 2: "slide", 3: "hinge"}
INERTIA_KEYS = ("ixx", "iyy", "izz", "ixy", "ixz", "iyz")


def _floats(raw, count, label):
    values = [float(v) for v in raw.split()]
    if len(values) != count:
        raise ValueError(f"{label}: expected {count} numbers, got {raw!r}")
    return values


def _vec(element, attribute, default):
    if element is None or element.get(attribute) is None:
        return list(default)
    return _floats(element.get(attribute), 3, attribute)


def _exists_case_sensitive(base: pathlib.Path, relative: str) -> bool:
    """Check a relative path exactly, also on case-insensitive file systems."""
    current = base
    for part in pathlib.PurePosixPath(relative.replace("\\", "/")).parts:
        if part in ("", "."):
            continue
        if part == "..":
            current = current.parent
            continue
        try:
            entries = os.listdir(str(current))
        except OSError:
            return False
        if part not in entries:
            return False
        current = current / part
    return current.is_file()


def _mesh_entry(filename, link, role, base):
    if "://" in filename:
        exists = None
        kind = "uri_unverified"
    else:
        kind = "local"
        exists = _exists_case_sensitive(base, filename.lstrip("/")) if filename.startswith("/") is False else _exists_case_sensitive(pathlib.Path("/"), filename.lstrip("/"))
    return {"filename": filename, "link": link, "role": role, "kind": kind, "exists": exists}


def parse_urdf(path: pathlib.Path) -> dict:
    path = path.resolve()
    raw = path.read_bytes()
    root = ET.fromstring(raw)
    if root.tag != "robot":
        raise ValueError("Root element must be <robot>")
    base = path.parent
    links = []
    mesh_entries = []
    for element in root.findall("link"):
        name = element.get("name")
        inertial = element.find("inertial")
        mass = None
        com = [0.0, 0.0, 0.0]
        inertia = None
        if inertial is not None:
            mass_el = inertial.find("mass")
            if mass_el is not None and mass_el.get("value") is not None:
                mass = float(mass_el.get("value"))
            inertial_origin = inertial.find("origin")
            com = _vec(inertial_origin, "xyz", (0.0, 0.0, 0.0))
            inertia_el = inertial.find("inertia")
            if inertia_el is not None:
                inertia = {key: float(inertia_el.get(key, "0") or 0.0) for key in INERTIA_KEYS}
        mesh_refs = {}
        for role in ("visual", "collision"):
            found = []
            for item in element.findall(role):
                mesh = item.find("geometry/mesh")
                if mesh is not None and mesh.get("filename"):
                    found.append(mesh.get("filename"))
                    mesh_entries.append(_mesh_entry(mesh.get("filename"), name, role, base))
            mesh_refs[role] = found
        links.append({
            "name": name,
            "has_inertial": inertial is not None,
            "mass_kg": mass,
            "com_m": com,
            "inertia_kg_m2": inertia,
            "visual_meshes": mesh_refs["visual"],
            "collision_meshes": mesh_refs["collision"],
        })
    joints = []
    for element in root.findall("joint"):
        name = element.get("name")
        jtype = element.get("type")
        parent_el = element.find("parent")
        child_el = element.find("child")
        origin_el = element.find("origin")
        axis_el = element.find("axis")
        axis_explicit = axis_el is not None and axis_el.get("xyz") is not None
        limit_el = element.find("limit")
        limit = None
        if limit_el is not None:
            limit = {}
            for key in ("lower", "upper", "effort", "velocity"):
                raw_value = limit_el.get(key)
                limit[key] = float(raw_value) if raw_value is not None else None
        mimic_el = element.find("mimic")
        mimic = None
        if mimic_el is not None:
            mimic = {
                "joint": mimic_el.get("joint"),
                "multiplier": float(mimic_el.get("multiplier", "1")),
                "offset": float(mimic_el.get("offset", "0")),
            }
        joints.append({
            "name": name,
            "type": jtype,
            "parent": parent_el.get("link") if parent_el is not None else None,
            "child": child_el.get("link") if child_el is not None else None,
            "origin_xyz_m": _vec(origin_el, "xyz", (0.0, 0.0, 0.0)),
            "origin_rpy_rad": _vec(origin_el, "rpy", (0.0, 0.0, 0.0)),
            "axis": _vec(axis_el, "xyz", (1.0, 0.0, 0.0)),
            "axis_explicit": axis_explicit,
            "limit": limit,
            "mimic": mimic,
        })
    joint_types = {}
    for joint in joints:
        joint_types[joint["type"]] = joint_types.get(joint["type"], 0) + 1
    floating = next((joint for joint in joints if joint["type"] == "floating"), None)
    derived_actuators = [joint["name"] for joint in joints if joint["type"] in ACTUATED_TYPES]
    local_meshes = [entry for entry in mesh_entries if entry["kind"] == "local"]
    missing_meshes = [entry for entry in local_meshes if not entry["exists"]]
    masses = [link["mass_kg"] for link in links if link["mass_kg"] is not None]
    issues = check(path)
    spec = {
        "format": FORMAT,
        "source": {
            "path": str(path),
            "robot_name": root.get("name"),
            "sha256": hashlib.sha256(raw).hexdigest(),
        },
        "summary": {
            "links": len(links),
            "joints": len(joints),
            "joint_types": joint_types,
            "dof_q": sum(Q_DOF.get(joint["type"], 0) for joint in joints),
            "dof_v": sum(V_DOF.get(joint["type"], 0) for joint in joints),
            "floating_base": None if floating is None else {
                "joint": floating["name"], "parent": floating["parent"], "child": floating["child"],
            },
            "links_without_inertial": [link["name"] for link in links if not link["has_inertial"]],
            "zero_mass_links": [link["name"] for link in links if link["mass_kg"] == 0],
            "total_mass_kg": sum(masses),
            "massless_fixed_children": [
                joint["child"] for joint in joints
                if joint["type"] == "fixed" and any(
                    link["name"] == joint["child"] and link["mass_kg"] == 0 for link in links)
            ],
            "mesh_references": {
                "total": len(mesh_entries),
                "local": len(local_meshes),
                "local_missing": len(missing_meshes),
                "uri_unverified": sum(1 for entry in mesh_entries if entry["kind"] != "local"),
                "missing": sorted({entry["filename"] for entry in missing_meshes}),
            },
            "derived_actuators": {"count": len(derived_actuators), "joints": derived_actuators},
            "static_preflight_issues": issues,
        },
        "links": links,
        "joints": joints,
        "meshes": mesh_entries,
    }
    return spec


def _joint_limit(joint):
    limit = joint.get("limit") or {}
    return limit.get("lower"), limit.get("upper")


def compare_mujoco(spec: dict, model_path: pathlib.Path, kind: str) -> dict:
    import mujoco

    model_path = model_path.resolve()
    model = mujoco.MjModel.from_xml_path(str(model_path))
    bodies = {}
    for index in range(model.nbody):
        name = mujoco.mj_id2name(model, mujoco.mjtObj.mjOBJ_BODY, index) or f"body_{index}"
        bodies[name] = {"mass_kg": float(model.body_mass[index])}
    mj_joints = {}
    for index in range(model.njnt):
        name = mujoco.mj_id2name(model, mujoco.mjtObj.mjOBJ_JOINT, index) or f"joint_{index}"
        mj_joints[name] = {
            "type": MUJOCO_JOINT_TYPES.get(int(model.jnt_type[index]), str(int(model.jnt_type[index]))),
            "limited": bool(model.jnt_limited[index]),
            "range": [float(model.jnt_range[index][0]), float(model.jnt_range[index][1])],
            "axis": [float(v) for v in model.jnt_axis[index]],
        }
    links = {link["name"]: link for link in spec["links"]}
    fused_children = []
    joint_type_mismatches = []
    axis_mismatches = []
    limit_mismatches = []
    missing_joints = []
    for joint in spec["joints"]:
        name = joint["name"]
        if joint["type"] == "fixed":
            if name in mj_joints:
                joint_type_mismatches.append(
                    {"joint": name, "expected": "dropped (fixed)", "actual": mj_joints[name]["type"]})
            if joint["child"] not in bodies:
                fused_children.append(joint["child"])
            continue
        expected_type = URDF_TO_MUJOCO[joint["type"]]
        if name not in mj_joints:
            missing_joints.append({"joint": name, "expected": expected_type})
            continue
        actual = mj_joints[name]
        if actual["type"] != expected_type:
            joint_type_mismatches.append(
                {"joint": name, "expected": expected_type, "actual": actual["type"]})
            continue
        if expected_type in ("hinge", "slide"):
            urdf_axis = joint["axis"]
            norm = math.sqrt(sum(v * v for v in urdf_axis)) or 1.0
            urdf_axis = [v / norm for v in urdf_axis]
            dot = sum(a * b for a, b in zip(urdf_axis, actual["axis"]))
            if abs(dot - 1.0) > 1e-6:
                axis_mismatches.append(
                    {"joint": name, "urdf_axis": urdf_axis, "mujoco_axis": actual["axis"]})
        lower, upper = _joint_limit(joint)
        if lower is not None and upper is not None:
            if not actual["limited"] or abs(actual["range"][0] - lower) > 1e-4 or abs(actual["range"][1] - upper) > 1e-4:
                limit_mismatches.append(
                    {"joint": name, "urdf_range": [lower, upper], "mujoco_limited": actual["limited"],
                     "mujoco_range": actual["range"]})
        elif joint["type"] == "continuous" and actual["limited"]:
            limit_mismatches.append(
                {"joint": name, "urdf_range": None, "mujoco_limited": actual["limited"],
                 "mujoco_range": actual["range"]})
    body_names = set(bodies)
    fixed_children = {joint["child"] for joint in spec["joints"] if joint["type"] == "fixed"}
    links_not_in_mujoco = sorted(name for name in links if name not in body_names)
    unexpected_missing_links = [name for name in links_not_in_mujoco if name not in fixed_children]
    # MuJoCo fuses the child link of every fixed joint into its parent body, so
    # the expected body mass is the sum of the body link and all links fused
    # into it. Compare totals too, so no mass can be lost silently.
    parent_joint = {joint["child"]: joint for joint in spec["joints"]}

    def fused_body(link_name):
        seen = set()
        current = link_name
        while current not in bodies and current not in seen:
            seen.add(current)
            joint = parent_joint.get(current)
            if joint is None or joint["type"] != "fixed":
                break
            current = joint["parent"]
        return current if current in bodies else None

    expected_mass = {}
    for link in spec["links"]:
        target = fused_body(link["name"])
        if target is not None and link["mass_kg"] is not None:
            expected_mass[target] = expected_mass.get(target, 0.0) + link["mass_kg"]
    mass_mismatches = []
    for name, expected in sorted(expected_mass.items()):
        actual_mass = bodies[name]["mass_kg"]
        if abs(actual_mass - expected) > max(1e-6, 1e-5 * abs(expected)):
            mass_mismatches.append(
                {"link": name, "urdf_mass_kg": expected, "mujoco_mass_kg": actual_mass})
    urdf_mass_total = spec["summary"]["total_mass_kg"]
    mujoco_mass_total = sum(body["mass_kg"] for body in bodies.values())
    if abs(urdf_mass_total - mujoco_mass_total) > max(1e-6, 1e-5 * abs(urdf_mass_total)):
        mass_mismatches.append(
            {"link": "<total>", "urdf_mass_kg": urdf_mass_total, "mujoco_mass_kg": mujoco_mass_total})
    expected_joints = sum(
        3 if joint["type"] == "planar" else 1 for joint in spec["joints"]
        if joint["type"] not in ("fixed", "planar_unsupported"))
    expected_q = spec["summary"]["dof_q"]
    expected_v = spec["summary"]["dof_v"]
    derived_count = spec["summary"]["derived_actuators"]["count"]
    count_mismatches = []
    if len(mj_joints) != expected_joints:
        count_mismatches.append({"item": "joints", "urdf_expected": expected_joints, "mujoco": len(mj_joints)})
    if int(model.nq) != expected_q:
        count_mismatches.append({"item": "nq", "urdf_expected": expected_q, "mujoco": int(model.nq)})
    if int(model.nv) != expected_v:
        count_mismatches.append({"item": "nv", "urdf_expected": expected_v, "mujoco": int(model.nv)})
    if kind == "mjcf":
        actuator_match = int(model.nu) == derived_count
        actuator_report = {"derived": derived_count, "model_nu": int(model.nu), "match": actuator_match}
    else:
        actuator_match = None
        actuator_report = {
            "derived": derived_count, "model_nu": int(model.nu), "match": None,
            "note": "URDF import creates no actuators; the derived MJCF should carry one per hinge/slide joint",
        }
    consistent = (not joint_type_mismatches and not axis_mismatches and not limit_mismatches
                  and not mass_mismatches and not missing_joints and not unexpected_missing_links
                  and not count_mismatches and actuator_match is not False)
    return {
        "kind": kind,
        "path": str(model_path),
        "mujoco_version": getattr(mujoco, "__version__", "unknown"),
        "counts": {"nbody": int(model.nbody), "njnt": int(model.njnt), "nq": int(model.nq),
                   "nv": int(model.nv), "nu": int(model.nu)},
        "expected": {"mujoco_joints": expected_joints, "nq": expected_q, "nv": expected_v,
                     "derived_actuators": derived_count},
        "fused_fixed_children": sorted(set(fused_children)),
        "links_not_in_mujoco": links_not_in_mujoco,
        "unexpected_missing_links": unexpected_missing_links,
        "missing_joints": missing_joints,
        "joint_type_mismatches": joint_type_mismatches,
        "axis_mismatches": axis_mismatches,
        "limit_mismatches": limit_mismatches,
        "mass_mismatches": mass_mismatches,
        "count_mismatches": count_mismatches,
        "actuators": actuator_report,
        "consistent": consistent,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("urdf", type=pathlib.Path)
    parser.add_argument("--mjcf", type=pathlib.Path, action="append", default=[],
                        help="Compare against a derived MJCF (may be repeated)")
    parser.add_argument("--urdf-import", action="store_true",
                        help="Also compare against MuJoCo's own URDF import")
    parser.add_argument("--report", type=pathlib.Path, help="Write the full specification JSON here")
    parser.add_argument("--full", action="store_true", help="Print the full specification, not only the summary")
    args = parser.parse_args()
    if not args.urdf.is_file():
        parser.error(f"URDF not found: {args.urdf}")
    try:
        spec = parse_urdf(args.urdf)
    except (OSError, ET.ParseError, ValueError) as exc:
        print(f"FAIL: cannot read URDF: {exc}", file=sys.stderr)
        return 1
    comparisons = []
    try:
        if args.urdf_import:
            comparisons.append(compare_mujoco(spec, args.urdf, "urdf"))
        for mjcf in args.mjcf:
            comparisons.append(compare_mujoco(spec, mjcf, "mjcf"))
    except ImportError:
        print("FAIL: MuJoCo is not installed; comparison needs `python3 -m pip install mujoco`",
              file=sys.stderr)
        return 2
    except Exception as exc:  # MuJoCo load errors are reported, not hidden
        print(f"FAIL: MuJoCo could not load the model: {exc}", file=sys.stderr)
        return 2
    if comparisons:
        spec["mujoco"] = comparisons
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(spec, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    if args.full:
        print(json.dumps(spec, indent=2, ensure_ascii=False))
    else:
        view = {"format": spec["format"], "source": spec["source"], "summary": spec["summary"]}
        if comparisons:
            view["mujoco"] = comparisons
        print(json.dumps(view, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
