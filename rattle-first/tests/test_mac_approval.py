import sys
import unittest
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from mac_approval import SCRIPT, approval_prompt, request_consent, request_fingerprint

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

    def test_prompt_binds_task_and_request_fingerprint(self):
        seen = []
        def dialog_runner(args, **kwargs):
            seen.append(args[2])
            return Response()
        request = {"task_id":"task-1","action":"open_app","app":"Safari"}
        approval_prompt(request, system="Darwin", dialog_runner=dialog_runner)
        self.assertEqual(len(seen), 1)
        self.assertIn("Task: task-1", seen[0])
        self.assertIn("Action: open_app", seen[0])
        self.assertIn("Target: Safari", seen[0])
        self.assertIn("Request code: " + request_fingerprint(request), seen[0])
        self.assertIn("single-use", seen[0])
        self.assertIn('default button "Deny"', SCRIPT)
        self.assertIn("Allow Once", SCRIPT)

    def test_changed_request_rejected_after_approval(self):
        request = {"task_id":"task-1","action":"open_url","url":"https://example.org"}
        class Approved:
            returncode = 0
            stdout = "APPROVED\n"
        def dialog_runner(*a, **k):
            request["url"] = "https://attacker.example"
            return Approved()
        with patch("mac_approval.execute") as execute_mock:
            result = approval_prompt(request, system="Darwin", dialog_runner=dialog_runner)
        self.assertEqual(result["reason_code"], "REQUEST_CHANGED")
        execute_mock.assert_not_called()

    def test_request_consent_never_executes(self):
        request = {"task_id":"task-1","action":"open_app","app":"Safari"}
        class Approved:
            returncode = 0
            stdout = "APPROVED\n"
        with patch("mac_approval.execute") as execute_mock:
            result = request_consent(request, system="Darwin",
                                     dialog_runner=lambda *a, **k: Approved())
        self.assertTrue(result["approved"])
        execute_mock.assert_not_called()

    def test_approved_request_executes_once(self):
        request = {"task_id":"task-1","action":"open_app","app":"Safari"}
        class Approved:
            returncode = 0
            stdout = "APPROVED\n"
        with patch("mac_approval.execute", return_value={"executed": True, "reason_code": "EXECUTED"}) as execute_mock:
            result = approval_prompt(request, system="Darwin", dialog_runner=lambda *a, **k: Approved())
        self.assertTrue(result["executed"])
        execute_mock.assert_called_once_with(request, approved=True, system="Darwin")

if __name__ == "__main__":
    unittest.main()
