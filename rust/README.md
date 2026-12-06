# Rust migration
Milestone 1 ports typed tags, address lookup, output masking, big-endian image snapshots, atomic input batches, a synchronous scan cycle, RUN/STOP/FAULT/RESET, single scan and timing diagnostics.

Milestone 2 adds startup/main/cyclic OB definitions, priority-ordered scan-boundary dispatch, fixed-phase releases, missed-release coalescing, per-OB timing/watchdog diagnostics, and main-only single stepping. The outer tick must be no slower than the shortest OB period. Network-checkpoint preemption is pending.

Milestone 3 initial block engine adds typed FB/FC interfaces, explicit FB instance DB allocation, independent persistent instance state, fresh FC outputs/temps, named input/output binding, and typed access to declared DB addresses. Invalid declarations and failed callback calls do not commit partial instance updates. Bodies are trusted Rust callbacks, not yet compiled PLC networks. Bounded byte-range DB aliases now share declared field values, including packed BOOLs and partial big-endian writes. Invalid raw writes are atomic; gaps read zero and cannot store nonzero values. Instance schema/address checks reject mismatched block handles. Unrestricted raw memory, nested FB calls, VAR_IN_OUT, real-time allocation optimization, and native ABI parity remain pending. Current memory staging clones the tag store during instance creation; this is a configuration-time operation.

Milestone 4 initial instruction library adds allocation-free scan-driven TON, TOF, TP, TONR, CTU, CTD, CTUD, rising/falling edge detection and SR/RS latches. TON/TOF/CTU/CTD preserve legacy ST behavior for nonnegative timing (including TON first-scan elapsed credit, TOF retained ET, CTU/CTD reset edge behavior). TP/TONR/CTUD semantics are explicit extensions, not proven Siemens or Mitsubishi parity. Timers use signed milliseconds and reject negative inputs. State is owned per Rust instance; DB/VM binding and automatic instance reset are pending. Checked scalar operations now cover ADD/SUB/MUL/DIV/MOD, comparison, MIN/MAX/LIMIT, ABS/SQRT, explicit numeric conversion (truncate or nearest-even), bit logic and logical shifts/rotates, NORM and SCALE. Mixed types require explicit conversion. Integer overflow, zero divisors, nonfinite results and invalid ranges return errors rather than silently wrap. Numeric conversions use project TIME milliseconds; floating conversions can lose precision. Vendor status words, arrays, MOVE_BLK, PID and compiler/VM integration remain pending. These are library functions, not yet importable executable PLC networks.

Run `cargo test --workspace`. Remaining work includes cooperative checkpoints, PLC instructions, parsers, native DLL loading, communication adapters, Studio integration and parity tests. Siemens and Mitsubishi importers follow engine parity. Customer project exports are not included. No hard real-time or safety PLC guarantees; physical equipment requires independent safeguards.

Control extensions add parallel PID with derivative on measurement and conditional integration, asymmetric rate limiting, and bounded fixed-slice MOVE_BLK/FILL helpers. PID/ramp use seconds, not TIME milliseconds. These are standalone primitives; typed PLC array declarations, VM binding, vendor PID semantics and bumpless manual/auto transfer are not implemented.

Milestone 5 initial common register IR validates scalar register types, tag references and jump targets before execution. It supports load/store, copy, arithmetic, comparison, bit logic, conditional/unconditional branches and HALT. Registers reset each scan; instruction budget bounds loops. Successful scalar execution uses preallocated registers. Runtime faults mask outputs; earlier marker/DB stores are not rolled back. No text/XML frontend, timer/FB binding, STRING registers, input write restrictions or vendor status-word semantics yet. IR is not a complete LAD/SCL/STL compiler.

VM timer integration: TON/TOF/TP have preallocated per-VM state, explicit elapsed milliseconds and reset support. A timer may execute at most once per scan; repeated calls fault to avoid double-crediting elapsed time. Skipped calls do not accumulate time. The legacy scan() API supplies zero elapsed time; runtime Program execution supplies actual elapsed time. VM stores reject input-area and System.CycleTime writes at construction and execution. Timer DB exposure, counter integration and vendor-specific behavior remain pending. Faults do not roll back earlier state or marker writes.

