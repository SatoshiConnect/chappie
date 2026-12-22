import sys
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from chappie_core import decide

class StrictPolicyTests(unittest.TestCase):
    def req(self, **changes):
        x = {"protocol_version":1,"operation":"transition","request_id":"r1",
             "task_id":"t1","current_state":"PENDING","requested_state":"RUNNING"}
        x.update(changes)
        return x
    def test_bool_version_rejected(self):
        self.assertEqual(decide(self.req(protocol_version=True))["reason_code"], "INVALID_PROTOCOL")
    def test_unhashable_state_rejected(self):
        self.assertEqual(decide(self.req(current_state=[]))["reason_code"], "INVALID_STATE")
    def test_missing_request_id_rejected(self):
        self.assertEqual(decide(self.req(request_id=None))["reason_code"], "INVALID_REQUEST_ID")
    def test_completion_requires_verification(self):
        self.assertEqual(decide(self.req(current_state="VERIFYING",requested_state="COMPLETED"))["reason_code"], "VERIFICATION_REQUIRED")
    def test_normal_transition(self):
        self.assertTrue(decide(self.req())["allowed"])

if __name__ == "__main__":
    unittest.main()
