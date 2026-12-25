#!/usr/bin/env python3
"""Tests for the derived-MJCF generator tools/robotics/actuate_urdf.py.

Run: python3 -m unittest discover -s tests/robotics -v
Requires the MuJoCo Python package for the dynamic cases; those tests skip
cleanly when `import mujoco` fails (e.g. on a machine without MuJoCo).
"""
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "tools" / "robotics" / "actuate_urdf.py"

try:
    import mujoco  # noqa: F401
    HAVE_MUJOCO = True
except Exception:  # pragma: no cover - depends on the environment
    HAVE_MUJOCO = False


def urdf(floating: bool = False) -> str:
    world = ('  <link name="world"/>\n' if floating else "")
    float_joint = ('  <joint name="world_joint" type="floating">\n'
                   '    <parent link="world"/><child link="base"/>\n  </joint>\n'
                   if floating else "")
    return f"""<robot name="fixture">
{world}
  <link name="base">
    <inertial><mass value="1.0"/>
      <inertia ixx="0.1" iyy="0.1" izz="0.1" ixy="0" ixz="0" iyz="0"/>
    </inertial>
  </link>
  <link name="arm">
    <inertial><mass value="0.5"/>
      <inertia ixx="0.01" iyy="0.01" izz="0.01" ixy="0" ixz="0" iyz="0"/>
    </inertial>
  </link>
  <link name="finger">
    <inertial><mass value="0.1"/>
      <inertia ixx="0.001" iyy="0.001" izz="0.001" ixy="0" ixz="0" iyz="0"/>
    </inertial>
  </link>
{float_joint}  <joint name="arm_joint" type="revolute">
    <parent link="base"/><child link="arm"/>
    <axis xyz="0 1 0"/>
    <limit lower="-1.0" upper="1.0" effort="45" velocity="2"/>
  </joint>
  <joint name="gripper_joint" type="prismatic">
    <parent link="arm"/><child link="finger"/>
    <axis xyz="0 0 1"/>
    <limit lower="0.0" upper="0.02" effort="0" velocity="1"/>
  </joint>
</robot>"""