VM stateful integration adds TONR, CTU/CTD/CTUD, rising/falling edge and SR/RS instructions with preallocated typed instances, reset support and one call per instance per scan. The existing timer constructor remains compatible. Instance DB exposure, vendor parity and text frontends remain pending. Earlier writes/state are not rolled back on fault.

Initial ST/SCL statement-body compiler (`st::compile`) lowers assignments, typed scalar references, numeric and Boolean literals, arithmetic/comparison/bit expressions and IF/ELSIF/ELSE into the bounded shared VM. Keywords are case-insensitive; existing tag names match exactly. Untyped integers are DINT and decimal literals LREAL; use BYTE#/INT#/DINT#/REAL#/LREAL# for explicit numeric types. Eager Boolean evaluation, no implicit coercion, source/token/register/code/nesting limits, and VM validation before execution. Declarations, loops, function/block calls, TIME literals, vendor syntax, quoted identifiers and full IEC conformance remain pending. No LAD/STL frontend yet.

Legacy C++ text compatibility extension: WHILE/DO/END_WHILE executes via actual VM branches and re-evaluates the condition each iteration; the per-scan instruction budget bounds runaway execution. RUNG condition => coil, SET coil, RESET coil; evaluates once, applies coils in source order, and preserves latches when unpowered, matching the reference C++ execRung. Optional trailing semicolons after IF/WHILE match the reference parser. Tests exercise actual compiled scans and Runtime fault/output masking using virtual I/O. This is a legacy textual rung frontend, not a graphical LAD or TIA FlgNet importer. FOR, REPEAT, CASE, declarations and FB/FC calls remain pending. No physical I/O or full reference differential comparison has been performed.

Compiled standard FB calls: `st::compile_with_instances(source, memory, budget, &[("T1", FbKind::Ton)])` binds explicit project-supplied named instances to persistent VM state. Supports TON/TOF/TP/TONR/CTU/CTD/CTUD/R_TRIG/F_TRIG/SR/RS using named input `:=` and output `=>` pins; all inputs required, optional outputs, strict types, duplicate bindings and aliases rejected. TIME literals support single nonnegative integral ms/s/m/h/d units. Example `T1(IN := Start, PT := T#100ms, Q => Motor);`. State survives scans and resets with VM; one call per instance per scan, skipped time not credited. These are actual standard FB VM calls, not arbitrary user-defined FB/FC bodies. No inline VAR declarations, instance DB field reads, retained unbound inputs, nested custom calls or full vendor compatibility yet. Pin names for extensions are project-defined. Tests use deterministic elapsed times and real compiled VM execution; not physical I/O.

ST/SCL REPEAT/UNTIL/END_REPEAT and EXIT now lower to VM jumps. REPEAT runs its body at least once, conditions are re-evaluated each iteration, nested EXIT targets the innermost WHILE/REPEAT, and invalid EXIT or non-BOOL conditions are rejected. The existing scan instruction budget bounds runaway loops. FOR/CASE and arbitrary FB/FC compilation remain outstanding.

ST/SCL control flow extension: FOR with writable DINT control variable, inclusive bounds evaluated once before initialization, nonzero signed literal BY step (default +1), ascending/descending loops and nested EXIT; assignments to the control tag within the body are rejected. Checked increments fault on overflow; normal termination leaves the control tag at the first out-of-range value. CASE uses DINT selector evaluated once, disjoint signed DINT labels (comma lists), optional ELSE and no fallthrough; label ranges and typed labels are rejected. Both lower to actual bounded VM instructions. Tests cover nested execution, dynamic bound snapshot, invalid source, overflow and instruction budget. These semantics are documented project choices, not full vendor parity.

