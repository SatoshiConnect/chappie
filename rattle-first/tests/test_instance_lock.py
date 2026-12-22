import sys
import tempfile
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from instance_lock import AlreadyRunning, InstanceLock

class LockTests(unittest.TestCase):
    def test_second_lock_denied_then_released(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "broker.lock"
            with InstanceLock(p):
                with self.assertRaises(AlreadyRunning):
                    with InstanceLock(p):
                        pass
            with InstanceLock(p):
                pass

    def test_lock_file_permissions(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "broker.lock"
            with InstanceLock(p):
                self.assertEqual(p.stat().st_mode & 0o777, 0o600)

    def test_symlink_rejected(self):
        with tempfile.TemporaryDirectory() as d:
            target = Path(d) / "target"
            target.touch()
            link = Path(d) / "link"
            link.symlink_to(target)
            with self.assertRaises(OSError):
                with InstanceLock(link):
                    pass

if __name__ == "__main__":
    unittest.main()
