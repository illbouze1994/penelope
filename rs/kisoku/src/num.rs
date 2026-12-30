//! 数を表す言葉を算用数字にする。言葉と値の表は言語の規則が持ち、組み立て方（足す、掛ける、くっつける）だけをここに置く。
use crate::{k, re::*, store::Lang};
struct W<'a> { s: &'a str, a: usize, b: usize }
fn words(t: &str) -> Vec<W<'_>> { let mut o: Vec<W> = vec![]; let mut from = None; for (i, c) in t.char_indices().chain([(t.len(), ' ')]) { if c.is_alphanumeric() { from.get_or_insert(i); } else if let Some(a) = from.take() { o.push(W { s: &t[a..i], a, b: i }) } } o }
/// くっつけて書かれた数の言葉を、表にある部分に分ける
fn split(w: &str, l: &Lang) -> Option<Vec<String>> { let mut r = w; let mut o = vec![]; let and = l.word(k!("and")); while !r.is_empty() { let n = (1..=r.len()).rev().filter(|i| r.is_char_boundary(*i)).find(|i| { let x = &r[..*i]; l.nums.contains_key(x) || l.big.contains_key(x) || x == l.word(k!("hund")) || (*i == r.len() && l.ords.contains_key(x)) || (!o.is_empty() && *i < r.len() && x == and) })?; o.push(r[..n].to_string()); r = &r[n..] } Some(o) }
pub struct Num { pub a: usize, pub b: usize, pub v: i64, /** 小数の部分 */ pub dec: String, /** 言葉をいくつ使ったか */ pub n: usize, /** 順番を表すか */ pub ord: bool, /** 終わりの大きな位の言葉と、その前までの値 */ pub tail: Option<(i64, String)> }
fn place(v: i64) -> i64 { let mut p = 1; while v > 0 && v % (p * 10) == 0 { p *= 10 } p }
/// 文に出る数を、左から順に
pub fn find(t: &str, l: &Lang) -> Vec<Num> {
    if l.nums.is_empty() { return vec![] }
    // 小文字にしても位置がずれないよう、長さの変わる字はそのまま残す
    let low: String = t.chars().map(|c| { let mut x = c.to_lowercase(); match (x.next(), x.next()) { (Some(y), None) if y.len_utf8() == c.len_utf8() => y, _ => c } }).collect(); let ws = words(&low); let glue = !l.word(k!("glue")).is_empty(); let (hund, and, point) = (l.word(k!("hund")), l.word(k!("and")), l.word(k!("point"))); let most = l.nums.keys().map(|k| k.split(' ').count()).max().unwrap_or(1);
    // 語を部分に分けて並べる。part = (言葉, 元の語の番号)
    let mut ps: Vec<(String, usize)> = vec![]; for (i, w) in ws.iter().enumerate() { let known = l.nums.contains_key(w.s) || l.big.contains_key(w.s) || l.ords.contains_key(w.s) || w.s == hund; match (glue && !known).then(|| split(w.s, l)).flatten() { Some(v) => ps.extend(v.into_iter().map(|x| (x, i))), None => ps.push((w.s.into(), i)) } }
    let near = |i: usize| i > 0 && i < ps.len() && { let (x, y) = (ps[i - 1].1, ps[i].1); x == y || matches!(&low[ws[x].b..ws[y].a], " " | "-") };
    let mut o = vec![]; let mut i = 0;
    while i < ps.len() {
        let from = i; let (mut total, mut cur, mut low_, mut last, mut any, mut ord, mut tail, mut dec) = (0i64, 0i64, i64::MAX, i64::MAX, false, false, None, String::new());
        while i < ps.len() && (i == from || near(i)) {
            let hit = (1..=most.min(ps.len() - i)).rev().filter(|n| (1..*n).all(|j| near(i + j))).find_map(|n| { let s = ps[i..i + n].iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(" "); l.nums.get(&s).map(|v| (n, *v, false)).or_else(|| l.ords.get(&s).map(|v| (n, *v, true))) });
            if let Some((n, v, od)) = hit { if cur > 0 || (any && total > 0) { if (10..=20).contains(&cur) && total == 0 && (10..100).contains(&v) && low_ != 100 && !l.word(k!("pairs")).is_empty() { cur *= 100 } else if v >= low_ || v == 0 { break } } else if any { break } cur += v; low_ = place(v); any = true; i += n; tail = None; if od { ord = true; break } }
            else if (ps[i].0 == hund || ps[i].0.strip_suffix('s') == Some(hund)) && !hund.is_empty() && cur < 100 && low_ != 100 { cur = cur.max(1) * 100; low_ = 100; any = true; i += 1; tail = None }
            else if let Some(&s) = l.big.get(&ps[i].0) { if total > 0 && cur == 0 && s > last { total *= s } else { if s >= last || (total > 0 && cur == 0) { break } total += cur.max(1) * s } tail = Some((total / s, ws[ps[i].1].s.to_string())).filter(|_| s >= 1_000_000 && total % s == 0); cur = 0; low_ = s; last = s; any = true; i += 1 }
            else if any && ps[i].0 == and && !and.is_empty() && low_ > 1 && near(i + 1) && ps.get(i + 1).is_some_and(|x| l.nums.get(&x.0).or(l.ords.get(&x.0)).is_some_and(|v| *v < low_ && *v > 0)) { i += 1 }
            else if any && dec.is_empty() && !point.is_empty() && point.split('|').any(|p| p == ps[i].0) && near(i + 1) && ps.get(i + 1).is_some_and(|x| l.nums.contains_key(&x.0)) { dec = l.nums[&ps[i + 1].0].to_string(); i += 2; break }
            else { break }
        }
        if any && i > from {
            // 語の途中では切らない
            if i < ps.len() && ps[i].1 == ps[i - 1].1 { while i < ps.len() && ps[i].1 == ps[i - 1].1 { i += 1 } continue }
            let (a, b) = (ws[ps[from].1].a, ws[ps[i - 1].1].b); o.push(Num { a, b, v: total + cur, dec, n: i - from, ord, tail: tail.map(|(v, w)| (v, t[b - w.len()..b].to_string())) })
        } else { i += 1 }
    }
    o
}
/// 字で数を書く言語の、数の並びを読む
fn place_value(s: &str, l: &Lang) -> Option<i64> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect(); let map: Vec<char> = l.word(k!("digitmap")).chars().collect();
    let to = |c: char| if c.is_ascii_digit() || map.contains(&c) && map.iter().position(|x| *x == c).is_some_and(|i| i % 2 == 1) { Some(c) } else { map.chunks(2).find(|p| p[0] == c).map(|p| p[1]) };
    if let Some(k) = s.chars().map(to).collect::<Option<String>>() { return Some(crate::rules::kan(&k)) } split(&s, l).map(|v| v.iter().filter_map(|x| l.nums.get(x)).sum())
}
fn group(v: i64, sep: &str) -> String { let s = v.to_string(); if v < 10_000 { return s } let mut o = String::new(); for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { o += sep } o.push(c) } o }
/// 数の言葉を算用数字に書き換える。all が偽なら、訳を誤りやすい大きさのものだけ
pub fn digits(t: &str, l: &Lang, all: bool) -> String {
    let mut o = t.to_string();
    if let Some(p) = l.pat(k!("numrun2")).filter(|_| all).or(l.pat(k!("numrun"))) {
        o = subf(p, &o, 0, |m| { let w = g(m, 0); let Some(v) = place_value(g(m, 1), l) else { return w.into() }; if !all && v < 11 && !w.contains(char::is_whitespace) && l.word(k!("numall")).is_empty() { return w.into() } let man = l.word(k!("man")); let oku = l.word(k!("oku")); let mut s = String::new(); let mut r = v;
            if v >= 100_000_000 { s += &format!("{}{oku}", v / 100_000_000); r = v % 100_000_000; if r > 0 { s.push(' ') } } if r >= 10_000 { s += &format!("{}{man}", r / 10_000); r %= 10_000; if r > 0 { s.push(' ') } } if r > 0 || v == 0 { s += &r.to_string() } if all { s = v.to_string() } w.replacen(g(m, 1), &s, 1) });
        return o;
    }
    let sep = l.word(k!("sep")).replace('_', "\u{a0}"); let dot = if l.word(k!("sep")) == "," { "." } else { "," };
    for n in find(t, l).iter().rev() {
        // 「4,6 Millionen」のように、前に数字がある大きな位は、そのまま残す
        if n.n == 1 && l.big.contains_key(&t[n.a..n.b].to_lowercase()) && t[..n.a].trim_end().ends_with(|c: char| c.is_ascii_digit()) { continue }
        let next = &t[n.b..]; if n.v == 1 && n.dec.is_empty() || l.pat(k!("numkeep")).is_some_and(|p| has(p, &format!("{}<{}>{}", tail(&t[..n.a], 20), &t[n.a..n.b], next.chars().take(20).collect::<String>()))) { continue }
        if !all && !(n.v > 1 && l.has(k!("partb"), &t[..n.a])) && (n.v < 13 && n.dec.is_empty() || n.n == 1 && matches!(n.v, 100 | 1000 | 1_000_000 | 1_000_000_000) || n.ord && !l.has(k!("ordok"), next)) { continue }
        let s = if !all { match &n.tail { Some((v, w)) => format!("{} {w}", group(*v, &sep)), None => group(n.v, &sep) } } else { n.v.to_string() }; let s = if n.dec.is_empty() { s } else { format!("{s}{dot}{}", n.dec) }; o.replace_range(n.a..n.b, &s);
    }
    o
}
/// 世紀などに使うローマ数字
fn roman(t: &str) -> String { subf(r"\b([XVI]{2,})(?:e|ème|er)?\b", t, 0, |m| { let v: Vec<i64> = g(m, 1).chars().map(|c| match c { 'X' => 10, 'V' => 5, _ => 1 }).collect(); (0..v.len()).map(|i| if v.get(i + 1).is_some_and(|n| *n > v[i]) { -v[i] } else { v[i] }).sum::<i64>().to_string() }) }
fn tail(s: &str, n: usize) -> String { let v: Vec<char> = s.chars().collect(); v[v.len().saturating_sub(n)..].iter().collect() }
/// 訳の前後を比べるための、文に出る数。1 は冠詞と区別できないので数えない
pub fn list(t: &str, l: &Lang) -> Vec<i64> {
    let t = roman(t); let t = l.pat(k!("numskip")).map_or(t.clone(), |p| sub(p, " _ ", &t)); let t = digits(&l.run(k!("time"), &t, &mut vec![]), l, true); let mut o = vec![];
    for m in caps(r"(\d{1,3}(?:[.,\x{a0}\x{202f} ]\d{3})+(?!\d)|\d+)(?:[.,](\d{1,2})(?!\d))?\s?([\p{L}]+)?", &t) {
        let v: i64 = g(&m, 1).chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0); let d = g(&m, 2); let w = g(&m, 3).to_lowercase();
        let s = l.big.get(&w).copied().or_else(|| w.chars().next().and_then(|c| match c { '만' | '万' => Some(10_000), '억' | '亿' => Some(100_000_000), '천' | '千' => Some(1000), _ => None }));
        match s { Some(s) => { o.push(v.saturating_mul(s) + d.parse::<i64>().map_or(0, |x| x * s / 10i64.pow(d.len() as u32))) } None => { o.push(v); if let Ok(x) = d.parse() { o.push(x) } } }
    }
    // 「3만 5000」のように、位で分けて書いた一つの数
    let mut r: Vec<i64> = vec![]; for v in o { match r.last_mut() { Some(p) if *p >= 10_000 && *p % 10_000 == 0 && v < 10_000 && v >= 100 && l.pat(k!("numrun")).is_some() => *p += v, _ => r.push(v) } }
    r.retain(|v| *v != 1); r
}
/// 時刻の規則の中で使う、小さな数
pub fn small(x: &str, l: &Lang) -> Option<i64> { if !l.word(k!("digitmap")).is_empty() { return place_value(x, l) } let x = x.trim().to_lowercase(); find(&x, l).first().map(|n| n.v).or_else(|| x.parse().ok()) }
