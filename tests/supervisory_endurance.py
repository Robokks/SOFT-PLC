"""Production qualification gate: real release executable, paced scans,
simultaneous OPC UA/HTTP polling, synchronous retain writes and restart.
Python and psutil are CI instruments, not runtime dependencies."""
import argparse
import asyncio
import hashlib
import json
import pathlib
import platform
import socket
import subprocess
import sys
import tempfile
import time
import traceback
import urllib.request

import psutil
from asyncua import Client, ua

MIB = 1024 * 1024
PERIOD_MS = 20
WATCHDOG_MS = 1000
SCAN_TARGET = 3600  # >=71.98 s at 20 ms, leaving startup/probe margin
MIN_OBSERVED_SECONDS = 60
MAX_RSS = 256 * MIB
MAX_GROWTH = 32 * MIB
MAX_RUNTIME_SECONDS = 240
NAMESPACE = "urn:robokks:softplc:tags"
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

def ports():
    with socket.socket() as a, socket.socket() as b:
        a.bind(("127.0.0.1", 0))
        b.bind(("127.0.0.1", 0))
        return a.getsockname()[1], b.getsockname()[1]

def http(port, path):
    start = time.monotonic()
    with opener.open(f"http://127.0.0.1:{port}{path}", timeout=3) as r:
        assert r.status == 200, r.status
        body = r.read(2 * MIB + 1)
        assert len(body) <= 2 * MIB, "unexpected HMI response size"
    return body, time.monotonic() - start

def tag(name, region, datatype, initial, retain=False, db=1):
    return dict(name=name, region=region, db=db, offset=None, bit=None,
                datatype=datatype, initial=initial, retain=retain)

def require_healthy(proc):
    assert proc.poll() is None, f"runtime exited early: {proc.returncode}"

def read_final(log):
    log.seek(0)
    return json.loads(log.read())

async def poll(client, ns, hmi):
    started = time.monotonic()
    saved = await client.get_node(ua.NodeId("tag:SavedCount", ns)).read_value()
    motor = await client.get_node(ua.NodeId("tag:Motor", ns)).read_value()
    ua_latency = time.monotonic() - started
    body, hmi_latency = await asyncio.to_thread(http, hmi, "/api/tags")
    data = json.loads(body)
    tags = {t["name"]: t["value"] for t in data["tags"]}
    assert data["state"] == "Run", data
    cycles = data["cycles"]
    assert type(cycles) is int and 0 < cycles <= SCAN_TARGET, cycles
    assert data["age_ms"] < 2000, f"stale HMI snapshot: {data['age_ms']}"
    assert tags["SavedCount"] == cycles == tags["VolatileCount"], tags
    assert tags["GlobalSaved"] is True and tags["Motor"] is True, tags
    assert type(saved) is int and 0 < saved <= cycles, (saved, cycles)
    assert motor is True
    assert ua_latency < 3 and hmi_latency < 3, (ua_latency, hmi_latency)
    return dict(cycles=cycles, ua_saved=saved, ua_ms=round(1000 * ua_latency, 3),
                http_ms=round(1000 * hmi_latency, 3), age_ms=data["age_ms"])