CASE inclusive signed DINT ranges (`-5..-1`, `1..10`) compile to comparisons, not expanded label lists; disjoint interval validation rejects reversed/overlapping ranges. `st::compile_project` parses user FUNCTION_BLOCK/FUNCTION scalar declarations, VAR_INPUT/VAR_OUTPUT/VAR/VAR_TEMP, literal initializers and bodies, allocates FB DB fields via existing Definition::instantiate, uses local scratch tags for temps and FC, and inlines typed bodies with named bindings into the same bounded VM. FB unbound inputs retain values; FC inputs required; FC fields and FB temps reset each call. Nested named calls supported with depth/recursion limits, and supplied bodies validated even when not called. Compilation stages memory atomically. FB DB byte aliases use the existing Memory representation; layout is sequential, BOOL occupies one byte bit zero, not vendor-optimized layout. Function results may be mapped by named output, not expression calls. No VAR_IN_OUT, arrays/UDTs, vendor explicit offsets, lexical nested instance declarations, standard FB DB exposure or runtime block-fault rollback yet. Inlining can grow code, bounded by existing VM limits. Tests cover real compiled execution and DB raw writes.

Graphical LAD initial graph compiler: topologically ordered rail/contact/join nodes represent series and parallel power paths; normal, negated, set and reset coils lower to typed shared VM operations. Networks execute in order; contacts are sampled before coils within each network. Forward/cyclic edges and invalid types are rejected. No graphical editor, vendor XML importer, function boxes, edge contacts or mixed-language linking yet. Tests exercise all eight combinations of a series/parallel circuit and latch priority.

Compiled OB scheduling: Task::compiled owns a VM; cooperative checkpoints before instructions dispatch due higher-priority cyclic OBs, prevent active-task reentry, enforce active ancestor watchdog deadlines, and restore System.CycleTime. Startup and STOP single-step do not preempt. RESET resets compiled VM state. Runtime rejects an outer tick slower than shortest configured periodic OB. Trusted callback tasks remain nonpreemptible and own their reset semantics. Cooperative timing is not OS hard real-time and full native C++ parity still requires differential tests.

Native bounded process images: one latest input/output slot per link, try_lock only in scan, generation invalidation on RUN/STOP, DB output masking, typed input validation, fault/zero/hold lease policy and up to eight links with exclusive input ownership. Native Modbus TCP client supports grouped contiguous holding/input registers (FC03/04/16), U16/I16/I32/F32, word order, bounded deadlines and exact response validation. Rtu transport implements CRC/unit/frame validation and quiet gap with a shared round-robin multiunit worker, but still needs a real OS serial adapter. Worker owns transport outside scan; one initial disabled exchange before enabling outputs. No coil/discrete, application handshake, Modbus server or TCP/UDP/gRPC JSON parity yet; no physical serial test. The wire tests use real TCP sockets and an injected RTU byte transport. No guarantee of delivery of in-flight outputs at STOP.

Native RTU OS adapter (`serial::SerialWire`) now uses the Rust serialport crate with no libudev default feature, configures 8-bit serial/parity/stop bits, bounds reads and writes by the request deadline, validates unit/function and response lengths, and uses the existing CRC/gap and multiunit Bus scheduler. Unix integration test uses real OS PTYs with two unit IDs; Windows compiles adapter and validates configuration but physical COM/RS485 commissioning is not performed. Automatic direction adapters are required; software RTS remains unsupported. No extra Python or compiler is needed at runtime for this module.

Process-image watchdog hardening: worker output reads mask stale scan images after the configured link lease, including mapped DB values; STOP/RESET safe publications invalidate previous epochs even when already disabled. FAULT policy retains notification of a failed exchange across subsequent successful mailbox overwrites until the scan observes it. This is a host-side freshness check, not a substitute for device output watchdogs.

Native Modbus client bit mappings: Coil/Discrete and BOOL support FC01/02 packed LSB-first reads, FC05 single coil writes and FC15 contiguous multiple coil writes. Bit batches honor 2000/1968 limits and reject writes to discrete inputs; BOOL holding registers accept 0/1 only. TCP loopback exercises all four functions with disabled first exchange and enabled next exchange. Same PDUs run over RTU.

