"""clamscan の出力を読み、許していない検出が1件でもあれば止める。"""
import datetime, hashlib, re, sys, tomllib
out, allow = open(sys.argv[1], encoding="utf-8", errors="replace").read(), tomllib.load(open(sys.argv[2], "rb")).get("allow", [])
if "Infected files:" not in out: sys.exit("検査が最後まで進んでいません / the scan did not finish")
today, bad = datetime.date.today(), 0
for path, sig in re.findall(r"^(.+): (\S+) FOUND$", out, re.M):
    h = hashlib.sha256(open(path, "rb").read()).hexdigest()
    a = next((a for a in allow if a["signature"] == sig and a["sha256"].lower() == h and a["until"] >= today and a["reason"].strip()), None)
    print(f"{'許可 / allowed' if a else 'NG'}  {sig}  {path}  sha256={h}" + (f"  {a['until']}まで: {a['reason']}" if a else "")); bad += not a
n = int(re.search(r"Infected files: (\d+)", out)[1])
if n and not re.search(r" FOUND$", out, re.M): bad += n
print("合格 / passed" if not bad else f"不合格 / failed: {bad}"); sys.exit(1 if bad else 0)
