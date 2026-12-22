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

    def test_contract_source_present(self):
        source = (ROOT / "rattle" / "src" / "main.rt").read_text()
        self.assertIn("transition_allowed", source)
        self.assertIn("Verifying", source)

if __name__ == "__main__":
    unittest.main()
