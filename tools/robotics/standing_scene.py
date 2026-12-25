#!/usr/bin/env python3
"""Build the reproducible CHAPPIE Phase 5 standing scene from the Walker S2 URDF.

The source URDF and meshes are not modified and not redistributed. The tool:
  1. generates a motor-actuated MJCF with a floating base (actuate_urdf.py);
  2. computes the standing base height from the URDF leg chain and the foot
     sole meshes (no invented value);
  3. adds explicit physics options, a flat ground plane, the documented
     self-collision excludes and the `stand` keyframe;
  4. reloads the scene in MuJoCo and verifies the keyframe, foot contact and
     gravity configuration.

Usage:
  python3 tools/robotics/standing_scene.py <walker_s2.urdf> \
      --output /path/to/chappie-standing.xml [--stand-height H]
"""
import argparse
import json
import pathlib
import re
import struct
import subprocess
import sys
import xml.etree.ElementTree as ET

HERE = pathlib.Path(__file__).resolve().parent
ACTUATE = HERE / "actuate_urdf.py"

FOOT_LINKS = ("L_ankle_roll_link", "R_ankle_roll_link")
# Self-collision pairs that overlap in the zero pose of the upstream URDF.
# Each pair is documented in docs/robotics/phase5-balance.md.
EXCLUDES = (
    ("base_link", "L_hip_yaw_link"),
    ("base_link", "R_hip_yaw_link"),
    ("waist_pitch_link", "L_shoulder_roll_link"),
    ("waist_pitch_link", "R_shoulder_roll_link"),
)
OPTIONS = {
    "timestep": "0.002",
    "integrator": "implicitfast",
    "cone": "elliptic",
    "impratio": "10",
    "gravity": "0 0 -9.81",
}
STAND_KEYFRAME = "stand"


def _urdf_joints(root):
    """Return {child_link: (joint_name, parent_link, xyz)} for every URDF joint."""
    joints = {}
    for joint in root.findall("joint"):
        parent = joint.find("parent")
        child = joint.find("child")
        if parent is None or child is None:
            continue
        origin = joint.find("origin")
        xyz = [0.0, 0.0, 0.0]
        if origin is not None and origin.get("xyz"):
            xyz = [float(v) for v in origin.get("xyz").split()]
        joints[child.get("link")] = (joint.get("name"), parent.get("link"), xyz)
    return joints


def _stl_min_z(path):
    """Minimum z over all vertices of a binary or ASCII STL file."""
    data = pathlib.Path(path).read_bytes()
    if data[:5].lower() == b"solid" and b"vertex" in data[:4000]:
        text = data.decode("utf-8", "ignore")
        verts = [
            [float(v) for v in match.split()]
            for match in re.findall(
                r"vertex\s+([-\d.eE+]+(?:\s+[-\d.eE+]+){2})", text
            )
        ]
        if not verts:
            raise ValueError(f"no vertices parsed from ASCII STL {path}")
        return min(v[2] for v in verts)
    if len(data) < 84:
        raise ValueError(f"STL file too short: {path}")
    triangles = struct.unpack("<I", data[80:84])[0]
    stride = 50
    if 84 + triangles * stride != len(data):
        raise ValueError(
            f"unexpected binary STL size {len(data)} for {triangles} triangles: {path}"
        )
    min_z = float("inf")
    for i in range(triangles):
        chunk = data[84 + i * stride + 12 : 84 + i * stride + 48]
        for k in range(3):
            z = struct.unpack_from("<f", chunk, k * 12 + 8)[0]
            if z < min_z:
                min_z = z
    return min_z


def _find_mesh_file(urdf_dir, link):
    """Find the STL file referenced by the link's visual or collision mesh."""
    for candidate in (
        urdf_dir / "meshes" / f"{link}.STL",
        urdf_dir / "meshes" / f"{link}.stl",
        urdf_dir / "meshes" / f"{link}.stl",
    ):
        if candidate.is_file():
            return candidate
    return None


