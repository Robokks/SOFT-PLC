# Batch 8 — industrial runtime integration

Batch 7 passed CI; this continuation is proposed because no numbered Batch 8
was defined in the original roadmap. Prioritize: (1) live communication
integration in headless runtime, DLL and Studio; (2) interactive LAD/FBD/SFC
editors; (3) FC/FB engineering and source call linking; (4) broader Siemens/GX
project execution; (5) retentive data/restart; (6) OPC UA/HMI; (7) deployment
qualification. Items remain open until their specific acceptance tests pass.

## Item 1A — headless connected runtime

The project compiler now yields common memory, scheduler and timing before
choosing an I/O adapter. Existing offline Studio and ABI behavior is unchanged.
The headless EXE accepts a separate, version-1 JSON I/O file:

    softplc-runtime.exe motor.softplc.json --io loopback.io.json --scans 100

Without --io the executable remains VirtualIo. The example binds only loopback
and uses ZERO policy; it is a lab test, not a machine configuration. Continuous
mode uses Ctrl+C for orderly STOP and best-effort disabled exchange. Non-loopback
or serial I/O is gated by an explicit --allow-external true command-line option.
Non-loopback gRPC requires TLS. Plain TCP/UDP/Modbus are unauthenticated and
must be isolated. No physical equipment was operated in development or CI.

Each link specifies name, protocol (tcp/udp/grpc/modbus_tcp/modbus_rtu), role
(client/server), numeric endpoint (or serial), period_ms, timeout_ms, lease_ms,
failure (fault/zero/hold), inputs and outputs. Server max_clients is optional
(default 8, max 32), client port cannot be zero. At most eight links, 128 points
each direction, unique input ownership across links. External writes are
restricted to Input-area tags; outputs may map declared readable tags.
No virtual --input overrides with network mode. Mapping order is explicit.

JSON mappings: {"tag":"Start","channel":"start"}.
Modbus mappings: {"tag":"Motor","area":"coil","address":0,"format":"bool"}.
Areas coil/discrete/holding/input; zero-based addresses. Formats bool/u16/i16/
i32/f32/i8/u8/i64/u64/f64/bcd16/bcd32/string, optional low_word_first and
string_words for strings. Input STRING is not enabled. Modbus unit required.
Optional handshake: {"request":100,"ack":101,"ready":102,"retries":0};
retries client-only (0..5). RTU serial object has port, baud, parity
(none/even/odd), stop_bits (1/2). One configured link per serial port.
Existing RTU worker requires automatic RS485 direction. Physical serial
behavior still needs verification.

gRPC TLS object: client ca_file/domain and optional cert_file/key_file;
server cert_file/key_file and optional client_ca_file. Both accept token_env
(environment variable name, not a literal token). Relative PEM paths resolve
relative to I/O configuration file. Missing or invalid credentials reject;
TLS certificate/hostname validation handled by existing core. No plaintext
fallback. Actual remote TLS configuration and real hardware require commissioning.

All worker/socket operations are outside scan execution. Existing mailbox
generation/lease logic, disabled first client exchange and fault/stop
output masking apply. On startup FAULT policy can fault before a good
exchange if a worker fails; no automatic RUN after fault. For read-only
monitoring use HOLD if no remote writer is expected. Configuration validation
rejects duplicate ownership before starting workers; if later worker setup
fails already-created workers are dropped while the CPU is STOP. No output
is enabled during configuration. Orderly shutdown masks output image and
allows up to 2 seconds grace for a best-effort disabled exchange, then joins
workers (driver timeout/retries may add time). It cannot guarantee remote
zero after disconnect. Physical outputs require an independent device watchdog
and safety interlocks; not a safety PLC.

Tests run two real PLC runtimes over loopback TCP, UDP, gRPC and Modbus TCP,
assert live input/output handoffs and STOP masking, reject invalid mappings,
and exercise two simultaneous independent server links. No mock parser or
transport is used in these tests. RTU and TLS core tests remain in workspace;
this increment does not claim integrated physical serial/TLS qualification.

