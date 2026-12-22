import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from command_parser import parse_command
from durable_broker import DurableBroker
from experience import ExperienceStore, lesson_for
from local_agent import LocalAgentSession
from mission1 import main, run_command


class CommandParserTests(unittest.TestCase):
    def test_english_commands(self):
        for text in ("open Safari", "Open safari.", "please launch the Safari app",
                     "show the app Safari", "start Safari please"):
            self.assertEqual(parse_command(text),
                             {"ok": True, "action": "open_app", "app": "Safari"}, text)

    def test_thai_commands(self):
        for text in ("เปิด Safari", "ช่วยเปิด Safari หน่อย", "เปิดแอป Safari ครับ",
                     "เปิดโปรแกรม safari"):
            self.assertEqual(parse_command(text),
                             {"ok": True, "action": "open_app", "app": "Safari"}, text)

    def test_only_allowlisted_apps(self):
        self.assertEqual(parse_command("open Terminal")["reason_code"], "APP_NOT_ALLOWED")
        self.assertEqual(parse_command("เปิด Calculator")["reason_code"], "APP_NOT_ALLOWED")

    def test_extra_words_and_shell_rejected(self):
        for text in ("open Safari and run Terminal", "open Safari; rm -rf /",
                     "run whoami", "open https://example.org", "", None, "x" * 201):
            self.assertFalse(parse_command(text)["ok"], text)
        self.assertEqual(parse_command("run whoami")["reason_code"],
                         "COMMAND_NOT_UNDERSTOOD")

    def test_other_allowlisted_apps(self):
        self.assertEqual(parse_command("open Finder"),
                         {"ok": True, "action": "open_app", "app": "Finder"})


class ExperienceTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.db = Path(self.tmp.name) / "experience.sqlite"
        self.store = ExperienceStore(self.db)

    def tearDown(self):
        self.store.close()
        self.tmp.cleanup()

    def test_records_verified_success_lesson(self):
        request = {"task_id": "t1", "action": "open_app", "app": "Safari"}
        result = {"ok": True, "state": "COMPLETED", "reason_code": "VERIFIED_APP_RUNNING"}
        saved = self.store.record("t1", request, result, command="open Safari", recorded_at=10.0)
        self.assertTrue(saved["recorded"])
        rows = self.store.recent()
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["task_id"], "t1")
        self.assertEqual(rows[0]["target"], "Safari")
        self.assertTrue(rows[0]["ok"])
        self.assertIn("Verified", rows[0]["lesson"])
        self.assertEqual(saved["lesson"], rows[0]["lesson"])

    def test_duplicate_experience_rejected(self):
        request = {"task_id": "t1", "action": "open_app", "app": "Safari"}
        result = {"ok": False, "state": "FAILED", "reason_code": "USER_DENIED"}
        self.assertTrue(self.store.record("t1", request, result)["recorded"])
        second = self.store.record("t1", request, result)
        self.assertFalse(second["recorded"])
        self.assertEqual(second["reason_code"], "EXPERIENCE_EXISTS")
        self.assertEqual(len(self.store.recent()), 1)

    def test_invalid_result_rejected(self):
        request = {"task_id": "t1", "action": "open_app", "app": "Safari"}
        with self.assertRaises(ValueError):
            self.store.record("t1", request, {"ok": True})
        with self.assertRaises(ValueError):
            self.store.record("t1", request, {"state": "COMPLETED", "reason_code": "bad code"})
        self.assertEqual(self.store.recent(), [])

    def test_failure_lessons_are_factual(self):
        request = {"action": "open_app", "app": "Safari"}
        denied = lesson_for(request, {"state": "FAILED", "reason_code": "USER_DENIED"})
        self.assertIn("Do not retry", denied)
        unverified = lesson_for(request, {"state": "VERIFYING",
                                          "reason_code": "VERIFICATION_UNAVAILABLE"})
        self.assertIn("unverified", unverified)
        failed = lesson_for(request, {"state": "FAILED",
                                      "reason_code": "VERIFICATION_FAILED_APP_NOT_RUNNING"})
        self.assertIn("Treat the launch as failed", failed)

    def test_recent_limit_and_order(self):
        for i in range(3):
            self.store.record(f"t{i}", {"action": "open_app", "app": "Safari"},
                              {"ok": True, "state": "COMPLETED",
                               "reason_code": "VERIFIED_APP_RUNNING"},
                              recorded_at=float(i))
        rows = self.store.recent(2)
        self.assertEqual([row["task_id"] for row in rows], ["t2", "t1"])
        with self.assertRaises(ValueError):
            self.store.recent(0)


