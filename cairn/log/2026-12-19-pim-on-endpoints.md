---
cairn: log
change: pim-on-endpoints
landed: 2026-12-19
---

# The pim binding on io-pim's endpoints

io-gmail follows io-pim's changes the-account-layer (the binding shape) and endpoints-by-delegation (the endpoint holding the session and the secret, the capability traits in a `Send` and a local variant), both in ~/code/pimalaya/io-pim/cairn/changes. There is no change folder here: io-pim's endpoints-by-delegation drives it. Commits, local on `coroutine-v2`, io-pim and io-http as path patches until they are pushed (io-http for `HttpLayer::handles`, its local 9f49620):

- f8f43cc lends the session: the capabilities are implemented on `GmailPimConfig` with `type Session = GmailSession`, `GmailPimBackend`, its `session` method and its `sent` memo are gone, and `PimSessionOpen` builds the session on the bearer token given in clear, sending nothing; `session_keep` does nothing and `session_close` closes the connections. `GmailPimConfig::token` (a `PimSecretKey`) is gone: no `PimSecretGet` is asked, and a request Gmail refuses with 401 is now coded `secret`. `submit` gives the id of the message sent, and `message_file` labels that message by the id instead of comparing the bytes of the next addition with the last message sent; without an id it inserts a copy. src/lib.rs names `GmailPimConfig` in its architecture list.
- 4ae893c, b939c19 and 5b8f9cd take the params structs and give the output structs of io-pim (mailboxes; messages and flags; envelope search and vacation). `PimMailboxes::aliases` is left empty and `PimFlagged::spellings` gives each flag as written.
- 9acae49 connects every exchange with the configuration's profile: `GmailPimConfig::profile`, carried by the session it opens (`GmailSession::profile`).
- f1fdc35 builds on io-pim's `Send` capability traits: no source change, the impls' futures already `Send`; io-process joins the patches io-pim's secret source needs.
- e1c79df patches pimalaya-config, io-fs and io-notify for io-pim's secret.

Spec moved:

- pim (new capability): "The binding is the configuration", "The session opens on the token in clear", "The session is kept and closed" and "A sent message filed by its id" added.

The other capabilities (labels as mailboxes, the search lowered to `q`, flags as labels, the batched writes, the vacation settings) are described by the doc comments of src/pim.rs and its unit tests, not yet by this spec.
