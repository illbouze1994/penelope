//! 一文の下ごしらえ、肯定と否定、数字、訳したあとの点検、題材の語。
use crate::{k, re::*, store::{Lang, View, h, lang, other}};
use serde_json::Value;
use std::collections::HashMap;
fn dv(c: char) -> Option<i64> { "〇一二三四五六七八九".chars().position(|x| x == c).map(|x| x as i64).or(c.to_digit(10).map(i64::from)).or(match c { '０'..='９' => Some(c as i64 - '０' as i64), _ => None }) }
/// 漢数字と算用数字を数にする
pub fn kan(s: &str) -> i64 {
    let (mut total, mut sec, mut num) = (0i64, 0i64, 0i64);
    for c in s.chars() {
        if let Some(d) = dv(c) { num = num.saturating_mul(10).saturating_add(d) }
        else if let Some(u) = match c { '十' => Some(10), '百' => Some(100), '千' => Some(1000), _ => None } { sec = sec.saturating_add(num.max(1).saturating_mul(u)); num = 0 }
        else if let Some(b) = match c { '万' => Some(10_000), '億' => Some(100_000_000), _ => None } { total = total.saturating_add((sec.saturating_add(num)).max(1).saturating_mul(b)); sec = 0; num = 0 }
    }
    total.saturating_add(sec).saturating_add(num)
}
fn nth(l: &Lang, k: u64, x: &str) -> Option<i64> { l.word(k).split(' ').position(|w| !w.is_empty() && w == x).map(|i| i as i64) }
fn unit(l: &Lang, x: &str) -> Option<i64> { nth(l, k!("units"), x).or_else(|| nth(l, k!("tens"), x).map(|i| i * 10 + 20)) }
fn scale(l: &Lang, x: &str) -> Option<i64> { nth(l, k!("scale"), x).map(|i| [100, 1000, 1_000_000, 1_000_000_000][i.min(3) as usize]) }
/// 数の言葉の表を持つ言語か（日本語と英語は、前からの読み方のまま）
fn has_nums(l: &Lang) -> bool { !l.nums.is_empty() }
/// 時刻などに出る、小さな数の言い方
pub fn small(x: &str, l: &Lang) -> i64 { if has_nums(l) { return crate::num::small(x, l).unwrap_or(0) } if !x.is_empty() && x.chars().all(|c| dv(c).is_some() || c == '十') { return kan(x) } x.parse().unwrap_or_else(|_| x.to_lowercase().split([' ', '-']).filter_map(|w| unit(l, w)).sum()) }
/// 数を漢字で書く言語
fn by_place(t: &str, l: &Lang) -> Vec<i64> {
    let t: String = t.chars().map(|c| if ('０'..='９').contains(&c) { char::from_u32(c as u32 - '０' as u32 + 48).unwrap_or(c) } else { c }).collect();
    let mut o: Vec<i64> = l.pat(k!("num")).map(|p| caps(p, &t).iter().map(|m| kan(&g(m, 1).replace(',', ""))).collect()).unwrap_or_default();
    if let Some(m) = l.cap(k!("num2"), &t) { o.insert(0, kan(g(&m, 1))) }
    o
}
/// 数を単語で並べる言語
fn by_word(t: &str, l: &Lang) -> Vec<i64> {
    let s = |k: u64, r: &str, t: &str| l.pat(k).map_or(t.to_string(), |p| sub(p, r, t)); let t = s(k!("thou"), "", &s(k!("numskip"), " _ ", &t.to_lowercase())).replace('-', " ");
    let (mut o, mut total, mut cur, mut on, mut prev) = (vec![], 0i64, 0i64, false, String::new());
    for m in l.pat(k!("tok")).map(|p| caps(p, &t)).unwrap_or_default() {
        let k = g(&m, 0);
        macro_rules! end { () => { if on { o.push(total + cur) } total = 0; cur = 0; on = false; } }
        if k.chars().all(|c| c.is_ascii_digit()) { end!(); cur = k.parse().unwrap_or(0); on = true }
        else if let Some(v) = unit(l, k) {
            if let (true, Some(p)) = (on, unit(l, &prev)) { if !(p >= 20 && v < 10) { if total == 0 && (10..=20).contains(&cur) && v >= 10 { cur *= 100 } else { end!(); } } }
            cur += v; on = true
        } else if let Some(v) = nth(l, k!("ord"), k).map(|x| x.max(1)).or((k == l.word(k!("twice"))).then_some(2)) { end!(); o.push(v) }
        else if let (true, Some(s)) = (on, scale(l, k)) { if s == 100 { cur = cur.saturating_mul(100) } else { total = total.saturating_add(cur.saturating_mul(s)); cur = 0 } }
        else if k == l.word(k!("and")) && on && scale(l, &prev).is_some() {} else { end!(); }
        prev = k.into();
    }
    if on { o.push(total + cur) }
    o
}
pub fn numbers(t: &str, l: &str) -> Vec<i64> { let l = lang(l); if has_nums(l) { return crate::num::list(t, l) } if l.word(k!("units")).is_empty() { by_place(t, l) } else { by_word(t, l) } }
#[derive(Default, Clone, Debug)]
pub struct A { pub plain: String, pub pol: &'static str, pub nums: Vec<i64>, pub flags: Vec<&'static str>, pub terms: Vec<Term> }
#[derive(Default, Clone, Debug)]
pub struct Term { pub heard: String, pub targets: Vec<String>, pub weight: f64, /** 日常の意味と見分けられると言えるか */ pub sure: bool, /** ほかの題材の語と一緒に出たときなら使ってよいか */ pub near: bool, /** 日常の語と同じ形だと、表に書いてあるか */ pub common: bool, /** 題材からではなく、分野の用語表から来た語か */ pub table: bool, /** 用語表の分野 */ pub field: String }
pub fn analyze(t: &str, code: &str) -> A {
    let l = lang(code); let mut no = vec![]; let p = l.run(k!("norm"), t.trim(), &mut no); let low = p.to_lowercase();
    let e = l.run(k!("end"), &p, &mut no); let b = l.run(k!("tag"), &low, &mut no); let m = l.run(k!("mask"), &b, &mut no); let n = p.chars().count(); let last: String = p.chars().skip(n.saturating_sub(6)).collect();
    let w = View { p: &p, e: &e, t: &last, b: &b, m: &m, v: "", q: p.ends_with(['?', '？']), tag: b != low };
    let (pol, mut flags) = l.pol.iter().find(|c| c.ok(&w)).map_or(("pos", vec![]), |c| (c.pol, if c.code == "-" { vec![] } else { vec![c.code] }));
    flags.extend(l.flag.iter().filter(|c| c.ok(&w)).map(|c| c.code)); let nums = numbers(&p, code); A { pol, nums, flags, terms: vec![], plain: p }
}
/// 訳したあとの点検。空なら合格
pub fn check(src: &str, l: &str, out: &str) -> Vec<String> { check_to(src, l, out, other(l)) }
/// 訳した先の言語を言って点検する
pub fn check_to(src: &str, l: &str, out: &str, to: &str) -> Vec<String> {
    let new = has_nums(lang(l)) || has_nums(lang(to)); if lang(l).pol.is_empty() || lang(to).pol.is_empty() { return vec![] }
    // 英語の「2.5 million」は、桁を開いてから数える
    let months = |t: &str, l: &str| if new && l == "ja" { sub(r"(?:十[一二]?|[一二三四五六七八九]|\d{1,2})月(?!間)", "", t) } else { t.to_string() };
    let open = |t: &str, l: &str| if new && l == "en" { subf(r"(?i)\b(\d+)\.(\d+) (million|billion)", t, 0, |m| { let u: f64 = if g(m, 3).eq_ignore_ascii_case("million") { 1e6 } else { 1e9 }; ((format!("{}.{}", g(m, 1), g(m, 2)).parse::<f64>().unwrap_or(0.) * u).round() as i64).to_string() }) } else { t.to_string() };
    let (mut a, mut b) = (analyze(&months(&open(src, l), l), l), analyze(&months(&open(out, to), to), to)); if new { for x in [&mut a, &mut b] { x.nums.retain(|v| ![1, 1_000_000, 1_000_000_000].contains(v)); // 部分否定、二重否定、対比は、言語ごとに形が違うので、食い違いとみなさない
        if x.flags.iter().any(|f| [k!("pa"), k!("d2"), k!("al"), k!("ag"), k!("q2"), k!("pl"), k!("on"), k!("ct"), k!("bc"), k!("lx")].contains(&h(f))) { x.pol = "unsure" } } } let mut r = vec![]; let soft = |x: &A| x.flags.iter().any(|f| h(f) == k!("lx"));
    if a.pol != "unsure" && b.pol != "unsure" && a.pol != b.pol && !soft(&a) && !soft(&b) { r.push(format!("肯定・否定が違う: {} → {}", a.pol, b.pol)) }
    let (mut x, mut y) = (a.nums.clone(), b.nums.clone()); x.sort(); y.sort(); if x != y { r.push(format!("数字が違う: {:?} → {:?}", a.nums, b.nums)) }
    r
}
// ---------- 題材ごとの語。中身は持たず、題材のデータから受け取る ----------
type Ix = HashMap<String, Vec<usize>>;
pub struct Book { terms: Vec<Value>, ix: HashMap<String, Ix>, long: HashMap<String, usize>, guards: HashMap<String, String>, sure: HashMap<String, Vec<(String, String)>>, /** 題材に出る人。呼び方と、分かれば f か m */ pub people: Vec<(String, String)>, /** 題材の書き手の呼び方 */ pub author: Option<String> }
fn strs<'a>(v: &'a Value) -> impl Iterator<Item = &'a str> { v.as_array().into_iter().flatten().filter_map(|x| x.as_str()) }
fn weight(t: &Value) -> f64 { t["weight"].as_f64().unwrap_or(0.) }
impl Book {
    pub fn new(j: &str) -> anyhow::Result<Self> { Self::with(j, &[]) }
    /// langs は、日本語と英語のほかに使う言語。使う言語の呼び方だけを表から足す
    pub fn with(j: &str, langs: &[&str]) -> anyhow::Result<Self> {
        let mut b: Value = serde_json::from_str(j)?; add_terms(&mut b, crate::store::table(), &[])?; add_labels(&mut b, langs);
        // 自動で選んだ訳は、確からしいものだけ使う
        let good = |t: &&Value| !t["id"].as_str().unwrap_or("").starts_with('d') || (t["confidence"].as_f64().unwrap_or(0.) >= 0.6);
        let terms: Vec<Value> = b["terms"].as_array().into_iter().flatten().filter(good).cloned().collect(); let (mut ix, mut long): (HashMap<String, Ix>, HashMap<String, usize>) = Default::default();
        // 人の呼び方は、いつも確かな語として足す
        let terms: Vec<Value> = terms.into_iter().chain(b["people"].as_array().into_iter().flatten().filter(|p| p["en"].is_string()).map(|p| serde_json::json!({"en": p["en"], "ja": p["forms"][0], "en_forms": [p["en"]], "ja_forms": p["forms"], "weight": 30.0, "confidence": 1.0, "preferred": true}))).collect();
        let mut ls: Vec<String> = terms.iter().filter_map(|t| t.as_object()).flat_map(|o| o.keys().filter_map(|k| k.strip_suffix("_forms").map(String::from))).collect(); ls.sort(); ls.dedup();
        for l in ls {
            let mut m = Ix::new(); let key = format!("{l}_forms"); for (i, t) in terms.iter().enumerate() { for f in strs(&t[&key]).filter(|f| !f.trim().is_empty()) { let v = m.entry(key_of(f, lang(&l))).or_default(); if v.last() != Some(&i) { v.push(i) } } }
            long.insert(l.clone(), m.keys().map(|k| k.chars().count()).max().unwrap_or(0)); ix.insert(l, m);
        }
        let sure = b["heard_as"].as_object().into_iter().flatten().map(|(l, v)| (l.clone(), v.as_array().into_iter().flatten().filter(|h| h["sure"] == true).filter_map(|h| Some((format!("(?i){}", h["pattern"].as_str()?), h["term"].as_str()?.replace('$', "$$")))).collect())).collect();
        let people = b["people"].as_array().into_iter().flatten().flat_map(|p| strs(&p["forms"]).map(|f| (f.to_string(), p["g"].as_str().unwrap_or("").to_string())).collect::<Vec<_>>()).collect();
        Ok(Book { terms, ix, long, sure, people, author: b["people"].as_array().into_iter().flatten().find(|p| p["author"] == true).and_then(|p| strs(&p["forms"]).next().map(String::from)), guards: b["guards"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.to_lowercase(), format!("(?i){}", v.as_str()?)))).collect() })
    }
    /// 聞き取りに教える名前。読みが字のままのもの（片仮名）だけを、題材でよく出る順に
    pub fn names(&self, n: usize) -> Vec<String> {
        let mut v: Vec<(f64, String)> = vec![]; for t in self.terms.iter().filter(|t| t["table"] != true) { for f in strs(&t["ja_forms"]) { if f.chars().count() >= 4 && f.chars().all(|c| ('ァ'..='ヶ').contains(&c) || "ー・".contains(c)) && !v.iter().any(|x| x.1 == f) { v.push((weight(t), f.into())) } } }
        v.sort_by(|a, b| b.0.total_cmp(&a.0)); v.into_iter().take(n).map(|x| format!("{0}={0}", x.1)).collect()
    }
    /// 題材の語の、書き方の一覧。分野の用語表から足した語は含めない
    pub fn forms(&self, l: &str) -> impl Iterator<Item = &String> { self.ix.get(l).into_iter().flat_map(|m| m.iter()).filter(|(_, v)| v.iter().any(|i| self.terms[*i]["table"] != true)).map(|x| x.0) }
    pub fn find(&self, text: &str, l: &str) -> Vec<Term> { self.find_to(text, l, other(l)) }
    pub fn find_to(&self, text: &str, l: &str, to: &str) -> Vec<Term> {
        let (text, r) = (text.replace('’', "'"), lang(l)); let (mut out, mut seen) = (vec![], vec![]); let Some(ix) = self.ix.get(l) else { return out }; let old = [l, to].iter().all(|x| ["ja", "en"].contains(x)); let on = |i: usize| !old || self.terms[i]["only"] != true; let words = r.pat(k!("word")).is_some();
        // 語が何万あっても速いよう、式にせず、長い方から表で引く
        let cs: Vec<(usize, char)> = text.char_indices().collect(); let at = |i: usize| cs.get(i).map_or(text.len(), |c| c.0); let same = |i: usize| i > 0 && i < cs.len() && { let (a, b) = (cs[i - 1].1, cs[i].1); if words { (a.is_alphanumeric() || a == '_') && (b.is_alphanumeric() || b == '_') } else { let f = |c: char| if ('ァ'..='ヺ').contains(&c) || c == 'ー' { 1 } else if c.is_ascii_alphanumeric() { 2 } else { 0 }; f(a) > 0 && f(a) == f(b) } };
        let stems = !r.word(k!("infl")).is_empty(); let part = |i: usize| r.pat(k!("particle")).is_some_and(|p| has(p, &text[at(i)..])); let hangul = |i: usize| i > 0 && i < cs.len() && [cs[i - 1].1, cs[i].1].iter().all(|c| ('가'..='힣').contains(c)); let ko = r.pat(k!("particle")).is_some();
        let mut i = 0; while i < cs.len() {
            if same(i) || (ko && hangul(i)) { i += 1; continue }
            let Some((n, key)) = (1..=(self.long.get(l).copied().unwrap_or(0) + 2).min(cs.len() - i)).rev().filter(|n| !same(i + n) && (!ko || !hangul(i + n) || part(i + n))).find_map(|n| { let raw = &text[at(i)..at(i + n)]; let low = if stems { if raw.ends_with(|c: char| !c.is_alphanumeric()) { return None } key_of(raw, r) } else { raw.to_lowercase() }; let ok = |x: &str| if stems { ix.get(x).is_some_and(|v| v.iter().any(|t| strs(&self.terms[*t][format!("{l}_forms")]).any(|f| (!caps_only(f) || raw.starts_with(f)) && case_ok(f, raw, &text[..at(i)], l)))) } else { ix.get(x).is_some_and(|v| v.iter().filter(|t| on(**t)).any(|t| strs(&self.terms[*t][format!("{l}_forms")]).any(|f| f.to_lowercase() == x && (!caps_only(f) || raw.starts_with(f))))) };
                if n == 1 && !words { return r.pat(k!("one")).is_none_or(|o| { let o = o.replace('%', &fancy_regex::escape(raw)); re(&o).find_iter(&text).flatten().any(|m| m.start() == at(i)) }).then_some(()).filter(|_| ok(&low)).map(|_| (n, low)) }
                if ok(&low) { return Some((n, low)) } if words && !stems { for e in ["'s", "s"] { if let Some(x) = low.strip_suffix(e) { if ok(x) { return Some((n, x.to_string())) } } } } None }) else { i += 1; continue };
            let (from, to_) = (at(i), at(i + n)); let raw = &text[from..to_]; i += n;
            let Some(ts) = ix.get(&key) else { continue }; if seen.contains(&key) { continue }
            if let Some(gd) = self.guards.get(&key) {
                let b: Vec<char> = text[..from].chars().collect(); let a: String = text[to_..].chars().take(15).collect();
                if has(gd, &format!("{}<{}>{a}", b[b.len().saturating_sub(25)..].iter().collect::<String>(), raw)) { continue }
            }
            let guarded = self.guards.contains_key(&key); seen.push(key); let mut ts: Vec<&Value> = ts.iter().filter(|i| on(**i)).map(|i| &self.terms[*i]).collect(); if ts.is_empty() { continue } ts.sort_by(|a, b| (a["preferred"] != true).cmp(&(b["preferred"] != true)).then(weight(b).total_cmp(&weight(a))));
            let top = ts[0]["preferred"] == true; let least = weight(ts[0]) * 0.7; let mut tg: Vec<String> = vec![]; for t in ts.iter().filter(|t| !top || (t["preferred"] == true && weight(t) >= least)) { let x = t[to].as_str().unwrap_or("").to_string(); if !x.is_empty() && !tg.contains(&x) { tg.push(x) } }
            let tg = if l == to { vec![] } else { tg }; if !tg.is_empty() { out.push(Term { heard: raw.into(), targets: tg, weight: weight(ts[0]), sure: guarded || ts[0]["preferred"] == true, near: ts[0]["confidence"].as_f64().unwrap_or(1.) >= 0.8, common: ts[0]["everyday"] == true || ts[0][format!("{l}_everyday")] == true, table: ts[0]["table"] == true, field: ts[0]["field"].as_str().unwrap_or("").into() }) }
        }
        out
    }
    pub fn analyze(&self, text: &str, l: &str) -> A { self.analyze_to(text, l, other(l)) }
    pub fn analyze_to(&self, text: &str, l: &str, to: &str) -> A { let mut t = text.to_string(); for (p, r) in self.sure.get(l).into_iter().flatten() { t = sub(p, r, &t) } let mut a = analyze(&t, l); a.terms = self.find_to(&a.plain, l, to); a }
}

