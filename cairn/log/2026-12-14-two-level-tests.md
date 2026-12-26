---
cairn: log
change: two-level-tests
landed: 2026-12-14
---

# Two-level tests

io-gmail tests on the two levels of GUIDELINES tests-002 (owner rulings of 2026-12-14, io-free cairn/changes/family-two-level-tests). The canned net module (tests/scripted/net.rs, 98 lines) and the fake half of tests/scripted/mod.rs (the `blocking` and `futures` catalogues, `run`, `layered`, the wire byte builders, 108 lines) are gone; tests/scripted/mod.rs keeps the hand driver (`script`, `refused`, the reply builders). No production code changed beyond the closing test modules and `run_traits!` named through a `use`.

- Unit tests in src/: 39, moved from tests/ and calling the pure items directly (src/v1/send.rs 13, src/v1/batch.rs 15, src/v1/rest/ 9 of which the settings files 6, src/v1/client.rs 1, src/v1/history_poll.rs 1).
- tests/ drives the coroutines by hand: tests/coroutines.rs 15, tests/batch.rs 6, tests/client.rs 5 (`GmailSession::run` driven over io-net's vocabulary up to its first read), tests/history_poll.rs 11; tests/logs.rs and tests/memory.rs stay alone in their binaries, driven by hand.
- Deleted, with their covers listed in the change's tasks.md: 8 D rows and the F row `generic_coroutines_run_through_the_session`, now a step of the live suite.
- The live suite (tests/gmail.rs) gained steps, not run locally: the label delete asserted, `gmail_send` and `gmail_batch` through `GmailSession::run`, Gmail's 404 and 409 answers, the read-only settings.

Counts per binary, all features (defaults the same): before src 0, batch 20, client 11, coroutines 37, gmail 1 ignored, history_poll 12, logs 1, memory 1 (83); after src 39, batch 6, client 5, coroutines 15, gmail 1 ignored, history_poll 11, logs 1, memory 1 (79). Doc tests unchanged (1 run, 5 ignored).

Left for the owner: Q2, Q3, Q5 and the batch refusals' level (see the change, left active).

Capabilities moved: testing (rewritten), client (scenarios re-pointed).
