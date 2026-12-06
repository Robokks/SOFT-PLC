# SOFT PLC deployment and commissioning guide

## 1. Scope and target hardware

SOFT PLC is a native x64 software PLC. This guide covers the portable
headless runtime and LabVIEW DLL, not a certified safety PLC. The Windows
package is built and tested on Windows Server 2022 x64 and the same
workspace on Ubuntu 24.04. Windows 10/11 x64 are deployment targets;
actual customer Windows desktop builds and physical hardware still need
acceptance testing. Use a supported, security-patched OS (prefer Windows
11; Windows 10 requires a supported servicing/ESU arrangement).

| Resource | Planning minimum (not a measured guarantee) | Recommended |
|---|---|---|
| CPU | x64, 2 logical cores | 4+ logical cores, reserve capacity for I/O and HMI |
| RAM | 4 GB headless runtime | 8 GB runtime + Studio; 16 GB Studio + HMI and other tools |
| Disk | 1 GB free for package, project and basic logs | SSD, 10 GB+ free plus application log/retain budget |
| Network | Loopback for local simulation | Dedicated industrial Ethernet as required by configured I/O |
| GPU | None for headless runtime | Studio requires a working supported graphics driver |

These are conservative provisioning recommendations, not proven minimum
requirements for arbitrary programs. Use the release benchmark and the
actual workload to size scan period, memory and disk. The small CI soak
fixture enforces a 256 MiB process RSS cap and 32 MiB growth cap; these
are regression budgets, not universal minimum RAM or performance promises.

## 2. Install and verify the package

Download the successful workflow artifact softplc-windows-x64-portable
from the rust/soft-plc-runtime branch and extract the ZIP to a local folder.
It includes softplc-runtime.exe, softplc_host.dll, softplc_host.h,
motor.softplc.json, loopback.io.json, dependency-report.json and docs.
The native Studio is a separate Windows artifact.

The portable headless EXE and DLL are built with MSVC static CRT
(-C target-feature=+crt-static). CI checks normal and delay-load PE imports
and rejects unbundled VC runtime dependencies. The validated portable
package does not require a separate VC++ Redistributable, Python, Node.js,
Rust, CMake, LLVM, Visual Studio or an OPC UA gateway on the target.
This statement does not cover unrelated Studio/LabVIEW/driver dependencies.
If a locally rebuilt package uses dynamic CRT, install the appropriate
Microsoft Visual C++ x64 Redistributable based on its actual import report.
Never download DLLs from untrusted sites. The package is unsigned; verify
the recorded SHA-256 hashes against the trusted CI artifact before install.

Open PowerShell in the extracted folder:

    Get-FileHash .\softplc-runtime.exe -Algorithm SHA256
    Get-FileHash .\softplc_host.dll -Algorithm SHA256
    Get-Content .\dependency-report.json
    .\softplc-runtime.exe --version

Expected version line:

    SOFT PLC runtime ABI 1.0

Use a dedicated non-admin account with read access to project/import files
and write access to the dedicated log/checkpoint directory. Keep the
configuration and retain files protected from unauthorized modification.
Do not make the package a Windows service without validating service
lifecycle, stop signals, permissions and recovery on the target.

## 3. Startup and shutdown

First verify the sample in offline simulation (no physical I/O):

    .\softplc-runtime.exe .\motor.softplc.json --scans 100 --input Start=TRUE --input Speed=1200

A successful run exits 0 and prints one JSON object on stdout. The final
pre-STOP image contains diagnostics.state=1 (RUN), fault=null, cycles=100,
tags.Motor=true and tags.ActualSpeed=1200. Timing values vary by system.
No output is physically connected in this mode.

For continuous operation with local supervisory services:

    .\softplc-runtime.exe .\motor.softplc.json --opcua-port 4840 --hmi-port 8080

Add --ua-write-inputs true only for a deliberate offline simulation test.
Both servers are disabled by default. Without --scans (or with 0) the
program runs until Ctrl+C. In the same terminal healthy service startup
currently prints on stderr (namespace index can vary):

    OPC UA opc.tcp://127.0.0.1:4840 namespace Some(2)
    HMI http://127.0.0.1:8080/

These endpoint lines indicate configured services, not proof of a running
CPU or successfully bound OPC UA socket. Confirm actual client connectivity
and the HMI RUN state with a progressing scan count. There is no per-scan
console message or persistent log file by default. To capture logs:

    .\softplc-runtime.exe .\motor.softplc.json --opcua-port 4840 --hmi-port 8080 1>runtime-summary.json 2>runtime.log

The stdout summary is written on normal exit (before outputs are masked);
stderr contains endpoint and error messages. Monitor exit code and latched
fault diagnostics; do not infer machine safety from a pre-STOP image.

The runtime loads and validates the project, compiles the memory and
scheduler, initializes safe outputs, restores retained data if configured,
applies offline input overrides, prepares optional I/O/supervisory workers,
and executes startup OBs before entering RUN. Each scan reads inputs,
executes logic, writes outputs, checkpoints retained data and publishes
a supervisory snapshot. On STOP, physical output commands are masked;
connected I/O shutdown is best-effort. Press Ctrl+C for orderly shutdown
and verify the process exits and actual machinery is safe.

