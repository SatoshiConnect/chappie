"""Safe startup entrypoint for durable CHAPPIE proposal ledger.

This entrypoint never executes actions or accepts remote requests.
It invalidates stale pending proposals before reporting status.
"""
import argparse
import json
import os
import sys
from pathlib import Path
from durable_broker import DurableBroker
from session_recovery import invalidate_pending

def start_session(path):
    broker = DurableBroker(path)
    try:
        recovery = invalidate_pending(broker)
        return {"ready": True, "recovery": recovery, "pending": broker.pending(),
                "execution_enabled": False}
    finally:
        broker.close()

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--db", default=str(Path.home() / ".chappie" / "broker.sqlite"))
    args = parser.parse_args()
    path = Path(args.db).expanduser()
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    os.chmod(path.parent, 0o700)
    result = start_session(path)
    print(json.dumps(result))
    return 0

if __name__ == "__main__":
    sys.exit(main())
