import sys
import unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"host"))
from approval_broker import ApprovalBroker

class BrokerTests(unittest.TestCase):
    def setUp(self):
        self.now=[100.0]
        self.b=ApprovalBroker(clock=lambda:self.now[0],ttl_seconds=10)
        self.p={"task_id":"task-1","action":"open_app","app":"Safari"}
        self.e={"protocol_version":1,"proposal":self.p}
    def test_submit_and_consume_once(self):
        n=self.b.submit(self.e)["nonce"]
        self.assertTrue(self.b.consume(n,self.p,approved=True)["authorized"])
        self.assertFalse(self.b.consume(n,self.p,approved=True)["authorized"])
    def test_expiry(self):
        n=self.b.submit(self.e)["nonce"]
        self.now[0]+=10
        self.assertEqual(self.b.consume(n,self.p,approved=True)["reason_code"],"EXPIRED")
    def test_denial_consumes(self):
        n=self.b.submit(self.e)["nonce"]
        self.assertFalse(self.b.consume(n,self.p,approved=False)["authorized"])
        self.assertFalse(self.b.consume(n,self.p,approved=True)["authorized"])
    def test_mismatch_consumes(self):
        n=self.b.submit(self.e)["nonce"]
        self.assertEqual(self.b.consume(n,dict(self.p,app="Finder"),approved=True)["reason_code"],"PROPOSAL_MISMATCH")
        self.assertFalse(self.b.consume(n,self.p,approved=True)["authorized"])
    def test_cancel(self):
        n=self.b.submit(self.e)["nonce"]
        self.assertTrue(self.b.cancel(n))
        self.assertFalse(self.b.consume(n,self.p,approved=True)["authorized"])
    def test_task_replay(self):
        self.b.submit(self.e)
        self.assertEqual(self.b.submit(self.e)["reason_code"],"TASK_ALREADY_USED")
    def test_no_bool_nonce(self):
        self.assertEqual(self.b.consume(True,self.p,approved=True)["reason_code"],"INVALID_NONCE")

if __name__=="__main__":
    unittest.main()