def compute_foot_geometry(urdf_path):
    """Compute foot sole height in the base frame from the URDF leg chain.

    The chain of joint origins from base_link to each ankle_roll_link gives the
    ankle height below the base; the lowest vertex of the foot mesh gives the
    sole offset below the ankle. The standing base height is the maximum foot
    depth so the lowest foot touches the ground plane at z = 0.
    """
    urdf_path = pathlib.Path(urdf_path).resolve()
    root = ET.parse(urdf_path).getroot()
    joints = _urdf_joints(root)
    feet = {}
    for link in FOOT_LINKS:
        if link not in joints:
            raise ValueError(f"foot link {link} not found in URDF")
        total = [0.0, 0.0, 0.0]
        current = link
        visited = set()
        while current in joints:
            if current in visited:
                raise ValueError("cyclic URDF chain")
            visited.add(current)
            name, parent, xyz = joints[current]
            for axis in range(3):
                total[axis] += xyz[axis]
            if parent == "base_link":
                break
            current = parent
        else:
            raise ValueError(f"link {link} is not attached to base_link")
        mesh = _find_mesh_file(urdf_path.parent, link)
        if mesh is None:
            raise ValueError(
                f"foot mesh for {link} not found next to {urdf_path}; "
                "pass --stand-height to override"
            )
        min_z = _stl_min_z(mesh)
        depth = -(total[2] + min_z)
        feet[link] = {
            "ankle_z": total[2],
            "mesh_min_z": min_z,
            "foot_depth": depth,
            "mesh": str(mesh.name),
        }
    stand_height = max(entry["foot_depth"] for entry in feet.values())
    return {"feet": feet, "stand_height": stand_height}


def _insert_after(root, tag, element):
    """Insert element after the last child whose tag is in the MJCF order."""
    existing = root.find(tag)
    if existing is not None:
        return existing
    order = [
        "compiler", "option", "size", "visual", "statistic", "asset", "default",
        "worldbody", "contact", "equality", "tendon", "actuator", "sensor",
        "keyframe", "custom",
    ]
    index = 0
    for position, child in enumerate(list(root)):
        if child.tag in order and order.index(child.tag) <= order.index(tag):
            index = position + 1
    root.insert(index, element)
    return element


def build_standing_scene(urdf_path, output_path, stand_height=None):
    """Build the standing scene MJCF and return a JSON-serialisable report."""
    urdf_path = pathlib.Path(urdf_path).resolve()
    output_path = pathlib.Path(output_path).resolve()
    if not urdf_path.is_file():
        raise FileNotFoundError(f"URDF not found: {urdf_path}")
    foot = compute_foot_geometry(urdf_path)
    height = float(foot["stand_height"]) if stand_height is None else float(stand_height)
    if not (height > 0.0):
        raise ValueError(f"stand height must be positive, got {height}")

    output_path.parent.mkdir(parents=True, exist_ok=True)
    proc = subprocess.run(
        [
            sys.executable,
            str(ACTUATE),
            str(urdf_path),
            "--output",
            str(output_path),
            "--actuator",
            "motor",
            "--fallback-torque-limit",
            "20.0",
        ],
        capture_output=True,
        text=True,
        timeout=600,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            "actuate_urdf.py failed\nstdout:\n" + proc.stdout + "\nstderr:\n" + proc.stderr
        )
    actuation = json.loads(proc.stdout)

    tree = ET.parse(output_path)
    root = tree.getroot()

    compiler = root.find("compiler")
    if compiler is None:
        compiler = ET.Element("compiler")
        root.insert(0, compiler)
    compiler.set("angle", "radian")
    # mesh file paths in the saved MJCF are relative to "meshes/"; pin meshdir
    # to the URDF directory so the scene can be written anywhere.
    compiler.set("meshdir", str(urdf_path.parent))

    option = root.find("option")
    if option is None:
        option = _insert_after(root, "option", ET.Element("option"))
    for key, value in OPTIONS.items():
        option.set(key, value)

    worldbody = root.find("worldbody")
    if worldbody is None:
        raise ValueError("saved MJCF has no worldbody")
    if worldbody.find("geom[@name='floor']") is None:
        ET.SubElement(
            worldbody,
            "geom",
            {
                "name": "floor",
                "type": "plane",
                "size": "0 0 0.05",
                "rgba": "0.7 0.7 0.7 1",
            },
        )

    contact = root.find("contact")
    if contact is None:
        contact = _insert_after(root, "contact", ET.Element("contact"))
    for body1, body2 in EXCLUDES:
        contact.append(ET.Element("exclude", {"body1": body1, "body2": body2}))

    # infer nq from the actuator joints: free base (7) + one hinge/slide per joint
    actuated_joints = [entry for entry in actuation["actuated_joint_names"]]
    nq = 7 + len(actuated_joints)
    qpos = [0.0] * nq
    qpos[0:3] = [0.0, 0.0, height]
    qpos[3:7] = [1.0, 0.0, 0.0, 0.0]
    keyframe = root.find("keyframe")
    if keyframe is None:
        keyframe = _insert_after(root, "keyframe", ET.Element("keyframe"))
    for old in list(keyframe.findall("key")):
        if old.get("name") == STAND_KEYFRAME:
            keyframe.remove(old)
    ET.SubElement(
        keyframe,
        "key",
        {
            "name": STAND_KEYFRAME,
            "qpos": " ".join(repr(float(value)) for value in qpos),
        },
    )

    tree.write(output_path, encoding="unicode", xml_declaration=True)
    report = {
        "source": str(urdf_path),
        "output": str(output_path),
        "actuator": actuation["actuator"],
        "fixed_base": actuation["fixed_base"],
        "nq": nq,
        "nu": actuation["output_nu"],
        "stand_height": height,
        "foot_geometry": foot["feet"],
        "options": OPTIONS,
        "floor": {"name": "floor", "type": "plane", "z": 0.0},
        "excludes": [list(pair) for pair in EXCLUDES],
        "keyframe": STAND_KEYFRAME,
    }
    return report


