//! Fail-closed startup reconciliation for durable proposal records.
use crate::durable_broker::DurableBroker;
use serde_json::Value;

pub fn invalidate_pending(broker: &DurableBroker) -> Value {
    broker.invalidate_pending()
}
