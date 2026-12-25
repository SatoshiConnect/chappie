"""Tests for tools/robotics/model_spec.py.

Static tests need only the standard library. Tests that load MuJoCo are
skipped when `mujoco` is not installed.
"""
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "robotics"))
import model_spec  # noqa: E402

try:
    import mujoco  # noqa: F401
    HAVE_MUJOCO = True
except ImportError:
    HAVE_MUJOCO = False


URDF_TEXT = """<robot name="fixture">
  <link name="world">
    <inertial><mass value="0"/><inertia ixx="0" iyy="0" izz="0" ixy="0" ixz="0" iyz="0"/></inertial>
  </link>
  <link name="base">
    <inertial><origin xyz="0 0 0.1"/><mass value="2"/>
      <inertia ixx="0.1" iyy="0.2" izz="0.3" ixy="0" ixz="0" iyz="0"/></inertial>
  </link>
  <link name="arm">
    <inertial><mass value="1"/><inertia ixx="0.1" iyy="0.1" izz="0.1" ixy="0" ixz="0" iyz="0"/></inertial>
  </link>
  <link name="slider">
    <inertial><mass value="0.5"/><inertia ixx="0.01" iyy="0.01" izz="0.01" ixy="0" ixz="0" iyz="0"/></inertial>
  </link>
  <link name="frame"/>
  <joint name="float" type="floating"><parent link="world"/><child link="base"/></joint>
  <joint name="hinge" type="revolute"><parent link="base"/><child link="arm"/>
    <axis xyz="0 1 0"/><limit lower="-1" upper="1" effort="10" velocity="2"/></joint>
  <joint name="slide" type="prismatic"><parent link="arm"/><child link="slider"/>
    <axis xyz="0 0 1"/><limit lower="0" upper="0.2" effort="5" velocity="1"/></joint>
  <joint name="fixed_frame" type="fixed"><parent link="slider"/><child link="frame"/></joint>
</robot>
"""

# Inline geometry only, so MuJoCo can load it without mesh files.
MUJOCO_SAFE_URDF = """<robot name="mini">
  <link name="world">
    <inertial><mass value="0"/><inertia ixx="0" iyy="0" izz="0" ixy="0" ixz="0" iyz="0"/></inertial>
  </link>
  <link name="base">
    <visual><geometry><box size="0.1 0.1 0.1"/></geometry></visual>
    <collision><geometry><box size="0.1 0.1 0.1"/></geometry></collision>
    <inertial><mass value="2"/><inertia ixx="0.02" iyy="0.02" izz="0.02" ixy="0" ixz="0" iyz="0"/></inertial>
  </link>
  <link name="arm">
    <visual><geometry><box size="0.05 0.05 0.2"/></geometry></visual>
    <inertial><mass value="1"/><inertia ixx="0.01" iyy="0.01" izz="0.01" ixy="0" ixz="0" iyz="0"/></inertial>
  </link>
  <link name="marker"/>
  <joint name="float" type="floating"><parent link="world"/><child link="base"/></joint>
  <joint name="hinge" type="revolute"><parent link="base"/><child link="arm"/>
    <origin xyz="0 0 0.2"/><axis xyz="0 1 0"/>
    <limit lower="-1" upper="1" effort="10" velocity="2"/></joint>
  <joint name="fixed_marker" type="fixed"><parent link="arm"/><child link="marker"/></joint>
</robot>
"""


