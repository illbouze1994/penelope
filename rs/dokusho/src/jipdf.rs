//! 文字の入った事典のPDF（横書き2段組み）から、見出し、読み、原語、生没年、解説、執筆者を切り分ける。
//! 五十音などで分かれた複数のファイルは、頁番号の順につなぎ、重なる頁は1つにする。PDFに入っている文字だけを使う。
use crate::{jisho::{Book, Item}, text::{self, Sheet, pct}};
use anyhow::{Context, Result, bail};
use fancy_regex::Regex;
use std::{collections::{BTreeMap, HashMap}, path::PathBuf, sync::LazyLock};
use unicode_normalization::UnicodeNormalization;

macro_rules! re { ($n:ident, $r:expr) => { static $n: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap()); } }
const LG: &str = r"\[\s*(英|独|仏|ギ|ラ|伊|露|サ|パ|中|蘭|西|ア|ヘ|へ|チ|ペ|希|羅|梵|ロ|口|□|八|ハ|\+|[^\]\d\s]{1,3}(?=\]\s*[A-Za-zÀ-ž'‘]))[^\]]{0,6}\]";
const YR: &str = r"((?:前\s?)?\d{1,4}(?:\s?頃|\s?\?|世紀[^\s]{0,4})?(?:\[[^\]]{1,8}\])?\s?[-–—~]\s?(?:以[後前]|(?:前\s?)?\d{0,4}(?:\s?頃|\s?\?)?)(?:\[[^\]]{1,8}\])?|(?:前\s?)?\d{1,2}\s?世紀[^\s、。]{0,6})";
re!(LANG, LG); re!(LANG0, &format!(r"^\s*{LG}\s*")); re!(YEARS, YR);
fn is(r: &Regex, t: &str) -> bool { r.is_match(t).unwrap_or(false) }
fn at<'a>(r: &Regex, t: &'a str) -> Option<fancy_regex::Match<'a>> { r.find(t).ok().flatten() }
fn cap<'a>(r: &Regex, t: &'a str) -> Option<fancy_regex::Captures<'a>> { r.captures(t).ok().flatten() }
fn sub(r: &Regex, t: &str, to: &str) -> String { r.replace_all(t, to).into_owned() }
fn n(t: &str) -> usize { t.chars().count() }

/// 英数字と括弧の全角をそろえる。句読点は「、。」にする。
fn clean(t: &str) -> String {
    // 古い文字認識は「に」を「Ｋ」と読み違えることが多い
    re!(NI, "(?<=[ぁ-ヶ一-龥）」』〉、 ])Ｋ(?=\\s?[ぁ-ヶ一-龥、 ])");
    let t = if t.contains('Ｋ') { sub(&NI, t, "に") } else { t.to_string() };
    let mut o = String::with_capacity(t.len());
    for c in t.chars() { match c { '｢' => o.push('「'), '｣' => o.push('」'), '·' | '･' => o.push('・'), '〔' | '［' => o.push('['), '〕' | '］' => o.push(']'), '，' => o.push('、'), '．' => o.push('。'), '＊' | '゛' => o.push('*'), c if c.is_whitespace() => if !o.ends_with(' ') { o.push(' ') }, '\u{ad}' | '\u{e0100}'..='\u{e01ef}' => {} 'Ａ'..='Ｚ' | 'ａ'..='ｚ' | '０'..='９' | '（' | '）' | '－' | '？' | '：' | '；' | '／' | '～' => o.extend(c.nfkc()), c => o.push(c) } }
    // 文字認識に多い読み違いで、前後の字から決められるもの
    re!(EL, "(?<=[A-Za-zÀ-ž】])】|】(?=[a-z])"); re!(RU, "(?<=[ァ-ヶー])(?:儿|[ノﾉ]し|ノレ)|(?:[ノﾉ]し)(?=[ァ-ヶー])"); re!(TAG, r"(?:\[\s*)*[\[1lI|{(囗]?\s*([英萸奘莢]|独|仏|ギ|ラ|伊|露|サ|中)\s*[\])}!]\s*(?=[A-Za-zÀ-ž'])");
    if o.contains('】') { o = sub(&EL, &o, "l"); }
    if o.contains(['儿', 'し', 'レ']) { o = sub(&RU, &o, "ル"); }
    if o.contains([']', ')', '}', '!']) { o = sub(&TAG, &o, "[$1]").replace("[萸]", "[英]").replace("[奘]", "[英]").replace("[莢]", "[英]"); }
    o
}

