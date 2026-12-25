"""Human contacts in a contest recording, step by step: would the assistant have managed them?
usage: contacts.py DIR PROGRAM SCP CTY slice...
DIR holds w<slice>.jsonl (skimmer words) and rbn40.txt (RBN spots of the band, "unixtime<TAB>DX de ...").
All slices must be of the 9A DX contest of 2026-12-19; the rules used for the value of a choice are 9A DX too."""
import sys,re,json,subprocess,collections,statistics as st,bisect
D,SK,SCP,CTY=sys.argv[1:5]; slices=sys.argv[5:]
T0=1797688876.787; DAY=1797638400
scp={l.strip() for l in open(SCP,errors='replace') if l[0]!='#'}
REP=re.compile(r'5NN|5C(?=[0-9A-Z*])|ENN|HNN|SNN|5NT|5NE|599')
PART=re.compile(r'^[A-Z0-9/]+\??$')
# RBN: who was on 40 m, where, seen by how many skimmers
rbn=[]
for l in open(f'{D}/rbn40.txt',errors='replace'):
    m=re.match(r'([\d.]+)\tDX de (\S+?)-#:\s+([\d.]+)\s+(\S+)\s+CW',l)
    if m: rbn.append((float(m[1]),m[2],float(m[3]),m[4]))
multi={'UA','UA9','UN','K','VE','BY','VK','PY','LU','JA','SM','LA','OH'}
tot=collections.Counter(); cyc=[]; seq=collections.defaultdict(list); bad=[];garb=[]; parts=[]; allr=collections.defaultdict(collections.Counter)
runs=[]
for z in slices:
    out=subprocess.run([SK,'report','--readings','--every','0','--contest','ninea','--mycall','SQ5TK','--scp',SCP,'--cty',CTY,f'{D}/w{z}.jsonl'],capture_output=True,text=True,check=True).stdout
    print(f'## {z}:',' | '.join(x[:75] for x in [l for l in out.splitlines() if l.startswith(('Readings','Stations with'))]))
    rd=[];on=collections.defaultdict(list)
    for l in out.splitlines():
        m=re.match(r'(\d\d):(\d\d):(\d\d)\s+([\d.]+) (\S+)\s+(\S+)\s*(\S*)',l)
        if not m: continue
        t=DAY+int(m[1])*3600+int(m[2])*60+int(m[3])
        if m[5] in('on','off'): on[m[6]].append((t,m[5]))
        elif m[5]=='run':
            rd.append((t,m[6],m[7])); allr[m[6]][m[7]]+=1; 
    runs.append((z,rd,on))
def truth(c):
    n=allr[c]
    if not n: return None
    (b,k),=n.most_common(1)
    return b if k>=3 and k>=.6*sum(n.values()) else None
for z,rd,on in runs:
    W=[json.loads(l) for l in open(f'{D}/w{z}.jsonl')]
    W=[(a['t'],a['hz']/1e3,i,a['word']) for i,a in enumerate(a for a in W if 'word' in a)]
    a,b=W[0][0],W[-1][0]
    who=collections.defaultdict(lambda:collections.defaultdict(set))
    for t,s,f,c in rbn:
        if a-60<t<b+60: who[c][round(f*10)].add(s)
    byf=sorted(W,key=lambda w:w[1]); fs=[w[1] for w in byf]
    best=[]
    for R,ff in who.items():
        f,sk=max(ff.items(),key=lambda x:len(x[1]))
        if len(sk)>=3: best.append((len(sk),R,f/10))
    # A cut-off or stretched reading of a call seen by more skimmers nearby is not a station.
    best.sort(reverse=True); keep=[]
    for n,R,f in best:
        if not any(abs(f-g)<.25 and (R in Q or Q in R or sum(x!=y for x,y in zip(R,Q))+abs(len(R)-len(Q))<=1) for _,Q,g in keep): keep.append((n,R,f))
    for _,R,f0 in keep:
        ws=sorted(byf[bisect.bisect(fs,f0-.09):bisect.bisect(fs,f0+.09)],key=lambda w:w[2])
        txt=''.join(w[3] for w in ws); tm=[w[0] for w in ws for _ in w[3]]; sp=[]
        n=0
        for w in ws: sp.append(n); n+=len(w[3])
        occ=[m.end() for m in re.finditer(re.escape(R),txt)]
        tot['rbn']+=1
        if len(occ)<3: continue
        tot['heard']+=1
        for i,j in zip(occ,occ[1:]):
            seg=txt[i:j-len(R)]; m=REP.search(seg)
            if not m or m.start()<2 or tm[j-1]-tm[i-1]>75: continue
            tot['contacts']+=1
            t1,t2=tm[i-1],tm[j-1]
            st_=[x for x in on[R] if x[0]<=t1+1]
            A=bool(st_) and st_[-1][1]=='on'
            pre=seg[:m.start()]
            call=next((pre[k:] for k in range(max(0,len(pre)-7),len(pre)-2) if pre[k:] in scp),None)
            if not call: garb.append((z,R,seg[:70]))
            r=[x[2] for x in rd if x[1]==R and t1<=x[0]<=t2+1]
            g=truth(R)
            X='none' if not r else 'unknown' if g is None else 'right' if r[0]==g else 'wrong'
            tot['A',A]+=1; tot['C',call is not None]+=1; tot['X',X]+=1
            tot['all',A and call is not None and X=='right']+=1
            tot['funnel',('unknown station' if not A else 'exch '+X)+('' if call else ' / answer garbled')]+=1
            e=collections.Counter(x[2] for x in rd if x[1]==R and x[0]<t1).most_common(1)
            K=bool(e) and e[0][1]>=2 and g is not None and e[0][0]==g
            KW=bool(e) and e[0][1]>=2 and g is not None and e[0][0]!=g
            tot['verdict','1 station not known' if not A else '2 clean: answer and exchange read' if call and X=='right' else '3 exchange read, answer garbled' if X=='right' else '4 exchange missed, known from before' if X!='wrong' and K else '5 exchange missed, must ask again' if X in('none','unknown') else '6 wrong, but earlier readings disagree' if K else '7 wrong exchange']+=1
            if X=='wrong': bad.append((z,R,g,r,seg[:60]))
            cyc.append(t2-t1)
            if call:
                seq[call].append((t2,R,f0))
                words=[w[3] for w,p in zip(ws,sp) if i<=p<i+m.start()]
                fr=[w for w in words if PART.match(w) and 2<=len(w.strip('?'))<len(call) and w.strip('?') in call]
                full=call in words
                if fr and not (''.join(fr)==call): parts.append((R,call,words))
