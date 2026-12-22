import re
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "host"))
from chappie_core import TRANSITIONS

SOURCE = ROOT / "rattle" / "src" / "main.rt"
PASCAL = {
    "PENDING": "Pending",
    "RUNNING": "Running",
    "VERIFYING": "Verifying",
    "COMPLETED": "Completed",
    "FAILED": "Failed",
    "CANCELLED": "Cancelled",
}
ARM = re.compile(r"\(State::(\w+),\s*State::(\w+)\)\s*=>\s*(\w+),")


class RattleSourceTests(unittest.TestCase):
    def setUp(self):
        self.text = SOURCE.read_text(encoding="utf-8")
        self.arms = {(left, right): result
                     for left, right, result in ARM.findall(self.text)}

    def test_targets_and_dialect_declared(self):
        self.assertIn('#![targets("x86_64-linux")]', self.text)
        self.assertIn("#![dialect(Rust)]", self.text)

    def test_transition_arms_match_python_reference(self):
        expected = {}
        for current, targets in TRANSITIONS.items():
            for requested in targets:
                if requested == "COMPLETED":
                    result = "verified"
                else:
                    result = "true"
                expected[(PASCAL[current], PASCAL[requested])] = result
        self.assertEqual(self.arms, expected)

    def test_fallback_denies_unknown_transitions(self):
        self.assertRegex(self.text, r"_ => false,")

    def test_completion_uses_verified_boolean(self):
        self.assertEqual(self.arms.get(("Verifying", "Completed")), "verified")

    def test_no_verified_flag_in_input_contract(self):
        # No approval or authorization path is added by the policy kernel.
        for banned in ("approved", "shell", "wallet"):
            self.assertNotIn(banned, self.text.lower())

    def test_test_functions_present(self):
        self.assertGreaterEqual(self.text.count("#[test]"), 5)

    def test_crate_manifest_present(self):
        build = (ROOT / "rattle" / "BUILD.bazel").read_text(encoding="utf-8")
        self.assertIn("rattle_binary", build)
        self.assertIn('name = "chappie_policy"', build)
        module = (ROOT / "rattle" / "MODULE.bazel").read_text(encoding="utf-8")
        self.assertIn('bazel_dep(name = "rattle")', module)


if __name__ == "__main__":
    unittest.main()