Native Modbus slave: mapped FC01/02/03/04/05/06/15/16 with complete typed fields, input batch validation, exception responses, single writer lease per link, bounded TCP clients, RTU CRC/unit validation and native OS serial worker. Generation changes clear staged inputs and ownership; STOP masks output image. Broadcast RTU writes intentionally ignored. Server acknowledges acceptance into the bounded mailbox, not completion of a scan. Per-tag multiple writer leases, application handshake, idle-server fault policy parity and physical serial validation remain open. Tests use native TCP and Unix PTY.

Scheduler differential fixture runs actual C++ Studio runtime and Rust Runtime against equivalent SCL tasks in CI, comparing main-only STEP, startup sequence, cyclic release, STOP masking and RESET. Reference uses source order for startup and stable same-priority periodic ordering; Rust now preserves these and uses configured period for first startup cycle time. Existing Rust and C++ standalone scheduler tests cover additional preemption/watchdog scenarios but a full cross-engine differential matrix for timing, missed releases, faults and nested interruptions remains outstanding.

Native version-1 JSON TCP and UDP client/server workers (`json_io`): four-byte BE TCP framing, bounded UDP datagrams/retries, typed channels, initial disabled exchange, sequence/ACK checking, duplicate reply cache, bounded peer and connection counts, generation checks, single writer lease and mailbox integration. Real socket tests cover both directions and STOP masking. Single writer ownership is whole-image rather than per-tag; strict duplicate JSON-key rejection and cross-language wire tests remain outstanding. No TLS/authentication for these transports.

Native gRPC client/server now uses tonic and a vendored build-time protoc, with the existing `/softplc.io.v1.IO/Exchange` method and wire-equivalent BytesValue protobuf. Unary calls share the TCP/UDP JSON handshake and bounded process-image queues; deadlines, message bounds and active RPC limit are configured. Native localhost roundtrip exercises disabled/enable/STOP behavior. Plaintext only in this increment; TLS, mTLS, connection-level admission and Python-to-Rust wire conformance remain to verify. Runtime deployment needs no protoc/Python/compiler.

Scheduler differential suite extended to repeat RUN after STOP, actual higher-priority cyclic preemption of a looping SCL main OB, division-by-zero fault, watchdog fault, output masking, restart rejection and RESET recovery. Cross-engine tests compare observable invariants rather than wall-clock counts. Full timing/coalescing distribution and nested-interrupt stress comparisons remain separate acceptance work.

Optional Modbus application handshake uses configurable distinct request/ACK/ready holding registers, nonzero wrapping 16-bit sequence, per-peer bounded staging and latched output snapshot, duplicate ACK without reapplying, exception NAK, configurable attempt timeout and up to five request retries. Expired sessions and generation changes discard staging and ACK. A reconnect may require a fresh exchange after lease expiry; ACK confirms mailbox acceptance, not physical actuation. Modbus and JSON servers now lease individual mapped input tags; conflicts reject whole transaction; expiry zeroes only expired tags and republishes coherent image. Separate links still cannot share mapped input tags. Tests cover TCP and Unix RTU handshake and disjoint writers.

Extended Modbus codecs: signed INT8 uses sign-extended 16-bit register, UINT8 zero-extended, INT64/LINT and UINT64/ULINT exact native memory variants, FLOAT64/LREAL, unsigned packed BCD16/BCD32 using DINT, and fixed-width UTF-8 STRING (1..123 registers, zero padding, no embedded NUL). Low-word-first reverses all 16-bit words, never the bytes within a word; STRING is high-byte-first only. All use mapped TCP/RTU client/server. New integer memory types are not yet supported in all SCL arithmetic/conversion instructions. STRING mailbox copies allocate bounded storage (max 254 bytes); numeric mappings retain fixed scalar size.

Native gRPC security: opt-in GrpcServer::secure and GrpcClient::secure configure PEM identity, explicit trust CA and hostname verification, optional required client certificate validation via client CA, and optional bearer metadata checked before exchange. Tokens require 16..512 visible ASCII characters and are marked sensitive; token authentication is only exposed with TLS. Plaintext constructors remain for isolated legacy links. Tests generate ephemeral CA/server/client certificates and exercise valid TLS, wrong hostname/CA, missing/wrong bearer, and missing/untrusted mTLS identity. Certificate provisioning/rotation, authorization by certificate subject, and deployment secrets management are outside this API.

