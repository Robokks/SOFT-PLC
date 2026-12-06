"""Exercise the actual release DLL/SO and portable EXE; no simulated ABI."""
import ctypes as C
import json
import pathlib
import subprocess
import sys
import time
import concurrent.futures

root = pathlib.Path(sys.argv[1]).resolve()
project = pathlib.Path(sys.argv[2]).resolve()
win = sys.platform == "win32"
dll = C.CDLL(str(root / ("softplc_host.dll" if win else "libsoftplc_host.so")))
exe = root / ("softplc-runtime.exe" if win else "softplc-runtime")
U32, I32, U64, I64, F64, P = C.c_uint32, C.c_int32, C.c_uint64, C.c_int64, C.c_double, C.c_void_p
def bind(name, args, ret=I32):
    f = getattr(dll, "softplc_" + name)
    f.argtypes, f.restype = args, ret
    return f
version=bind("abi_version",[],U32)
create=bind("create",[P,U32,C.POINTER(U64)])
destroy,start,stop,reset,scan,step=[bind(n,[U64]) for n in ("destroy","start","stop","reset","scan","step")]
state=bind("state",[U64,C.POINTER(U32)])
ri=bind("read_i64",[U64,P,U32,C.POINTER(I64)])
wi=bind("write_i64",[U64,P,U32,I64])
rf=bind("read_f64",[U64,P,U32,C.POINTER(F64)])
wf=bind("write_f64",[U64,P,U32,F64])
rj=bind("read_json",[U64,P,U32,P,U32,C.POINTER(U32)])
wj=bind("write_json",[U64,P,U32,P,U32])
batch=bind("write_batch_json",[U64,P,U32])
snap=bind("snapshot_json",[U64,P,U32,C.POINTER(U32)])
diag=bind("diagnostics_json",[U64,P,U32,C.POINTER(U32)])
err=bind("last_error",[P,U32,C.POINTER(U32)])
def text(f,*args):
    n=U32()
    assert f(*args,None,0,C.byref(n))==2
    b=C.create_string_buffer(n.value)
    assert f(*args,b,len(b),C.byref(n))==0
    assert b[n.value-1]==b"\0"
    return b.value.decode("utf-8")
def make():
    h=U64()
    p=str(project).encode("utf-8")
    assert create(p,len(p),C.byref(h))==0, text(err)
    assert h.value
    return h.value
def read(h,n):
    b=n.encode()
    x=I64()
    assert ri(h,b,len(b),C.byref(x))==0
    return x.value
def write(h,n,v):
    b=n.encode()
    return wi(h,b,len(b),v)
def send(h,pairs):
    b=json.dumps(pairs).encode()
    return batch(h,b,len(b))
assert version()==0x10000
h=make()
h2=make()
try:
    assert h!=h2
    assert write(h,"Start",1)==0
    assert write(h,"Motor",1)<0
    assert write(h,"Stop",2)<0
    assert read(h,"Stop")==0
    assert send(h,[["Start",False],["Motor",True]])<0
    assert read(h,"Start")==1
    assert send(h,[["Start",False],["Start",True]])<0
    assert read(h,"Start")==1
    assert wf(h,b"Speed",5,123.5)==0
    assert start(h)==0
    assert scan(h)==0
    assert read(h,"Motor")==1
    f=F64()
    assert rf(h,b"ActualSpeed",11,C.byref(f))==0 and f.value==123.5
    assert read(h2,"Motor")==0
    assert read(h2,"Start")==0
    n=U32()
    assert rj(h,b"Motor",5,None,0,C.byref(n))==2 and n.value==5
    small=C.create_string_buffer(b"XX",3)
    assert rj(h,b"Motor",5,small,2,C.byref(n))==2 and small.raw==b"XX\0"
    assert json.loads(text(snap,h))["Motor"] is True
    assert json.loads(text(diag,h))["cycles"]>=1
    assert wj(h,b"Stop",4,b"true",4)==0
    deadline=time.monotonic()+2
    while True:
        code=scan(h)
        if code==0: break
        assert code==1 and time.monotonic()<deadline
        time.sleep(.002)
    assert read(h,"Motor")==0
    assert reset(h)<0
    assert stop(h)==0
    assert reset(h)==0
    assert step(h)==0
    assert read(h,"Motor")==0
    st=U32()
    assert state(h,C.byref(st))==0 and st.value==0
    assert state(h,None)<0
    assert create(None,0,C.byref(U64()))<0
    assert "buffer" in text(err)
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        assert all(x==0 for x in pool.map(lambda _: read(h2,"Motor"),range(100)))
finally:
    assert destroy(h)==0
    assert destroy(h2)==0
assert destroy(h)<0
assert scan(h)<0
h3=make()
assert h3 not in (h,h2) and read(h3,"Motor")==0
assert destroy(h3)==0
result=subprocess.run([str(exe),str(project),"--scans","3","--input","Start=TRUE","--input","Speed=42"],check=True,capture_output=True,text=True,timeout=15)
data=json.loads(result.stdout)
assert data["diagnostics"]["cycles"]==3
assert data["tags"]["Motor"] is True
assert data["tags"]["ActualSpeed"]==42
print("Release ABI and portable runtime smoke passed")
