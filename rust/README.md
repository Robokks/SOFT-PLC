# Rust migration
Milestone 1 ports typed tags, address lookup, output masking, big-endian image snapshots, atomic input batches, a synchronous scan cycle, RUN/STOP/FAULT/RESET, single scan and timing diagnostics.

Milestone 2 adds startup/main/cyclic OB definitions, priority-ordered scan-boundary dispatch, fixed-phase releases, missed-release coalescing, per-OB timing/watchdog diagnostics, and main-only single stepping. The outer tick must be no slower than the shortest OB period. Network-checkpoint preemption is pending.

Milestone 3 initial block engine adds typed FB/FC interfaces, explicit FB instance DB allocation, independent persistent instance state, fresh FC outputs/temps, named input/output binding, and typed access to declared DB addresses. Invalid declarations and failed callback calls do not commit partial instance updates. Bodies are trusted Rust callbacks, not yet compiled PLC networks. Undeclared/raw overlapping DB access, nested FB calls, VAR_IN_OUT, real-time allocation optimization, and native ABI parity remain pending. Current memory staging clones the tag store during instance creation; this is a configuration-time operation.

Run `cargo test --workspace`. Remaining work includes cooperative checkpoints, PLC instructions, parsers, native DLL loading, communication adapters, Studio integration and parity tests. Siemens and Mitsubishi importers follow engine parity. Customer project exports are not included. No hard real-time or safety PLC guarantees; physical equipment requires independent safeguards.
