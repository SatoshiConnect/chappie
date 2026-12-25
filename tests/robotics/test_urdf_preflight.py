#!/usr/bin/env python3
"""Regression tests for the CHAPPIE URDF static preflight.

Run: python3 -m unittest discover -s tests/robotics -v
No third-party dependencies or robot assets are required.
"""
import pathlib
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "robotics"))
from urdf_preflight import check


def urdf(*, mass="1", ixx="0.1", lower="-1", upper="1", child="tool"):
    return f"""<robot name="fixture">
  <link name="base">
    <inertial><mass value="{mass}"/>
      <inertia ixx="{ixx}" iyy="0.1" izz="0.1"
               ixy="0" ixz="0" iyz="0"/>
    </inertial>
  </link>
  <link name="tool"/>
  <joint name="hinge" type="revolute">
    <parent link="base"/><child link="{child}"/>
    <limit lower="{lower}" upper="{upper}" effort="1" velocity="1"/>
  </joint>
</robot>"""


class PreflightTests(unittest.TestCase):
    def validate(self, xml):
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "fixture.urdf"
            path.write_text(xml, encoding="utf-8")
            return check(path)

    def test_valid_two_link_model(self):
        self.assertEqual(self.validate(urdf()), [])

    def test_nonpositive_mass_rejected(self):
        self.assertTrue(any("mass" in issue for issue in self.validate(urdf(mass="0"))))

    def test_nonpositive_inertia_rejected(self):
        self.assertTrue(any("positive definite" in issue
                            for issue in self.validate(urdf(ixx="-0.1"))))

    def test_inverted_joint_limits_rejected(self):
        self.assertTrue(any("joint limits" in issue
                            for issue in self.validate(urdf(lower="2", upper="-2"))))

    def test_missing_child_link_rejected(self):
        self.assertTrue(any("unresolved" in issue
                            for issue in self.validate(urdf(child="missing"))))

    def test_massless_world_fixed_frame_allowed(self):
        xml = """<robot name="fixed"><link name="world"><inertial><mass value="0"/>
          <inertia ixx="0" iyy="0" izz="0" ixy="0" ixz="0" iyz="0"/>
          </inertial></link><link name="base"/>
          <joint name="anchor" type="fixed"><parent link="world"/>
          <child link="base"/></joint></robot>"""
        self.assertEqual(self.validate(xml), [])

    def test_massless_world_floating_frame_allowed(self):
        xml = """<robot name="floating"><link name="world"><inertial><mass value="0"/>
          <inertia ixx="0" iyy="0" izz="0" ixy="0" ixz="0" iyz="0"/>
          </inertial></link><link name="base"/>
          <joint name="world_joint" type="floating"><parent link="world"/>
          <child link="base"/></joint></robot>"""
        self.assertEqual(self.validate(xml), [])

    def test_massless_dynamic_base_rejected(self):
        self.assertTrue(any("zero mass allowed" in issue
                            for issue in self.validate(urdf(mass="0", ixx="0"))))

    def test_malformed_xml_rejected(self):
        self.assertTrue(any("Cannot read URDF" in issue
                            for issue in self.validate("<robot")))


if __name__ == "__main__":
    unittest.main()
