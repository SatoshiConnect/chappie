import sys
import tempfile
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from journal import TaskJournal
from local_agent import process

class LocalAgentTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.journal = TaskJournal(Path(self.temp.name) / "tasks.sqlite")
    def tearDown(self):
        self.journal.close()
        self.temp.cleanup()
    def test_no_approval_field_injection(self):
        result = process(self.journal, {"task_id":"x", "action":"open_app","app":"Safari","approved":True},
                         approval=lambda _: self.fail("prompt invoked"))
        self.assertEqual(result["reason_code"], "UNKNOWN_FIELDS")
    def test_no_shell(self):
        result = process(self.journal, {"task_id":"x","action":"shell","command":"whoami"},
                         approval=lambda _: self.fail("prompt invoked"))
        self.assertEqual(result["reason_code"], "UNKNOWN_FIELDS")
    def test_denial_logged(self):
        result = process(self.journal, {"task_id":"x","action":"open_app","app":"Safari"},
                         approval=lambda _: {"executed":False,"reason_code":"USER_DENIED"})
        self.assertEqual(result["state"], "FAILED")
        self.assertEqual(self.journal.state("x")["state"], "FAILED")
    def test_launch_requires_verification(self):
        result = process(self.journal, {"task_id":"x","action":"open_url","url":"https://example.org"},
                         approval=lambda _: {"executed":True,"reason_code":"EXECUTED"})
        self.assertEqual(result["state"], "VERIFYING")
        self.assertEqual(self.journal.state("x")["state"], "VERIFYING")
    def test_no_replay(self):
        req = {"task_id":"x","action":"open_app","app":"Finder"}
        process(self.journal, req, approval=lambda _: {"executed":False})
        result = process(self.journal, req, approval=lambda _: self.fail("prompt invoked"))
        self.assertEqual(result["reason_code"], "TASK_ALREADY_EXISTS")
    def test_invalid_input(self):
        self.assertEqual(process(self.journal, [])["reason_code"], "INVALID_REQUEST")
    def test_approval_exception_fail_closed(self):
        def fail(_):
            raise RuntimeError("dialog failure")
        result = process(self.journal, {"task_id":"x","action":"open_app","app":"Safari"}, approval=fail)
        self.assertEqual(result["state"], "FAILED")

if __name__ == "__main__":
    unittest.main()
