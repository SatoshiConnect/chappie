import sys
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'host'))
from chappie_core import decide

BASE = dict(protocol_version=1, request_id='r1', task_id='t1', operation='transition', current_state='VERIFYING', requested_state='COMPLETED')

class PolicyTests(unittest.TestCase):
    def test_requires_verification(self):
        self.assertEqual(decide(BASE)['reason_code'], 'VERIFICATION_REQUIRED')
    def test_verified_completion(self):
        self.assertTrue(decide(dict(BASE, verified_result=True))['allowed'])
    def test_string_true_not_accepted(self):
        self.assertFalse(decide(dict(BASE, verified_result='true'))['allowed'])
    def test_invalid_transition(self):
        self.assertFalse(decide(dict(BASE, current_state='PENDING', verified_result=True))['allowed'])
    def test_invalid_protocol(self):
        self.assertFalse(decide(dict(BASE, protocol_version=2))['allowed'])
    def test_missing_task(self):
        self.assertFalse(decide(dict(BASE, task_id=''))['allowed'])
    def test_unknown_state(self):
        self.assertFalse(decide(dict(BASE, current_state='UNKNOWN'))['allowed'])
    def test_cancel(self):
        self.assertTrue(decide(dict(BASE, current_state='PENDING', requested_state='CANCELLED'))['allowed'])
    def test_terminal(self):
        self.assertFalse(decide(dict(BASE, current_state='COMPLETED', requested_state='RUNNING'))['allowed'])
    def test_non_dict(self):
        self.assertFalse(decide([])['allowed'])

if __name__ == '__main__': unittest.main()
