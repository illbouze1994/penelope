"""OSV-Scanner の結果を読み、High以上（CVSS 7.0以上）か、深刻度の分からない弱点か、悪意のある部品があれば止める。
Fails on High or above (CVSS >= 7.0), on malware, and on vulnerabilities with no severity. Lower ones and "unmaintained" notices are only listed."""
import json, sys

def level(p, g):
    v = [x for x in p.get("vulnerabilities", []) if x["id"] in g["ids"]]
    if any(i.startswith("MAL-") for i in g["ids"]): return "malware", True
    # 「保守終了」などのお知らせ。弱点が見つかったという意味ではない
    info = {a.get("database_specific", {}).get("informational") for x in v for a in x.get("affected", [])} - {None}
    if info and "unsound" not in info: return "/".join(sorted(info)), False
    names = {str(x.get("database_specific", {}).get("severity", "")).upper() for x in v}
    score = float(g.get("max_severity") or 0)
    if score >= 7 or names & {"HIGH", "CRITICAL"}: return f"High {score or ''}".strip(), True
    if score or names & {"LOW", "MODERATE", "MEDIUM"}: return f"Medium/Low {score or ''}".strip(), False
    return "unsound" if info else "unknown", not info

def main(path):
    d = json.load(open(path, encoding="utf-8")); seen, bad = set(), 0
    for r in d.get("results") or []:
        for p in r["packages"]:
            for g in p.get("groups", []):
                k = (p["package"]["name"], p["package"]["version"], g["ids"][0])
                if k in seen: continue
                seen.add(k); name, stop = level(p, g); bad += stop
                s = next((x.get("summary", "") for x in p["vulnerabilities"] if x["id"] in g["ids"]), "")
                print(f"{'NG' if stop else '--'}  {name:14} {k[0]} {k[1]}  {k[2]}  {s}")
    print(f"High以上 / High or above: {bad}, その他 / other: {len(seen) - bad}")
    return 1 if bad else 0

if __name__ == "__main__": sys.exit(main(sys.argv[1]))
