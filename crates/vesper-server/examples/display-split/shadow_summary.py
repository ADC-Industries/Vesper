# Sums up a VESPER_SHADOW file: shadow_summary.py FILE. Differences are logged once per server,
# level and fact, so their counts are servers, not frames.
import json,sys,collections,re
f=sys.argv[1]; ok=collections.Counter(); lv=collections.defaultdict(lambda:[0,0,0,0,0,0]); d={}; other=collections.Counter(); srv=set(); ms=[]
for l in open(f):
    try: r=json.loads(l)
    except Exception: other['bad line']+=1; continue
    srv.add(r.get('server'))
    if 'fact' in r:
        k=(r['level'],r.get('stale'),re.sub(r'[0-9a-f]{8}-[0-9a-f-]{27}','ID',r['fact'][r['fact'].find('/'):] if '/' in r['fact'] else r['fact']))
        e=d.setdefault(k,[0,r['full'],r['part'],set()]); e[0]+=1; e[3].add(r['server'])
    elif r.get('pass')=='ok':
        ok['stale' if r['stale'] else 'fresh']+=1; ok['facts']+=r['facts']; ok['screens']+=r['screens']; ms.append(r['ms'])
        for L,s,b,n,u in r['levels']:
            e=lv[(L,r['stale'])]; e[0]+=1; e[1]+=n==0; e[2]=max(e[2],s); e[3]=max(e[3],b); e[4]+=u; e[5]+=b
    else: other[json.dumps({k:v for k,v in r.items() if k!='server'})[:160]]+=1
print('servers',len(srv),dict(ok)); print(other.most_common(8))
for k,e in sorted(lv.items(),key=str): print(k,'passes',e[0],'same',e[1],'max state',e[2],'max docs',e[3],'mean docs',e[5]//max(e[0],1),'unsteady',e[4])
for k,e in sorted(d.items(),key=str): print(*k,'x',e[0],'servers',len(e[3]),'\n   full',str(e[1])[:300],'\n   part',str(e[2])[:300])
