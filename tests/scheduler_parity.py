"""Compare actual native C++ Studio runtime with the Rust scheduler fixture."""
import os, subprocess, sys, time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT/'tools'))
from plc_build import compile_project
from plc_studio import RuntimeProcess
def t(ob,kind,period,priority,source):
    return dict(ob=ob,kind=kind,period_ms=period,priority=priority,watchdog_ms=1000,networks=[dict(language='SCL',source=source)])
p=dict(schema=1,name='Scheduler differential',data_blocks=[dict(number=1,fields=[
    dict(name=n,type='DINT',offset=i*4,initial=0) for i,n in enumerate(['A','Startups','Order'])]+[dict(name='Flag',type='BOOL',offset=12,bit=0,initial=False)])],
    globals=[dict(name='Motor',type='BOOL',address='%Q0.0',initial=False)],instances=[],blocks=[],tasks=[
    t(1,'main',100,1,'DB1.A := DB1.A + 1; Motor := TRUE;'),
    t(102,'startup',10,1,'DB1.Startups := DB1.Startups + 1; DB1.Order := DB1.Order * 10 + 2;'),
    t(100,'startup',10,10,'DB1.Order := DB1.Order * 10 + 1;'),
    t(35,'cyclic',5,12,'IF DB1.A > 0 THEN DB1.Flag := TRUE; END_IF;')])
def vals(s):return {t['name']:t['value'] for t in s['tags']}
def main():
    result=compile_project(p);rt=RuntimeProcess();rt.ensure(result['runtime'])
    try:
        rt.command('LOAD\t'+result['module'])
        v=vals(rt.command('STEP'));lines=[f"step={v['DB1.A']},{v['DB1.Startups']}"]
        rt.command('RESET');rt.command('RUN')
        end=time.monotonic()+4
        while time.monotonic()<end:
            if vals(rt.command('STATUS'))['DB1.Flag']:break
            time.sleep(.005)
        else:raise AssertionError('C++ cyclic task did not run')
        s=rt.command('STOP');v=vals(s);assert not v['Motor']
        lines.append(f"run={v['DB1.Startups']},{v['DB1.Order']},{str(s['state']=='STOP').lower()}")
        v=vals(rt.command('RESET'));lines.append(f"reset={v['DB1.A']},{v['DB1.Order']}")
    finally:rt.close()
    rust=subprocess.check_output(['cargo','run','--quiet','--release','-p','softplc-core','--example','scheduler_parity'],cwd=ROOT,text=True).strip().splitlines()
    assert rust==lines,(rust,lines)
    print('C++ / Rust scheduler differential:',lines)
if __name__=='__main__':main()
