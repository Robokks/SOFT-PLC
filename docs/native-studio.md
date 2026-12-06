# Native Engineering Studio — first integration increment

Run `cargo run -p softplc-studio --release`. Native eframe/egui 0.31.1 with
Glow/OpenGL, no browser, Python or Node runtime. Linux development needs X11
and OpenGL libraries. Windows target needs a working graphics driver; GPU
hardware is not assumed. Actual low-spec physical measurements remain pending.

Offline-only project explorer with editable OB timing/priority, ordered
networks, scalar tags and DB fields, ST/STL/IL text and LAD/FBD/SFC JSON
source, source-based network previews, new-file save/open, TIA XML/ZIP and GX
XML/CSV inspection and selected-block compile. Import uses the existing strict
vendor importers; no automatic whole-project linking. Native project version
1 is JSON and rejects unknown fields. Save uses create-new to avoid overwriting
existing files; use a new filename for each save. Imported source files remain
external, so moving them requires updating the path. All compilation uses the
existing real Rust compiler/OB scheduler. SFC JSON supports all qualifiers,
TON/Bool/Always guards, compiled action bodies and nested charts.

Build invalidates the old CPU on failure; no rebuild while RUN. Worker owns
the runtime on its own thread, bounded 16-command queue and coalesced latest
snapshot, nominal 100ms refresh. RUN/STOP/RESET/single scan, typed simulated
input edits, watch filter, scan duration and fault display. STOP and fault mask
output image, STEP executes with outputs masked. Offline VirtualIo is the
only adapter; no real sockets/serial or field-device commands. No claim of
hard-real-time or safety PLC suitability. Worker scheduling and snapshot
overhead are not a benchmark.

Still pending: full interactive drag/wire LAD/FBD/SFC editors, editable native
FC/FB interfaces and graphical call tree, native file dialogs, live remote
connection and communication mapping/configuration, online instruction
highlighting, advanced diagnostics, complete vendor project linking, Windows
GUI smoke on physical targets, signed installer and LabVIEW DLL. Existing
Python/C++ Studio remains unchanged. CI builds the new Windows executable
artifact and runs Linux GUI smoke under Xvfb with software rendering.

Linux GUI smoke requires `libxkbcommon-x11-0` (and the development package for the unversioned shared-library name), in addition to X11, Mesa software rendering (`libgl1-mesa-dri`), Xvfb and xauth. CI keeps both matrix jobs running independently (`fail-fast: false`) so Linux GUI failures do not cancel Windows release verification. The smoke test launches the actual release executable with a 24-bit virtual display and a bounded timeout.