Still open for Item 1: connected DLL API with explicit arming and lifecycle,
Studio connection editor and online diagnostics, aggregate link health and
startup readiness gating, serial port commissioning, secure end-to-end
configuration test, communication interruption/endurance and package retest.

## Item 1B — connected DLL entry point

The additive softplc_create_connected export accepts project and I/O config UTF-8 paths and an explicit 0/1 external permission. Existing ABI version and offline exports are unchanged. Caller drives softplc_scan at the configured cadence; no autonomous scan thread is started. Connected handles reject all host input writes and STEP. Diagnostics include configured endpoint metadata, not measured link health. Destroy removes the handle before waiting for worker shutdown; STOP retains workers for restart. Do not unload the DLL with live handles. Create is a configuration operation and may block other registry calls; do not create during a time-critical scan. Physical output disable remains best effort. LabVIEW CLFN hardware validation remains outstanding.

## Item 1B/1C — connected DLL and Engineering Studio
The additive ABI v1 `softplc_create_connected` accepts project path, I/O
configuration path, external opt-in (0/1), and U64 output handle. Standard
RUN/STOP/RESET/scan/read APIs work unchanged. Connected instances disallow host
input writes and STEP. Destruction stops and joins network workers outside
the handle registry lock. Release ctypes smoke tests the exported function
with actual TCP exchange, not just Rust unit calls.

Studio's Communication tab selects the same version-1 I/O file as the CLI
and DLL. Build opens configured workers in STOP; RUN is a separate command.
Non-loopback/serial permission is an explicit session-only checkbox, cleared
when project or I/O path changes. All five protocols reuse Connected; no
second transport stack. Watch values are read-only in connected mode,
STEP disabled. STOP before disconnect/rebuild; disconnect joins workers and
invalidates the executable. Failed build cannot run stale logic. Closing
Studio stops the CPU, restores OS scheduling and joins workers.
Both DLL and Studio expose endpoint metadata and nonblocking input-mailbox
health (Waiting/Fresh/Stale/Failed/Busy, age, epoch, local CPU fault status).
Fresh mailbox data is not proof of remote connectivity or physical readiness;
no automatic startup readiness gate is added in this increment. Studio uses
a config file path rather than a graphical per-register mapping editor.
Regression tests exercise real Studio worker TCP handoff and lifecycle,
external opt-in rejection, and return to offline simulation. Physical serial,
remote TLS commissioning, independent device watchdog, and extended outage/
endurance qualification remain separate. No physical equipment was operated.

## Item 2 — native graphical editors
LAD/FBD/SFC tabs select existing matching networks or add a native network to
the selected OB. Structured editor operations modify the existing JSON compiler
source; Build runs the existing VM/scheduler. Source tab remains available.
LAD supports series/parallel groups, NO/NC/P/N contacts, standard blocks and
normal/set/reset/negated coils. P/N compiler lowering uses existing Edge and
AND VM operations, sampling the tag independently of incoming power. Retentive
coil UI maps to SET (retains between scans until reset); power-cycle retention
is deferred. FBD supports draggable standard blocks, click-output/click-input
wires, reconnect and delete, real topological-order display, tag/constant
properties. Layout is session-only (program topology persists); no saved
coordinates or custom user-defined FBs in this increment. SFC directed arcs,
steps, transitions, guards, actions and all nine qualifiers are editable.
Action body uses existing source editor field. Graph edits disabled in RUN;
live tag values are read-only sampled snapshots, not per-instruction power
flow or active SFC marking. Build is the authoritative typed validation.
Undo for recent source edits; original source is preserved when parsing fails.
Editor caps rendering/additions to 256 elements per collection and nested
LAD display depth 16; source editor remains available for larger projects.
Tests exercise actual PLC runtime and editor serialization, wire/arc mutations,
P/N history and worker overlay. Linux GUI smoke visits all three graph tabs.

## Item 3A — first-class native FC/FB definitions and static cross-language linking

