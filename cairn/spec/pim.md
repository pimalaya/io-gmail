---
cairn: spec
capability: pim
status: current
---

# io-pim binding

Gmail as a backend of io-pim's capability catalogue, behind the `pim` feature: `GmailPimConfig` serves the capabilities on the `GmailSession` its caller lends, the credential and the HTTP connections, built on the OAuth 2.0 token given in clear.

### Requirement: The binding is the configuration
With the `pim` feature, `GmailPimConfig` (the mailbox owner `user_id`, the ALPN protocols and a `NetProfile`) SHALL implement io-pim's `PimBackend` with `type Session = GmailSession`, keeping the session between calls (`KEEP` left true), `PimSessionOpen`, `PimCapabilities` and every capability trait in its `Send` variant, each future `Send`. Each capability SHALL take `&self`, the `GmailSession` its caller lends (`&mut`) and the params struct of the capability, and SHALL give its output struct. The binding SHALL hold no session nor any message between calls, and ask its host no secret. `PimMailboxes::aliases` SHALL be empty, and `PimFlagged::spellings` SHALL give each flag written as given.

### Requirement: The session opens on the token in clear
`PimSessionOpen::session_open(io, secret)` SHALL build a `GmailSession` whose `Authorization` header is `Bearer` and `secret`, given in clear (empty when none is), for the configured owner, ALPN protocols and profile, sending no request. Every request of the session SHALL connect with `GmailPimConfig::profile`. A request Gmail refuses with 401 SHALL fail coded `secret`; a rate or daily limit SHALL be coded `rate-limited`, another 403 `permission-denied`, any other failure `backend`.

#### Scenario: The token given in clear
- GIVEN a configuration whose owner is `a@x.org`, its ALPN `http/1.1`
- WHEN `session_open` runs with the token `t`, then `vacation_get` on the session
- THEN the open writes nothing, and the vacation request reads `/users/a@x.org/settings/vacation` with `Authorization: Bearer t`

#### Scenario: A profile configured
- GIVEN a configuration whose profile is `NetProfile(7)`
- WHEN `session_open` runs, then `vacation_get` on the session it gave
- THEN the open asks no connection, and the request asks its connection with `NetProfile(7)`

#### Scenario: A token refused
- GIVEN Gmail answering a request with 401
- WHEN `vacation_get` runs
- THEN it fails coded `secret`

### Requirement: The session is kept and closed
`GmailSession` SHALL implement io-pim's `PimSession`: `handles` the connections of its HTTP layer, the streams' too, and never lost, the layer reconnecting itself. `session_keep` SHALL do nothing. `session_close` SHALL close every connection of the HTTP layer, a failure coded `session`.

#### Scenario: A session closed
- GIVEN a session that ran one request
- WHEN `session_close` runs
- THEN its `handles` named that connection, and it is closed

### Requirement: The labels listed once
A session SHALL list the labels (`labels.list`) the first time a mailbox name, role or id is resolved or the trash is looked for, and resolve the next ones from the list it keeps, a name missing from it refused coded `mailbox-not-found` without listing again. A label created, renamed or deleted through the binding SHALL make the session forget the list, whatever Gmail answers. `mailbox_list` SHALL neither read the list kept nor fill it.

#### Scenario: Two mailboxes resolved, then a label renamed
- GIVEN a session that listed the envelopes of `Work`
- WHEN it lists those of `INBOX`, then renames `Work`, then lists those of the new name
- THEN `labels.list` is sent once before the renaming and once after it

### Requirement: A sent message filed by its id
`submit` SHALL send the message (`messages.send`) in the thread it answers, Gmail filing it under `SENT`, and give its id in `PimSubmitOutput`. `message_file` SHALL file the copy of that message by the id `PimMessageFileParams::sent` carries, never by comparing bytes: the message takes the label named, resolved as listed and left out when it is `SENT`, and the labels of the flags given (`messages.modify`, `UNREAD` removed for `\Seen`), no request sent when no label changes, and its id is the one sent. Without an id, `message_file` SHALL insert the message as `message_add` does.

#### Scenario: A copy filed by labelling
- GIVEN a message `submit` sent, which gave the id `s1`
- WHEN `message_file` files it under `Work` with `\Seen` and `\Flagged`
- THEN `messages/s1/modify` adds `STARRED` and `Label_1` and removes `UNREAD`, and the id filed is `s1`

#### Scenario: A copy without an id
- GIVEN a `PimSubmitOutput` carrying no id
- WHEN `message_file` files a message under `SENT`
- THEN the message is inserted (`messages` POST), no `modify` sent, and the id is the one the insertion gave