/// 「見出し[ [英]…」のように重なった括弧を1つにする。
fn two(t: &str) -> String { re!(TWO, r"\[\s*(?=\[)|\s(?=\s)"); if t.contains('[') { sub(&TWO, t, "") } else { t.into() } }
struct Row { page: i64, right: bool, ind: f64, x0: f64, x1: f64, w: f64, t: String, ruby: String }
struct Leaf { rows: Vec<Row>, guide: String }
#[derive(Clone)]
struct L { x0: f64, y0: f64, x1: f64, y1: f64, t: String }

fn lines(s: &Sheet) -> Vec<L> { s.lines.iter().map(|l| L { x0: l.x0, y0: l.y0, x1: l.x1, y1: l.y1, t: clean(&l.t).trim().to_string() }).filter(|l| !l.t.is_empty()).collect() }
/// 紙面の上の、頁番号と「アイタ」のような見出しの案内。
fn top(s: &Sheet) -> (Option<i64>, String) {
    re!(NUM, r"(?:^|\s)(\d{1,4})(?:\s|$)"); re!(GUIDE, r"(?:^|[\s\d])([ァ-ヶー]{1,6})(?:[\s\d]|$)");
    let t = lines(s).into_iter().filter(|l| l.y1 < 0.062).map(|l| l.t).collect::<Vec<_>>().join(" ");
    (cap(&NUM, &t).and_then(|c| c[1].parse().ok()), cap(&GUIDE, &t).map(|c| c[1].to_string()).unwrap_or_default())
}
/// 1枚を左右の段に分け、行に組む。ふりがなは行に添える。
fn leaf(s: &Sheet, page: i64) -> Leaf {
    let l: Vec<L> = lines(s).into_iter().filter(|l| l.y1 >= 0.062).collect();
    if l.is_empty() { return Leaf { rows: vec![], guide: top(s).1 }; }
    let h = pct(l.iter().map(|l| l.y1 - l.y0).collect(), 0.5);
    let mut out = vec![];
    for right in [false, true] {
        let c: Vec<L> = l.iter().filter(|l| (l.x0 >= 0.497) == right).cloned().collect();
        if c.is_empty() { continue; }
        let full: Vec<&L> = c.iter().filter(|l| l.x1 - l.x0 > 0.3).collect();
        let left = if full.is_empty() { c.iter().map(|l| l.x0).fold(1., f64::min) } else { let mut v: Vec<f64> = full.iter().map(|l| l.x0).collect(); v.sort_by(f64::total_cmp); v[v.len() / 4] };
        let w = if full.is_empty() { 0.0165 } else { pct(full.iter().map(|l| (l.x1 - l.x0) / l.t.chars().map(|c| if c.is_ascii() { 0.5 } else { 1. }).sum::<f64>()).collect(), 0.5) };
        re!(KANA, "^[ぁ-んァ-ヶー ]+$");
        let (mut big, small): (Vec<L>, Vec<L>) = c.into_iter().partition(|l| l.y1 - l.y0 > 0.8 * h || !is(&KANA, &l.t));
        big.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        let mut r: Vec<(f64, Vec<L>, Vec<L>)> = vec![];
        for l in big { let y = (l.y0 + l.y1) / 2.; match r.last_mut() { Some(x) if (x.0 - y).abs() < 0.55 * h => x.1.push(l), _ => r.push((y, vec![l], vec![])) } }
        for s in small { let y = (s.y0 + s.y1) / 2.; if let Some(x) = r.iter_mut().min_by(|a, b| (a.0 - y).abs().total_cmp(&(b.0 - y).abs())) { x.2.push(s); } }
        for (_, mut v, mut k) in r {
            v.sort_by(|a, b| a.x0.total_cmp(&b.x0)); k.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            out.push(Row { page, right, ind: v[0].x0 - left, x0: v[0].x0 - left, x1: v.last().unwrap().x1 - left, w, t: two(&v.iter().map(|l| l.t.as_str()).collect::<Vec<_>>().join(" ")), ruby: k.iter().map(|l| l.t.replace(' ', "")).collect() });
        }
    }
    Leaf { rows: out, guide: top(s).1 }
}