@unittest.skipUnless(HAVE_MUJOCO, "MuJoCo Python package not installed")
class ActuateUrdfTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = pathlib.Path(self._tmp.name)
        self.urdf = self.tmp / "fixture.urdf"
        self.urdf.write_text(urdf(), encoding="utf-8")

    def tearDown(self):
        self._tmp.cleanup()

    def run_tool(self, *extra, expect_ok=True, output_name="out.xml"):
        output = self.tmp / output_name
        proc = subprocess.run(
            [sys.executable, str(SCRIPT), str(self.urdf), "--output", str(output), *extra],
            capture_output=True, text=True, timeout=120,
        )
        if expect_ok:
            self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        return proc, output

    def test_default_output_is_position_actuators_with_free_base(self):
        proc, output = self.run_tool()
        report = json.loads(proc.stdout)
        self.assertEqual(report["actuator"], "position")
        self.assertFalse(report["fixed_base"])
        self.assertEqual(report["kp"], 1.0)
        self.assertEqual(report["output_nu"], 2)
        self.assertEqual(sorted(report["actuated_joint_names"]),
                         ["arm_joint", "gripper_joint"])
        root = ET.parse(output).getroot()
        actuators = root.find("actuator")
        positions = actuators.findall("position")
        self.assertEqual(len(positions), 2)
        self.assertEqual(actuators.findall("motor"), [])
        self.assertEqual({p.get("kp") for p in positions}, {"1.0"})
        import mujoco
        model = mujoco.MjModel.from_xml_path(str(output))
        self.assertEqual((model.nu, model.njnt, model.nq), (2, 2, 2))

    def test_fixed_base_removes_free_joint(self):
        self.urdf.write_text(urdf(floating=True), encoding="utf-8")
        _, with_float = self.run_tool(output_name="floating.xml")
        root = ET.parse(with_float).getroot()
        free = [j for j in root.iter("joint") if j.get("type") == "free"]
        self.assertEqual(len(free), 1)
        proc, fixed = self.run_tool("--fixed-base", output_name="fixed.xml")
        self.assertTrue(json.loads(proc.stdout)["fixed_base"])
        root = ET.parse(fixed).getroot()
        self.assertFalse(any(j.get("type") == "free" for j in root.iter("joint")))
        import mujoco
        floating_model = mujoco.MjModel.from_xml_path(str(with_float))
        fixed_model = mujoco.MjModel.from_xml_path(str(fixed))
        self.assertEqual(floating_model.nq, 9)
        self.assertEqual(fixed_model.nq, 2)
        self.assertEqual((fixed_model.nu, fixed_model.njnt), (2, 2))

    def test_kp_option_is_applied(self):
        proc, output = self.run_tool("--kp", "2.5")
        self.assertEqual(json.loads(proc.stdout)["kp"], 2.5)
        root = ET.parse(output).getroot()
        self.assertEqual({p.get("kp") for p in root.find("actuator").findall("position")},
                         {"2.5"})
        bad = subprocess.run(
            [sys.executable, str(SCRIPT), str(self.urdf), "--output",
             str(self.tmp / "bad.xml"), "--kp", "0"],
            capture_output=True, text=True, timeout=120,
        )
        self.assertNotEqual(bad.returncode, 0)

    def test_motor_fixed_base_uses_effort_limits_and_fallback(self):
        proc, output = self.run_tool(
            "--actuator", "motor", "--fixed-base", "--fallback-torque-limit", "7.5")
        report = json.loads(proc.stdout)
        self.assertEqual(report["actuator"], "motor")
        self.assertTrue(report["fixed_base"])
        limits = {entry["joint"]: entry for entry in report["actuator_limits"]}
        # arm_joint has effort=45 in the URDF; gripper_joint has effort=0 -> fallback
        self.assertEqual(limits["arm_joint"], {"joint": "arm_joint", "limit": 45.0,
                                               "source": "urdf_effort"})
        self.assertEqual(limits["gripper_joint"],
                         {"joint": "gripper_joint", "limit": 7.5,
                          "source": "software_fallback"})
        self.assertNotIn("kp", report)
        root = ET.parse(output).getroot()
        motors = root.find("actuator").findall("motor")
        self.assertEqual(len(motors), 2)
        by_joint = {m.get("joint"): m for m in motors}
        self.assertEqual(by_joint["arm_joint"].get("ctrlrange"), "-45.0 45.0")
        self.assertEqual(by_joint["gripper_joint"].get("ctrlrange"), "-7.5 7.5")
        self.assertEqual(by_joint["arm_joint"].get("gear"), "1")
        self.assertEqual(by_joint["arm_joint"].get("ctrllimited"), "true")
        # fixed base: the free joint is removed from the saved MJCF
        self.assertFalse(any(j.get("type") == "free" for j in root.iter("joint")))
        # the derived file loads in MuJoCo with the expected joint DOFs
        import mujoco
        model = mujoco.MjModel.from_xml_path(str(output))
        self.assertEqual(model.nu, 2)
        self.assertEqual(model.njnt, 2)
        self.assertEqual(model.nq, 2)

    def test_motor_default_fallback_is_20(self):
        proc, _ = self.run_tool("--actuator", "motor")
        report = json.loads(proc.stdout)
        limits = {entry["joint"]: entry for entry in report["actuator_limits"]}
        self.assertEqual(limits["gripper_joint"]["limit"], 20.0)
        self.assertEqual(limits["gripper_joint"]["source"], "software_fallback")
        bad = subprocess.run(
            [sys.executable, str(SCRIPT), str(self.urdf), "--output",
             str(self.tmp / "bad.xml"), "--actuator", "motor",
             "--fallback-torque-limit", "0"],
            capture_output=True, text=True, timeout=120,
        )
        self.assertNotEqual(bad.returncode, 0)


if __name__ == "__main__":
    unittest.main()
