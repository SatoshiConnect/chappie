"""Tests for tools/robotics/standing_scene.py (Phase 5 standing scene builder).

The tests use a synthetic URDF plus binary/ASCII STL foot meshes so they run
without the upstream Walker S2 model. The MJCF that actuate_urdf.py would
produce is mocked (the post-processing of that MJCF is what is tested here);
the real Walker S2 scene is generated and verified in the CI smoke workflow
and with tools/robotics/standing_scene.py itself.

A MuJoCo scene verification test runs when the `mujoco` package is installed
and is skipped otherwise (the static tests still run in the preflight job).
"""
import json
import pathlib
import re
import struct
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from types import SimpleNamespace
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
TOOLS = HERE.parents[1] / "tools" / "robotics"
if str(TOOLS) not in sys.path:
    sys.path.insert(0, str(TOOLS))

import standing_scene  # noqa: E402


def make_binary_stl(path, triangles):
    """Write a binary STL. Each triangle is (normal, (v0, v1, v2))."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "wb") as fh:
        fh.write(b"\0" * 80)
        fh.write(struct.pack("<I", len(triangles)))
        for normal, verts in triangles:
            fh.write(struct.pack("<3f", *normal))
            for v in verts:
                fh.write(struct.pack("<3f", *v))
            fh.write(struct.pack("<H", 0))


def foot_triangles(min_z):
    """Two triangles that form a flat foot sole whose lowest z is min_z."""
    a = (-0.1, -0.05, min_z)
    b = (0.14, -0.05, min_z)
    c = (0.14, 0.05, min_z)
    d = (-0.1, 0.05, min_z)
    e = (0.02, 0.0, min_z + 0.03)
    return [((0, 0, -1), (a, b, c)), ((0, 0, -1), (a, c, d)), ((0, 0, 1), (e, b, a))]


URDF_TEMPLATE = """<?xml version="1.0"?>
<robot name="foot_fixture">
  <link name="base_link"/>
  <link name="L_ankle_roll_link"/>
  <link name="R_ankle_roll_link"/>
  <joint name="L_hip_pitch_joint" type="revolute">
    <parent link="base_link"/><child link="L_ankle_roll_link"/>
    <origin xyz="0 0.1 -0.80" rpy="0 0 0"/>
    <axis xyz="0 1 0"/><limit lower="-1" upper="1" effort="10" velocity="1"/>
  </joint>
  <joint name="R_hip_pitch_joint" type="revolute">
    <parent link="base_link"/><child link="R_ankle_roll_link"/>
    <origin xyz="0 -0.1 -0.79" rpy="0 0 0"/>
    <axis xyz="0 1 0"/><limit lower="-1" upper="1" effort="10" velocity="1"/>
  </joint>
</robot>
"""

MOCK_MJCF_TEMPLATE = """<mujoco model="foot_fixture">
  <compiler angle="radian" meshdir="{meshdir}"/>
  <asset>
    <mesh name="L_foot" file="meshes/L_ankle_roll_link.STL"/>
    <mesh name="R_foot" file="meshes/R_ankle_roll_link.STL"/>
  </asset>
  <worldbody>
    <body name="base_link" pos="0 0 0.83">
      <freejoint name="root"/>
      <inertial pos="0 0 0" mass="10" diaginertia="0.1 0.1 0.1"/>
      <body name="L_hip_yaw_link"/>
      <body name="R_hip_yaw_link"/>
      <body name="waist_pitch_link">
        <body name="L_shoulder_roll_link"/>
        <body name="R_shoulder_roll_link"/>
      </body>
      <body name="L_ankle_roll_link" pos="0 0.1 -0.80">
        <joint name="L_hip_pitch_joint" type="hinge" axis="0 1 0" range="-1 1"/>
        <inertial pos="0 0 0" mass="1" diaginertia="0.01 0.01 0.01"/>
        <geom name="L_foot_geom" type="mesh" mesh="L_foot"/>
      </body>
      <body name="R_ankle_roll_link" pos="0 -0.1 -0.79">
        <joint name="R_hip_pitch_joint" type="hinge" axis="0 1 0" range="-1 1"/>
        <inertial pos="0 0 0" mass="1" diaginertia="0.01 0.01 0.01"/>
        <geom name="R_foot_geom" type="mesh" mesh="R_foot"/>
      </body>
    </body>
  </worldbody>
  <actuator>
    <motor name="m_L" joint="L_hip_pitch_joint" ctrlrange="-10 10"/>
    <motor name="m_R" joint="R_hip_pitch_joint" ctrlrange="-10 10"/>
  </actuator>
