import sys
import tempfile
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from doctor import diagnose

class DoctorTests(unittest.TestCase):
    def test_nonmac_not_ready(self):
        with tempfile.TemporaryDirectory() as tmp:
            report = diagnose(system="Linux", home=tmp, which=lambda _: "/bin/true")
            self.assertFalse(report["ready_for_interactive_demo"])
            self.assertFalse(report["checks"]["macos"])
    def test_missing_tools_not_ready(self):
        with tempfile.TemporaryDirectory() as tmp:
            report = diagnose(system="Darwin", home=tmp, which=lambda _: None)
            self.assertFalse(report["ready_for_interactive_demo"])
    def test_report_is_read_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            diagnose(system="Darwin", home=tmp, which=lambda _: "/bin/true")
            self.assertEqual(list(Path(tmp).iterdir()), [])

if __name__ == "__main__":
    unittest.main()
