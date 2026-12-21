---
cairn: log
change: labels-listed-once
landed: 2026-12-21
---

# Labels listed once per session

`GmailSession` keeps the labels listed to resolve a mailbox (`labels`, a non-public field built by `new`, under the `pim` feature), and a label write of the binding forgets them. Himalaya v3.0.0 kept them in its client; on the endpoints each resolution listed again, `message delete` sending 5 requests for 3.

A label made elsewhere is found once the session is opened again, which io-pim's endpoint does after a failed call, as v3.0.0 did. Capability moved: pim.
