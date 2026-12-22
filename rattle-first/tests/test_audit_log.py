import sys
import tempfile
import unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"host"))
from audit_log import AuditLog

class AuditTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.path=Path(self.tmp.name)/"audit.sqlite"
        self.log=AuditLog(self.path)
    def tearDown(self):
        self.log.close()
        self.tmp.cleanup()
    def test_append_order(self):
        self.log.record("t1","abc","SUBMITTED","PENDING")
        self.log.record("t1","abc","DENIED","USER_DENIED")
        self.assertEqual([x["event"] for x in self.log.list_events("t1")],["SUBMITTED","DENIED"])
    def test_invalid_event_rejected(self):
        with self.assertRaises(ValueError):
            self.log.record("t1","abc","EXECUTE_SHELL","ALLOW")
    def test_persists_restart(self):
        self.log.record("t1","abc","SUBMITTED","PENDING")
        self.log.close()
        self.log=AuditLog(self.path)
        self.assertEqual(len(self.log.list_events("t1")),1)
    def test_task_filter(self):
        self.log.record("t1","abc","SUBMITTED","PENDING")
        self.assertEqual(self.log.list_events("t2"),[])

if __name__=="__main__":
    unittest.main()
