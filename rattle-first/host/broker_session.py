"""Safe, non-executing startup for a single local broker session."""
import argparse
import json
import os
import sys
from pathlib import Path
from durable_broker import DurableBroker
from instance_lock import AlreadyRunning, InstanceLock
from session_recovery import invalidate_pending

def start_session(path):
    path = Path(path)
    # Lock is held across database open, recovery and close.
    with InstanceLock(str(path) + ".lock"):
        broker = DurableBroker(path)
        try:
            recovery = invalidate_pending(broker)
            return {"ready": True, "recovery": recovery,
                    "pending": broker.pending(), "execution_enabled": False}
        finally:
            broker.close()

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--db", default=str(Path.home() / ".chappie" / "broker.sqlite"))
    args = parser.parse_args()
    path = Path(args.db).expanduser()
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    os.chmod(path.parent, 0o700)
    try:
        result = start_session(path)
    except AlreadyRunning:
        print(json.dumps({"ready":False,"reason_code":"BROKER_ALREADY_RUNNING"}))
        return 3
    print(json.dumps(result))
    return 0

if __name__ == "__main__":
    sys.exit(main())