#[derive(Default, Debug)]
struct Head { h: String, rd: String, o: Vec<(String, String)>, y: String, person: bool }
/// 見出しの行から、見出し語、原語、生没年を分ける。
fn head(first: &str, second: &str, ruby: &str) -> Head {
    re!(DE, r"\d$"); re!(DS, r"^\d"); re!(FOREIGN, r"^[^\u3040-\u30ff\u4e00-\u9fff\[*→『「〈【]*"); re!(TAIL, r"[\s,.;:、。]+$");
    re!(SL, "(?<=[ぁ-ヶー一-龥])\\s*/\\s*(?=[ぁ-ヶ一-龥])"); re!(BOOK, "^[rｒfΓ「](?=[^」]{1,20}[』亅」])");
    let first = sub(&BOOK, &sub(&SL, first, "/"), "『");
    let t = sub(&SL, &format!("{first}{}{second}", if is(&DE, &first) && is(&DS, second) { "" } else { " " }), "/").replace('亅', "』").trim().to_string();
    let t = two(&t);
    let b = |i: usize| n(&t[..i]);
    let m = at(&LANG, &t).map(|m| m.start()).filter(|i| b(*i) < 45);
    let ym = cap(&YEARS, &t).map(|c| (c.get(0).unwrap().start(), c[1].to_string()));
    let (mut o, mut y, mut person): (Vec<(String, String)>, String, bool) = (vec![], String::new(), false);
    let mut h: String;
    if let Some(i) = m {
        h = t[..i].into();
        let mut rest = &t[i..];
        while let Some(q) = cap(&LANG0, rest) {
            let l = match &q[1] { "へ" => "ヘ", "口" | "□" => "ロ", "八" | "ハ" => "パ", "+" => "サ", "希" => "ギ", "羅" => "ラ", "梵" => "サ", x => x }.to_string();
            rest = &rest[q.get(0).unwrap().end()..];
            let w = at(&FOREIGN, rest).map_or("", |m| m.as_str());
            o.push((l, sub(&TAIL, w, "")));
            rest = &rest[w.len()..];
        }
    } else if let Some((i, v)) = ym.as_ref().filter(|x| b(x.0) < 75) {
        re!(LAT, r"[A-Za-zÀ-žḀ-ỿ'‘’][^\u3040-\u30ff\u4e00-\u9fff]*$");
        h = t[..*i].into(); y = v.clone(); person = true;
        if let Some(q) = at(&LAT, &h.clone()) { o.push((String::new(), q.as_str().trim_matches([' ', ',', '.', '、', '。']).into())); h.truncate(q.start()); }
    } else {
        re!(OKURI, r"^([一-龥々]{1,8})[ぁ-ん]{1,6}\s?(?=[\[A-Za-z「〈一-龥]).*"); re!(LAT, r"\s([A-Za-zÀ-žḀ-ỿ][^\u3040-\u30ff\u4e00-\u9fff]{2,})");
        h = sub(&OKURI, first.split(['→', '⇒']).next().unwrap(), "$1");
        if let Some(q) = cap(&LAT, &h.clone()) { o.push((String::new(), q[1].trim_matches([' ', ',', '.', '、', '。']).into())); h.truncate(q.get(0).unwrap().start()); }
        else if let Some((a, _)) = h.split_once(' ') { h = a.into(); } else { h = h.chars().take(30).collect(); }
    }
    re!(FURI, "^[一-龥々]{1,8}[ぁ-ん]{2,6}$"); re!(K6, r"\s*[ぁ-ん]{1,6}$"); re!(K3, r"\s*[ぁ-ん]{1,3}$"); re!(GAP, r"[一-龥]\s+\S");
    if m.is_some() && is(&FURI, &h) && !h.ends_with(['る', 'い', 'う', 'く']) { h = sub(&K6, &h, ""); } else if is(&GAP, &h) { h = sub(&K3, &h, ""); }
    h = h.trim_matches([' ', ',', '.', '、', '。']).to_string();
    let mut rd = ruby.to_string();
    let hira = |t: &str| -> String { t.chars().filter(|c| ('ぁ'..='ん').contains(c)).collect() };
    re!(QUO, "^([『「][^』」]+[』」])\\s*(.*)$"); re!(CUT, "(?<=.)[「〈\\[『*【]");
    if let Some(q) = cap(&QUO, &h.clone()) { h = q[1].into(); if rd.is_empty() { rd = hira(&q[2]); } }
    else if m.is_none() && !person { if let Some(q) = at(&CUT, &h) { h.truncate(q.start()); } }
    if y.is_empty() && !o.is_empty() {
        re!(REAL, r"\d[-–—~]|世紀"); re!(BR, r"\[.{1,3}\]"); re!(KA, "[\u{3040}-\u{30ff}]");
        let r: String = t.chars().skip(n(&h)).take(110).collect();
        if let Some(c) = cap(&YEARS, &r) { let i = c.get(0).unwrap().start(); if n(&r[..i]) < 85 && is(&REAL, &c[1]) && !is(&KA, &sub(&BR, &r[..i], "")) { y = c[1].into(); person = true; } }
    }
    re!(HY, "- (?=[a-z])"); re!(NUMS, r"\s+[-–?\d\s]+$");
    for x in &mut o { x.1 = sub(&NUMS, &sub(&HY, &x.1, ""), ""); }
    re!(SPLIT, r"^([^\s]*[一-龥々][^\s]*)\s+(.{1,14})$");
    if let Some(q) = cap(&SPLIT, &h.clone()) { h = q[1].into(); if rd.is_empty() { rd = hira(&q[2]); } }
    re!(ODD, r"[、。，,*]|[(（/]$"); re!(KL, r"^[ァ-ヶー・゠=]+\s*[A-Za-z]");
    if n(&h) > 11 && !h.starts_with(['『', '「', '[']) && (is(&ODD, &h) || is(&KL, &h)) {        // 読みや本文まで見出しに入ったもの
        re!(A, r"^([一-龥々]{2,10})\s*((?:[ぁ-ん]+\s?)*)"); re!(B, r"^([ァ-ヶー・゠=]{2,})\s*([A-Za-zÀ-ž][^,(\d\u3040-\u30ff\u4e00-\u9fff]*)?"); re!(Y2, r"^[A-Za-zÀ-ž\s'’-]*((?:前\s?)?\d{2,4}(?:/\d+)?\s?[-–]\s?(?:前|後)?\s?\d{1,4}\s?頃?)");
        if let Some(r) = cap(&B, &t) { h = r[1].into(); if let Some(x) = r.get(2) { o.insert(0, (String::new(), x.as_str().trim().into())); } }
        else if let Some(q) = cap(&A, &t) { h = q[1].into(); rd = ruby.into(); match cap(&Y2, &t[q.get(0).unwrap().end()..]) { Some(c) => { y = c[1].into(); person = true; } None => { y.clear(); person = false; } } }
    }
    re!(NOT, "(哲学|主義|思想|学派|仏教|儒教|宗教)$"); re!(PA, r"[(（].*");
    if person && is(&NOT, &sub(&PA, &h, "")) { y.clear(); person = false; }
    Head { h: h.replace(' ', ""), rd: if is(&RUBY, &rd) { rd } else { String::new() }, o: o.into_iter().filter(|x| !x.1.is_empty()).collect(), y, person }
}
re!(RUBY, "^[ぁ-んァ-ヶー]{2,}$");

