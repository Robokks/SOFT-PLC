# SOFT PLC portable runtime and LabVIEW DLL (ABI 1.0)

Windows x64 package: softplc-runtime.exe, softplc_host.dll, softplc_host.h,
motor.softplc.json, dependency-report.json, this README. Headless artifacts
are built with MSVC static CRT and verified by inspecting actual PE normal
and delay imports. Windows 10/11 OS libraries are required; no Python,
Node, compiler, or Visual Studio installation is required on the target.
Python is used only in CI. Native Studio remains a separate artifact.

## Standalone executable
Extract the ZIP to one folder. Open PowerShell there:
```powershell
.\softplc-runtime.exe .\motor.softplc.json --scans 100 --input Start=TRUE --input Speed=1200
```
Without --scans (or 0) the paced CPU runs until Ctrl+C. It prints final
diagnostics and tag snapshot before masking outputs at STOP. Optional
--core N selects an allowed CPU core. Input assignments are initial values,
not a live command channel. Load the same version-1 project JSON as Studio.
Vendor import descriptors refer to external exported XML/ZIP/CSV files.
No GUI or physical I/O in this headless build: VirtualIo/host input only.
Network drivers exist in core but aren't configured by this deployment API.

## LabVIEW 64-bit Call Library Function Node
Select softplc_host.dll and C calling convention (cdecl). Return type I32
except ABI version U32. Handle U64 by value, not pointer-sized LabVIEW refnum.
For path/name/value strings use String to Byte Array and Array Data Pointer
(U8, 1D), length U32 by value excluding terminating NUL. Numeric scalar
out parameters use Pointer to Value; input numbers use Value. Output text
buffers must be preallocated U8 arrays, with capacity U32 by value and
needed U32 pointer. Read exact needed-1 bytes and Byte Array to String.
Use the provided header as authority; no LabVIEW array/string handles,
no callbacks, no allocator ownership transfer.

Sequence: abi_version (0x00010000), create(path,len,&handle), start(handle),
loop: write_i64(handle,"Start",5,1), write_f64(handle,"Speed",5,1200.0),
scan(handle), read_i64(handle,"Motor",5,&motor), read_f64(handle,
"ActualSpeed",11,&speed). Use a timed loop at configured period or faster.
scan is nonblocking relative to release wait: 1 means not due, 0 executed.
Do not interpret 1 as a fault. Actual VM execution is synchronous and
bounded by existing instruction/watchdog checks, not hard realtime.
step only in STOP, output image masked. stop then reset, destroy on exit,
including error paths. Do not unload DLL with live handles or active calls.

All calls serialize via one registry lock (up to 16 independent handles);
no parallel scan guarantee. Never use a stale handle. Only Input tags can
be written, no direct output forcing. I64 API accepts BOOL (0/1), BYTE,
SINT/INT/DINT/LINT/TIME (ms); F64 API accepts REAL/LREAL; ULINT and STRING
use JSON APIs. Batch writes accept JSON array of [name,value] pairs;
duplicate aliases or invalid/non-input values reject entire batch.
Snapshot JSON reads all tags; individual reads by name or resolved address.
For text output call with capacity zero and null buffer to obtain needed
(includes NUL), then allocate and retry; if changed concurrently, repeat.
Use numeric functions in fast loops, JSON snapshots at slower rates.

Return codes: 0 success, 1 not due, 2 buffer too small, -1 invalid argument
or handle, -2 runtime/compiler error, -3 panic/poisoned registry (stop using
instance, reload process). State STOP=0 RUN=1 FAULT=2. Last error is per
calling OS thread and only meaningful after a failure; LabVIEW can migrate
threads, so use same-thread calls when retrieving it, or use diagnostics
JSON for the latched CPU fault. Do not call with invalid native pointers:
the C ABI cannot validate arbitrary foreign memory. All arrays must
remain valid for the entire call and not overlap. ABI tests run against
actual compiled DLL via ctypes; actual LabVIEW CLFN execution and physical
Windows target validation remain required. Unsigned package, no claim of
safety PLC certification or production readiness.

## Connected I/O (additive ABI v1)
Use softplc_create_connected(project_path,project_len,io_path,io_len,
allow_external,&handle) in place of create; all lengths are UTF-8 bytes,
allow_external is U32 0 for loopback only or 1 for explicitly permitted
non-loopback/serial I/O. Workers start in STOP. Connected mode rejects host
input writes and STEP; use mapped protocol inputs and standard scan/read
functions. Diagnostics JSON includes endpoints and mailbox freshness, not
remote readiness. STOP masks local outputs; remote zero is best effort and
requires an independent watchdog. Destroy joins workers, which can block
for configured timeouts; call outside the timed scan loop. See connected-
runtime.md for mappings and TLS setup. Offline create remains unchanged.