Lease expiry now follows the existing link failure policy: ZERO clears only expired owned tags, HOLD retains their values while releasing ownership, FAULT notifies the scan through its latched failure path. Runtime FAULT is propagated atomically to workers: Modbus ready register and JSON ready flag report not ready, writes are rejected, and worker output snapshots are masked; RESET clears fault state. No physical safety certification.

Batch 6 LAD: graphical JSON branch/coil parser (legacy Studio simple branches and nested series/parallel groups) lowers actual typed contacts, normal/negated/set/reset coils, comparisons EQ/NE/LT/LE/GT/GE, gated math ADD/SUB/MUL/DIV/MOD, TON/TOF/TP, CTU/CTD, SR/RS and rising/falling edges into the common VM. Stateful node identity is its graph position; timers/counters evaluate on unpowered scans as well. Math writes only when enabled. Scheduler Task::compiled executes the result with checkpoint/watchdog/reset support. Nested graph parser bounds depth and rejects unknown fields; legacy arbitrary `calls` and vendor graphical XML are not accepted yet. No claim of full Siemens LAD compatibility.

Batch 6 STL/AWL: `stl::compile` and `compile_with_instances` lower text to the shared bounded VM, with runtime ACCU1/ACCU2 (typed scalar, not raw 32-bit reinterpretation), RLO/STA/first-check/OR/BR and condition-code state, nested boolean branches (7 levels), AND-before-OR groups, SET/RESET/normal coils, FP/FN edge memory, forward/backward labels and conditional/unconditional jumps. L/T, TAK/PUSH/POP, arithmetic and comparisons with I/D/R suffixes, generic arithmetic, MOD, ABS, SQR (square), SQRT, explicit conversions, word logic, NOP/BE and explicit named standard FB CALL pins. CALL emits ordinary shared timer/counter/edge/latch instructions, state retained across scans. Siemens status-word reference: https://docs.tia.siemens.cloud/r/en-us/v20/programming-basics/program-flow-control/status-word-for-s7-300-s7-400-s7-300-s7-400/basic-information-on-the-status-word-s7-300-s7-400 . Checked arithmetic faults rather than wrapping or continuing with OV/OS flags; strict typed operands, no raw accumulator bit reinterpretation, classic S5 timer/counter addressing, AR/indirect addressing, MCR, arbitrary CALL/UC/CC or full S7-400 four-accumulator emulation. Unsupported instructions rejected. Status behavior for supported instructions requires further hardware differential verification. Named IEC FB CALL uses SOFT-PLC project syntax, not native S7 CALL DB export syntax.

STL direct-address support resolves declared I/Q/M (E/A aliases), IB/IW/ID, QB/QW/QD, MB/MW/MD and DBn.DBX/DBB/DBW/DBD fields, optional percent and spaces. Operand width must match the declared memory field; quoted missing symbols do not fall back to address interpretation. Numeric conversions and typed negation enforce their source types. Tests cover actual address alias execution, I/D/R typed arithmetic, SQR separately, retained set/reset and both edge directions. No implicit reinterpretation of declared words or undeclared overlapping memory is allowed.

Batch 6 Mitsubishi IL: `mitsubishi_il::compile` lowers LD/LDI/AND/ANI/OR/ORI/OUT/SET/RST/PLS/PLF/MC/MCR/NOP/END to shared VM operations, with declared symbolic devices and strictly nested N0–N7 master control zones. Disabled zones force normal outputs off, preserve SET/RST state and suppress pulses. Pulse history follows gated power; native GX CPU behavior on MC re-enable needs hardware differential verification. No native GX project import, device radix mapping, timer/counter device instructions or arbitrary MCR unwinding is claimed. Unsupported syntax is rejected.

