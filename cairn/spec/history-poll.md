---
cairn: spec
capability: history-poll
status: current
---

# History poll

How `gmail_history_poll` watches a mailbox, one round per call: where a round starts, what it reports and when it fails.

### Requirement: A history poll round asks nothing but HTTP
`gmail_history_poll(io, http_auth, user_id, mailbox, history_id)` SHALL run one round and give a `GmailHistoryPollEvent` carrying the cursor of the next round (`history_id()`): without `history_id`, `Started` with the cursor of `users.getProfile`; with one, `Diff` with the changes since it, or `Expired` with the cursor of `users.getProfile` when the listing answers 404. It SHALL ask no clock and no sleep: the caller runs the next round `GMAIL_HISTORY_POLL_INTERVAL` (30 s) later. A listing naming no cursor SHALL leave the one given.

#### Scenario: A watch from scratch
- GIVEN a profile whose history id is `100`
- WHEN a round runs without a cursor
- THEN it gives `Started("100")` after one `users.getProfile` request

### Requirement: The watch starts from the profile or from a stored cursor
A round without a cursor SHALL take it from `users.getProfile` and give `Started`, nothing listed. A round with the cursor the caller stored SHALL list from it at once, without a profile request. Both SHALL fail with `GmailHistoryPollError::MissingHistoryId` when the cursor is missing or empty, the empty one before any request, and no `users.history.list` request SHALL carry an empty `startHistoryId`.

#### Scenario: A cursor stored from the last diff
- GIVEN the cursor `100`
- WHEN a round runs from it
- THEN its first request is `users.history.list` with `startHistoryId=100`, and it gives a diff

#### Scenario: A profile without history id
- GIVEN a profile answer carrying no `historyId`
- WHEN a round runs without a cursor
- THEN it fails with `MissingHistoryId` and sends no listing

### Requirement: The token can be replaced between rounds
Every request of a round SHALL carry the `http_auth` the round was given, so that a caller replaces an expiring token between two rounds.

#### Scenario: A token replaced between rounds
- GIVEN a round that gave the cursor `200`
- WHEN the next round runs with another token
- THEN its listing carries `startHistoryId=200` and the new token

### Requirement: An expired cursor is reported
When `users.history.list` answers 404, the round SHALL take the current cursor from `users.getProfile`, then give `GmailHistoryPollEvent::Expired` carrying it. It SHALL NOT start over without that event. The new cursor is taken before the event so that a full resync run by the caller on receiving it overlaps the next diffs, leaving no gap.

#### Scenario: A cursor out of the retained window
- GIVEN a round whose listing answers 404, then a profile whose history id is `300`
- WHEN the round runs
- THEN it gives `Expired("300")` after two requests

### Requirement: A round is reported whole or not at all
A message added in a round and gone when fetched (404) SHALL be left out of the diff. Any other error on a message fetch, a listing or a profile SHALL fail the round with that error, without a diff, so that the cursor given still covers what was not reported.

#### Scenario: A throttled message fetch
- GIVEN a round listing two added messages, the fetch of the first answering 429
- WHEN the round runs
- THEN it fails with the rate limit error, gives no diff and does not fetch the second

### Requirement: The listing of a round is bounded
A round SHALL read at most `GMAIL_HISTORY_POLL_MAX_PAGES` pages, failing with `GmailHistoryPollError::TooManyPages` when the last of them names a next page, and SHALL fail with `GmailHistoryPollError::RepeatedPageToken` when a page names as next the token it was asked with.
