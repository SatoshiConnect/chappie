"""Advisory single-instance lock for local CHAPPIE broker sessions.

POSIX flock is held for the entire context lifetime. This is a cooperative
lock: unrelated processes that ignore it can still access the database.
"""
import fcntl
import os
from pathlib import Path

class AlreadyRunning(RuntimeError):
    pass

class InstanceLock:
    def __init__(self, path):
        self.path = Path(path)
        self.fd = None

    def __enter__(self):
        if self.fd is not None:
            raise RuntimeError("lock already held by this object")
        fd = os.open(str(self.path), os.O_CREAT | os.O_RDWR | getattr(os, "O_NOFOLLOW", 0), 0o600)
        try:
            os.fchmod(fd, 0o600)
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as exc:
                raise AlreadyRunning("another broker session holds the lock") from exc
            self.fd = fd
            return self
        except BaseException:
            os.close(fd)
            raise

    def __exit__(self, exc_type, exc, tb):
        if self.fd is not None:
            try:
                fcntl.flock(self.fd, fcntl.LOCK_UN)
            finally:
                os.close(self.fd)
                self.fd = None
