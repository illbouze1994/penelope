# 足りない外部の名前を、それを持つ枠組みに割り当てて、つなぐための目次(.tbd)を作る。中身は入らない
import sys,re,glob,os
root=sys.argv[1]; und=open(sys.argv[2]).read().split()
own={}
for f in glob.glob(os.path.expanduser('~/.cargo/registry/src/*/*/src/**/*.rs'),recursive=True):
    if not re.search(r'/(objc2|dispatch2|block2|core-foundation|coreaudio|security-framework|system-configuration|cpal|wry|tao|muda|netdev|iroh|rustls-platform)',f): continue
    c=None
    for l in open(f,errors='ignore'):
        m=re.search(r'link\(name = "(\w+)", kind = "framework"\)',l)
        if m: c=m[1]
        for n in re.findall(r'(?:fn|static(?: mut)?) (\w+)\s*[(:<]',l):
            if c: own.setdefault(n,c)
import json
extra=json.load(open(sys.argv[3])) if len(sys.argv)>3 else {}
by={}
for u in und:
    n=u[1:]; k=extra.get(n) or own.get(n); by.setdefault(k,[]).append(u)
print({k:len(v) for k,v in by.items()}); print('NONE',by.get(None))
fw=set(open(sys.argv[2]+'.fw').read().split())|{k for k in by if k and not k.startswith('/')}
def tbd(p,inst,s):
    os.makedirs(os.path.dirname(p),exist_ok=True)
    open(p,'w').write(f"--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos, x86_64-macos ]\ninstall-name: '{inst}'\ncurrent-version: 1\ncompatibility-version: 1\nexports:\n  - targets: [ arm64-macos, x86_64-macos ]\n    symbols: [ {', '.join(s) or '_penelope_none'} ]\n...\n")
V={'CoreFoundation':'A','Foundation':'C','AppKit':'C','Cocoa':'A'}
for k in fw: tbd(f'{root}/F/{k}.framework/{k}.tbd',f'/System/Library/Frameworks/{k}.framework/Versions/{V.get(k,"A")}/{k}',by.get(k,[]))
tbd(f'{root}/L/libobjc.tbd','/usr/lib/libobjc.A.dylib',by.get('/objc',[])); tbd(f'{root}/L/libiconv.tbd','/usr/lib/libiconv.2.dylib',by.get('/iconv',[]))
