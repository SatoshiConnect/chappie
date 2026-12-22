import sys
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from local_control import classify, execute

class FakeResult:
    returncode = 0

class LocalControlTests(unittest.TestCase):
    def test_app_allowlist(self):
        self.assertEqual(classify({"action":"open_app","app":"Safari"}), "APPROVAL_REQUIRED")
        self.assertEqual(classify({"action":"open_app","app":"Terminal"}), "APP_NOT_ALLOWED")

    def test_url_safety(self):
        for url in ("file:///etc/passwd", "http://example.org", "javascript:alert(1)", "https://user:pass@example.org"):
            self.assertEqual(classify({"action":"open_url","url":url}), "INVALID_URL")
        self.assertEqual(classify({"action":"open_url","url":"https://example.org"}), "APPROVAL_REQUIRED")

    def test_unknown_action(self):
        self.assertEqual(classify({"action":"shell","command":"rm -rf /"}), "ACTION_NOT_ALLOWED")

    def test_approval_required(self):
        self.assertEqual(execute({"action":"open_app","app":"Safari"})["reason_code"], "APPROVAL_REQUIRED")

    def test_non_mac_denied(self):
        self.assertEqual(execute({"action":"open_app","app":"Safari"}, approved=True, system="Linux")["reason_code"], "MACOS_REQUIRED")

    def test_injected_runner(self):
        commands = []
        def fake_run(args, **kwargs):
            commands.append(args)
            return FakeResult()
        result = execute({"action":"open_url","url":"https://example.org"}, approved=True, system="Darwin", runner=fake_run)
        self.assertTrue(result["executed"])
        self.assertEqual(commands, [["open", "https://example.org"]])

if __name__ == "__main__":
    unittest.main()