class ModelSpecStaticTests(unittest.TestCase):
    def write(self, tmp, text=URDF_TEXT, name="fixture.urdf"):
        path = pathlib.Path(tmp) / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def test_counts_dof_mass_and_actuators(self):
        with tempfile.TemporaryDirectory() as tmp:
            spec = model_spec.parse_urdf(self.write(tmp))
        summary = spec["summary"]
        self.assertEqual(spec["format"], "chappie.urdf.model_spec/v1")
        self.assertEqual(summary["links"], 5)
        self.assertEqual(summary["joints"], 4)
        self.assertEqual(summary["joint_types"],
                         {"floating": 1, "revolute": 1, "prismatic": 1, "fixed": 1})
        self.assertEqual(summary["dof_q"], 9)
        self.assertEqual(summary["dof_v"], 8)
        self.assertEqual(summary["floating_base"],
                         {"joint": "float", "parent": "world", "child": "base"})
        self.assertAlmostEqual(summary["total_mass_kg"], 3.5)
        self.assertEqual(summary["links_without_inertial"], ["frame"])
        self.assertEqual(summary["zero_mass_links"], ["world"])
        self.assertEqual(summary["derived_actuators"]["count"], 2)
        self.assertEqual(summary["derived_actuators"]["joints"], ["hinge", "slide"])
        self.assertEqual(summary["static_preflight_issues"], [])

    def test_joint_fields_limits_axis_origin(self):
        with tempfile.TemporaryDirectory() as tmp:
            spec = model_spec.parse_urdf(self.write(tmp))
        joints = {joint["name"]: joint for joint in spec["joints"]}
        hinge = joints["hinge"]
        self.assertEqual(hinge["axis"], [0.0, 1.0, 0.0])
        self.assertTrue(hinge["axis_explicit"])
        self.assertEqual(hinge["limit"], {"lower": -1.0, "upper": 1.0, "effort": 10.0, "velocity": 2.0})
        self.assertEqual(hinge["origin_xyz_m"], [0.0, 0.0, 0.0])
        self.assertEqual(hinge["origin_rpy_rad"], [0.0, 0.0, 0.0])
        self.assertEqual(joints["fixed_frame"]["axis"], [1.0, 0.0, 0.0])
        self.assertFalse(joints["fixed_frame"]["axis_explicit"])
        links = {link["name"]: link for link in spec["links"]}
        self.assertEqual(links["base"]["com_m"], [0.0, 0.0, 0.1])
        self.assertEqual(links["base"]["inertia_kg_m2"]["izz"], 0.3)

    def test_mesh_paths_checked_case_sensitively(self):
        text = """<robot name="meshes">
  <link name="world">
    <inertial><mass value="0"/><inertia ixx="0" iyy="0" izz="0" ixy="0" ixz="0" iyz="0"/></inertial>
  </link>
  <link name="base">
    <inertial><mass value="1"/><inertia ixx="0.1" iyy="0.1" izz="0.1" ixy="0" ixz="0" iyz="0"/></inertial>
    <visual><geometry><mesh filename="meshes/arm.STL"/></geometry></visual>
    <collision><geometry><mesh filename="meshes/arm.stl"/></geometry></collision>
    <collision><geometry><mesh filename="package://pkg/meshes/arm.STL"/></geometry></collision>
  </link>
  <joint name="float" type="floating"><parent link="world"/><child link="base"/></joint>
</robot>
"""
        with tempfile.TemporaryDirectory() as tmp:
            path = self.write(tmp, text, name="robot/robot.urdf")
            meshes = path.parent / "meshes"
            meshes.mkdir()
            (meshes / "arm.STL").write_text("solid arm\nendsolid arm\n", encoding="utf-8")
            spec = model_spec.parse_urdf(path)
        refs = spec["summary"]["mesh_references"]
        self.assertEqual(refs["total"], 3)
        self.assertEqual(refs["local"], 2)
        self.assertEqual(refs["local_missing"], 1)
        self.assertEqual(refs["uri_unverified"], 1)
        self.assertEqual(refs["missing"], ["meshes/arm.stl"])

    def test_cli_writes_report_and_handles_missing_file(self):
        script = ROOT / "tools" / "robotics" / "model_spec.py"
        with tempfile.TemporaryDirectory() as tmp:
            urdf = self.write(tmp)
            report = pathlib.Path(tmp) / "out" / "spec.json"
            result = subprocess.run([sys.executable, str(script), str(urdf), "--report", str(report)],
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            data = json.loads(result.stdout)
            self.assertEqual(data["summary"]["links"], 5)
            self.assertNotIn("links", data)  # summary view, not the full spec
            full = json.loads(report.read_text(encoding="utf-8"))
            self.assertEqual(len(full["links"]), 5)
            self.assertEqual(len(full["joints"]), 4)
            missing = subprocess.run([sys.executable, str(script), str(pathlib.Path(tmp) / "none.urdf")],
                                     capture_output=True, text=True)
            self.assertNotEqual(missing.returncode, 0)


@unittest.skipUnless(HAVE_MUJOCO, "MuJoCo is not installed")
class ModelSpecMujocoTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = pathlib.Path(self.tmp.name)
        self.urdf = self.dir / "mini.urdf"
        self.urdf.write_text(MUJOCO_SAFE_URDF, encoding="utf-8")

    def tearDown(self):
        self.tmp.cleanup()

    def test_urdf_import_comparison_is_consistent(self):
        spec = model_spec.parse_urdf(self.urdf)
        result = model_spec.compare_mujoco(spec, self.urdf, "urdf")
        self.assertTrue(result["consistent"], result)
        self.assertEqual(result["fused_fixed_children"], ["marker"])
        self.assertEqual(result["counts"]["nu"], 0)
        self.assertEqual(result["counts"]["njnt"], 2)
        self.assertEqual(result["actuators"]["derived"], 1)
        self.assertIsNone(result["actuators"]["match"])

    def test_comparison_detects_limit_and_axis_mismatch(self):
        spec = model_spec.parse_urdf(self.urdf)
        for joint in spec["joints"]:
            if joint["name"] == "hinge":
                joint["limit"]["upper"] = 2.5
                joint["axis"] = [0.0, -1.0, 0.0]
        result = model_spec.compare_mujoco(spec, self.urdf, "urdf")
        self.assertFalse(result["consistent"])
        self.assertEqual([item["joint"] for item in result["limit_mismatches"]], ["hinge"])
        self.assertEqual([item["joint"] for item in result["axis_mismatches"]], ["hinge"])

    def test_derived_mjcf_actuator_mapping(self):
        spec = model_spec.parse_urdf(self.urdf)
        actuated = self.dir / "actuated.xml"
        run = subprocess.run([sys.executable, str(ROOT / "tools" / "robotics" / "actuate_urdf.py"),
                              str(self.urdf), "--output", str(actuated), "--kp", "1.0"],
                             capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stderr + run.stdout)
        report = json.loads(run.stdout)
        self.assertEqual(report["actuated_joint_names"], ["hinge"])
        result = model_spec.compare_mujoco(spec, actuated, "mjcf")
        self.assertTrue(result["consistent"], result)
        self.assertEqual(result["actuators"], {"derived": 1, "model_nu": 1, "match": True})


if __name__ == "__main__":
    unittest.main()
