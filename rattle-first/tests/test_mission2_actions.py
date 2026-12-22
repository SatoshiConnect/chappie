"""Simulated tests for Mission 2 action schemas and field rules.

No real Mac, dialog or process runs here. File roots point at a temp dir.
"""
import shutil
import sys
import tempfile
import unittest
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from action_verifier import probe, verification_codes
from durable_broker import DurableBroker
from local_agent import LocalAgentSession
from local_control import ALLOWED_FILE_ROOTS, classify, execute
from mac_approval import request_consent, request_fingerprint
from tool_gateway import normalize_proposal


class FileActionTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        base = Path(self.tmp.name)
        self.root = base / "allowed"
        self.root.mkdir()
        self.outside = base / "outside"
        self.outside.mkdir()
        self.roots = [self.root]

    def tearDown(self):
        self.tmp.cleanup()

    def test_valid_file_actions(self):
        path = str(self.root / "note.txt")
        self.assertEqual(classify({"action": "read_file", "path": path}, roots=self.roots),
                         "APPROVAL_REQUIRED")
        self.assertEqual(classify({"action": "list_directory", "path": str(self.root)},
                                  roots=self.roots), "APPROVAL_REQUIRED")
        self.assertEqual(classify({"action": "write_file", "path": path, "content": "hello"},
                                  roots=self.roots), "APPROVAL_REQUIRED")

    def test_relative_and_control_paths_rejected(self):
        for path in ("note.txt", "./note.txt", "~/" + "note.txt", "", None, 5,
                     str(self.root) + "/bad\x00name", "/" + "x" * 1025,
                     str(self.root) + "/bad\nname"):
            self.assertEqual(classify({"action": "read_file", "path": path}, roots=self.roots),
                             "INVALID_PATH", repr(path))

    def test_path_escape_rejected(self):
        self.assertEqual(
            classify({"action": "read_file", "path": str(self.root) + "/../outside/a.txt"},
                     roots=self.roots), "PATH_NOT_ALLOWED")
        self.assertEqual(
            classify({"action": "read_file", "path": str(self.outside / "a.txt")},
                     roots=self.roots), "PATH_NOT_ALLOWED")
        self.assertEqual(
            classify({"action": "list_directory", "path": "/etc"}, roots=self.roots),
            "PATH_NOT_ALLOWED")
        self.assertEqual(
            classify({"action": "write_file", "path": str(self.outside / "a.txt"),
                      "content": "x"}, roots=self.roots), "PATH_NOT_ALLOWED")

    def test_symlink_escape_rejected(self):
        link = self.root / "link"
        link.symlink_to(self.outside, target_is_directory=True)
        self.assertEqual(
            classify({"action": "read_file", "path": str(link / "secret.txt")},
                     roots=self.roots), "PATH_NOT_ALLOWED")
        self.assertEqual(
            classify({"action": "write_file", "path": str(link / "new.txt"),
                      "content": "x"}, roots=self.roots), "PATH_NOT_ALLOWED")

    def test_content_rules(self):
        path = str(self.root / "note.txt")
        for content in (None, 5, "a" * 1025, "bad\x00value", "bad\x07value"):
            self.assertEqual(
                classify({"action": "write_file", "path": path, "content": content},
                         roots=self.roots), "INVALID_CONTENT", repr(content))
        self.assertEqual(
            classify({"action": "write_file", "path": path, "content": "line1\nline2\tok"},
                     roots=self.roots), "APPROVAL_REQUIRED")

    def test_exact_fields_enforced(self):
        path = str(self.root / "note.txt")
        self.assertEqual(classify({"action": "read_file"}, roots=self.roots), "INVALID_FIELDS")
        self.assertEqual(classify({"action": "read_file", "path": path, "content": "x"},
                                  roots=self.roots), "INVALID_FIELDS")
        self.assertEqual(classify({"action": "write_file", "path": path}, roots=self.roots),
                         "INVALID_FIELDS")
        self.assertEqual(classify({"action": "open_app", "app": "Safari",
                                   "path": path}, roots=self.roots), "INVALID_FIELDS")


