# Scan timing and CPU scheduling

The Rust core has two paced APIs: blocking Runtime::tick and nonblocking
Runtime::run_due with next_release. Both use the same absolute monotonic
release deadlines; early calls do nothing, missed releases are coalesced,
and the phase stays aligned to the original release grid. There are no
catch-up bursts. The Studio worker waits on its bounded command channel
until the next release, uses run_due, and publishes latest-only monitoring
snapshots at approximately 100 ms. Unpaced run_once and STOP single-step
record execution duration but not wake lateness. Do not mix unpaced and paced
calls in a production loop.

Diagnostics count execution duration including virtual/actual I/O calls,
min/max/mean/last duration, execution overruns (duration > period), and
wake lateness relative to the scheduled release (min/max/mean/last, sample
count). Missed release count and coalescing events are separate. RESET clears
all metrics. Wake lateness is not peak-to-peak period jitter and does not
imply hardware interrupt latency. The OB checkpoint caches the next eligible
higher-priority release instead of walking all tasks every VM instruction.
OBs remain cooperatively preemptible on one scan thread.

The separate softplc-platform crate isolates OS-specific unsafe FFI; the core
still forbids unsafe code. Guard::apply accepts a logical core index from
available_cores and optional real-time opt-in. Apply on the actual scan
thread, restore explicitly after STOP, or use the thread-affine Drop guard.
Linux uses sched_setaffinity and SCHED_FIFO with explicit priority 1..99;
requires CAP_SYS_NICE or appropriate resource limits. Windows uses
SetThreadAffinityMask and, on explicit opt-in, REALTIME_PRIORITY_CLASS
(process-wide) plus THREAD_PRIORITY_HIGHEST on the scan thread. Windows
multi-processor-group hosts are rejected by this adapter rather than using
an ambiguous mask. Windows does not use the Linux FIFO priority number.
OS refusal is reported; no silent fallback. Partial configuration changes
are rolled back. Default configuration changes nothing. Studio settings are
session-only, applied on next RUN, restored on STOP/fault/exit; single STEP
is not elevated. Windows realtime class affects other threads in the same
process. Prefer a dedicated standalone scan process, not a GUI, for actual
real-time workloads. Elevated scheduling can starve OS/I/O tasks; do not
use it on shared or critical machines without validation. No busy spin,
global timer resolution change, CPU isolation or kernel RT claim.

## Repeatable benchmark

cargo run --release -p softplc-core --example scan_benchmark -- --scans 100

Defaults: 1/2/5/10/20/50 ms, 1k/10k/100k declared DINT tags, 256 updated
tags per scan, actual typed VM (769 instructions) and OB scheduler using
VirtualIo. The inactive tags test image size, not 100k operations per scan.
CSV includes execution and wake min/mean/p50/p95/p99/max in nanoseconds,
runtime/OB cycles, elapsed wall time, execution overruns and missed releases.
It verifies all updated values, untouched tags, and metric accounting.
Example options: --tags 10000 --period-ms 10 --scans 1000 --updates 1000
--core 2 (use an allowed core). --fifo-priority 1 explicitly opts into OS
real-time; --max-p99-wake-us 500 enforces an optional user-defined target
on a characterized machine. CI runs the 18-case matrix with 12 samples
per case, uploads per-OS CSV, and verifies correctness, not arbitrary latency
thresholds on shared hosted runners. A long-duration target machine benchmark,
physical I/O and OS tuning are still required before claiming real-time
performance or hardware minimums. No safety certification.


Paced execution separates actual elapsed time (for generic Program implementations and runtime cycle time) from scheduled release delta (for OB dispatch and scheduler-managed elapsed time). Matching main OB and runtime periods produce exactly one main invocation per executed release even when wakes vary; skipped slots advance the logical clock without catch-up bursts. In paced mode OB elapsed time follows the release grid, with skipped periods included. Affinity is read back and verified on both Linux and Windows using the actual thread mask; explicit restore is tested on both platforms. `available_cores` reflects the Linux current allowed thread mask and Windows process mask; `current_affinity` reads the actual thread mask.