Batch 6 Item 3 expanded MELSEC IL: lexer supports newline instructions, comments, comma-separated operands and named/P-number labels; compiler validates device ranges (X/Y octal, M/S/T/C/D decimal, configured SM/SD 0..9999) and emits shared VM instructions. declare_device binds individual devices to disjoint process-image offsets; X/SM/SD read-only, Y in output image. Supports LD/LDI/LDP/LDF, AND/ANI/ANDP/ANDF, OR/ORI/ORP/ORF, OUT/SET/RST, PLS/PLF, MC/MCR N0..N7, MPS/MRD/MPP (11-level stack), NOP/END, CJ/SCJ, LD=/LD<>/LD</LD>/LD<=/LD>= with INT/DINT operands and K/H constants. SCJ delays jump until subsequent enabled execution; CJ immediate. Jumps cannot enter MC or stack regions; stateful op reentry within a scan faults. OUT Tn Kp uses nonretentive TON with configured per-device time base (default 100 ms); OUT Cn Kp uses saturating rising-edge counter, RST clears contact and state, optional Cn.CV DINT. Presets literal 1..32767. Not a full GX Works CPU emulator: no model-specific SM/SD behavior, native retentive/high-speed timers/counters or register-preset timer coil yet. Source references: Mitsubishi Q-series GX Works2 basic course SH-081123ENG, section 4.6 (CJ/SCJ). Tests use actual VM scans and scheduler.

### Batch 6 Item 4 — FBD

`fbd::compile_json(source, memory, budget)` accepts an array of networks with
`nodes` and directed `wires`. Each node has an ID and kind; each wire has
`from` and `to` endpoints with `node` and `pin`. For example:

```json
[{"language":"FBD","nodes":[
  {"id":"start","kind":"CONTACT","tag":"I0.0"},
  {"id":"stop","kind":"CONTACT","tag":"I0.1","nc":true},
  {"id":"and","kind":"AND"},
  {"id":"motor","kind":"COIL","tag":"Q0.0"}
],"wires":[
  {"from":{"node":"start","pin":"OUT"},"to":{"node":"and","pin":"IN1"}},
  {"from":{"node":"stop","pin":"OUT"},"to":{"node":"and","pin":"IN2"}},
  {"from":{"node":"and","pin":"OUT"},"to":{"node":"motor","pin":"IN"}}
]}]
```

The typed Rust graph API is also available. Pin conventions: READ/CONTACT/CONSTANT
produce OUT; WRITE/COIL consume IN; binary logic/math/comparison consume IN1/IN2
and produce OUT; NOT/CONVERT consume IN and produce OUT. TON/TOF use IN/PT and
Q/ET; CTU uses CU/R/PV, CTD uses CD/LD/PV, both return Q/CV; SR/RS use S/R and Q.
CONSTANT specifies type and value (TIME in milliseconds); CONVERT specifies to
and optional rounding (truncate or nearest_even). COIL modes normal, negated,
set, reset. Typed BOOL/BYTE/INT/DINT/REAL/LREAL/TIME conversion uses existing
checked scalar operations, with explicit conversions required between types.

Graph validation uses deterministic Kahn topological sorting with declaration
index as a tie-breaker; wires may fan out but each input must have exactly one
driver. Cycles, unknown pins/nodes, duplicate IDs, multiple same-network tag
writes, invalid types and read-only writes are rejected. Tag reads precede
network writes; subsequent networks see completed prior network writes.
Explicit tag feedback models scan-to-scan state, not combinational feedback.
Writes are not a cross-network transaction and a runtime fault may leave
earlier marker/DB writes committed. Timers, counters and latches use persistent
per-node shared VM instances, reset with the scheduler; no graph allocation or
sorting in the scan. Symbolic and declared I/Q/M/DB addresses share the STL
resolver. Supports the requested standard FBs plus XOR/MOD and contact/coil
modes. No arbitrary vendor FBD XML, user-defined FB call, implicit EN/ENO or
in-place wire feedback; those require additional compiler/import work.

### Batch 6 Item 5 — Sequential Function Control