State codes: STOP=0, RUN=1, FAULT=2. A latched fault requires reset in STOP
or a corrected fresh runtime process. Watchdog time includes synchronous
logic, I/O and retained-data disk writes; it is checked at execution
boundaries, not an independent hardware watchdog that can preempt blocked
OS operations. A watchdog, runtime logic, I/O or persistence failure
faults the CPU and attempts safe output delivery. Worker failures cause
CLI shutdown. Missed releases are coalesced, not replayed in a catch-up
burst. Diagnose overruns, missed_releases, scan_max_ns and jitter_max_ns.
The sample uses a 10 ms period and 100 ms watchdog; qualify timing for the
actual workload and operating system. Windows/Linux are not hard-real-time
safety controllers. External E-stop, safety relays/PLC and independent
device watchdogs are mandatory wherever required by risk assessment.

## 4. OPC UA connectivity verification

Start the runtime with the local command above. In an OPC UA client such
as UaExpert, add the following endpoint:

    opc.tcp://127.0.0.1:4840

Select SecurityPolicy None / anonymous for this local development server.
Read NamespaceArray and locate URI urn:robokks:softplc:tags (resolve the
index dynamically). Browse Objects / PLC. The stable string NodeIds
are tag:Start, tag:Motor, tag:Speed and tag:ActualSpeed in that namespace.
Read the nodes, verify types and changing values. Use an explicit offline
--ua-write-inputs true start to test writing Boolean Start and REAL Speed;
Motor and ActualSpeed should follow logic after a completed scan. Attempt
to write Motor: it must be rejected. Set Stop true to verify Motor clears.
Writes are only permitted to simulated input tags in RUN. Connected mode
is read-only. This service binds loopback only, with no remote TLS,
authentication or role authorization. Do not expose it to a plant network
through a proxy or port-forward. Studio and DLL do not yet expose their own
supervisory service lifecycle API.

## 5. HMI HTTP verification

Open http://127.0.0.1:8080/ in a local browser. Confirm CPU RUN, completed
scans increasing, snapshot age and live tag values. The page polls every
500 ms. The API is read-only:

    Invoke-RestMethod http://127.0.0.1:8080/api/tags | ConvertTo-Json -Depth 5

A healthy response has state "Run", increasing cycles, age_ms below 2000,
and a tags array. If snapshots become stale, the API returns 503 and the
page shows disconnected/stale data. HTTP POST/PUT/PATCH/DELETE are rejected
with 403 for valid requests within the bounded body limit, even with UA
input writes enabled. Unknown GET endpoints return 404. The browser is
monitoring only, not an operator safety interface.

## 6. Retention, recovery and backups

Retention is opt-in via retain_path and retain-qualified marker/DB/FB
fields or explicit retain_tags. Use an existing local directory and an
absolute base path in deployment. Every successful scan synchronously
writes a checksummed alternating checkpoint (base.0 / base.1); base.lock
prevents concurrent ownership. Use the same project and schema on restart.
A valid older generation is recovered if the latest is corrupt; both
invalid or project/schema mismatches reject startup rather than silently
resetting. Nonretained values start from their declared initial values.
Physical inputs/outputs and hidden VM timer/counter/SFC state are not
retained. Startup OBs may deliberately overwrite restored values.
Archive both slots with the exact project after an orderly stop.
Do not remove the lock file during operation. To intentionally cold-start,
stop/destroy, archive both slots, then use a new checkpoint base.
Per-scan fsync can increase latency, missed releases and SSD wear; measure
before selecting a fast cycle time. Windows directory-level durability is
not guaranteed. Test real storage and power interruptions separately.

## 7. LabVIEW and physical I/O commissioning

See README.md in the package (repository docs/labview-deployment.md) and
connected-runtime.md for cdecl ABI, error codes and connected mapping
configuration. The connected runtime can be started with --io CONFIG.json.
Use explicit --allow-external true only after reviewing real endpoints,
ownership, leases, protocol failure policy, safe state and independent
hardware interlocks. Never attach test fixtures to energized equipment.
Review all imported project compatibility limits in docs/batch8.md before
using real Siemens/Mitsubishi exports. Verify LabVIEW x64 CLFN execution
on the target; CI uses ctypes, not LabVIEW itself.

## 8. Qualification gate and remaining site acceptance

The CI matrix retains all existing workspace tests, release builds,
standalone feature checks, timing benchmarks, accelerated 100000-scan and
5-second paced endurance, native GUI smoke, independent UA/HMI smoke, C ABI
and Windows static-CRT portable packaging/dependency checks. The added
production supervisory endurance step runs the actual release EXE
(packaged EXE on Windows), with a 20 ms scan, 1000 ms watchdog, 3600 scans,
two retained variables, continuous UA reads and HTTP polling, and process
RSS sampling. At least 60 seconds of observed live service and at least 60
successful probes are required; scan count must progress, no stale snapshot,
panic, crash or unexpected fault is accepted. Bounded RSS (256 MiB peak,
32 MiB post-warmup growth) and latency checks apply to the test fixture.
Then a fresh process using the same checkpoints verifies the final retained
count/DB flag and reset of nonretained variables, plus restore generation.
A JSON report artifact records executable SHA-256, OS, samples, memory,
latency, scan diagnostics and restart evidence, including failures when
available. Reported performance applies only to the measured CI run.

This is a 60+ second integrated CI qualification gate, not full industrial
production certification. Before deployment, run an extended 1/8/24/72-hour
soak on the actual Windows 10/11 x64 target with representative tag counts,
network links, retention settings and load; validate recovery from power
failure, cable disconnect, watchdog fault, storage full, multiple clients
and safe shutdown. Establish accepted latency/jitter/overrun, memory, disk
wear, backup and recovery limits with the equipment owner. Physical
hardware safety, vendor compatibility, cybersecurity approval, Windows
desktop acceptance and longer endurance are not established by CI alone.
