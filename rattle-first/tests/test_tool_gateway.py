import sys
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from tool_gateway import normalize_proposal

class ToolGatewayTests(unittest.TestCase):
    def test_valid_app_proposal(self):
        result = normalize_proposal({"task_id":"a", "action":"open_app", "app":"Safari"})
        self.assertTrue(result["accepted"])
        self.assertEqual(result["reason_code"], "REQUIRES_LOCAL_USER_APPROVAL")
    def test_valid_url_proposal(self):
        self.assertTrue(normalize_proposal({"task_id":"b", "action":"open_url", "url":"https://example.org"})["accepted"])
    def test_cannot_self_approve(self):
        req = {"task_id":"a", "action":"open_app", "app":"Safari", "approved":True}
        self.assertEqual(normalize_proposal(req)["reason_code"], "UNKNOWN_FIELDS")
    def test_shell_rejected(self):
        self.assertEqual(normalize_proposal({"task_id":"a","action":"shell"})["reason_code"], "ACTION_NOT_ALLOWED")
    def test_mixed_fields_rejected(self):
        req = {"task_id":"a", "action":"open_app", "app":"Safari", "url":"https://example.org"}
        self.assertEqual(normalize_proposal(req)["reason_code"], "INVALID_FIELDS")
    def test_oversize_rejected(self):
        req = {"task_id":"a"*5000,"action":"open_app","app":"Safari"}
        self.assertEqual(normalize_proposal(req)["reason_code"], "PROPOSAL_TOO_LARGE")
    def test_invalid_type(self):
        self.assertFalse(normalize_proposal([])["accepted"])
    def test_url_scheme_rejected(self):
        self.assertFalse(normalize_proposal({"task_id":"a","action":"open_url","url":"file:///etc/passwd"})["accepted"])

if __name__ == "__main__":
    unittest.main()