/// 索引にある語と頁。見出しの始まりを見つけ、読み違いを直すのに使う。
type Ref = HashMap<i64, Vec<(String, String)>>;
fn bare(t: &str) -> String { t.chars().filter(|c| !"『』「」〈〉()[]・=＝ ".contains(*c)).collect() }
/// 1字の置き換え、足し、抜けを1と数えた違い。
fn far(a: &[char], b: &[char]) -> usize {
    let mut p: Vec<usize> = (0..=b.len()).collect();
    for i in 0..a.len() { let mut q = vec![i + 1]; for j in 0..b.len() { q.push((p[j] + (a[i] != b[j]) as usize).min(p[j + 1] + 1).min(q[j] + 1)); } p = q; }
    p[b.len()]
}
fn mend(h: &str, page: i64, ix: &Ref) -> Option<String> {
    let b = bare(h); let c: Vec<char> = b.chars().collect();
    let v = || (-1..=1).flat_map(|d| ix.get(&(page + d)).into_iter().flatten());
    if let Some(x) = v().find(|x| x.0 == b) { return Some(x.1.clone()); }
    // 後ろにふりがなの切れ端が付いたもの
    if let Some(x) = v().filter(|x| n(&x.0) > 1 && b.starts_with(&x.0) && c.len() - n(&x.0) <= 4).max_by_key(|x| x.0.len()) { return Some(x.1.clone()); }
    let k = match c.len() { 0..=3 => return None, 4..=6 => 1, 7..=10 => 2, _ => 3 };
    v().map(|x| (far(&c, &x.0.chars().collect::<Vec<_>>()), x)).filter(|x| x.0 <= k).min_by_key(|x| x.0).map(|x| x.1.1.clone())
}

