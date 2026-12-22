import sys
import unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"host"))
from proposal_protocol import prepare_proposal,verify_binding

class ProposalTests(unittest.TestCase):
    def test_binding(self):
        p={"task_id":"t1","action":"open_app","app":"Safari"}
        x=prepare_proposal({"protocol_version":1,"proposal":p})
        self.assertTrue(x["accepted"])
        self.assertTrue(verify_binding(x,p))
        self.assertFalse(verify_binding(x,dict(p,app="Finder")))
    def test_boolean_version(self):
        self.assertFalse(prepare_proposal({"protocol_version":True,"proposal":{"task_id":"t1","action":"open_app","app":"Safari"}})["accepted"])
    def test_approval_injection(self):
        self.assertFalse(prepare_proposal({"protocol_version":1,"proposal":{"task_id":"t1","action":"open_app","app":"Safari","approved":True}})["accepted"])
    def test_invalid_task_id(self):
        self.assertFalse(prepare_proposal({"protocol_version":1,"proposal":{"task_id":"../bad","action":"open_app","app":"Safari"}})["accepted"])

if __name__=="__main__":
    unittest.main()