def verify_scene(scene_path, report):
    """Reload the scene in MuJoCo and verify the standing configuration."""
    import mujoco  # imported lazily: the scene builder itself has no MuJoCo import

    model = mujoco.MjModel.from_xml_path(str(scene_path))
    data = mujoco.MjData(model)
    key_id = mujoco.mj_name2id(model, mujoco.mjtObj.mjOBJ_KEY, STAND_KEYFRAME)
    if key_id < 0:
        raise AssertionError("stand keyframe missing from scene")
    if model.nq != report["nq"] or model.nu != report["nu"]:
        raise AssertionError(
            f"dimension mismatch: nq={model.nq} nu={model.nu}, expected {report['nq']}/{report['nu']}"
        )
    timestep = float(model.opt.timestep)
    gravity = [float(v) for v in model.opt.gravity]
    if abs(timestep - float(OPTIONS["timestep"])) > 1e-12:
        raise AssertionError(f"timestep {timestep} != {OPTIONS['timestep']}")
    if abs(gravity[2] + 9.81) > 1e-9:
        raise AssertionError(f"gravity {gravity} != (0, 0, -9.81)")
    floor_id = mujoco.mj_name2id(model, mujoco.mjtObj.mjOBJ_GEOM, "floor")
    if floor_id < 0:
        raise AssertionError("floor geom missing")
    mujoco.mj_resetDataKeyframe(model, data, key_id)
    mujoco.mj_forward(model, data)
    key_qpos = model.key_qpos[key_id]
    if abs(key_qpos[2] - report["stand_height"]) > 1e-9:
        raise AssertionError("keyframe height does not match stand height")
    # foot sole lowest point in world at the keyframe
    foot_ids = [
        mujoco.mj_name2id(model, mujoco.mjtObj.mjOBJ_BODY, link) for link in FOOT_LINKS
    ]
    lowest = float("inf")
    for geom in range(model.ngeom):
        if int(model.geom_bodyid[geom]) not in foot_ids:
            continue
        mesh_id = int(model.geom_dataid[geom])
        if mesh_id < 0:
            continue
        start = int(model.mesh_vertadr[mesh_id])
        count = int(model.mesh_vertnum[mesh_id])
        verts = model.mesh_vert[start : start + count]
        rotation = data.geom_xmat[geom].reshape(3, 3)
        world = verts @ rotation.T + data.geom_xpos[geom]
        lowest = min(lowest, float(world[:, 2].min()))
    if abs(lowest) > 5e-4:
        raise AssertionError(f"foot sole not on the floor: lowest z = {lowest:.6f}")
    body_floor_contacts = 0
    for i in range(data.ncon):
        c = data.contact[i]
        if c.geom1 == floor_id:
            other = int(model.geom_bodyid[c.geom2])
        elif c.geom2 == floor_id:
            other = int(model.geom_bodyid[c.geom1])
        else:
            continue
        if other not in foot_ids:
            body_floor_contacts += 1
    report = dict(report)
    report["verified"] = {
        "mujoco_version": mujoco.__version__,
        "nq": int(model.nq),
        "nu": int(model.nu),
        "njnt": int(model.njnt),
        "nbody": int(model.nbody),
        "total_mass_kg": float(model.body_mass.sum()),
        "timestep_s": timestep,
        "gravity": gravity,
        "stand_sole_z": lowest,
        "contacts_at_reset": int(data.ncon),
        "non_foot_contacts_at_reset": int(body_floor_contacts),
    }
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("urdf", type=pathlib.Path)
    parser.add_argument("--output", required=True, type=pathlib.Path)
    parser.add_argument("--stand-height", type=float, default=None)
    parser.add_argument("--no-verify", action="store_true")
    args = parser.parse_args()
    try:
        report = build_standing_scene(args.urdf, args.output, args.stand_height)
        if not args.no_verify:
            report = verify_scene(report["output"], report)
    except Exception as exc:  # noqa: BLE001 - CLI boundary
        print(f"standing_scene: error: {exc}", file=sys.stderr)
        return 1
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
