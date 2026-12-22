"""Mission 1 entry point: natural-language command to verified Safari launch.

Flow: parse one command, take the single-instance lock, get interactive user
consent on macOS, record approval in the broker ledger, launch, verify with a
process probe, and save the outcome as an experience.

On a non-macOS host the command is refused with MACOS_REQUIRED and nothing
executes. The outcome is still saved as an experience.
"""
import argparse
import json
import os
import sys
import uuid
from pathlib import Path

from command_parser import parse_command
from experience import ExperienceStore
from instance_lock import AlreadyRunning
from local_agent import LocalAgentSession


def run_command(db, text, *, task_id=None, consent=None, executor=None,
                probe=None, clock=None, ttl_seconds=60):
    parsed = parse_command(text)
    if not parsed["ok"]:
        return parsed
    if task_id is None:
        task_id = "mission1-" + str(uuid.uuid4())
    request = {"task_id": task_id, "action": parsed["action"], "app": parsed["app"]}
    try:
        with LocalAgentSession(db, clock=clock, ttl_seconds=ttl_seconds) as session:
            result = session.process(request, consent=consent, executor=executor, probe=probe)
            if isinstance(result.get("state"), str):
                store = ExperienceStore(db)
                try:
                    recorded = store.record(task_id, request, result, command=text)
                finally:
                    store.close()
            else:
                recorded = {"recorded": False, "reason_code": "NO_TASK_STATE"}
    except AlreadyRunning:
        return {"ok": False, "reason_code": "AGENT_ALREADY_RUNNING"}
    output = dict(result)
    output["task_id"] = task_id
    output["action"] = parsed["action"]
    output["app"] = parsed["app"]
    output["experience"] = recorded
    return output


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Run one Mission 1 command, for example: open Safari")
    parser.add_argument("--db", default=str(Path.home() / ".chappie" / "local.sqlite"))
    parser.add_argument("command", nargs="*")
    args = parser.parse_args(argv)
    if args.command:
        text = " ".join(args.command).strip()
    else:
        text = sys.stdin.readline().strip()
    db = Path(args.db).expanduser()
    db.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    os.chmod(db.parent, 0o700)
    result = run_command(db, text)
    print(json.dumps(result))
    return 0 if result.get("state") == "COMPLETED" else 1


if __name__ == "__main__":
    sys.exit(main())
