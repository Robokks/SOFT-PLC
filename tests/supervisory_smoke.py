"""Independent asyncua client exercises real released runtime over TCP.
Python is CI-only; the deployed EXE has no Python dependency."""
import asyncio
from http.client import HTTPResponse
import json
import pathlib
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from asyncua import Client, ua

# Windows CI can redirect stdout to CP1252. Keep diagnostics lossless
# even on a console that cannot represent a PLC string's Unicode characters.
for stream in (sys.stdout, sys.stderr):
    stream.reconfigure(encoding="utf-8", errors="backslashreplace")

exe = pathlib.Path(sys.argv[1]).resolve()
project = pathlib.Path(sys.argv[2]).resolve()
def ports():
    with socket.socket() as a, socket.socket() as b:
        a.bind(("127.0.0.1",0)); b.bind(("127.0.0.1",0))
        return a.getsockname()[1], b.getsockname()[1]
def http(port,path="/"):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}{path}",timeout=3) as r:
        return r.read()
def assert_forbidden(port, request, expected_body, fragmented=False, delayed_header=False):
    with socket.create_connection(("127.0.0.1",port),timeout=3) as sock:
        if delayed_header:
            # Ensure accept happens before any request bytes exist, then
            # split the header itself. This catches inherited nonblocking
            # sockets on Windows, independently of POST body handling.
            time.sleep(0.05)
            sock.sendall(request[:7])
            time.sleep(0.05)
            sock.sendall(request[7:])
        elif fragmented:
            header,body=request.split(b"\r\n\r\n",1)
            sock.sendall(header+b"\r\n\r\n")
            # Exercise delayed request body; do not half-close the client,
            # retry an aborted connection, or accept a missing 403.
            time.sleep(0.05)
            sock.sendall(body[:1])
            time.sleep(0.05)
            sock.sendall(body[1:])
        else:
            sock.sendall(request)
        response=HTTPResponse(sock)
        try:
            response.begin()
            body=response.read()
            assert response.status == 403, (
                f"Expected 403, got {response.status} {response.reason}; body={body!r}")
            assert expected_body in body, body
            print(f"HTTP rejection verified: {response.status} {response.reason}; {body!r}", flush=True)
        finally:
            response.close()

def value_only(variant):
    # asyncua 1.1.8 set_value is an alias of write_value. Passing a bare
    # Variant adds SourceTimestamp; an explicit DataValue bypasses that.
    # Omit even the default Good status to send only the Value field.
    data = ua.DataValue(Value=variant, StatusCode_=None)
    assert ua.ua_binary.struct_to_binary(data)[0] == 0x01
    return data

async def expect_value(node, name, expected, timeout=5.0):
    # A successful UA write acknowledges application to PLC input memory,
    # not publication of the next completed-scan snapshot. Wait for that
    # snapshot instead of assuming an immediate read-after-write guarantee.
    deadline = time.monotonic() + timeout
    first = await node.read_value()
    actual = first
    while True:
        if type(actual) is type(expected) and actual == expected:
            if first != expected or type(first) is not type(expected):
                print(f"Tag={name!a}: initial={first!a} "
                      f"({type(first).__name__}), published={actual!a} "
                      f"({type(actual).__name__})", flush=True)
            return actual
        if time.monotonic() >= deadline:
            raise AssertionError(
                f"Tag={name!a}, expected={expected!a} "
                f"({type(expected).__name__}), first={first!a} "
                f"({type(first).__name__}), actual={actual!a} "
                f"({type(actual).__name__})")
        await asyncio.sleep(0.02)
        actual = await node.read_value()

