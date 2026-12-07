---
cairn: tasks
change: family-rulings-2026-12-07
---

# Tasks

- [x] Baseline at 5884502: 81 tests pass, 1 ignored (16 unit, 61 integration, 4 doc); 112 guard hits
- [x] src/script.rs deleted, its reply builders (`send`, `ok`, `send_with`, `fail`, `response`) merged into tests/scripted/mod.rs (was tests/common.rs, its `[[test]]` entry gone)
- [x] Client tests of src/v1/client.rs moved to tests/client.rs (6, with the `Scripted` and `Detached` implementors)
- [x] Tests of src/v1/send.rs (9) and src/v1/rest/settings/send_as.rs (1) moved to tests/coroutines.rs
- [x] src/v1/client.rs split into client/error.rs, client/std.rs and client/connect.rs; doc links and examples follow the new paths
- [x] `GmailClientStdOptions` renamed `GmailClientOptions` in code, tests/gmail.rs, docs and spec
- [x] Module headers, import order and item order fixed until the guard exits 0
- [x] Final: 81 tests pass, 1 ignored (0 unit, 77 integration, 4 doc); clippy clean; no-default-features, `client` and `std` build with all targets; fuzz builds; docs build with `-D warnings`; Cargo.lock and fuzz/Cargo.lock unchanged