print(dict((k if isinstance(k,str) else ' '.join(map(str,k)),v) for k,v in tot.items()))
print('contact length s: median %.0f, quartiles %.0f %.0f'%(st.median(cyc),*[st.quantiles(cyc,n=4)[i] for i in(0,2)]))
print('wrong:');[print('  ',*b) for b in bad[:25]]
print('partials:',len(parts),'with ?:',sum(any('?' in w for w in p[2]) for p in parts));[print('  ',p[0],'->',p[1],':',' '.join(p[2])) for p in parts[:30]]
gaps=[];mv=collections.Counter()
for c,q in seq.items():
    q=sorted(set(q))
    if len({x[1] for x in q})<4: continue
    for x,y in zip(q,q[1:]):
        if y[1]!=x[1] and y[0]-x[0]<400: gaps.append(y[0]-x[0]); mv['up' if y[2]>x[2] else 'down']+=1
        
print('human S&P: stations with 4+ contacts seen',sum(len({x[1] for x in q})>=4 for q in seq.values()),'gaps',len(gaps), 'median %.0f s'%st.median(gaps) if gaps else '',dict(mv))
for c,q in sorted(seq.items(),key=lambda x:-len(set(x[1])))[:8]:
    print('  ',c,' '.join(f'{int(t-T0)//60}:{int(t-T0)%60:02d}/{r}@{f:.1f}' for t,r,f in sorted(set(q))))

import random
random.seed(1);print('garbled sample');[print('  ',*g) for g in random.sample(garb,min(40,len(garb)))]

# --- what did the human choose, what would the ranking have chosen? (9A DX rules, seen from the caller's country)
pref={};exact={}
for rec in open(CTY).read().split(';'):
    f=[x.strip() for x in rec.split(':',8)]
    if len(f)<9: continue
    for al in f[8].split(','):
        al=al.strip(); ex=al.startswith('='); al=al.lstrip('=')
        n=re.split(r'[(\[<{~]',al)[0]; zi=re.search(r'\[(\d+)\]',al); co=re.search(r'\{(\w+)\}',al)
        (exact if ex else pref)[n]=(f[7].strip('*'),co[1] if co else f[3],zi[1] if zi else f[2])
def place(c):
    if c in exact: return exact[c]
    c=min(c.split('/'),key=len) if '/' in c and len(min(c.split('/'),key=len))>1 else c.split('/')[0]
    return next((pref[c[:n]] for n in range(len(c),0,-1) if c[:n] in pref),None)
def gain(me,r,mult,mv):
    p=place(r)
    if not p: return 0
    pts=10 if p[0]=='9A' else 6 if p[1]!=me[1] else 2
    return pts+mv*((p[0] not in mult)+(('z'+p[2]) not in mult and p[0]!='9A'))
H=[];M=[];B=[];near=[];newm=[]
for mv in (5,):
    for c,q in seq.items():
        q=sorted({(r,round(f,1)):(t,r,f) for t,r,f in sorted(set(q),reverse=True)}.values())
        me=place(c)
        if len(q)<4 or not me: continue
        done=set();mult=set();pf=None
        for t,r,f in q:
            cand=[]
            for z,rd,on in runs:
                for s,ev in on.items():
                    e=[x for x in ev if x[0]<=t-20]
                    if e and e[-1][1]=='on' and s!=c and s not in done and abs(t-e[-1][0])<1500: cand.append(s)
            p=place(r)
            if len(done)>=3 and len(cand)>=8 and p:
                g=sorted(gain(me,s,mult,mv) for s in cand)
                H.append(gain(me,r,mult,mv));M.append(sum(g)/len(g));B.append(g[-1])
                newm.append(p[0] not in mult)
                if pf: near.append(abs(f-pf))
            done.add(r); pf=f
            if p: mult|={p[0],'z'+p[2]}
print(f'choices {len(H)}: value of the human choice {st.mean(H):.1f}, average station on the band {st.mean(M):.1f}, best on the band {st.mean(B):.1f}; human took a new country {sum(newm)}/{len(newm)}; median move {st.median(near):.1f} kHz')

n=tot['contacts']
for k in sorted(k for k in tot if k[0]=='verdict'): print('VERDICT',k[1],tot[k],'%.0f%%'%(100*tot[k]/n))