Project JSON version 1 adds optional `blocks` (default empty for old projects).
Each definition has name, kind FC/FB, language ST/LAD/FBD/SFC/STL/IL, typed
fields (Input/Output/Static/Temp), and ordinary compiler source. Studio FC/FB
tab edits the table, field list, and text or graphical bodies. Graphical LAD
and FBD tabs insert named call entries and edit explicit tag bindings.
Example call rung/network (one entry of a LAD/FBD JSON source array):

    {"call":{"block":"MotorControl","instance_db":42,
             "inputs":{"In":"Start"},"outputs":{"Out":"Motor"}}}

Block names are case-insensitively resolved at Build; field names are exact.
Every input is required, outputs may be omitted. Native definitions compile
only when reachable from an OB. FBs own unique symbolic instance DBs (explicit
1..65535 or deterministic automatic allocation starting at 10000); no raw DB
byte layout is synthesized. FC fields and FB Temp fields initialize each call.
FB persistent fields survive calls and reset with CPU reset. Existing VM/SFC
instruction state belongs to its compiled call site, including FC bodies;
this is not a full IEC stateless-function conformance claim. Body scope exposes
only declared fields, with input fields read-only. IL uses canonical MELSEC
device names for field identifiers. Explicit pin transfers use existing typed
mixed-language calls. Nested named calls are supported, recursion and reused
DB ownership rejected globally. No source rewrite or second interpreter.
Call entries execute unconditionally at rung/network boundaries in source
order. Adjacent ordinary networks compile as before. Arbitrary conditional
calls embedded inside LAD branches, FBD wires crossing a named block node,
source-level ST/STL/IL CALL syntax, SFC action calls, IN_OUT/reference types,
shared instance DB invocations and user-defined block returns are not yet
implemented. No vendor import linking change. Tests cover both graphical
callers, six callee languages, both kinds (24 combinations), isolated DBs,
FC/FB Temp behavior, nested calls, ordering, invalid bindings and project
roundtrip. Linux GUI smoke includes the FC/FB editor. This is an initial
native linker increment, not complete IEC or vendor compatibility.

## Item 4A — broader vendor export execution

TIA: import SW.Types.PlcStruct UDTs, recursively expand named scalar members
of UDTs/embedded FBs in DBs; reject unknown/recursive aggregates, mismatching
override types, aggregate initializers and invented absolute layout. Explicit
imported OB schedule (startup/main/cyclic, period, priority, watchdog) compiles
multiple exported OBs into one real scheduler. Empty schedule preserves the
single-selected-block mode. Standalone FlgNet Call/CallInfo FB with local
Static instance, rail EN, variable pin bindings and open ENO can compile into
nested mixed calls with independent symbolic subfields in the parent's DB.
All inputs connected, outputs optional; reject conditional enables, arbitrary
mixed graph calls, duplicate instance calls, recursive FBs, TEMP/InOut and
unsupported aggregates on the embedded interface. Selected outer FB execution
requires matching exported instance DB. This is not complete vendor CALL
linking or Siemens hardware interrupt emulation. No array/UDT absolute-layout
or tokenized SCL expansion.

GX: native GX Works2/3 PLCopen XML exports, listed instruction CSV with CPU
metadata, and ZIP bundles of supported XML exports. Q/iQ-R profiles use
hexadecimal X/Y; retain internal octal canonical names for IL, expand X/Y
and M/D ranges, separate nonoverlapping process image, custom configured
limits. Defaults are example allocation profiles, not universal CPU limits:
Q X/Y 0..1FFF, M/D 0..8191; iQ-R X/Y 0..2FFF, M 0..12287, D 0..18431.
Confirm device allocation from actual CPU parameters; u16 upper bound on
M/D, no expanded T/C, B/W, L or other unsupported device families. Existing
FX/legacy profile behavior unchanged. No proprietary .gx3/.gxw decoder,
no inference of vendor hardware addresses from synthetic image. GX3 XML
export route is documented by GX Works3 and PLCopen tooling; export fixtures
in this repository are synthetic, not genuine project validation.

