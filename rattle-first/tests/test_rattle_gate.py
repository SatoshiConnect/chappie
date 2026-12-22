import json
import os
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "toolchain" / "run-rattle-gate.sh"


class RattleGateScriptTests(unittest.TestCase):
    def test_script_exists_and_is_executable(self):
        self.assertTrue(SCRIPT.is_file())
        self.assertTrue(os.access(SCRIPT, os.X_OK))

    def test_bash_syntax_valid(self):
        result = subprocess.run(["bash", "-n", str(SCRIPT)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_uses_pin_file_not_hardcoded_commit(self):
        text = SCRIPT.read_text(encoding="utf-8")
        pin = json.loads((ROOT / "toolchain" / "upstream.json").read_text(encoding="utf-8"))
        self.assertNotIn(pin["pinned_commit"], text)
        self.assertIn("upstream.json", text)
        self.assertIn("git clone", text)
        self.assertIn("./bootstrap.sh", text)
        self.assertIn("bazel build //:chappie_policy", text)
        self.assertIn("summary.md", text)

    def test_check_only_saves_results_and_blocks_on_weak_host(self):
        with tempfile.TemporaryDirectory() as temp:
            env = dict(os.environ, RATTLE_RESULTS_DIR=temp)
            result = subprocess.run(
                ["bash", str(SCRIPT), "--check-only"],
                capture_output=True, text=True, env=env, timeout=60)
            self.assertIn(result.returncode, (0, 2))
            latest = Path(temp) / "LATEST"
            self.assertTrue(latest.is_file())
            run_dir = Path(latest.read_text().strip())
            self.assertTrue((run_dir / "summary.md").is_file())
            self.assertTrue((run_dir / "preflight.txt").is_file())
            self.assertTrue((run_dir / "versions.txt").is_file())
            if result.returncode == 2:
                summary = (run_dir / "summary.md").read_text(encoding="utf-8")
                self.assertIn("BLOCKED", summary)

    def test_missing_tool_is_reported(self):
        text = SCRIPT.read_text(encoding="utf-8")
        self.assertIn("for tool in gcc git python3 bazel rustup cargo sha256sum", text)
        self.assertIn('add_check "tool_${tool}"', text)

    def test_help_exits_zero(self):
        result = subprocess.run(["bash", str(SCRIPT), "--help"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0)
        self.assertIn("--check-only", result.stdout)


if __name__ == "__main__":
    unittest.main()
