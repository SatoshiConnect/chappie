import json
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

class ToolchainTests(unittest.TestCase):
    def test_check_emits_json(self):
        result = subprocess.run([sys.executable, str(ROOT / "toolchain" / "check.py")], capture_output=True, text=True, check=True)
        data = json.loads(result.stdout)
        self.assertFalse(data["formal_proofs_verified"])
        self.assertIn("official_target_supported", data)
        self.assertIn("ready_for_official_compiler_test", data)

    def test_upstream_pin_is_loaded_and_matches_report(self):
        pin = json.loads((ROOT / "toolchain" / "upstream.json").read_text())
        self.assertEqual(pin["repository"], "https://github.com/anthropics/rattle")
        self.assertEqual(pin["license"], "Apache-2.0")
        self.assertEqual(len(pin["pinned_commit"]), 40)
        self.assertEqual(pin["supported_targets"], ["x86_64-linux"])
        result = subprocess.run([sys.executable, str(ROOT / "toolchain" / "check.py")], capture_output=True, text=True, check=True)
        data = json.loads(result.stdout)
        self.assertTrue(data["upstream_pin_loaded"])
        self.assertEqual(data["upstream_commit"], pin["pinned_commit"])
        self.assertEqual(data["upstream_license"], "Apache-2.0")
        self.assertIn("bootstrap_memory_supported", data)
        self.assertIn("ready_for_bootstrap", data)

    def test_contract_source_present(self):
        source = (ROOT / "rattle" / "src" / "main.rt").read_text()
        self.assertIn("transition_allowed", source)
        self.assertIn("Verifying", source)

if __name__ == "__main__":
    unittest.main()
