import sys
import tempfile
import unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"host"))
from durable_broker import DurableBroker
from broker_session import start_session

class SessionTests(unittest.TestCase):
    def test_startup_cancels_pending(self):
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp)/"broker.sqlite"
            broker=DurableBroker(path)
            proposal={"task_id":"task-1","action":"open_app","app":"Safari"}
            broker.submit({"protocol_version":1,"proposal":proposal})
            broker.close()
            result=start_session(path)
            self.assertEqual(result["recovery"]["invalidated"],1)
            self.assertFalse(result["execution_enabled"])
            self.assertEqual(result["pending"],[])
            broker=DurableBroker(path)
            self.assertEqual(broker.history("task-1"),["SUBMITTED","CANCELLED"])
            broker.close()
    def test_empty_startup(self):
        with tempfile.TemporaryDirectory() as temp:
            result=start_session(Path(temp)/"broker.sqlite")
            self.assertEqual(result["recovery"]["invalidated"],0)

if __name__=="__main__":
    unittest.main()