/// 文の途中で大文字で始まる語は名前らしいので、小文字の用語とみなさない。ドイツ語は、逆に小文字の語を名詞とみなさない
fn case_ok(form: &str, raw: &str, before: &str, l: &str) -> bool {
    let up = |s: &str| s.chars().next().is_some_and(char::is_uppercase); let b = before.trim_end(); let start = b.is_empty() || b.ends_with(['.', '?', '!', ':', '…', '¿', '¡']);
    if l == "de" { form.contains(' ') || up(raw) || !up(form) } else { start || !up(raw) || up(form) }
}
/// 語形の変わる言語では、語ごとに終わりを落とした形で引く。短い語は、別の語と混ざるのでそのまま
pub(crate) fn key_of(s: &str, l: &Lang) -> String {
    let s = s.to_lowercase(); let infl = l.word(k!("infl")); if infl.is_empty() { return s }
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| { let n = w.chars().count(); let c = infl.split(' ').filter(|e| n >= e.chars().count() + 4).find_map(|e| w.strip_suffix(e)).unwrap_or(w); if l.word(k!("fold")).is_empty() { c.to_string() } else { c.chars().map(|c| match c { 'ä' => 'a', 'ö' => 'o', 'ü' => 'u', c => c }).collect() } }).collect::<Vec<_>>().join(" ")
}
/// ほかの言語の呼び方を、日本語か英語の同じ語に足す。題材が自分で持っている呼び方は変えない
fn add_labels(b: &mut Value, langs: &[&str]) {
    let rows: Vec<(String, String)> = crate::store::table().lines().skip(1).map(|l| { let mut c = l.split('\t'); (c.next().unwrap_or("").to_lowercase(), c.next().unwrap_or("").to_lowercase()) }).collect(); let Some(ts) = b["terms"].as_array_mut() else { return };
    let mut at: HashMap<String, usize> = HashMap::new(); for (i, t) in ts.iter().enumerate() { for f in ["ja_forms", "en_forms"].into_iter().flat_map(|k| strs(&t[k]).map(str::to_lowercase).collect::<Vec<_>>()) { at.entry(f).or_insert(i); } }
    for l in langs.iter().filter(|l| !["ja", "en"].contains(l)) { for x in crate::store::labels(l).lines() {
        let c: Vec<&str> = x.split('\t').collect(); // 日英では意味が割れるので外した語。ほかの言語と組むときだけ使う
        if let Some((ja, en)) = c[0].split_once('=') { let (lj, le) = (ja.to_lowercase(), en.to_lowercase()); if !at.contains_key(&lj) && !at.contains_key(&le) { at.insert(lj.clone(), ts.len()); at.insert(le.clone(), ts.len()); ts.push(serde_json::json!({"en": en, "ja": ja, "en_forms": [en], "ja_forms": [ja], "weight": 5.0, "confidence": 0.9, "table": true, "only": true})) } }
        let own = c[0].split_once('=').map(|(a, b)| (a.to_lowercase(), b.to_lowercase())); let Some((ja, en)) = own.as_ref().or_else(|| c[0].parse::<usize>().ok().and_then(|i| rows.get(i))) else { continue }; let (Some(i), Some(name)) = (at.get(ja).filter(|i| at.get(en) == Some(i)), c.get(1)) else { continue }; let t = &mut ts[*i]; if t[*l].is_string() { continue }
        t[*l] = (*name).into(); t[format!("{l}_forms")] = std::iter::once(*name).chain(c.get(2).into_iter().flat_map(|a| a.split('|')).filter(|a| !a.is_empty())).collect::<Vec<_>>().into(); if c.get(3) == Some(&"1") { t[format!("{l}_everyday")] = true.into() }
    } }
}

