import sys
import tempfile
import unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"host"))
from durable_broker import DurableBroker

class DurableBrokerTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.path=Path(self.tmp.name)/"broker.sqlite"
        self.clock=[1000.]
        self.b=DurableBroker(self.path,clock=lambda:self.clock[0],ttl_seconds=10)
        self.p={"task_id":"task-1","action":"open_app","app":"Safari"}
        self.e={"protocol_version":1,"proposal":self.p}
    def tearDown(self):
        self.b.close()
        self.tmp.cleanup()
    def test_atomic_submission(self):
        n=self.b.submit(self.e)["nonce"]
        self.assertEqual(self.b.history("task-1"),["SUBMITTED"])
        self.assertEqual(self.b.decide(n,self.p,"deny")["reason_code"],"DENIED")
        self.assertEqual(self.b.history("task-1"),["SUBMITTED","DENIED"])
    def test_replay(self):
        n=self.b.submit(self.e)["nonce"]
        self.b.decide(n,self.p,"record")
        self.assertEqual(self.b.decide(n,self.p,"record")["reason_code"],"UNKNOWN_OR_USED_NONCE")
        self.assertFalse(self.b.submit(self.e)["accepted"])
    def test_expiry(self):
        n=self.b.submit(self.e)["nonce"]
        self.clock[0]+=10
        self.assertEqual(self.b.decide(n,self.p,"record")["reason_code"],"EXPIRED")
    def test_mismatch(self):
        n=self.b.submit(self.e)["nonce"]
        self.assertEqual(self.b.decide(n,dict(self.p,app="Finder"),"record")["reason_code"],"MISMATCH")
    def test_restart_persistence(self):
        n=self.b.submit(self.e)["nonce"]
        self.b.close()
        self.b=DurableBroker(self.path,clock=lambda:self.clock[0],ttl_seconds=10)
        self.assertEqual(self.b.pending(),["task-1"])
        self.assertEqual(self.b.decide(n,self.p,"cancel")["reason_code"],"CANCELLED")
    def test_invalid_decision(self):
        n=self.b.submit(self.e)["nonce"]
        self.assertEqual(self.b.decide(n,self.p,"execute")["reason_code"],"INVALID_DECISION")
        self.assertEqual(self.b.pending(),["task-1"])

    def test_record_result_appends_history_without_authorizing(self):
        n=self.b.submit(self.e)["nonce"]
        self.assertTrue(self.b.record_result("task-1", "EXECUTED")["recorded"])
        self.assertEqual(self.b.history("task-1"), ["SUBMITTED", "EXECUTED"])
        self.assertEqual(self.b.pending(), ["task-1"])
        self.assertEqual(self.b.decide(n, self.p, "record")["reason_code"], "RECORDED")
        self.assertEqual(self.b.record_result("task-1", "bad-status")["reason_code"], "INVALID_STATUS")
        self.assertEqual(self.b.record_result("missing", "EXECUTED")["reason_code"], "UNKNOWN_TASK")

if __name__=="__main__":
    unittest.main()
