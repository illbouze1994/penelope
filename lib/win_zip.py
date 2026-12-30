import zipfile,os
z=zipfile.ZipFile('/tmp/Penelope_Windows.zip','w',zipfile.ZIP_DEFLATED,compresslevel=6); R='/tmp/winpk'
for r,d,f in os.walk(R):
    d.sort()
    for x in sorted(f):
        p=os.path.join(r,x); i=zipfile.ZipInfo.from_file(p,os.path.relpath(p,R)); i.compress_type=zipfile.ZIP_DEFLATED
        with open(p,'rb') as a, z.open(i,'w') as b:
            while c:=a.read(1<<22): b.write(c)
z.close()