/// 頭字語（IT、US など）。小文字の it や us とは別の語
fn caps_only(f: &str) -> bool { f.chars().count() <= 5 && f.chars().filter(|c| c.is_uppercase()).count() >= 2 }
/// 分野の用語表（TSV。1行目が列の名前で、ja, en, ja_alt, en_alt, field, ambig, everyday を読む）を、題材のデータに足す。返す文字列を Kisoku::new に渡す。
/// 題材に元からある語を優先し、ambig=1 の語は使わない。fields が空なら全部の分野。表の中身は埋め込まず、別ファイルのまま読む
pub fn merge_terms(book: &str, tsv: &str, fields: &[&str]) -> anyhow::Result<String> {
    let mut b: Value = serde_json::from_str(book)?; add_terms(&mut b, tsv, fields)?; Ok(b.to_string())
}
fn add_terms(b: &mut Value, tsv: &str, fields: &[&str]) -> anyhow::Result<()> {
    let mut ls = tsv.lines(); let head: Vec<&str> = ls.next().unwrap_or("").trim_start_matches('\u{feff}').split('\t').collect(); let at = |n: &str| head.iter().position(|x| x.trim() == n);
    let (Some(j), Some(e)) = (at("ja"), at("en")) else { anyhow::bail!("用語表に ja と en の列がありません") }; let o = b.as_object_mut().ok_or_else(|| anyhow::anyhow!("題材のデータの形が違います"))?;
    let list = o.entry("terms").or_insert(Value::Array(vec![])).as_array_mut().ok_or_else(|| anyhow::anyhow!("題材のデータの形が違います"))?;
    let mut have: std::collections::HashSet<String> = list.iter().flat_map(|t| ["ja_forms", "en_forms"].into_iter().flat_map(|k| strs(&t[k]).map(str::to_lowercase).collect::<Vec<_>>())).collect();
    for l in ls {
        let c: Vec<&str> = l.split('\t').map(str::trim).collect(); let col = |n: &str| at(n).and_then(|i| c.get(i)).copied().unwrap_or(""); let (ja, en) = (c.get(j).copied().unwrap_or(""), c.get(e).copied().unwrap_or(""));
        if ja.is_empty() || en.is_empty() || col("ambig") == "1" || !(fields.is_empty() || fields.contains(&col("field"))) { continue }
        let f = |m: &str, k: &str| std::iter::once(m).chain(col(k).split('|')).map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect::<Vec<_>>(); let (jf, ef) = (f(ja, "ja_alt"), f(en, "en_alt"));
        if jf.iter().chain(&ef).any(|x| have.contains(&x.to_lowercase())) { continue } have.extend(jf.iter().chain(&ef).map(|x| x.to_lowercase()));
        list.push(serde_json::json!({"en": en, "ja": ja, "en_forms": ef, "ja_forms": jf, "weight": 5.0, "confidence": 0.9, "everyday": col("everyday") == "1", "table": true, "field": col("field")}));
    }
    Ok(())
}
