#!/usr/bin/env python3
"""Static preflight for a URDF before MuJoCo conversion (stdlib only).

Usage: python3 tools/robotics/urdf_preflight.py path/to/robot.urdf
This is not a dynamic simulation or a substitute for MuJoCo validation.
"""
import argparse
import math
import pathlib
import sys
import xml.etree.ElementTree as ET


def check(path: pathlib.Path) -> list[str]:
    errors = []
    try:
        root = ET.parse(path).getroot()
    except (OSError, ET.ParseError) as exc:
        return [f"Cannot read URDF: {exc}"]
    if root.tag != "robot":
        return ["Root element must be <robot>"]
    links = {}
    zero_inertia_frames = set()
    for link in root.findall("link"):
        name = link.get("name")
        if not name or name in links:
            errors.append(f"Missing or duplicate link name: {name!r}")
        links[name] = link
        for inertial in link.findall("inertial"):
            mass = inertial.find("mass")
            inertia = inertial.find("inertia")
            try:
                m = float(mass.get("value")) if mass is not None else float("nan")
                if not math.isfinite(m) or m < 0:
                    errors.append(f"{name}: invalid mass")
                elif m == 0:
                    zero_inertia_frames.add(name)
                if inertia is None:
                    raise ValueError("missing inertia")
                xx, yy, zz = (float(inertia.get(k)) for k in ("ixx", "iyy", "izz"))
                xy, xz, yz = (float(inertia.get(k, "0")) for k in ("ixy", "ixz", "iyz"))
                if not all(math.isfinite(v) for v in (xx, yy, zz, xy, xz, yz)):
                    raise ValueError("non-finite inertia")
                # Sylvester's criterion for symmetric positive-definite inertia.
                if not (xx > 0 and xx * yy - xy * xy > 0 and
                        xx * (yy * zz - yz * yz) - xy * (xy * zz - yz * xz) +
                        xz * (xy * yz - yy * xz) > 0):
                    if m != 0 or any(v != 0 for v in (xx, yy, zz, xy, xz, yz)):
                        errors.append(f"{name}: inertia not positive definite")
            except (ValueError, TypeError, AttributeError) as exc:
                errors.append(f"{name}: malformed inertial properties ({exc})")
    joint_names = set()
    child_links = set()
    for joint in root.findall("joint"):
        name = joint.get("name")
        typ = joint.get("type")
        if not name or name in joint_names:
            errors.append(f"Missing or duplicate joint name: {name!r}")
        joint_names.add(name)
        parent_el, child_el = joint.find("parent"), joint.find("child")
        parent = parent_el.get("link") if parent_el is not None else None
        child = child_el.get("link") if child_el is not None else None
        if parent not in links or child not in links:
            errors.append(f"{name}: unresolved parent/child link")
        if child in child_links:
            errors.append(f"{name}: child link has multiple parents")
        child_links.add(child)
        if parent == child:
            errors.append(f"{name}: self-referential joint")
        if typ in ("revolute", "prismatic"):
            limit = joint.find("limit")
            try:
                lo, hi = float(limit.get("lower")), float(limit.get("upper"))
                if not math.isfinite(lo) or not math.isfinite(hi) or lo > hi:
                    errors.append(f"{name}: invalid joint limits")
            except (ValueError, TypeError, AttributeError):
                errors.append(f"{name}: missing/malformed joint limits")
        elif typ not in ("fixed", "continuous", "floating", "planar"):
            errors.append(f"{name}: unknown joint type {typ!r}")
    roots = set(links) - child_links
    if len(roots) != 1:
        errors.append(f"Expected one root link, found {len(roots)}")
    for name in zero_inertia_frames:
        link = links[name]
        is_frame = (name == "world" and name in roots and
                    link.find("visual") is None and link.find("collision") is None and
                    any(j.get("type") in ("fixed", "floating") and
                        j.find("parent") is not None and
                        j.find("parent").get("link") == name for j in root.findall("joint")))
        if not is_frame:
            errors.append(f"{name}: zero mass allowed only for geometry-free root world frame with fixed/floating child joint")
    if links and len(joint_names) != len(links) - 1:
        errors.append("Link/joint count does not describe a single tree")
    # Validate local mesh paths only; package:// and other URI resolution
    # require ROS package context and are reported as unverified.
    for mesh in root.iter("mesh"):
        filename = mesh.get("filename")
        if not filename:
            errors.append("Mesh missing filename")
        elif "://" not in filename and not (path.parent / filename).exists():
            errors.append(f"Missing local mesh: {filename}")
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("urdf", type=pathlib.Path)
    args = parser.parse_args()
    issues = check(args.urdf)
    if issues:
        for issue in issues:
            print(f"FAIL: {issue}")
        return 1
    print("PASS: basic static URDF checks; dynamics, package URIs, and MuJoCo still unverified")
    return 0


if __name__ == "__main__":
    sys.exit(main())