Studio import tab exposes schedule and device profile/range controls, GxZip,
and UDT inspection. Tests execute UDT field accesses, imported multi-OB
schedule, isolated embedded FBs, Q/iQ-R XML and CSV, GX3 XML bundle and
range rejection. Physical PLC/vendor-export commissioning remains required.
References: Siemens Openness UDT namespace documentation:
https://docs.tia.siemens.cloud/r/en-us/v20/tia-portal-openness-api-for-automation-of-engineering-workflows/tia-portal-openness-api/functions-for-accessing-the-data-of-a-plc-device/functions-for-software-units/accessing-namespaces-for-udt
Mitsubishi migration guide L08510ENG and GX Works3 operating manual SH081215ENG.

## Item 5 — retained values and restart persistence

Opt-in project fields: "retain_path": "/existing/directory/cpu-retain" (Windows
use an escaped absolute path) and "retain_tags": ["%M0.0","DB5.Symbol"].
Native tag and FB field definitions also accept "retain": true; default false
for legacy files. Marker and DB storage only; I/Q, FC locals, FB TEMP and
System.CycleTime cannot be retained. TIA explicit Remanence=Retain is applied
to DB scalar members, including inherited aggregate qualifiers with explicit
NonRetain override; explicit marker retain metadata is recognized. GX or
other imported fields can be selected by symbolic name/address. No inference
of unspecified hardware retain ranges. Global DB regions are retained at
declared member granularity, not undeclared bytes. Studio Tags tab configures
checkpoint base and selection; native FC/FB fields have retain checkboxes.
Path is relative to working directory unless absolute. Existing parent
directory required. A project with no enabled retain_path performs no disk I/O.
Enabled retention requires at least one marked tag.

All execution targets call the same Runtime::with_retention. It restores
before startup OB execution. Every successful scan (including offline STEP)
writes a new generation synchronously at scan end, after normal logic and
I/O checks. Retention time is included in scan duration and watchdog.
No coalescing, skipping or asynchronous queue. Faulted logic/IO scans do
not checkpoint; persistence failure faults and masks outputs. A successful
disk commit that exceeds the watchdog remains a valid generation even
though CPU faults. Startup OBs may deliberately overwrite restored values.
STOP never persists output state. RESET is warm with persistence enabled:
restore last committed retained values, reset all other variables and
VM/SFC internal state. Cold initialization requires STOP/destroy, archive
both slots, then start with a fresh checkpoint base; no silent deletion.

Two alternating slots (base.0 and base.1), exclusive OS advisory lock
(base.lock, leave file in place), SHA-256 payload integrity, generation,
project identity and typed memory schema, bounded 16 MiB record, atomic
same-directory tempfile replacement after file sync_all; Unix directory
sync_all after replacement. The previous slot is not modified. Startup picks
newest valid generation, falls back if latest is truncated/corrupt, rejects
both corrupt or checksum-valid mismatched project/schema. Missing both slots
means fresh initial state. Project identity includes serialized project and
import source file digest if enabled; don't modify imports during build.
SHA-256 is corruption detection, not authentication against an attacker
with disk write access. Keep directory access restricted. On Windows the
replacement uses tempfile's platform implementation; directory flush is not
implemented there. Power-loss guarantees depend on the filesystem, OS and
storage honoring flushes; not a certified power-loss guarantee. Real power-cut
tests on deployment hardware still needed. Per-scan writes may increase
jitter, SSD wear and missed releases; measure before enabling on fast scans.
Diagnostics JSON includes retain count, current/restored generation and
fallback flag. No hidden VM timer/edge/counter state, SFC marking, physical
outputs or temporary call frames are restored. Tests cover simulated restart,
nonretain initial values, isolated FB static fields, corrupt slots, lock,
schema/project mismatch, failed write/fault and actual release EXE/DLL restart.

## Item 6 — OPC UA and industrial HMI

See [OPC UA and HTML5 HMI](opcua-hmi.md) for the local runtime integration, typed mappings, safety restrictions and regression scope.

## Item 7 — production deployment qualification

See [DEPLOYMENT.md](../DEPLOYMENT.md). The matrix adds a 60+ second live release-runtime supervisory soak, paced 20 ms scans with retention, UA/HTTP probes, RSS bounds and restart verification. JSON evidence is uploaded for each platform. Physical target qualification and longer-duration endurance remain outstanding.
