# CHAPPIE v1.5 — cooperative single-instance locking

`host/instance_lock.py` implements a POSIX `flock` advisory lock.
It rejects a second cooperative broker process and releases the lock on exit.
No elevated permissions, background daemon, or remote listener are used.

Limitations: only cooperative processes honor the lock. A malicious process
with write access to the SQLite file can ignore it. Lock file directory must
be controlled by the local user. This module does not authenticate the user,
approve actions, or execute commands. A broker entrypoint must hold the lock
for its entire lifetime, not only during startup.

Run tests:
```sh
cd rattle-first
python3 -m unittest discover -s tests -v
```