</mujoco>
"""

ACTUATION_REPORT = {
    "actuator": "motor",
    "fixed_base": False,
    "actuated_joint_names": ["L_hip_pitch_joint", "R_hip_pitch_joint"],
    "output_nu": 2,
}


class SceneFixture:
    """Synthetic URDF + STL meshes in a temporary directory."""

    def __init__(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="chappie-standing-test-")
        self.dir = pathlib.Path(self._tmp.name)
        self.urdf = self.dir / "robot.urdf"
        self.urdf.write_text(URDF_TEMPLATE)
        make_binary_stl(self.dir / "meshes" / "L_ankle_roll_link.STL", foot_triangles(-0.03))
        make_binary_stl(self.dir / "meshes" / "R_ankle_roll_link.STL", foot_triangles(-0.02))
        self.meshes_dir = self.dir / "meshes"

    def cleanup(self):
        self._tmp.cleanup()


class FootGeometryTests(unittest.TestCase):
    def setUp(self):
        self.fixture = SceneFixture()

    def tearDown(self):
        self.fixture.cleanup()

    def test_stand_height_uses_deepest_foot(self):
        foot = standing_scene.compute_foot_geometry(self.fixture.urdf)
        left = foot["feet"]["L_ankle_roll_link"]
        right = foot["feet"]["R_ankle_roll_link"]
        self.assertAlmostEqual(left["ankle_z"], -0.80)
        self.assertAlmostEqual(left["mesh_min_z"], -0.03, places=6)
        self.assertAlmostEqual(left["foot_depth"], 0.83, places=6)
        self.assertAlmostEqual(right["ankle_z"], -0.79)
        self.assertAlmostEqual(right["foot_depth"], 0.81, places=6)
        self.assertAlmostEqual(foot["stand_height"], 0.83, places=6)
        self.assertEqual(left["mesh"], "L_ankle_roll_link.STL")

    def test_missing_foot_link_is_rejected(self):
        self.fixture.urdf.write_text(URDF_TEMPLATE.replace("R_ankle_roll_link", "R_other_link"))
        with self.assertRaises(ValueError):
            standing_scene.compute_foot_geometry(self.fixture.urdf)

    def test_missing_mesh_is_rejected(self):
        (self.fixture.dir / "meshes" / "R_ankle_roll_link.STL").unlink()
        with self.assertRaises(ValueError):
            standing_scene.compute_foot_geometry(self.fixture.urdf)

    def test_binary_stl_min_z(self):
        path = self.fixture.dir / "meshes" / "L_ankle_roll_link.STL"
        self.assertAlmostEqual(standing_scene._stl_min_z(path), -0.03, places=6)

    def test_ascii_stl_min_z(self):
        path = self.fixture.dir / "ascii.stl"
        path.write_text(
            "solid foot\n facet normal 0 0 -1\n  outer loop\n"
            "   vertex 0 0 -0.04\n   vertex 1 0 -0.01\n   vertex 0 1 -0.02\n"
            "  endloop\n endfacet\nendsolid foot\n"
        )
        self.assertAlmostEqual(standing_scene._stl_min_z(path), -0.04, places=6)


class BuildSceneTests(unittest.TestCase):
    def setUp(self):
        self.fixture = SceneFixture()
        self.output = self.fixture.dir / "out" / "standing.xml"

    def tearDown(self):
        self.fixture.cleanup()

    def _mock_actuate(self, *args, **kwargs):
        # emulate actuate_urdf.py: write the base MJCF and report actuator mapping
        self.output.parent.mkdir(parents=True, exist_ok=True)
        self.output.write_text(
            MOCK_MJCF_TEMPLATE.format(meshdir=str(self.fixture.dir).replace("%", "%%"))
        )
        return SimpleNamespace(
            returncode=0, stdout=json.dumps(ACTUATION_REPORT), stderr=""
        )

    def test_build_adds_physics_floor_contact_and_keyframe(self):
        with mock.patch.object(standing_scene.subprocess, "run", side_effect=self._mock_actuate):
            report = standing_scene.build_standing_scene(self.fixture.urdf, self.output)
        self.assertAlmostEqual(report["stand_height"], 0.83, places=6)
        self.assertEqual(report["nq"], 9)
        self.assertEqual(report["nu"], 2)
        self.assertFalse(report["fixed_base"])
        self.assertEqual(report["keyframe"], "stand")
        root = ET.parse(self.output).getroot()
        option = root.find("option")
        for key, value in standing_scene.OPTIONS.items():
            self.assertEqual(option.get(key), value)
        world = root.find("worldbody")
        floor = world.find("geom[@name='floor']")
        self.assertIsNotNone(floor)
        self.assertEqual(floor.get("type"), "plane")
        excludes = root.findall("contact/exclude")
        self.assertEqual(len(excludes), len(standing_scene.EXCLUDES))
        key = root.find("keyframe/key[@name='stand']")
        self.assertIsNotNone(key)
        qpos = [float(v) for v in key.get("qpos").split()]
        self.assertEqual(len(qpos), 9)
        self.assertEqual(qpos[0:2], [0.0, 0.0])
        self.assertAlmostEqual(qpos[2], 0.83, places=6)
        self.assertEqual(qpos[3:7], [1.0, 0.0, 0.0, 0.0])
        self.assertEqual(qpos[7:], [0.0, 0.0])
        compiler = root.find("compiler")
        self.assertEqual(compiler.get("angle"), "radian")
        self.assertEqual(compiler.get("meshdir"), str(self.fixture.dir.resolve()))

    def test_explicit_stand_height_is_honoured(self):
        with mock.patch.object(standing_scene.subprocess, "run", side_effect=self._mock_actuate):
            report = standing_scene.build_standing_scene(
                self.fixture.urdf, self.output, stand_height=0.9
            )
        self.assertEqual(report["stand_height"], 0.9)
        root = ET.parse(self.output).getroot()
        qpos = [float(v) for v in root.find("keyframe/key[@name='stand']").get("qpos").split()]
        self.assertEqual(qpos[2], 0.9)

    def test_non_positive_stand_height_is_rejected(self):
        with self.assertRaises(ValueError):
            standing_scene.build_standing_scene(self.fixture.urdf, self.output, stand_height=0.0)

    def test_missing_urdf_is_rejected(self):
        with self.assertRaises(FileNotFoundError):
            standing_scene.build_standing_scene(self.fixture.dir / "nope.urdf", self.output)

    def test_actuate_failure_is_reported(self):
        failure = SimpleNamespace(returncode=1, stdout="", stderr="actuate failed")
        with mock.patch.object(standing_scene.subprocess, "run", return_value=failure):
            with self.assertRaises(RuntimeError):
                standing_scene.build_standing_scene(self.fixture.urdf, self.output)

    def test_scene_is_reproducible(self):
        with mock.patch.object(standing_scene.subprocess, "run", side_effect=self._mock_actuate):
            first = standing_scene.build_standing_scene(self.fixture.urdf, self.output)
            first_xml = self.output.read_text()
            second = standing_scene.build_standing_scene(self.fixture.urdf, self.output)
            second_xml = self.output.read_text()
        self.assertEqual(first, second)
        self.assertEqual(first_xml, second_xml)


class VerifySceneTests(unittest.TestCase):
    def setUp(self):
        try:
            import mujoco  # noqa: F401
        except ImportError:
            self.skipTest("mujoco is not installed")
        self.fixture = SceneFixture()
        self.output = self.fixture.dir / "out" / "standing.xml"
        with mock.patch.object(
            standing_scene.subprocess, "run", side_effect=self._mock_actuate
        ):
            self.report = standing_scene.build_standing_scene(self.fixture.urdf, self.output)

    def tearDown(self):
        self.fixture.cleanup()

    def _mock_actuate(self, *args, **kwargs):
        self.output.parent.mkdir(parents=True, exist_ok=True)
        self.output.write_text(
            MOCK_MJCF_TEMPLATE.format(meshdir=str(self.fixture.dir).replace("%", "%%"))
        )
        return SimpleNamespace(returncode=0, stdout=json.dumps(ACTUATION_REPORT), stderr="")

    def test_verify_scene_accepts_valid_scene(self):
        verified = standing_scene.verify_scene(self.output, self.report)
        info = verified["verified"]
        self.assertEqual(info["nq"], 9)
        self.assertEqual(info["nu"], 2)
        self.assertAlmostEqual(info["timestep_s"], 0.002)
        self.assertAlmostEqual(info["gravity"][2], -9.81)
        self.assertAlmostEqual(info["stand_sole_z"], 0.0, places=4)
        self.assertEqual(info["non_foot_contacts_at_reset"], 0)

    def test_verify_scene_rejects_wrong_keyframe_height(self):
        text = re.sub(
            r'(<key name="stand" qpos=")[^"]+',
            r"\g<1>0 0 0.9 1 0 0 0 0 0",
            self.output.read_text(),
        )
        self.output.write_text(text)
        with self.assertRaises(AssertionError):
            standing_scene.verify_scene(self.output, self.report)

    def test_verify_scene_rejects_wrong_timestep(self):
        text = self.output.read_text().replace('timestep="0.002"', 'timestep="0.01"')
        self.output.write_text(text)
        with self.assertRaises(AssertionError):
            standing_scene.verify_scene(self.output, self.report)


if __name__ == "__main__":
    unittest.main()