fn entries(v: Vec<Row>, ix: &Ref) -> Vec<Item> {
    re!(NOHEAD, r"^(.{0,3}文\s?献|\s*【)"); re!(SEE, "^[^。、]{1,24}[→⇒]"); re!(HL, &format!(r"^[^。、,.]{{1,22}}\s*{LG}")); re!(ONE, "^[ァ-ヶ]$");
    re!(AUTH, r"\[\s*([一-龥々ぁ-んァ-ヶー・A-Z.=\s]{2,22})\s*\]$"); re!(DATE, r"\d|昭和|明治|大正");
    struct E { l: Vec<String>, ruby: String, page: i64, end: i64, right: bool, author: String }
    // full は、前の行が段落の終わりらしいか
    let (mut e, mut prev, mut full): (Vec<E>, bool, bool) = (vec![], true, true);
    for r in v {
        let i = r.ind / r.w;
        let mut start = false;
        if (i > 0.7 || i > 0.3 && r.t.starts_with(['『', '「', 'r', 'Γ'])) && i < 2. && !is(&NOHEAD, &r.t) { start = prev || full && ix.get(&r.page).is_some_and(|x| { let b = bare(&r.t); x.iter().any(|w| n(&w.0) > 1 && b.strip_prefix(w.0.as_str()).is_some_and(|z| !z.starts_with(|c| ('ぁ'..='ん').contains(&c) || "、。,.".contains(c)))) }) || is(&SEE, &r.t) && n(&r.t) < 40 || !e.is_empty() && is(&HL, &r.t); }
        if is(&ONE, &r.t) { continue; }                      // 五十音の見出し
        if start { e.push(E { l: vec![], ruby: r.ruby.clone(), page: r.page, end: r.page, right: r.right, author: String::new() }); }
        let Some(x) = e.last_mut() else { continue };
        x.end = r.page;
        prev = false;
        full = r.x1 < 0.34 || r.t.ends_with(['。', ']', '.', ')', '」', '』']);
        let a = cap(&AUTH, &r.t).map(|c| c[1].replace(' ', "")).filter(|a| (r.x0 > 0.2 || r.x1 > 0.36) && !is(&DATE, a));
        if x.l.is_empty() && r.t.contains(['→', '⇒']) && n(&r.t) < 40 && a.is_none() && start { prev = true; }
        if let Some(a) = a { x.author = a; prev = true; }
        x.l.push(r.t);
    }
    re!(PART, r"^(\d|[A-Z])\s?[.．。]|^[【(\[]"); re!(WORD, "[ぁ-ゖァ-ヶ一-龥A-Za-z]"); re!(HYEND, "[a-z]-$"); re!(LE, "[A-Za-z,.;]$"); re!(LS, "^[A-Za-z0-9(]"); re!(KANAH, "^[ぁ-んァ-ヶー・=＝]+$");
    let mut out: Vec<Item> = vec![];
    for x in e {
        let q = head(&x.l[0], x.l.get(1).map_or("", |s| s), &x.ruby);
        let mut b = String::new();
        for t in &x.l { if is(&HYEND, &b) { b.pop(); } else if is(&LE, &b) && is(&LS, t) { b.push(' '); } b.push_str(t); }
        let mut q = q;
        re!(JUNK, r"(?<=[ぁ-ヶー一-龥』)])[A-Za-z0-9(\[{|!'*・:.]+$");
        if let Some(w) = mend(&q.h, x.page, ix) { q.h = w; } else { q.h = sub(&JUNK, &q.h, ""); }
        if is(&PART, &q.h) && !out.is_empty() && x.l.len() > 1 { let p = out.last_mut().unwrap(); p.body.push('\n'); p.body.push_str(&b); p.page_end = x.end; continue; }
        if q.h.is_empty() || !is(&WORD, &q.h) { continue; }
        let bare: String = q.h.chars().filter(|c| !"『』「」〈〉()".contains(*c)).collect();
        out.push(Item { reading: if is(&KANAH, &bare) { bare } else { q.rd }, head: q.h, orig: q.o, years: q.y, person: q.person, body: b, page: x.page, page_end: x.end, right: x.right, author: x.author, ..Default::default() });
    }
    out
}

