import sys
import tempfile
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from journal import TaskJournal

class JournalTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.path = Path(self.tmp.name) / "journal.sqlite"
        self.j = TaskJournal(self.path)
        self.j.create("task1")

    def tearDown(self):
        self.j.close()
        self.tmp.cleanup()

    def test_persists_after_reopen(self):
        self.assertTrue(self.j.transition("r1", "task1", "RUNNING")["allowed"])
        self.j.close()
        self.j = TaskJournal(self.path)
        self.assertEqual(self.j.state("task1"), {"state": "RUNNING", "version": 1})

    def test_duplicate_is_idempotent(self):
        first = self.j.transition("r1", "task1", "RUNNING")
        second = self.j.transition("r1", "task1", "RUNNING")
        self.assertEqual(first, second)
        self.assertEqual(self.j.state("task1")["version"], 1)

    def test_idempotency_conflict(self):
        self.j.transition("r1", "task1", "RUNNING")
        self.assertEqual(self.j.transition("r1", "task1", "CANCELLED")["reason_code"], "IDEMPOTENCY_CONFLICT")

    def test_version_conflict(self):
        self.assertEqual(self.j.transition("r1", "task1", "RUNNING", expected_version=1)["reason_code"], "VERSION_CONFLICT")

    def test_completion_needs_verification(self):
        self.j.transition("r1", "task1", "RUNNING")
        self.j.transition("r2", "task1", "VERIFYING")
        self.assertEqual(self.j.transition("r3", "task1", "COMPLETED")["reason_code"], "VERIFICATION_REQUIRED")
        self.assertEqual(self.j.state("task1")["state"], "VERIFYING")
        self.assertTrue(self.j.transition("r4", "task1", "COMPLETED", verified_result=True)["allowed"])

    def test_missing_task(self):
        self.assertEqual(self.j.transition("r1", "missing", "RUNNING")["reason_code"], "TASK_NOT_FOUND")

    def test_invalid_id(self):
        self.assertEqual(self.j.transition("", "task1", "RUNNING")["reason_code"], "INVALID_REQUEST_ID")

    def test_duplicate_task_rejected(self):
        with self.assertRaises(Exception):
            self.j.create("task1")

    def test_restart_reconciles_running_and_verifying(self):
        self.j.transition("r1", "task1", "RUNNING")
        self.j.create("task2")
        self.j.transition("r2", "task2", "RUNNING")
        self.j.transition("r3", "task2", "VERIFYING")
        self.j.create("task3")
        self.j.transition("r4", "task3", "RUNNING")
        self.j.transition("r5", "task3", "VERIFYING")
        self.j.transition("r6", "task3", "COMPLETED", verified_result=True)
        self.j.close()
        self.j = TaskJournal(self.path)
        result = self.j.reconcile_interrupted()
        self.assertEqual(result["reconciled"], 2)
        self.assertEqual(self.j.state("task1")["state"], "FAILED")
        self.assertEqual(self.j.state("task2")["state"], "FAILED")
        self.assertEqual(self.j.state("task3")["state"], "COMPLETED")
        self.assertEqual(self.j.reconcile_interrupted()["reconciled"], 0)

if __name__ == "__main__":
    unittest.main()
