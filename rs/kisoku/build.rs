//! 規則を確かめて、一つの塊にする。規則の間違いはここで止まる。
//! private/ に規則一式があればそれを、無ければ sample/ の小さな見本を使う。見本のときは cfg(sample) が付く。
use std::{collections::BTreeMap, fs, path::PathBuf};
fn main() {
    let d = if PathBuf::from("private/rules").is_dir() { "private" } else { println!("cargo:rustc-cfg=sample"); "sample" };
    println!("cargo:rustc-check-cfg=cfg(sample)\ncargo:rerun-if-changed={}\ncargo:rerun-if-changed=sample\ncargo:rerun-if-changed=build.rs", if d == "private" { d } else { "private/.none" }); // 見本のときは毎回見直す。あとから置いた規則は、日付が古くて気づけないことがあるため
    let mut fs_: Vec<PathBuf> = fs::read_dir(format!("{d}/rules")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "txt")).collect(); fs_.sort();
    let mut all = String::new();
    for p in fs_ {
        let s = fs::read_to_string(&p).unwrap(); let name = p.file_stem().unwrap().to_string_lossy().to_string(); let mut mac: BTreeMap<String, String> = BTreeMap::new(); all += &format!("\u{1}{name}\n");
        // use 組の名前: rules/groups/ の組を、この言語の部品でそのまま広げる。この言語に無い部品を使う行は飛ばす
        let s: Vec<(bool, String)> = s.lines().flat_map(|l| match l.strip_prefix("use\t") { Some(g) => fs::read_to_string(format!("{d}/rules/groups/{}.txt", g.trim())).unwrap_or_else(|_| panic!("{name}: 組がない {g}")).lines().map(|x| (true, x.to_string())).collect::<Vec<_>>(), None => vec![(false, l.to_string())] }).collect();
        for (i, (group, l)) in s.iter().enumerate() {
            if *group && !l.starts_with('#') && lacks(l, &mac) { continue }
            if l.trim().is_empty() || l.starts_with('#') { continue }
            let at = format!("{name}:{}", i + 1);
            if let Some(x) = l.strip_prefix('@') { let (k, v) = x.split_once('\t').unwrap_or_else(|| panic!("{at}: 部品の形")); let v = expand(v, &mac, &at); if !v.contains('\t') { ok(&v, &at) } mac.insert(k.into(), v); continue }
            let l = expand(l, &mac, &at); let c: Vec<&str> = l.split('\t').collect();
            match c[0] {
                "pat" => { assert!(c.len() == 3, "{at}: 列の数"); ok(c[2], &at) }
                "do" => { assert!(c.len() >= 5, "{at}: 列の数"); ok(c[3], &at); for o in &c[5..] { cond(o, &at) } }
                "pol" => { assert!(c.len() >= 3 && ["pos", "neg", "partial", "unsure"].contains(&c[2]), "{at}: 列の数"); for o in &c[3..] { cond(o, &at) } }
                "flag" => for o in &c[2..] { cond(o, &at) },
                "say" | "word" | "term" => assert!(c.len() == 3, "{at}: 列の数"),
                x => panic!("{at}: 知らない種類 {x}"),
            }
            all += &l; all.push('\n');
        }
    }
    // 決まった短い返事は、意味を行、言語を列にした一枚の表から、すべての組み合わせを作る。欄は | 区切りで、先頭が訳に使う形
    let t = fs::read_to_string(format!("{d}/rules/say.tsv")).unwrap(); let mut ls = t.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')); let head: Vec<&str> = ls.next().unwrap().split('\t').collect(); let rows: Vec<Vec<&str>> = ls.map(|l| l.split('\t').collect()).collect();
    for r in &rows { assert!(r.len() == head.len(), "say.tsv: 列の数 {r:?}") }
    for (a, x) in head.iter().enumerate() { for (b, y) in head.iter().enumerate() { if a == b || (["ja", "en"].contains(x) && ["ja", "en"].contains(y)) { continue } all += &format!("\u{1}pair_{x}_{y}\n"); for r in &rows { let o = r[b].split('|').next().unwrap(); if o.is_empty() { continue } for f in r[a].split('|').filter(|f| !f.is_empty()) { all += &format!("say\t{f}\t{o}\n") } } } }
    // 口語表現と基本の単語のうち、モデルが間違えるもの。見つけた所に、訳を指定する
    for l in fs::read_to_string(format!("{d}/tables/idioms.tsv")).unwrap_or_default().lines().filter(|l| !l.starts_with('#')) { let c: Vec<&str> = l.split('\t').collect(); let at = format!("idioms.tsv: {}", c[0]); assert!(c.len() == 4, "{at}: 列の数 {l}"); ok(c[1], &at); for (t, x) in [("ja", c[2]), ("en", c[3])] { if !x.is_empty() { all += &format!("\u{1}pair_{}_{t}\nidi\t(?i){}\t{x}\n", c[0], c[1]) } } }
    for l in fs::read_to_string(format!("{d}/tables/words.tsv")).unwrap_or_default().lines().filter(|l| !l.starts_with('#')) { let c: Vec<&str> = l.split('\t').collect(); assert!(c.len() == 5, "words.tsv: 列の数 {l}"); all += &format!("\u{1}pair_{}_{}\n", c[0], c[1]); all += &if c[4] == "alone" { format!("say\t{}\t{}\n", c[2], c[3]) } else if ["ja", "zh"].contains(&c[0]) { format!("idi\t({})\t{}\n", c[2], c[3]) } else { format!("idi\t(?i)(?<!\\p{{L}})({})\t{}\n", c[2], c[3]) } }
    all += "\u{1}\u{2}\n"; all += &fs::read_to_string(format!("{d}/tables/terms_cc0.tsv")).unwrap();
    let mut ts: Vec<PathBuf> = fs::read_dir(format!("{d}/tables/labels")).map(|d| d.map(|e| e.unwrap().path()).collect()).unwrap_or_default(); ts.sort();
    for p in ts { all += &format!("\u{1}\u{3}{}\n", p.file_stem().unwrap().to_string_lossy()); all += &fs::read_to_string(&p).unwrap() }
    for n in ["senses", "topics"] { let t = fs::read_to_string(format!("{d}/tables/{n}.tsv")).unwrap(); for l in t.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) { assert!(l.split('\t').count() == 9, "{n}.tsv: 列の数 {l}") } all += &format!("\u{1}\u{3}#{n}\n{t}") }
    let (bin, a, b) = seal::pack(all.as_bytes()); let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    fs::write(out.join("r.bin"), bin).unwrap(); fs::write(out.join("k.rs"), format!("static A: [u32; 8] = {a:?}; static B: [u32; 8] = {b:?};")).unwrap();
}
fn lacks(l: &str, m: &BTreeMap<String, String>) -> bool { let mut r = l; while let Some(i) = r.find('<') { let t = &r[i + 1..]; match t.find('>') { Some(j) if j > 0 && t[..j].chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) => { if !m.contains_key(&t[..j]) { return true } r = &t[j + 1..] } _ => r = t } } false }
fn ok(p: &str, at: &str) { if let Err(e) = fancy_regex::Regex::new(p) { panic!("{at}: {e}: {p}") } }
fn cond(o: &str, at: &str) { let o = o.trim_start_matches('!'); if let Some((v, p)) = o.split_once('~') { assert!(["p", "e", "t", "b", "m", "v"].contains(&v), "{at}: 知らない条件 {o}"); ok(p, at) } else { assert!(["q", "all", "once", "tag", ""].contains(&o), "{at}: 知らない条件 {o}") } }
fn expand(l: &str, m: &BTreeMap<String, String>, at: &str) -> String {
    let mut o = String::new(); let mut r = l;
    while let Some(i) = r.find("<") { o += &r[..i]; let t = &r[i + 1..]; match t.find('>') { Some(j) if j > 0 && t[..j].chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) => { o += m.get(&t[..j]).unwrap_or_else(|| panic!("{at}: 部品がない {}", &t[..j])); r = &t[j + 1..] } _ => { o.push('<'); r = t } } }
    o + r
}