`sfc::Chart::new` accepts typed steps, transitions and actions; initial
marking activates on construction/RESET. `Task::sequential(config,chart)`
integrates with OB dispatch, cooperative checkpoints, watchdog and recursive
reset. Actions may expose a BOOL status tag, execute a compiled LAD/ST/STL/IL/FBD
VM, or call a nested chart. Nested charts pause when disabled and resume from
their marking; CPU RESET resets the entire hierarchy. No automatic undo of
arbitrary action-body writes: use status outputs or explicit exit actions.
A scan executes qualifiers/actions for the current marking, evaluates
boolean or scan-driven TON guards, selects disjoint enabled transitions in
declaration order, and commits the new marking simultaneously. Successors
execute actions next scan; no same-scan transition cascades. Parallel
divergence/convergence uses multiple endpoints, alternatives use source order.
Already-active successors not consumed by the transition are rejected at
runtime by not firing (safe single-token marking). Active elapsed, last
duration, cumulative time and activation count are available per step.
N/S/R/P/L/D/SD/DS/SL supported: P is entry pulse; L/D use elapsed completed
scans; SD delay survives deactivation, DS cancels on exit, SL continues to
deadline after exit. Reset wins in its activation scan and cancels pending
timed stored requests. Shared action runs once per scan even if multiple
steps request it. Durations in integer milliseconds 1 ms..24 h, quantized
to scan boundaries. Limits: 4096 total chart items/endpoints/bindings, eight
nested levels. No allocation of chart traversal buffers during scans.
This is a typed chart API, not vendor SFC XML import or a claim of complete
IEC/vendor conformance. Status outputs represent the action phase, while
step state reflects the committed marking for the next scan.

### Batch 7 Item 1 — Mixed-language execution

`mixed::MixedProgram` owns a bounded ordered call tree. `Task::mixed(config,
program)` runs it within one OB invocation, with the same elapsed time and
watchdog/checkpoint callback across all leaves. `Body::compile` selects the
existing ST, LAD, STL, Mitsubishi IL or FBD compiler; `Body::Compiled` also
accepts preconfigured VMs with standard/user instances. `Body::Sequential`
runs an SFC chart, and `Body::Calls` nests ordered calls. Each leaf executes
synchronously, so later blocks immediately observe earlier shared-memory writes.
A normal runtime scan samples physical I/O once and publishes once, not once per
language. Higher-priority OBs can preempt at existing checkpoints.

`Call::fc` uses explicit local frame tags (Area::Local) reinitialized on entry;
`Call::fb` uses an existing unique instance DB and retains its memory and
owned VM state. `Ports` lists typed source/destination transfers, sampled
before batch writes. Input copies occur before the body, output copies only
after successful completion. Locals and scalar transfer buffers are allocated
during construction. CPU RESET clears all owned VM/chart state and diagnostics
recursively; Runtime also resets shared memory. A failed call aborts the rest of
the tree and reports the full call path to the OB/CPU fault handler. Earlier
marker/DB writes are not rolled back; physical output image is masked on fault.

The call tree is static, limited to 4096 calls/ports and 16 levels, without
recursion or shared dynamic instance reentry. Distinct FB call nodes must own
distinct DB numbers; FC local tags must be unique. This is explicit project-level
call composition, not yet cross-language CALL mnemonic resolution in vendor
source, automatic interface generation, or enforcement of local-only access
inside arbitrary compiled code. FC direct VM instances remain owned until CPU
RESET; use explicit nested FBs for persistent instance DB interfaces.
Tests cover all five Batch 6 languages, ST, typed nested FC/FB handoff, reset,
deterministic single-scan ordering and fault propagation.

### Batch 7 Item 2 — Siemens SimaticML importer

`tia::TiaProject::from_xml`, `add_xml`, `from_files`, and `from_zip`
parse TIA Portal Openness exported XML and ZIPs containing it. Raw .ap17/.ap18
project databases and binary-only archives are not XML; export via TIA
Openness first. Namespace versions are accepted by local element name.
DTD is disabled, file/archive limits are enforced, ZIP entries are read in
memory without extracting paths, and UTF-8 / BOM UTF-16 are supported.
Metadata covers OB/FC/FB/global DB/instance DB, symbolic tags/addresses,
block numbers, namespace, layout, instance relationship, interface sections,
nested members, vendor datatypes/start values/remanence, compile-unit language,
raw network XML, FlgNet access/part/wire graph and tokenized STL statements.
Unknown network bodies/types are retained for diagnosis.

