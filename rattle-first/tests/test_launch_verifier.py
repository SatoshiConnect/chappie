import subprocess
import sys
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "host"))
from launch_verifier import is_running


class Result:
    def __init__(self, returncode, stdout=""):
        self.returncode = returncode
        self.stdout = stdout


class LaunchVerifierTests(unittest.TestCase):
    def test_running_process_verified(self):
        calls = []
        def runner(args, **kwargs):
            calls.append(args)
            return Result(0, "1234\n")
        self.assertTrue(is_running({"action": "open_app", "app": "Safari"},
                                   system="Darwin", runner=runner))
        self.assertEqual(calls, [["pgrep", "-x", "Safari"]])

    def test_not_running(self):
        self.assertFalse(is_running({"action": "open_app", "app": "Safari"},
                                    system="Darwin",
                                    runner=lambda *a, **k: Result(1)))

    def test_non_mac_never_probes(self):
        self.assertIsNone(is_running({"action": "open_app", "app": "Safari"},
                                     system="Linux",
                                     runner=lambda *a, **k: self.fail("probe invoked")))

    def test_unsupported_action_never_probes(self):
        self.assertIsNone(is_running({"action": "open_url", "url": "https://example.org"},
                                     system="Darwin",
                                     runner=lambda *a, **k: self.fail("probe invoked")))

    def test_app_not_allowlisted_never_probes(self):
        self.assertIsNone(is_running({"action": "open_app", "app": "Terminal"},
                                     system="Darwin",
                                     runner=lambda *a, **k: self.fail("probe invoked")))

    def test_timeout_is_unavailable(self):
        def runner(*a, **k):
            raise subprocess.TimeoutExpired(cmd="pgrep", timeout=5)
        self.assertIsNone(is_running({"action": "open_app", "app": "Safari"},
                                     system="Darwin", runner=runner))

    def test_os_error_is_unavailable(self):
        def runner(*a, **k):
            raise OSError("pgrep missing")
        self.assertIsNone(is_running({"action": "open_app", "app": "Safari"},
                                     system="Darwin", runner=runner))

    def test_unexpected_returncode_is_unavailable(self):
        self.assertIsNone(is_running({"action": "open_app", "app": "Safari"},
                                     system="Darwin",
                                     runner=lambda *a, **k: Result(2)))


if __name__ == "__main__":
    unittest.main()