/// 索引の頁。行の終わりに頁番号が並ぶ。(語, 原語, 頁)
fn index(s: &Sheet) -> Vec<(String, String, Vec<i64>)> {
    let l: Vec<L> = lines(s).into_iter().filter(|l| l.y1 >= 0.062).collect();
    if l.len() < 30 { return vec![]; }
    let h = pct(l.iter().map(|l| l.y1 - l.y0).collect(), 0.5);
    // 段の左端は、多くの行がそろって始まる所
    let mut bins = [0usize; 100];
    for x in &l { bins[(x.x0.clamp(0., 0.99) * 100.) as usize] += 1; }
    let mut left: Vec<f64> = vec![];
    for i in 0..100 { let k = bins[i] + bins.get(i + 1).unwrap_or(&0); if k * 14 > l.len() && left.last().is_none_or(|x| i as f64 / 100. - x > 0.2) { left.push(i as f64 / 100. - 0.012); } }
    let mut out: Vec<String> = vec![];
    for (i, a) in left.iter().enumerate() {
        let b = left.get(i + 1).copied().unwrap_or(1.);
        let mut c: Vec<&L> = l.iter().filter(|l| l.x0 >= *a && l.x0 < b).collect();
        c.sort_by(|p, q| (p.y0 + p.y1).total_cmp(&(q.y0 + q.y1)));
        let mut r: Vec<(f64, Vec<&L>)> = vec![];
        for x in c { let y = (x.y0 + x.y1) / 2.; match r.last_mut() { Some(z) if (z.0 - y).abs() < 0.55 * h => z.1.push(x), _ => r.push((y, vec![x])) } }
        let mut ls: Vec<f64> = r.iter().map(|r| r.1.iter().map(|x| x.x0).fold(1., f64::min)).collect();
        ls.sort_by(f64::total_cmp);
        let lf = ls.get(ls.len() / 4).copied().unwrap_or(0.);
        for (_, mut v) in r {
            v.sort_by(|p, q| p.x0.total_cmp(&q.x0));
            let t = v.iter().map(|x| x.t.as_str()).collect::<Vec<_>>().join(" ");
            match out.last_mut() { Some(o) if v[0].x0 - lf > 0.0085 => { if !o.ends_with('-') { o.push(' '); } o.push_str(&t); } _ => out.push(t) }
        }
    }
    re!(REF, r"^(.*?)[\s,.、。]+(\d{1,4}[^ぁ-ヶ一-龥]*)$"); re!(LAT, r"[A-Za-zÀ-žḀ-ỿ'‘][^\u3040-\u30ff\u4e00-\u9fff]+"); re!(HY, r"-\s(?=[a-z])");
    let pun = [' ', ',', '.', '、', '。'];
    out.into_iter().filter_map(|t| {
        let mut t = sub(&HY, &t, "");
        // 生没年の数字を頁と取り違えないよう、先に抜く
        if let Some(m) = at(&YEARS, &t) { t.replace_range(m.range(), " "); }
        let c = cap(&REF, &t)?;
        // 段の印（l、r）は、数字の1や7に読み違えられることが多い
        let p: Vec<i64> = c[2].split(|c: char| !c.is_ascii_digit()).filter(|x| x.len() < 6).flat_map(|x| { let v = x.parse::<i64>().unwrap_or(0); if x.len() > 1 && x.ends_with(['1', '7']) { [v, v / 10] } else { [v, 0] } }).filter(|x| *x > 0).collect();
        if p.is_empty() { return None; }
        let mut nm = c[1].to_string();
        let o = match at(&LAT, &nm).filter(|m| m.start() > 0) { Some(m) => { let o = m.as_str().trim_matches(pun).to_string(); nm.truncate(m.start()); o } None => String::new() };
        let nm = nm.trim_matches(pun).replace(' ', "");
        (!nm.is_empty()).then_some((nm, o, p))
    }).collect()
}

