"""Verify normal and delay-import DLL names from the actual PE binaries.
No third-party Python packages required. Windows 10/11 system DLLs are allowed;
any other DLL must be bundled in the package, and recursively checked."""
import pathlib, struct, sys, hashlib, json
root=pathlib.Path(sys.argv[1])
system=pathlib.Path(r"C:\Windows\System32")
def imports(p):
    b=p.read_bytes()
    def u16(i): return struct.unpack_from("<H",b,i)[0]
    def u32(i): return struct.unpack_from("<I",b,i)[0]
    pe=u32(0x3c)
    assert b[pe:pe+4]==b"PE\0\0" and u16(pe+4)==0x8664, f"not x64: {p}"
    n=u16(pe+6); opt=pe+24; size=u16(pe+20)
    assert u16(opt)==0x20b
    sec=opt+size
    sections=[(u32(sec+i*40+12),u32(sec+i*40+16),u32(sec+i*40+20)) for i in range(n)]
    def offset(rva):
        for va,length,pos in sections:
            if va<=rva<va+length: return pos+rva-va
        raise ValueError(f"unmapped RVA {rva}: {p}")
    def name(rva):
        i=offset(rva)
        return b[i:b.index(0,i)].decode("ascii").lower()
    out=set()
    for directory,stride,name_field in [(1,20,12),(13,32,4)]:
        rva=u32(opt+112+directory*8)
        if not rva: continue
        i=offset(rva)
        for _ in range(4096):
            if not any(b[i:i+stride]): break
            if directory==13: assert u32(i)&1, "non-RVA delay import"
            out.add(name(u32(i+name_field)))
            i+=stride
        else: raise ValueError("unterminated import table")
    return sorted(out)
seen={}
def check(p):
    if p.name.lower() in seen: return
    deps=imports(p)
    seen[p.name.lower()]={"sha256":hashlib.sha256(p.read_bytes()).hexdigest(),"imports":deps}
    for d in deps:
        local=root/d
        # Reject VC redistributable dependencies unless actually bundled.
        if local.is_file(): check(local)
        elif d.startswith(("vcruntime","msvcp","msvcr","concrt","vcomp")): raise AssertionError(f"unbundled CRT dependency: {d}")
        elif d.startswith(("api-ms-win-","ext-ms-win-")): continue
        elif not (system/d).is_file(): raise AssertionError(f"missing Windows dependency: {d}")
for n in ("softplc-runtime.exe","softplc_host.dll"): check(root/n)
(root/"dependency-report.json").write_text(json.dumps(seen,indent=2))
print(json.dumps(seen,indent=2))
