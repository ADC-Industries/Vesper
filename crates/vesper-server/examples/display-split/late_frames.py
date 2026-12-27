# Experiment E3: late frames of screens with a video beside other GPU work.
#   late_frames.py CASE SECONDS DATA [RATE]
# CASE: alone | http (thumbnails through the server's API, as today) | drawer (thumbnails on a
#   second renderer in the server's process) | process (the same in another process) | switcher
#   (process + a 1080p30 compositing load). RATE: thumbnails a second for drawer, process and
#   switcher; 0 or left out = without a pause. (http is always without a pause.)
# DATA: a folder made by make_show.py. Environment: BIN_DIR (vesper, gpu_load; default
#   target/release of this checkout), IDN_PROGRAMS (folder of IDN's helper programs, optional).
# Reads amdgpu's figures from /sys/class/drm/card0; elsewhere those stay 0. Server log: DATA/../
# e3-<case>-<data>.log. Run it in its own network (see the hand-off note).
import json,os,sys,subprocess,time,threading,glob,http.client,itertools,signal
HERE=os.path.dirname(os.path.abspath(__file__)); T=os.environ.get('BIN_DIR',HERE+'/../../../../target/release')
case,secs=sys.argv[1],int(sys.argv[2]); port=5791
env=dict(os.environ)
rate=float(sys.argv[4]) if len(sys.argv)>4 else 0
if case=='drawer': env['VESPER_DRAWER']=str(rate)
data=os.path.abspath(sys.argv[3]); name=os.path.basename(data)
LOG=open(f'{os.path.dirname(data)}/e3-{case}-{name}.log','w')
srv=subprocess.Popen([T+'/vesper','--data',data,'--listen',f'127.0.0.1:{port}','--no-displays','--audio-device','','--no-site-manager','--no-media-prep']+(['--idn-programs',os.environ['IDN_PROGRAMS']] if 'IDN_PROGRAMS' in os.environ else []),stdout=LOG,stderr=LOG,env=env); pid=srv.pid
def get(path,c=None):
    c=c or http.client.HTTPConnection('127.0.0.1',port,timeout=30); c.request('GET',path); r=c.getresponse(); b=r.read(); return r.status,b
gpu='/sys/class/drm/card0/device/'
def rd(p):
    try: return int(open(p).read())
    except Exception: return 0
def drm(p):
    seen={}
    for f in glob.glob(f'/proc/{p}/fdinfo/*'):
        try: t=dict(l.split(':',1) for l in open(f).read().splitlines() if ':' in l)
        except Exception: continue
        if 'drm-client-id' in t: seen[t['drm-client-id'].strip()]=t
    def kib(t,k): return int(t.get(k,'0').split()[0])
    return {k:round(sum(kib(t,k2) for t in seen.values())/1024) for k,k2 in(('vram','drm-memory-vram'),('gtt','drm-memory-gtt'))}
for _ in range(600):
    try:
        c=http.client.HTTPConnection('127.0.0.1',port,timeout=5); c.request('POST','/api/v1/commands',json.dumps({'type':'triggerSlide','presentation':open(data+'/first.txt').read(),'index':0}),{'Content-Type':'application/json'}); r=c.getresponse(); x=r.read()
        if r.status<300: break
        print(r.status,x[:200])
    except OSError: pass
    time.sleep(.1)
time.sleep(8)
made=[0]; stop=threading.Event(); kid=None
def thumbs():
    c=http.client.HTTPConnection('127.0.0.1',port,timeout=30); todo=[]
    for f in glob.glob(data+'/**/presentation/*.json',recursive=True):
        d=json.load(open(f)); todo+= [(d['id'],s['id']) for x in d['sections'] for s in x['slides']]
    for w in range(320,480):
        for p,s in todo:
            if stop.is_set(): return
            st,b=get(f'/api/v1/presentations/{p}/slides/{s}/thumbnail?w={w}',c)
            if st==200: made[0]+=1
            else: print('thumb',st,b[:200]); return
if case=='http': threading.Thread(target=thumbs,daemon=True).start()
if case in('process','switcher'):
    kid=subprocess.Popen([next(p for p in(T+'/gpu_load',T+'/examples/gpu_load') if os.path.exists(p)),'--thumbs','--rate',str(rate)]+(['--switcher'] if case=='switcher' else [])+['--seconds',str(secs+6)],stdout=subprocess.PIPE,text=True)
time.sleep(4)
a=json.loads(get('/api/v1/server/stats')[1]); m0=made[0]; t0=time.time(); loads=[]; busy=[]; clk=[]; mem=[]
while time.time()-t0<secs:
    clk.append(rd((glob.glob(gpu+'hwmon/hwmon*/freq1_input')+[''])[0])/1e6); loads.append(os.getloadavg()[0]); busy.append(rd(gpu+'gpu_busy_percent')); mem.append((rd(gpu+'mem_info_vram_used')+rd(gpu+'mem_info_gtt_used'))>>20); time.sleep(.2)
b=json.loads(get('/api/v1/server/stats')[1]); dt=time.time()-t0
print(json.dumps({'case':case,'rate':rate,'data':name,'secs':round(dt),'load':[min(loads),max(loads)],'gpuMHz':[min(clk),sorted(clk)[len(clk)//2],max(clk)],'gpuBusy':sum(busy)/len(busy),'gpuMemMiB':max(mem),
 'server':drm(pid),'kid':kid and drm(kid.pid),'thumbs/s':(made[0]-m0)/dt}))
for i,(x,y) in enumerate(zip(a['screens'],b['screens'])):
    print('  screen',i,{k:y[k]-x[k] for k in('ticks','lateTicks','lateRenders','renders') if k in y},{k:y.get(k) for k in('maxRenderMs','p95RenderMs')})
print('  videos',[(v.get('late')) for v in a['videos']],'->',[(v.get('late')) for v in b['videos']])
stop.set()
if kid: print('  ',kid.communicate()[0].strip())
srv.terminate(); srv.wait(30)
