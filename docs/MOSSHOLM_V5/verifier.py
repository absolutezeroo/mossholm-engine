"""Verify the archive and optional successor without modifying files."""
from pathlib import Path
import hashlib,sys,zipfile,json
root=Path(__file__).resolve().parent
def check(ok,details):
    if not ok: raise SystemExit(details)
for filename,digest in json.loads((root/'empreintes.json').read_text(encoding='utf-8')).items():
    f=root/filename
    check(f.is_file() and hashlib.sha256(f.read_bytes()).hexdigest()==digest,filename)
with zipfile.ZipFile(root/'MOSSHOLM_AUDIT_V4_AGENT.zip') as archive:
    v4=archive.read('MOSSHOLM_V4/MOSSHOLM_AUDIT_CONCEPTION_V4.md')
v5=(root/'MOSSHOLM_AUDIT_CONCEPTION_V5.md').read_bytes()
check(v5.endswith(v4),'V4 incomplète')
for prefix,count in [('O',9),('E',10)]:
    for i in range(1,count+1):
        key=f'| {prefix}{i:02} · '
        check(v5.count(key.encode())==1,key)
print('OK | empreintes et V4 intégrale,',len(v4.splitlines()),'lignes, neuf outils et dix pistes')
if len(sys.argv)>1:
    it=iter(Path(sys.argv[1]).read_text(encoding='utf-8-sig').splitlines())
    for i,s in enumerate(v5.decode('utf-8-sig').splitlines(),1):
        check(s in it,f'Vérifier la ligne V5 {i}')
    print('OK | lignes de la V5 conservées')
