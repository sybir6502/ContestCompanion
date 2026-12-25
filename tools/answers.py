"""Real answers of running stations, for "contest-companion drill --replay".
usage: answers.py words.jsonl MASTER.SCP > answers.txt
A caller read once right after a station's call or TU is taken as the one the station answers; the line holds
what was read after it, up to the second report: the station's answer, however badly it was read."""
import sys,json,re,collections
scp={l.strip() for l in open(sys.argv[2],errors='replace') if l[0]!='#'}
ch=collections.defaultdict(list); seen=set()
for l in open(sys.argv[1]):
    a=json.loads(l)
    if 'word' in a: ch[a['ch']].append((a['t'],a['word']))
for w in ch.values():
    c=collections.Counter(x[1] for x in w if x[1] in scp)
    if not c or c.most_common(1)[0][1]<8: continue
    R=c.most_common(1)[0][0]
    for i,(t,x) in enumerate(w):
        if x not in(R,'TEST','TU') : continue
        j=i+1
        while j<len(w) and w[j][1] in('E','T','I',R,'TEST'): j+=1
        if j>=len(w) or w[j][0]-t>6: continue
        C=w[j][1]
        if C not in scp or C==R: continue
        n=0
        while j+n<len(w) and w[j+n][1]==C: n+=1
        k=j+(n-1 if n>1 else 1)      # the last of several is the station's, the others are the caller's
        seg=[]; rep=0
        for u,y in w[k:k+14]:
            if u-w[j][0]>12 or y in('TU','CQ','TEST',R): break
            if y in('5NN','599') or (seg and y in('NN','N') ):
                rep+=1
                if rep==2: break
            seg.append(y)
        if len(seg)>=2 and rep and (id(w),j) not in seen: seen.add((id(w),j)); print(C,R,*seg)