`load_memory` strictly builds the shared memory image from all imported tags
and DBs. Unsupported datatypes, overlapping addresses and mismatches reject
loading; symbolic optimized DB fields are not assigned invented absolute
offsets. BOOL/BYTE/SINT/USINT/INT/DINT/LINT/ULINT/REAL/LREAL/TIME/STRING and
WORD/DWORD bit patterns are mapped. WORD and DWORD use signed INT/DINT
storage with identical bits, not unsigned arithmetic semantics. UINT/UDINT,
LTIME, arrays, UDTs and hardware/system types are retained as metadata but
not silently coerced. STRING max length is checked on initial import; runtime
storage uses the existing generic 254-byte limit. TIME is internal 64-bit ms;
raw Siemens TIME/STRING addressing is rejected. Retain metadata is not yet
mapped to warm-start persistence.

`compile_block(name, instance_db, &mut memory, budget)` produces a
MixedProgram from supported networks for use in Task::mixed, with staged
local declarations and an explicit matching instance DB for FBs.
Flgnets lower to the common typed FBD VM: series contacts (NO/NC),
terminal normal/set/reset/negated coils, AND/OR merges, and simple
unconditionally enabled arithmetic/comparison nodes. STL StatementList
tokens lower to the existing STL compiler; adjacent STL networks are combined.
Unknown instructions, conditional EN/ENO, arbitrary vendor CALL linking,
complex accesses, coil continuation, tokenized SCL, instance timers and
unsupported types are explicit errors. FC/FB call interfaces and OB task
periods remain caller-configured; compile_block is not a whole-project
automatic executable loader. Tests are synthetic Openness-shaped exports,
not private industrial project data. Reference: Siemens Openness export
documentation (https://docs.tia.siemens.cloud/r/en-us/v20/tia-portal-openness-api-for-automation-of-engineering-workflows/export/import/importing/exporting-data-of-a-plc-device/blocks/exporting-blocks).

### Batch 7 Item 3 — GX Works interchange
`gx::GxProject` imports IEC/PLCopen project XML (POUs, scalar interface/global
labels, direct device addresses, ST and IL text and basic graphical LD) and
GX Works2/3 English listed-ladder CSV (UTF-16 LE BOM or UTF-8, tab-delimited
quoted rows, step numbers, comments, operand continuations). Program name
is supplied from the export filename. Separate label CSV import and project
merge are transactional. Choose XyRadix explicitly: FX octal or Q/R hex;
the existing runtime canonical names are octal and retain the same numerical
bit positions. Current device bounds remain those of the existing IL engine,
not full Q/R CPU capacity. Address-backed labels resolve to one device image;
D/SD use INT/WORD bit storage, X/Y/M/S/T/C/SM use BOOL; T/C OUT presets in
listed IL use existing persistent timer/counter engine with configured base.
Scalar unbound variables use existing TiaType conversions. No unsigned
arithmetic parity or nonzero mapped-device initialization. Invalid devices
remain in source and fail strict compilation/loading rather than being
executed at another address. `load_memory` and `compile_program` expose
existing mixed scheduler integration. XML ladder supports NO/NC contacts,
parallel merges, terminal coils; unsupported graphical blocks and coil
continuation reject. Unsupported network bodies retained. Not a native
.gxw/.gx3 decoder or verified vendor XML roundtrip, no automatic POU linking,
FB instance creation or task schedule; IEC XML fixtures are synthetic.
Refs: Mitsubishi GX Works2 simple project operating manual section 6.16,
GX Works3 operating manual section 6.3 and IEC61131-10 XML import section.

GX follow-up: extract function return-type metadata; preserve jump labels even when they resemble hex devices, reject direct/aliased T/C graphical coils without presets, duplicate graphical coil destinations and ambiguous multi-coil feedback requiring rung ordering. Two additional regression cases cover these boundaries.