async def soak(exe, fixture, report):
    port, hmi = ports()
    with tempfile.TemporaryDirectory(prefix="softplc-soak-") as tmp:
        root = pathlib.Path(tmp)
        base = root / "retain"
        p = json.loads(fixture.read_text(encoding="utf-8"))
        p["retain_path"] = str(base)
        p["tags"].extend([
            tag("SavedCount", "Marker", "DINT", "0", True),
            tag("VolatileCount", "Marker", "DINT", "0"),
            tag("GlobalSaved", "DB", "BOOL", "FALSE", True, 5),
        ])
        p["obs"][0]["period_ms"] = PERIOD_MS
        p["obs"][0]["watchdog_ms"] = WATCHDOG_MS
        p["obs"][0]["networks"][0]["source"] += (
            " SavedCount := SavedCount + DINT#1;"
            " VolatileCount := VolatileCount + DINT#1;"
            " GlobalSaved := GlobalSaved OR Start;"
        )
        project = root / "soak.softplc.json"
        project.write_text(json.dumps(p), encoding="utf-8")
        command = [str(exe), str(project), "--scans", str(SCAN_TARGET),
                   "--input", "Start=TRUE", "--opcua-port", str(port),
                   "--hmi-port", str(hmi)]
        with (root / "stdout.log").open("w+", encoding="utf-8") as out, \
             (root / "stderr.log").open("w+", encoding="utf-8") as err:
            proc = subprocess.Popen(command, stdout=out, stderr=err)
            started = time.monotonic()
            child = psutil.Process(proc.pid)
            try:
                deadline = started + 30
                while True:
                    require_healthy(proc)
                    try:
                        page, _ = http(hmi, "/")
                        body, _ = http(hmi, "/api/tags")
                        data = json.loads(body)
                        if data["state"] == "Run" and data["cycles"] > 0:
                            assert b"SOFT PLC" in page and b"/api/tags" in page
                            with socket.create_connection(("127.0.0.1", port), timeout=1):
                                pass
                            break
                    except (OSError, ValueError):
                        pass
                    assert time.monotonic() < deadline, "service startup timeout"
                    await asyncio.sleep(0.1)
                async with Client(f"opc.tcp://127.0.0.1:{port}", timeout=3) as client:
                    ns = await client.get_namespace_index(NAMESPACE)
                    observed = time.monotonic()
                    previous_cycles = -1
                    previous_ua = -1
                    last_progress = observed
                    # Observe every half-second, including most of the final
                    # 2 s before the finite scan count ends. Never mistake an
                    # aborted request, stale snapshot, or crashed CPU for success.
                    while True:
                        require_healthy(proc)
                        assert time.monotonic() - started < MAX_RUNTIME_SECONDS, "soak deadline"
                        sample = await poll(client, ns, hmi)
                        now = time.monotonic()
                        elapsed = now - observed
                        sample["elapsed_s"] = round(elapsed, 3)
                        sample["rss_bytes"] = child.memory_info().rss
                        report["samples"].append(sample)
                        assert sample["rss_bytes"] <= MAX_RSS, sample
                        assert sample["cycles"] >= previous_cycles, sample
                        assert sample["ua_saved"] >= previous_ua, sample
                        if sample["cycles"] > previous_cycles:
                            last_progress = now
                        assert now - last_progress < 3, "cyclic scan stalled"
                        previous_cycles = sample["cycles"]
                        previous_ua = sample["ua_saved"]
                        if len(report["samples"]) % 20 == 1:
                            print(f"Soak {elapsed:.1f}s: scans={previous_cycles}, "
                                  f"RSS={sample['rss_bytes']/MIB:.1f} MiB, "
                                  f"UA={sample['ua_ms']} ms, HTTP={sample['http_ms']} ms", flush=True)
                        if previous_cycles >= SCAN_TARGET - 100:
                            assert elapsed >= MIN_OBSERVED_SECONDS, "less than 60 s live monitoring"
                            break
                        await asyncio.sleep(0.5)
                samples = report["samples"]
                duration = samples[-1]["elapsed_s"] - samples[0]["elapsed_s"]
                assert duration >= MIN_OBSERVED_SECONDS, duration
                assert len(samples) >= 60, "too few successful service probes"
                gap = max(b["elapsed_s"] - a["elapsed_s"] for a,b in zip(samples,samples[1:]))
                assert gap < 5, f"monitoring gap {gap:.3f} s"
                warm = [s["rss_bytes"] for s in samples if 3 <= s["elapsed_s"] <= 10]
                assert warm, "missing warmup memory samples"
                baseline = max(warm)
                peak = max(s["rss_bytes"] for s in samples)
                growth = max(0, max(s["rss_bytes"] for s in samples
                                    if s["elapsed_s"] > 10) - baseline)
                report["summary"] = dict(observed_s=duration, sample_count=len(samples),
                    warmup_rss_bytes=baseline, peak_rss_bytes=peak, growth_bytes=growth,
                    max_probe_gap_s=gap, max_ua_ms=max(s["ua_ms"] for s in samples),
                    max_http_ms=max(s["http_ms"] for s in samples))
                assert growth <= MAX_GROWTH, report["summary"]
                # A finite run ends through the normal stop path, not a kill.
                remaining = max(1, MAX_RUNTIME_SECONDS - (time.monotonic() - started))
                assert proc.wait(timeout=remaining) == 0, f"runtime exit {proc.returncode}"
                final = read_final(out)
                report["first_run"] = final
                diag = final["diagnostics"]
                assert diag["state"] == 1 and diag["fault"] is None, diag
                assert diag["cycles"] == SCAN_TARGET, diag
                assert diag["retention"]["generation"] == SCAN_TARGET, diag
                assert diag["retention"]["restored_generation"] is None, diag
                assert diag["retention"]["retained_tags"] == 2, diag
                assert final["tags"]["SavedCount"] == SCAN_TARGET
                assert final["tags"]["VolatileCount"] == SCAN_TARGET
                assert final["tags"]["GlobalSaved"] is True
                for slot in (0,1):
                    file = pathlib.Path(f"{base}.{slot}")
                    assert 40 < file.stat().st_size <= 16*MIB, file
                # Fresh process uses exactly the same project and checkpoints.
                # No initial input override: Start/Motor reset, volatile
                # counter starts at 0 and increments once, retain continues.
                restart = subprocess.run([str(exe),str(project),"--scans","1"],
                    check=True,capture_output=True,encoding="utf-8",timeout=30)
                restored = json.loads(restart.stdout)
                report["restart"] = restored
                d = restored["diagnostics"]
                tags = restored["tags"]
                assert d["fault"] is None and d["state"] == 1 and d["cycles"] == 1, d
                assert d["retention"]["restored_generation"] == SCAN_TARGET, d
                assert d["retention"]["generation"] == SCAN_TARGET+1, d
                assert not d["retention"]["recovered_previous"], d
                assert tags["SavedCount"] == SCAN_TARGET+1 and tags["GlobalSaved"] is True, tags
                assert tags["VolatileCount"] == 1, tags
                assert tags["Start"] is False and tags["Motor"] is False, tags
                report["result"] = "passed"
                print("60-second supervisory endurance and restart passed:", report["summary"], flush=True)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait(timeout=10)
                err.seek(0)
                logs = err.read()
                report["runtime_stderr_tail"] = logs[-16000:]
                print(logs[-16000:], flush=True)

def main():
    for stream in (sys.stdout,sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="backslashreplace")
    parser = argparse.ArgumentParser()
    parser.add_argument("exe", type=pathlib.Path)
    parser.add_argument("fixture", type=pathlib.Path)
    parser.add_argument("report", type=pathlib.Path)
    args = parser.parse_args()
    exe = args.exe.resolve()
    report = {"result":"failed","platform":platform.platform(),
              "exe_sha256":hashlib.sha256(exe.read_bytes()).hexdigest(),
              "configuration":{"period_ms":PERIOD_MS,"watchdog_ms":WATCHDOG_MS,
                "target_scans":SCAN_TARGET,"min_observed_seconds":MIN_OBSERVED_SECONDS,
                "rss_cap_bytes":MAX_RSS,"rss_growth_cap_bytes":MAX_GROWTH},
              "samples":[]}
    try:
        asyncio.run(soak(exe,args.fixture.resolve(),report))
    except BaseException:
        report["error"] = traceback.format_exc()
        raise
    finally:
        args.report.write_text(json.dumps(report,indent=2),encoding="utf-8")

if __name__ == "__main__":
    main()
