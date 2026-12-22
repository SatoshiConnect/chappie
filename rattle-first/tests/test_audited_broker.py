import sys
import tempfile
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from audited_broker import AuditedBroker

class AuditedBrokerTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.path = Path(self.tmp.name) / "audit.sqlite"
        self.now = [100.]
        self.b = AuditedBroker(self.path, clock=lambda: self.now[0], ttl_seconds=10)
        self.p = {"task_id":"task-1","action":"open_app","app":"Safari"}
        self.e = {"protocol_version":1,"proposal":self.p}
    def tearDown(self):
        self.b.close()
        self.tmp.cleanup()
    def test_approved_audited(self):
        n = self.b.submit(self.e)["nonce"]
        self.assertTrue(self.b.consume(n,self.p,approved=True)["authorized"])
        self.assertEqual([e["event"] for e in self.b.history("task-1")], ["SUBMITTED","CONSUMED"])
    def test_denied_audited(self):
        n = self.b.submit(self.e)["nonce"]
        self.b.consume(n,self.p)
        self.assertEqual([e["event"] for e in self.b.history("task-1")], ["SUBMITTED","DENIED"])
    def test_expired_audited(self):
        n = self.b.submit(self.e)["nonce"]
        self.now[0] += 11
        self.b.consume(n,self.p,approved=True)
        self.assertEqual(self.b.history("task-1")[-1]["event"], "EXPIRED")
    def test_cancel_audited(self):
        n = self.b.submit(self.e)["nonce"]
        self.assertTrue(self.b.cancel(n))
        self.assertEqual(self.b.history("task-1")[-1]["event"], "CANCELLED")
    def test_mismatch_audited(self):
        n = self.b.submit(self.e)["nonce"]
        self.b.consume(n,dict(self.p,app="Finder"),approved=True)
        self.assertEqual(self.b.history("task-1")[-1]["event"], "MISMATCH")
    def test_audit_survives_restart_but_pending_does_not(self):
        n = self.b.submit(self.e)["nonce"]
        self.b.close()
        self.b = AuditedBroker(self.path)
        self.assertEqual(self.b.history("task-1")[0]["event"], "SUBMITTED")
        self.assertFalse(self.b.consume(n,self.p,approved=True)["authorized"])

if __name__ == "__main__":
    unittest.main()
