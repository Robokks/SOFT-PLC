# OPC UA and HTML5 HMI (Batch 8 Item 6)

The native runtime embeds open62541 0.12.1, using its real data-source
callbacks and UA binary protocol; no external OPC gateway or web server.
All services disabled by default. Launch a local simulation:

    softplc-runtime.exe motor.softplc.json --opcua-port 4840 --hmi-port 8080 --ua-write-inputs true

Connect a UA client to opc.tcp://127.0.0.1:4840 and resolve namespace URI
urn:robokks:softplc:tags via NamespaceArray. Browse Objects / PLC. Stable
string node identifiers are tag:<exact PLC tag name>, e.g. tag:Start.
Open http://127.0.0.1:8080/ in a local browser. HMI polls /api/tags every
500 ms; CPU state, cycles, snapshot age, search and typed values.
Int64/UInt64 use a separate exact display string to avoid JavaScript
integer precision loss. No external JS/CSS/CDN or browser writes.

PLC BOOL, INT, DINT, LINT, REAL, LREAL, STRING map to UA Boolean, Int16,
Int32, Int64, Float, Double, String. SINT/BYTE/ULINT map to SByte/Byte/UInt64;
TIME maps to Int64 milliseconds. All declared scalar tags appear, bounded
to 100000; tag names must be NUL-free and <=1024 bytes. Invalid type, arrays,
nonfinite floats and invalid/oversize strings rejected.

The initial implementation is local-only, anonymous SecurityPolicy None.
No exposed remote endpoint, TLS/cert management, authentication or role
authorization yet; do not proxy these endpoints onto an untrusted network.
With explicit --ua-write-inputs true only simulated Input-area tags in RUN
are writable. No direct Q/M/DB/Local forcing. Connected mode (--io)
is read-only; a write opt-in there is rejected to protect input ownership.
No automatic RUN/STOP command from HMI. All write requests use a bounded
128-entry queue with one-second deadline, acknowledgement after input
application (not after program execution); scan thread never waits for
a network lock. Snapshot refresh after scans, stale after 2s. Slow scan
periods may time out or show stale data; no hard real-time guarantee.
No browser write route, loopback Host check, bounded header reads/timeouts,
no cross-origin permission, safe textContent rendering and CSP.

Services run on separate threads, joined on orderly CLI shutdown; worker
failure stops CLI runtime. Native Studio/DLL do not yet expose a service
configuration/lifecycle API; they continue existing operation. Windows
build needs CMake, C compiler, libclang on CI, but runtime package is intended
to remain self-contained (existing PE dependency audit must pass).
Third-party library MPL-2.0 and open62541 licenses apply; review notices
before redistribution. Independent asyncua test runs against actual Linux
release EXE and packaged Windows EXE; tests namespace browse, typed reads
and writes, actual motor logic, wrong type/oversized string/output rejection,
HTTP HTML and live data and Host check. Physical/remote HMI qualification
and production security remain outstanding.

HTTP method policy: valid non-GET requests receive 403 Forbidden, including
POST attempts targeting simulated inputs or physical outputs. Non-local Host
headers are also rejected with 403. The independent smoke test parses the
complete HTTP response across TCP segments and verifies that attempted
writes leave the original PLC values unchanged.

HTTP rejection delivery: consume up to 8192 declared body bytes with a
one-second body deadline before returning the method/Host rejection. The
body is discarded, never applied to PLC memory. Duplicate/invalid lengths,
unsupported Transfer-Encoding/Expect, oversized or incomplete bodies are
rejected. Explicit write-side TCP shutdown follows the response to avoid
losing the rejection on normal close. Regression exercises both combined
and separately transmitted POST headers/body on Linux and Windows.

Accepted HMI sockets explicitly switch to blocking mode with bounded read
and write timeouts, independently of the nonblocking listener. This avoids
Winsock inherited nonblocking mode and premature close before request data
arrives. Header reads use a one-second total deadline, and connection I/O
errors are logged with OS error codes. Regression repeatedly checks strict
403 status/body for both immediate and delayed fragmented GET headers;
no socket abort is counted as success.
