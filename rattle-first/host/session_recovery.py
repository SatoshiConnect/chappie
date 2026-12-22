"""Fail-closed startup reconciliation for durable proposal records.

No execution or approval. All previously pending proposals are invalidated
when the broker starts a new trusted session.
"""
import time

def invalidate_pending(broker):
    def update():
        rows=broker.db.execute(
            "SELECT task_id FROM proposals WHERE status='PENDING' ORDER BY task_id").fetchall()
        for (task_id,) in rows:
            broker.db.execute(
                "UPDATE proposals SET status='CANCELLED' WHERE task_id=? AND status='PENDING'",
                (task_id,))
            broker.db.execute(
                "INSERT INTO decisions(task_id,status,recorded_at) VALUES (?,?,?)",
                (task_id,"CANCELLED",broker.clock()))
        return {"invalidated":len(rows),"task_ids":[row[0] for row in rows]}
    return broker._transaction(update)
