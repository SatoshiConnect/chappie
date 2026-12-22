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

    def test_verified_launch_completes(self):
        probes = iter([False, True])
        result = process(
            self.journal, {"task_id":"x","action":"open_app","app":"Safari"},
            approval=lambda _: {"executed":True,"reason_code":"EXECUTED"},
            probe=lambda _: next(probes))
        self.assertTrue(result["ok"])
        self.assertEqual(result["state"], "COMPLETED")
        self.assertEqual(result["reason_code"], "VERIFIED_APP_RUNNING")
        self.assertEqual(self.journal.state("x")["state"], "COMPLETED")

    def test_app_not_running_after_launch_fails(self):
        result = process(
            self.journal, {"task_id":"x","action":"open_app","app":"Safari"},
            approval=lambda _: {"executed":True,"reason_code":"EXECUTED"},
            probe=lambda _: False)
        self.assertFalse(result["ok"])
        self.assertEqual(result["state"], "FAILED")
        self.assertEqual(result["reason_code"], "VERIFICATION_FAILED_APP_NOT_RUNNING")
        self.assertEqual(self.journal.state("x")["state"], "FAILED")

    def test_already_running_is_inconclusive(self):
        result = process(
            self.journal, {"task_id":"x","action":"open_app","app":"Finder"},
            approval=lambda _: {"executed":True,"reason_code":"EXECUTED"},
            probe=lambda _: True)
        self.assertEqual(result["state"], "VERIFYING")
        self.assertEqual(result["reason_code"], "VERIFICATION_INCONCLUSIVE_ALREADY_RUNNING")
        self.assertEqual(self.journal.state("x")["state"], "VERIFYING")

    def test_probe_unavailable_stays_verifying(self):
        result = process(
            self.journal, {"task_id":"x","action":"open_app","app":"Safari"},
            approval=lambda _: {"executed":True,"reason_code":"EXECUTED"},
            probe=lambda _: None)
        self.assertEqual(result["state"], "VERIFYING")
        self.assertEqual(result["reason_code"], "VERIFICATION_UNAVAILABLE")
        self.assertEqual(self.journal.state("x")["state"], "VERIFYING")

    def test_probe_error_after_launch_fails_closed(self):
        calls = []
        def probe(_):
            calls.append(1)
            if len(calls) == 1:
                return False
            raise RuntimeError("probe failed")
        result = process(
            self.journal, {"task_id":"x","action":"open_app","app":"Safari"},
            approval=lambda _: {"executed":True,"reason_code":"EXECUTED"}, probe=probe)
        self.assertFalse(result["ok"])
        self.assertEqual(result["state"], "FAILED")
        self.assertEqual(result["reason_code"], "VERIFICATION_ERROR")
        self.assertEqual(self.journal.state("x")["state"], "FAILED")

    def test_denied_request_never_probes_after_launch(self):
        calls = []
        def probe(_):
            calls.append(1)
            return False
        result = process(
            self.journal, {"task_id":"x","action":"open_app","app":"Safari"},
            approval=lambda _: {"executed":False,"reason_code":"USER_DENIED"}, probe=probe)
        self.assertEqual(result["state"], "FAILED")
        self.assertEqual(result["reason_code"], "USER_DENIED")
        self.assertEqual(len(calls), 1)
        self.assertEqual(self.journal.state("x")["state"], "FAILED")

if __name__ == "__main__":
    unittest.main()
