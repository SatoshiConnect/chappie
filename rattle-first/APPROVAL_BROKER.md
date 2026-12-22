# CHAPPIE Approval Broker v0.8 (non-executing prototype)

Adds a single-process proposal lifecycle with random one-time nonces,
monotonic-clock expiry, cancellation, task replay rejection and digest
matching. Tests use an injected clock.

**Important security limit:** `consume(..., approved=True)` is a test
interface, NOT user authentication. The broker does not execute anything,
and its in-memory state is lost on restart. Do not expose it as a network
service, MCP tool, or LLM-callable approval function.

Before enabling execution, build a trusted local GUI which obtains consent
from the logged-in macOS user and binds it to a displayed proposal; persist
audit records, handle concurrent clients, and enforce cancellation.
