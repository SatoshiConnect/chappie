import io
import json
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

HOST = Path(__file__).resolve().parents[1] / "host"
sys.path.insert(0, str(HOST))
import local_agent
from durable_broker import DurableBroker
from instance_lock import AlreadyRunning
from journal import TaskJournal
from local_agent import LocalAgentSession


class LocalAgentLockTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.db = Path(self.tmp.name) / "local.sqlite"

    def tearDown(self):
        self.tmp.cleanup()

    def test_second_session_rejected_while_first_open(self):
        with LocalAgentSession(self.db) as first:
            self.assertIsNotNone(first.journal)
            self.assertIsNotNone(first.broker)
            with self.assertRaises(AlreadyRunning):
                with LocalAgentSession(self.db):
                    self.fail("second session acquired the lock")
            # First session still works after the rejected attempt.
            result = first.process(
                {"task_id": "t1", "action": "open_app", "app": "Safari"},
                approval=lambda _: {"executed": False, "reason_code": "USER_DENIED"})
            self.assertEqual(result["state"], "FAILED")
            self.assertEqual(first.broker.history("t1"),
                             ["SUBMITTED", "DENIED", "USER_DENIED"])

    def test_lock_released_after_close(self):
        with LocalAgentSession(self.db):
            pass
        with LocalAgentSession(self.db) as second:
            self.assertEqual(second.recovery["tasks"]["reconciled"], 0)
            self.assertEqual(second.recovery["broker"]["invalidated"], 0)

    def test_lock_file_permissions(self):
        with LocalAgentSession(self.db):
            mode = (Path(str(self.db) + ".lock")).stat().st_mode & 0o777
            self.assertEqual(mode, 0o600)

    def test_lock_released_if_init_fails(self):
        with self.assertRaises(ValueError):
            with LocalAgentSession(self.db, ttl_seconds=0):
                self.fail("invalid ttl accepted")
        with LocalAgentSession(self.db):
            pass

    def test_startup_recovery_runs_under_lock(self):
        journal = TaskJournal(self.db)
        journal.create("stale")
        journal.transition("r1", "stale", "RUNNING")
        journal.close()
        broker = DurableBroker(self.db)
        broker.submit({"protocol_version": 1,
                       "proposal": {"task_id": "pending",
                                    "action": "open_app", "app": "Safari"}})
        broker.close()
        with LocalAgentSession(self.db) as session:
            self.assertEqual(session.recovery["tasks"]["reconciled"], 1)
            self.assertEqual(session.recovery["broker"]["invalidated"], 1)
            self.assertEqual(session.journal.state("stale")["state"], "FAILED")
            self.assertEqual(session.broker.history("pending"), ["SUBMITTED", "CANCELLED"])
            self.assertEqual(session.broker.pending(), [])

    def test_second_process_rejected_while_first_holds_lock(self):
        script = (
            "import sys\n"
            f"sys.path.insert(0, {str(HOST)!r})\n"
            "from local_agent import LocalAgentSession\n"
            f"with LocalAgentSession({str(self.db)!r}):\n"
            "    print('LOCKED', flush=True)\n"
            "    sys.stdin.readline()\n"
        )
        proc = subprocess.Popen(
            [sys.executable, "-u", "-c", script],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True)
        try:
            line = proc.stdout.readline()
            self.assertEqual(line.strip(), "LOCKED", proc.stderr.read() if proc.poll() is not None else "")
            with self.assertRaises(AlreadyRunning):
                with LocalAgentSession(self.db):
                    self.fail("second process acquired the lock")
            proc.stdin.write("release\n")
            proc.stdin.flush()
            self.assertEqual(proc.wait(timeout=10), 0)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
            for stream in (proc.stdin, proc.stdout, proc.stderr):
                if stream is not None:
                    stream.close()
        with LocalAgentSession(self.db):
            pass

    def test_main_refuses_when_lock_is_held(self):
        with LocalAgentSession(self.db):
            with patch("local_agent.platform.system", return_value="Darwin"), \
                 patch.object(sys, "stdin", io.StringIO("")), \
                 patch.object(sys, "argv", ["local_agent.py", "--db", str(self.db)]):
                out = io.StringIO()
                with redirect_stdout(out):
                    rc = local_agent.main()
        self.assertEqual(rc, 3)
        self.assertEqual(json.loads(out.getvalue().strip())["reason_code"],
                         "AGENT_ALREADY_RUNNING")

    def test_process_requires_open_session(self):
        session = LocalAgentSession(self.db)
        with self.assertRaises(RuntimeError):
            session.process({"task_id": "x", "action": "open_app", "app": "Safari"})


if __name__ == "__main__":
    unittest.main()
