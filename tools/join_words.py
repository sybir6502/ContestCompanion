"""Join words of consecutive parts of one recording ("skimmer words --skip") into one file.
usage: join_words.py START:FILE... > all.jsonl      START = from where the part counts [s]
Channel numbers start again in every part, so they are moved apart. Of parts that overlap the later one counts."""
import sys,json
parts=sorted((float(a.split(':',1)[0]),a.split(':',1)[1]) for a in sys.argv[1:])
t0=None
for i,(s,f) in enumerate(parts):
    end=parts[i+1][0] if i+1<len(parts) else 1e18
    first=None
    for l in open(f):
        try: a=json.loads(l)
        except ValueError: continue      # a line cut off when the decoder was stopped
        if t0 is None: t0=a['t']-s
        if a['t']-t0>=end: break
        if a['t']-t0<s: continue         # decoded only to warm up
        if 'ch' in a: a['ch']+=i*1000000
        print(json.dumps(a,separators=(',',':')))
