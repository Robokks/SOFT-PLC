# Rust migration
Milestone 1 ports typed tags, address lookup, output masking, big-endian image snapshots, atomic input batches, a synchronous scan cycle, RUN/STOP/FAULT/RESET, single scan and timing diagnostics.

Milestone 2 adds startup/main/cyclic OB definitions, priority-ordered scan-boundary dispatch, fixed-phase releases, missed-release coalescing, per-OB timing/watchdog diagnostics, and main-only single stepping. The main runtime's outer tick must be configured no slower than the shortest OB period. This scheduler does not yet interrupt a running OB at network checkpoints; arbitrary callbacks must return promptly, and callback-owned state is not reset automatically. No hard real-time or safety PLC guarantees.

Run `cargo test --workspace` from the repository root. Remaining parity work includes cooperative network checkpoints, shared raw DB writes, FB/FC execution, parsers, C ABI DLL loading, communication adapters and Studio integration. Siemens and Mitsubishi importers follow parity. Customer project exports are not included. Physical equipment requires independent safety and watchdog mechanisms.