pub(crate) fn read(ps: &[PathBuf]) -> Result<Book> {
    let mut leaves: BTreeMap<i64, Leaf> = BTreeMap::new();
    let mut ix = vec![];
    let mut loose = 0;
    for p in ps {
        crate::docs::halt::check();
        let name = p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        let s = match text::read(p) {
            Ok(s) => s,
            // 表紙や奥付のように字の少ないファイルは飛ばす
            Err(e) if e.to_string() == text::no_text() => { if ps.len() > 1 && std::fs::metadata(p).map_or(0, |m| m.len()) < 8 << 20 { continue; } if crate::l("", "e").is_empty() { bail!("「{name}」には文字が入っていません。PDFを開いて文字を選べない場合は、先に文字認識（OCR）をして、文字の入ったPDFにしてから入れてください。") } else { bail!("“{name}” contains no text. If you cannot select text in the PDF, run OCR on it first and add the result.") } }
            Err(_) => if crate::l("", "e").is_empty() { bail!("「{name}」が読めませんでした。ファイルが壊れているか、パスワードが付いています。") } else { bail!("Could not read “{name}”. It may be damaged or have a password.") },
        };
        crate::jisho::garbled(&s.iter().skip(s.len() / 3).take(20).flat_map(|s| &s.lines).map(|l| l.t.as_str()).collect::<Vec<_>>().join("\n")).map_err(|_| if crate::l("", "e").is_empty() { anyhow::anyhow!("「{name}」に入っている文字が壊れています（文字化け）。PDFから文字をコピーしても読めない状態です。文字認識（OCR）をやり直したPDFか、別に保存したものを入れてください。") } else { anyhow::anyhow!("The text inside “{name}” is garbled: even text copied from the PDF is unreadable. Add a PDF with OCR redone, or a copy saved another way.") })?;
        // 頁番号の読み違いを、近くの頁で最も多いずれから補う
        let tops: Vec<_> = s.iter().map(top).collect();
        let many = |r: std::ops::Range<usize>| {
            let mut c: HashMap<i64, usize> = HashMap::new();
            for i in r.clone() { if let Some(p) = tops[i].0 { *c.entry(p - i as i64).or_default() += 1; } }
            c.into_iter().max_by_key(|x| (x.1, -x.0)).filter(|x| x.1 * 4 > r.len() || x.1 > 2).map(|x| x.0)
        };
        let all = many(0..s.len());
        re!(REFEND, r"\d{1,4}\s?[rlLI1/|]?[\s,.、。]*$");
        for (i, x) in s.iter().enumerate() {
            crate::docs::halt::check();
            let l = lines(x);
            let refs = l.iter().filter(|l| is(&REFEND, &l.t)).count();
            if l.len() > 30 && refs * 10 > l.len() * 4 { ix.extend(index(x)); continue; }
            // 途中で頁が抜けたり重なったりすることがあるので、近くの頁だけで決める
            let off = many(i.saturating_sub(6)..(i + 7).min(s.len())).or(all);
            let no = match off { Some(o) => i as i64 + o, None => { loose += 1; 1_000_000 + loose } };
            if no >= 1 && !leaves.contains_key(&no) { leaves.insert(no, leaf(x, if off.is_some() { no } else { 0 })); }
        }
    }
    // 見出しの案内がある事典では、案内の無い前書きや凡例を除く
    let guided = leaves.values().filter(|x| !x.guide.is_empty()).count();
    if guided * 2 > leaves.len() {
        let k: Vec<i64> = leaves.iter().filter(|x| !x.1.guide.is_empty()).map(|x| *x.0).collect();
        leaves.retain(|n, _| { let i = k.partition_point(|x| x < n); (i < k.len() && k[i] - n <= 3) && (i == 0 && k[0] == *n || i > 0) || k.contains(n) });
    }
    let (pages, chars) = (leaves.len(), leaves.values().flat_map(|l| &l.rows).map(|r| n(&r.t)).sum::<usize>());
    let mut at: Ref = HashMap::new();
    for (w, _, p) in &ix { let b = bare(w); if n(&b) > 1 { for p in p { at.entry(*p).or_default().push((b.clone(), w.clone())); } } }
    let items = entries(leaves.into_values().flat_map(|l| l.rows).collect(), &at);
    let long = items.iter().filter(|x| n(&x.head) > 25).count();
    if items.len() < 5 || pages > 4 && items.len() * 3 < pages || long * 4 > items.len() || chars / items.len().max(1) > 6000 {
        if crate::l("", "e").is_empty() { bail!("見出しと解説を切り分けられませんでした（{pages}ページから{}項目）。このまま入れられるのは、横書き2段組みで、見出しが1字下げで始まる事典です。ほかの組み方の事典は、見出しと解説の列がある CSV か Excel の表に直してから入れてください。本として読むだけなら「本を足す」から入れられます。", items.len()) } else { bail!("Could not separate headwords from explanations ({pages} pages, {} entries). Only horizontal two-column dictionaries whose headwords are indented by one character can be added as PDF. For others, make a CSV or Excel table with headword and description columns.", items.len()) };
    }
    re!(JA, "[ぁ-んァ-ヶ一-龥]");
    let names = ix.into_iter().filter(|x| is(&JA, &x.0)).map(|x| (x.0, x.1, x.2[0])).collect();
    Ok(Book { items, names, ..Default::default() })
}
/// 「ア_○○事典」「イ_○○事典」に共通する部分を、辞書の名前にする。
pub fn name(ps: &[PathBuf]) -> Option<String> {
    let v: Vec<Vec<char>> = ps.iter().filter_map(|p| Some(p.file_stem()?.to_string_lossy().nfkc().collect())).collect();
    let f = v.first()?;
    let suf = (0..f.len()).take_while(|&i| v.iter().all(|x| x.len() > i && x[x.len() - 1 - i] == f[f.len() - 1 - i])).count();
    let pre = (0..f.len()).take_while(|&i| v.iter().all(|x| x.get(i) == Some(&f[i]))).count();
    let s: String = if suf >= pre { f[f.len() - suf..].iter().collect() } else { f[..pre].iter().collect() };
    Some(s.trim_matches([' ', '_', '-', '(', ')', '　', '・']).to_string()).filter(|x| x.chars().count() > 1)
}
pub fn check(ps: &[PathBuf]) -> Result<bool> {
    let mut k = 0;
    for p in ps { let mut h = [0u8; 5]; std::io::Read::read(&mut std::fs::File::open(p).context(crate::l("ファイルが開けません。", "Cannot open the file."))?, &mut h)?; k += (&h == b"%PDF-") as usize; }
    if k > 0 && k < ps.len() { bail!(crate::l("PDFとほかの形式のファイルは、分けて入れてください。", "Please add PDFs and other files separately.")); }
    Ok(k > 0)
}
