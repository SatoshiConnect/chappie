import sys
import unittest
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from mac_approval import approval_prompt

class Response:
    returncode = 0
    stdout = "DENIED\n"

class ApprovalTests(unittest.TestCase):
    def test_deny(self):
        result = approval_prompt({"action":"open_app","app":"Safari"}, system="Darwin", dialog_runner=lambda *a, **k: Response())
        self.assertEqual(result["reason_code"], "USER_DENIED")
    def test_unsupported_action_never_prompts(self):
        result = approval_prompt({"action":"shell","command":"whoami"}, system="Darwin",
                                 dialog_runner=lambda *a, **k: self.fail("dialog invoked"))
        self.assertEqual(result["reason_code"], "ACTION_NOT_ALLOWED")
    def test_nonmac_never_prompts(self):
        result = approval_prompt({"action":"open_app","app":"Safari"}, system="Linux",
                                 dialog_runner=lambda *a, **k: self.fail("dialog invoked"))
        self.assertEqual(result["reason_code"], "MACOS_REQUIRED")

if __name__ == "__main__":
    unittest.main()