class BrowserActionTests(unittest.TestCase):
    def test_url_rules(self):
        self.assertEqual(classify({"action": "open_url", "url": "https://example.org/a?b=1"}),
                         "APPROVAL_REQUIRED")
        for url in ("http://example.org", "file:///etc/passwd", "javascript:alert(1)",
                    "https://user:pass@example.org", "https://example.org/a b",
                    "https://example.org/\n", "https://", "", None, "x" * 2049,
                    "https://example.org\r\nX: y"):
            self.assertEqual(classify({"action": "open_url", "url": url}), "INVALID_URL", repr(url))

    def test_exact_fields_enforced(self):
        self.assertEqual(classify({"action": "open_url"}), "INVALID_FIELDS")
        self.assertEqual(classify({"action": "open_url", "url": "https://example.org",
                                   "path": "/tmp/x"}), "INVALID_FIELDS")


class TerminalActionTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        base = Path(self.tmp.name)
        self.root = base / "allowed"
        self.root.mkdir()
        self.outside = base / "outside"
        self.outside.mkdir()
        self.roots = [self.root]

    def tearDown(self):
        self.tmp.cleanup()

    def test_valid_commands(self):
        target = str(self.root / "note.txt")
        for argv in (["pwd"], ["date"], ["whoami"], ["ls", str(self.root)],
                     ["ls", "-la", str(self.root)], ["cat", target],
                     ["wc", "-l", target]):
            self.assertEqual(classify({"action": "run_command", "argv": argv}, roots=self.roots),
                             "APPROVAL_REQUIRED", argv)

    def test_shell_text_rejected(self):
        for argv in ("ls -la", "rm -rf /", "cat /etc/passwd; whoami",
                     ["ls", str(self.root) + "; rm -rf /"],
                     ["ls", "$(whoami)"], ["ls", "`id`"], ["ls", "a|b"],
                     ["ls", "a && b"], ["ls", "*.txt"], ["ls", "~/x"],
                     ["cat", str(self.root) + "/a\nb"]):
            self.assertEqual(classify({"action": "run_command", "argv": argv}, roots=self.roots),
                             "SHELL_NOT_ALLOWED", argv)

    def test_unlisted_commands_rejected(self):
        for name in ("rm", "sudo", "curl", "python3", "bash", "sh", "open", "mv", "cp", "chmod"):
            self.assertEqual(
                classify({"action": "run_command", "argv": [name, "/tmp/x"]}, roots=self.roots),
                "COMMAND_NOT_ALLOWED", name)

    def test_argv_shape_and_flags(self):
        self.assertEqual(classify({"action": "run_command", "argv": []}, roots=self.roots),
                         "INVALID_ARGV")
        self.assertEqual(classify({"action": "run_command", "argv": "pwd"}, roots=self.roots),
                         "SHELL_NOT_ALLOWED")
        self.assertEqual(classify({"action": "run_command", "argv": ["pwd", "x"]},
                                  roots=self.roots), "INVALID_ARGV")
        self.assertEqual(classify({"action": "run_command", "argv": ["pwd", 1]},
                                  roots=self.roots), "INVALID_ARGV")
        self.assertEqual(classify({"action": "run_command", "argv": ["pwd"] * 9},
                                  roots=self.roots), "INVALID_ARGV")
        self.assertEqual(classify({"action": "run_command", "argv": ["ls"]}, roots=self.roots),
                         "INVALID_ARGV")
        self.assertEqual(classify({"action": "run_command", "argv": ["ls", "-R", str(self.root)]},
                                  roots=self.roots), "ARG_NOT_ALLOWED")
        self.assertEqual(classify({"action": "run_command", "argv": ["cat", str(self.root),
                                                                     str(self.root)]},
                                  roots=self.roots), "INVALID_ARGV")

    def test_command_paths_stay_in_roots(self):
        self.assertEqual(classify({"action": "run_command", "argv": ["cat", "/etc/passwd"]},
                                  roots=self.roots), "PATH_NOT_ALLOWED")
        self.assertEqual(
            classify({"action": "run_command",
                      "argv": ["cat", str(self.root) + "/../outside/a.txt"]},
                     roots=self.roots), "PATH_NOT_ALLOWED")
        self.assertEqual(
            classify({"action": "run_command", "argv": ["ls", "relative"]},
                     roots=self.roots), "INVALID_PATH")

    def test_exact_fields_enforced(self):
        self.assertEqual(classify({"action": "run_command"}, roots=self.roots), "INVALID_FIELDS")
        self.assertEqual(classify({"action": "run_command", "argv": ["pwd"], "path": "/tmp/x"},
                                  roots=self.roots), "INVALID_FIELDS")


class GatewayAndAgentTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.db = Path(self.tmp.name) / "local.sqlite"

    def tearDown(self):
        self.tmp.cleanup()

    def test_gateway_accepts_and_rejects_new_actions(self):
        accepted = normalize_proposal({"task_id": "t1", "action": "run_command",
                                       "argv": ["pwd"]})
        self.assertTrue(accepted["accepted"])
        self.assertEqual(accepted["proposal"],
                         {"action": "run_command", "argv": ["pwd"], "task_id": "t1"})
        self.assertEqual(
            normalize_proposal({"task_id": "t2", "action": "run_command",
                                "argv": ["rm", "-rf", "/"]})["reason_code"],
            "COMMAND_NOT_ALLOWED")
        self.assertEqual(
            normalize_proposal({"task_id": "t3", "action": "read_file",
                                "path": "/etc/passwd"})["reason_code"],
            "PATH_NOT_ALLOWED")
        self.assertEqual(
            normalize_proposal({"task_id": "t4", "action": "write_file",
                                "path": "/tmp/x"})["reason_code"],
            "INVALID_FIELDS")

    def test_default_executor_fails_closed_for_new_actions(self):
        calls = []
        def runner(*args, **kwargs):
            calls.append(args)
            return None
        result = execute({"action": "run_command", "argv": ["pwd"]},
                         approved=True, system="Darwin", runner=runner)
        self.assertFalse(result["executed"])
        self.assertEqual(result["reason_code"], "EXECUTION_NOT_IMPLEMENTED")
        self.assertEqual(calls, [])

    def test_agent_records_approved_command_as_unverified(self):
        executed = []
        def executor(request, *, approved=False):
            executed.append((request, approved))
            return {"executed": True, "reason_code": "EXECUTED"}
        with LocalAgentSession(self.db) as session:
            result = session.process(
                {"task_id": "m2-1", "action": "run_command", "argv": ["pwd"]},
                consent=lambda _: {"approved": True, "reason_code": "USER_APPROVED"},
                executor=executor, probe=lambda _: None)
        self.assertEqual(result["state"], "VERIFYING")
        self.assertEqual(result["reason_code"], "VERIFICATION_UNAVAILABLE")
        self.assertEqual(executed, [({"action": "run_command", "argv": ["pwd"],
                                      "task_id": "m2-1"}, True)])
        broker = DurableBroker(self.db)
        try:
            self.assertEqual(broker.history("m2-1"),
                             ["SUBMITTED", "RECORDED", "EXECUTED", "VERIFICATION_UNAVAILABLE"])
            self.assertEqual(broker.pending(), [])
        finally:
            broker.close()

    def test_agent_rejects_bad_command_without_prompt_or_proposal(self):
        with LocalAgentSession(self.db) as session:
            for task_id, request in (
                ("m2-2", {"task_id": "m2-2", "action": "run_command",
                          "argv": ["rm", "-rf", "/"]}),
                ("m2-3", {"task_id": "m2-3", "action": "run_command",
                          "argv": "ls -la"}),
                ("m2-4", {"task_id": "m2-4", "action": "read_file",
                          "path": "/etc/passwd"}),
            ):
                result = session.process(
                    request, consent=lambda _: self.fail("consent invoked"),
                    executor=lambda *a, **k: self.fail("executor invoked"))
                self.assertFalse(result["ok"], task_id)
                self.assertIsNone(session.journal.state(task_id), task_id)
        broker = DurableBroker(self.db)
        try:
            self.assertEqual(broker.pending(), [])
        finally:
            broker.close()

    def test_fingerprint_and_dialog_cover_new_fields(self):
        a = {"task_id": "t1", "action": "run_command", "argv": ["pwd"]}
        b = dict(a, argv=["whoami"])
        self.assertNotEqual(request_fingerprint(a), request_fingerprint(b))
        c = {"task_id": "t2", "action": "write_file", "path": "/Users/x/Documents/a.txt",
             "content": "hello"}
        d = dict(c, content="other")
        self.assertNotEqual(request_fingerprint(c), request_fingerprint(d))

        seen = []
        class Approved:
            returncode = 0
            stdout = "APPROVED\n"
        request = dict(a)
        def dialog_runner(args, **kwargs):
            seen.append(args[2])
            request["argv"] = ["whoami"]
            return Approved()
        result = request_consent(request, system="Darwin", dialog_runner=dialog_runner)
        self.assertEqual(result["reason_code"], "REQUEST_CHANGED")
        self.assertIn("Target: pwd", seen[0])


class PerActionProbeTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.base = Path(self.tmp.name)
        self.db = self.base / "local.sqlite"
        # The broker re-checks file paths against the default file roots, so
        # use a unique folder under the first default root and remove it after.
        self.root = Path(ALLOWED_FILE_ROOTS[0]) / ("chappie-test-" + uuid.uuid4().hex)
        self.root.mkdir(parents=True)

    def tearDown(self):
        shutil.rmtree(self.root, ignore_errors=True)
        self.tmp.cleanup()

    def test_probes_check_file_postconditions(self):
        note = self.root / "note.txt"
        note.write_text("hello\n", encoding="utf-8")
        missing = str(self.root / "missing.txt")
        self.assertIs(probe({"action": "read_file", "path": str(note)}), True)
        self.assertIs(probe({"action": "read_file", "path": missing}), False)
        self.assertIs(probe({"action": "read_file", "path": str(self.root)}), False)
        self.assertIsNone(probe({"action": "read_file"}))
        self.assertIs(probe({"action": "list_directory", "path": str(self.root)}), True)
        self.assertIs(probe({"action": "list_directory", "path": str(note)}), False)
        self.assertIs(probe({"action": "write_file", "path": str(note), "content": "hello\n"}), True)
        self.assertIs(probe({"action": "write_file", "path": str(note), "content": "other"}), False)
        self.assertIs(probe({"action": "write_file", "path": missing, "content": "x"}), False)
        self.assertIsNone(probe({"action": "write_file", "path": str(note)}))
        self.assertIsNone(probe({"action": "open_url", "url": "https://example.org"}))
        self.assertIsNone(probe({"action": "run_command", "argv": ["pwd"]}))
        self.assertEqual(verification_codes("write_file"),
                         ("VERIFIED_FILE_WRITTEN", "VERIFICATION_FAILED_FILE_NOT_WRITTEN"))
        self.assertIsNone(verification_codes("shell"))

    def test_agent_verifies_write_and_fails_missing_effect(self):
        note = self.root / "note.txt"
        def executor(request, *, approved=False):
            if request["action"] == "write_file":
                Path(request["path"]).write_text(request["content"], encoding="utf-8")
            return {"executed": True, "reason_code": "EXECUTED"}
        with LocalAgentSession(self.db) as session:
            result = session.process(
                {"task_id": "w1", "action": "write_file", "path": str(note), "content": "hello"},
                consent=lambda _: {"approved": True, "reason_code": "USER_APPROVED"},
                executor=executor)
            self.assertEqual(result["state"], "COMPLETED")
            self.assertEqual(result["reason_code"], "VERIFIED_FILE_WRITTEN")
            result = session.process(
                {"task_id": "w2", "action": "write_file", "path": str(self.root / "never.txt"),
                 "content": "hello"},
                consent=lambda _: {"approved": True, "reason_code": "USER_APPROVED"},
                executor=lambda request, approved=True: {"executed": True, "reason_code": "EXECUTED"})
            self.assertFalse(result["ok"])
            self.assertEqual(result["state"], "FAILED")
            self.assertEqual(result["reason_code"], "VERIFICATION_FAILED_FILE_NOT_WRITTEN")
            result = session.process(
                {"task_id": "w3", "action": "read_file", "path": str(note)},
                consent=lambda _: {"approved": True, "reason_code": "USER_APPROVED"},
                executor=executor)
            self.assertEqual(result["state"], "COMPLETED")
            self.assertEqual(result["reason_code"], "VERIFIED_FILE_READABLE")
            result = session.process(
                {"task_id": "w4", "action": "write_file", "path": str(self.base / "outside.txt"),
                 "content": "x"},
                consent=lambda _: self.fail("consent invoked"))
            self.assertEqual(result["reason_code"], "PATH_NOT_ALLOWED")
        broker = DurableBroker(self.db)
        try:
            self.assertEqual(broker.history("w1"),
                             ["SUBMITTED", "RECORDED", "EXECUTED", "VERIFIED_FILE_WRITTEN"])
            self.assertEqual(broker.history("w2"),
                             ["SUBMITTED", "RECORDED", "EXECUTED", "VERIFICATION_FAILED_FILE_NOT_WRITTEN"])
            self.assertEqual(broker.pending(), [])
        finally:
            broker.close()


if __name__ == "__main__":
    unittest.main()
