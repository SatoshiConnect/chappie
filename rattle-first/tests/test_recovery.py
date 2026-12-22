import sys
import unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"host"))
from recovery import assess

class RecoveryTests(unittest.TestCase):
    def test_pending_requires_review(self):
        self.assertEqual(assess([{"task_id":"t","seq":1,"event":"SUBMITTED"}])[0]["status"],
                         "UNRESOLVED_REQUIRES_MANUAL_REVIEW")
    def test_terminal(self):
        rows=[{"task_id":"t","seq":1,"event":"SUBMITTED"},
              {"task_id":"t","seq":2,"event":"DENIED"}]
        self.assertEqual(assess(rows)[0]["status"],"TERMINAL_RECORDED")
    def test_duplicate_sequence_inconsistent(self):
        rows=[{"task_id":"t","seq":1,"event":"SUBMITTED"},
              {"task_id":"t","seq":1,"event":"CONSUMED"}]
        self.assertEqual(assess(rows)[0]["status"],"INCONSISTENT_AUDIT")
    def test_unknown_event_inconsistent(self):
        self.assertEqual(assess([{"task_id":"t","seq":1,"event":"EXECUTED"}])[0]["status"],"INCONSISTENT_AUDIT")
    def test_no_auto_recovery(self):
        self.assertEqual(assess([]),[])
    def test_invalid_input(self):
        with self.assertRaises(ValueError):
            assess([{"task_id":"t","seq":True,"event":"SUBMITTED"}])

if __name__=="__main__":
    unittest.main()
