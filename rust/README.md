# Rust migration milestone 1
The original C++ and Python files remain unchanged. This dependency-free crate ports typed tags, address lookup, output masking, big-endian image snapshots, atomic input batches, a synchronous scan cycle, RUN/STOP/FAULT/RESET, single scan, and timing diagnostics.

Run `cargo test --workspace` from the repository root. The Rust core is not yet a drop-in replacement for the native Studio CPU. It lacks periodic OB scheduling, shared raw DB writes, FB/FC execution, parsers, C ABI DLL loading, communication adapters, and Studio integration. Watchdog checks are cooperative/post-execution; no hard real-time or safety PLC guarantees. Physical equipment must have independent safety and watchdog mechanisms.

Next: achieve C++ parity before implementing Siemens TIA XML and Mitsubishi GX Works importers. Customer project exports are not included.