class Mission1Tests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.db = Path(self.tmp.name) / "local.sqlite"

    def tearDown(self):
        self.tmp.cleanup()

    def _experiences(self):
        store = ExperienceStore(self.db)
        try:
            return store.recent()
        finally:
            store.close()

    def test_verified_safari_launch_records_experience(self):
        executed = []

        def executor(request, *, approved=False):
            executed.append((request, approved))
            return {"executed": True, "reason_code": "EXECUTED"}

        probes = iter([False, True])
        result = run_command(
            self.db, "open Safari",
            consent=lambda _: {"approved": True, "reason_code": "USER_APPROVED"},
            executor=executor, probe=lambda _: next(probes))
        self.assertTrue(result["ok"])
        self.assertEqual(result["state"], "COMPLETED")
        self.assertEqual(result["reason_code"], "VERIFIED_APP_RUNNING")
        self.assertEqual(result["app"], "Safari")
        self.assertEqual(len(executed), 1)
        self.assertIs(executed[0][1], True)
        self.assertTrue(result["experience"]["recorded"])
        rows = self._experiences()
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["state"], "COMPLETED")
        self.assertEqual(rows[0]["command"], "open Safari")
        broker = DurableBroker(self.db)
        try:
            self.assertEqual(broker.history(result["task_id"]),
                             ["SUBMITTED", "RECORDED", "EXECUTED", "VERIFIED_APP_RUNNING"])
        finally:
            broker.close()

    def test_denied_command_does_not_execute_and_saves_lesson(self):
        result = run_command(
            self.db, "เปิด Safari",
            consent=lambda _: {"approved": False, "reason_code": "USER_DENIED"},
            executor=lambda *a, **k: self.fail("executor invoked"))
        self.assertEqual(result["state"], "FAILED")
        self.assertEqual(result["reason_code"], "USER_DENIED")
        rows = self._experiences()
        self.assertEqual(rows[0]["state"], "FAILED")
        self.assertFalse(rows[0]["ok"])
        self.assertIn("Do not retry", rows[0]["lesson"])

    def test_unverified_launch_is_not_recorded_as_success(self):
        result = run_command(
            self.db, "open Safari",
            consent=lambda _: {"approved": True, "reason_code": "USER_APPROVED"},
            executor=lambda request, approved=True: {"executed": True, "reason_code": "EXECUTED"},
            probe=lambda _: False)
        self.assertEqual(result["state"], "FAILED")
        self.assertEqual(result["reason_code"], "VERIFICATION_FAILED_APP_NOT_RUNNING")
        rows = self._experiences()
        self.assertEqual(rows[0]["state"], "FAILED")
        self.assertFalse(rows[0]["ok"])
        self.assertIn("Treat the launch as failed", rows[0]["lesson"])

    def test_parse_error_does_not_touch_database(self):
        result = run_command(self.db, "run whoami")
        self.assertFalse(result["ok"])
        self.assertEqual(result["reason_code"], "COMMAND_NOT_UNDERSTOOD")
        self.assertFalse(self.db.exists())

    def test_second_agent_is_rejected_and_no_experience_saved(self):
        with LocalAgentSession(self.db):
            result = run_command(
                self.db, "open Safari",
                consent=lambda _: self.fail("consent invoked"),
                executor=lambda *a, **k: self.fail("executor invoked"))
        self.assertEqual(result["reason_code"], "AGENT_ALREADY_RUNNING")
        self.assertEqual(self._experiences(), [])

    def test_default_path_on_linux_refuses_and_records(self):
        result = run_command(
            self.db, "open Safari",
            executor=lambda *a, **k: self.fail("executor invoked"))
        if sys.platform == "darwin":
            self.skipTest("Linux behavior test")
        self.assertEqual(result["state"], "FAILED")
        self.assertEqual(result["reason_code"], "MACOS_REQUIRED")
        rows = self._experiences()
        self.assertEqual(rows[0]["reason_code"], "MACOS_REQUIRED")
        self.assertIn("not macOS", rows[0]["lesson"])

    def test_cli_returns_json_and_nonzero_on_refusal(self):
        out = io.StringIO()
        with redirect_stdout(out):
            rc = main(["--db", str(self.db), "open", "Safari"])
        self.assertEqual(rc, 1)
        payload = json.loads(out.getvalue().strip())
        self.assertEqual(payload["app"], "Safari")
        self.assertEqual(payload["state"], "FAILED")


if __name__ == "__main__":
    unittest.main()