async def test():
    port,hmi=ports()
    with tempfile.TemporaryDirectory() as tmp:
        root=pathlib.Path(tmp)
        p=json.loads(project.read_text(encoding="utf-8"))
        kinds=[("I16","INT",ua.VariantType.Int16,-1234),("I32","DINT",ua.VariantType.Int32,123456),("I64","LINT",ua.VariantType.Int64,9007199254740993),("F32","REAL",ua.VariantType.Float,12.25),("F64","LREAL",ua.VariantType.Double,-34.125),("Text","STRING",ua.VariantType.String,"motor Ω")]
        for name,kind,_,_ in kinds:
            p["tags"].append({"name":name,"region":"Input","db":1,"offset":None,"bit":None,"datatype":kind,"initial":"" if kind=="STRING" else "0"})
        f=root/"ua.softplc.json";f.write_text(json.dumps(p),encoding="utf-8")
        with (root/"runtime.log").open("w+",encoding="utf-8") as log:
            proc=subprocess.Popen([str(exe),str(f),"--opcua-port",str(port),"--hmi-port",str(hmi),"--ua-write-inputs","true"],stdout=log,stderr=log)
            try:
                deadline=time.monotonic()+30
                while True:
                    assert proc.poll() is None,"runtime exited during startup"
                    try:
                        page=http(hmi);data=json.loads(http(hmi,"/api/tags"))
                        if data["state"]=="Run":
                            with socket.create_connection(("127.0.0.1",port),timeout=1): pass
                            break
                    except (OSError,ValueError): pass
                    assert time.monotonic()<deadline,"services startup timeout"
                    await asyncio.sleep(.1)
                assert b"SOFT PLC" in page and b"/api/tags" in page
                async with Client(f"opc.tcp://127.0.0.1:{port}",timeout=5) as client:
                    ns=await client.get_namespace_index("urn:robokks:softplc:tags")
                    folder=client.get_node(ua.NodeId("PLC",ns))
                    children=await folder.get_children()
                    assert len(children)>=len(p["tags"])
                    def node(name): return client.get_node(ua.NodeId("tag:"+name,ns))
                    assert await node("Start").read_value() is False
                    await node("Start").set_value(value_only(ua.Variant(True,ua.VariantType.Boolean)))
                    for name,kind,typ,value in kinds:
                        await node(name).set_value(value_only(ua.Variant(value,typ)))
                    deadline=time.monotonic()+5
                    while not await node("Motor").read_value():
                        assert time.monotonic()<deadline
                        await asyncio.sleep(.02)
                    for name,kind,typ,value in kinds:
                        assert await node(name).read_data_type_as_variant_type()==typ
                        await expect_value(node(name), name, value)
                    for name,val in [("Motor",ua.Variant(False,ua.VariantType.Boolean)),("I16",ua.Variant("wrong",ua.VariantType.String)),("Text",ua.Variant("x"*255,ua.VariantType.String))]:
                        try:
                            await node(name).set_value(value_only(val))
                        except ua.UaStatusCodeError: pass
                        else: raise AssertionError("invalid write accepted: "+name)
                    # Exercise different UTF-8 lengths, including the PLC's
                    # 254-byte limit. Do not normalize or strip strings:
                    # genuine corruption must still fail the smoke test.
                    for message in ("ASCII motor", "motor Ω", "Ω"*127, "motor Ω"):
                        await node("Text").set_value(value_only(
                            ua.Variant(message, ua.VariantType.String)))
                        actual = await expect_value(node("Text"), "Text", message)
                        print(f"Text readback: {actual!a}, type={type(actual).__name__}, "
                              f"UTF-8 bytes={len(actual.encode('utf-8'))}", flush=True)
                    data=json.loads(http(hmi,"/api/tags"))
                    tags={t["name"]:t for t in data["tags"]}
                    assert tags["Motor"]["value"] is True and tags["Motor"]["opcua_writable"] is False
                    assert tags["I64"]["display"]=="9007199254740993"
                    assert tags["Text"]["value"]=="motor Ω"
                    # Parse the complete HTTP status/header, not a single TCP
                    # recv: a status line may be split across TCP segments.
                    bad_host = b"GET /api/tags HTTP/1.1\r\nHost: example.invalid\r\n\r\n"
                    # No retry or ignored socket exception: every request
                    # must return the full 403, including delayed headers.
                    for _ in range(6):
                        assert_forbidden(hmi, bad_host, b"Loopback host required")
                        assert_forbidden(hmi, bad_host, b"Loopback host required", delayed_header=True)
                    # Local clients must not be able to write any PLC tag
                    # through HTTP, even when OPC UA input writes are enabled.
                    for target in ("Motor", "Start"):
                        body=json.dumps({"tag":target,"value":False}).encode("utf-8")
                        request=(f"POST /api/tags HTTP/1.1\r\nHost: 127.0.0.1:{hmi}\r\n"
                                 f"Content-Type: application/json\r\nContent-Length: {len(body)}\r\n\r\n").encode("ascii")+body
                        assert_forbidden(hmi, request, b"HMI is read-only")
                        assert_forbidden(hmi, request, b"HMI is read-only", fragmented=True)
                    await expect_value(node("Start"), "Start", True)
                    await expect_value(node("Motor"), "Motor", True)
                    after=json.loads(http(hmi,"/api/tags"))
                    assert {t["name"]:t["value"] for t in after["tags"]}["Motor"] is True
                    await node("Stop").set_value(value_only(ua.Variant(True,ua.VariantType.Boolean)))
                    deadline=time.monotonic()+5
                    while await node("Motor").read_value():
                        assert time.monotonic()<deadline
                        await asyncio.sleep(.02)
            finally:
                proc.terminate()
                try: proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill();proc.wait(timeout=5)
                log.seek(0);print(log.read()[-12000:])
    print("Independent OPC UA typed read/write and HTTP HMI smoke passed")
asyncio.run(test())
