# 同梱した部品の使用条件を1つの文書に集める
import json,subprocess,os,glob,re
E={**os.environ}
m=json.loads(subprocess.run(['cargo','metadata','--format-version','1','--filter-platform',__import__('sys').argv[1],*(['--features',__import__('sys').argv[3]] if len(__import__('sys').argv)>3 else [])],cwd=os.path.join(os.path.dirname(os.path.abspath(__file__)),'../../rs'),capture_output=True,text=True,env=E).stdout)
P={p['id']:p for p in m['packages']}; R={n['id']:n for n in m['resolve']['nodes']}; seen=set(); st=[m['resolve']['root']]
while st:
    i=st.pop()
    if i in seen: continue
    seen.add(i)
    for d in R[i]['deps']:
        if any(k['kind'] is None for k in d['dep_kinds']): st.append(d['pkg'])
texts={}; miss=[]
for i in seen:
    p=P[i]
    if p['source'] is None and p['name']!='llama-cpp-sys-2': continue
    d=os.path.dirname(p['manifest_path']); fs=[f for f in glob.glob(d+'/*') if re.search(r'(?i)/(licen[sc]e|copying|notice|unlicense)[^/]*$',f) and os.path.isfile(f)]
    if not fs: miss.append(f"{p['name']} {p['version']} ({p.get('license')})")
    for f in fs:
        t=open(f,errors='replace').read().strip(); texts.setdefault(t,[]).append(f"{p['name']} {p['version']}")
o=['Rust crates used in Penelope','',]
for t,n in sorted(texts.items(),key=lambda x:-len(x[1])): o+=['='*70,'Applies to: '+', '.join(sorted(set(n))),'='*70,t,'']
o+=['='*70,'Crates that state their licence only in their metadata:',*sorted(miss)]
open(__import__('sys').argv[2],'w').write('\n'.join(o)); print(len(seen),len(texts),len(miss)); print([x for x in miss][:60]); print({P[i].get('license') for i in seen})
