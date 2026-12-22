import sys
import tempfile
import unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"host"))
from durable_broker import DurableBroker
from session_recovery import invalidate_pending

class SessionRecoveryTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.path=Path(self.tmp.name)/"ledger.sqlite"
        self.b=DurableBroker(self.path,clock=lambda:1000.,ttl_seconds=60)
        self.p={"task_id":"t1","action":"open_app","app":"Safari"}
        self.e={"protocol_version":1,"proposal":self.p}
    def tearDown(self):
        self.b.close()
        self.tmp.cleanup()
    def test_restart_invalidates_pending(self):
        nonce=self.b.submit(self.e)["nonce"]
        self.b.close()
        self.b=DurableBroker(self.path,clock=lambda:1001.,ttl_seconds=60)
        result=invalidate_pending(self.b)
        self.assertEqual(result["invalidated"],1)
        self.assertEqual(self.b.pending(),[])
        self.assertEqual(self.b.decide(nonce,self.p,"record")["reason_code"],"UNKNOWN_OR_USED_NONCE")
        self.assertEqual(self.b.history("t1"),["SUBMITTED","CANCELLED"])
    def test_idempotent_reconciliation(self):
        self.b.submit(self.e)
        self.assertEqual(invalidate_pending(self.b)["invalidated"],1)
        self.assertEqual(invalidate_pending(self.b)["invalidated"],0)
    def test_terminal_preserved(self):
        nonce=self.b.submit(self.e)["nonce"]
        self.b.decide(nonce,self.p,"deny")
        self.assertEqual(invalidate_pending(self.b)["invalidated"],0)
        self.assertEqual(self.b.history("t1"),["SUBMITTED","DENIED"])

if __name__=="__main__":
    unittest.main()
