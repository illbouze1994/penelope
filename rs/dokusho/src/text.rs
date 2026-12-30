//! 本の文字を読み、柱やページ番号や注番号を除いて、ページ・段落・文に分ける。
use anyhow::{Result, bail};
use rayon::prelude::*;
use regex::Regex;
use std::{collections::{HashMap, HashSet}, path::Path, sync::LazyLock};

/// 紙面の1行。位置はページの幅と高さに対する割合（左上が0）。
#[derive(Clone, Debug, PartialEq)]
pub struct Line { pub x0: f64, pub y0: f64, pub x1: f64, pub y1: f64, pub t: String }
#[derive(Clone, Debug, Default)]
pub struct Sheet { pub ratio: f64, pub lines: Vec<Line> }
#[derive(Clone, Debug)]
pub struct Para { pub sec: String, pub pdf: i64, pub pdf_end: i64, pub text: String }
#[derive(Clone, Debug)]
pub struct Sent { pub para: i64, pub pdf: i64, pub pdf_end: i64, pub text: String }
pub struct Section { pub key: String, pub title: String, pub pdf: i64 }
#[derive(Default)]
pub struct Book {
    pub labels: Vec<Option<i64>>, pub parts: Vec<String>, pub heads: Vec<String>,
    pub sections: Vec<Section>, pub paras: Vec<Para>, pub sents: Vec<Sent>, pub missing: Vec<String>,
}
/// 目次。部、節のキー、題、印刷ページ
pub type Toc = Vec<[String; 4]>;

macro_rules! re { ($n:ident, $r:expr) => { static $n: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap()); } }

fn is_kana(c: char) -> bool { ('ぁ'..='ん').contains(&c) || ('ァ'..='ヶ').contains(&c) }
fn is_kata(c: char) -> bool { ('ァ'..='ヶ').contains(&c) || c == 'ー' }
fn is_kanji(c: char) -> bool { ('一'..='龥').contains(&c) || c == '々' }
fn is_ja(c: char) -> bool { is_kana(c) || is_kanji(c) || c == 'ー' }

pub fn no_text() -> &'static str { crate::l("このPDFは紙面の画像だけで、文字が入っていません。文字を読み取った（OCR済みの）PDFを入れてください。", "This PDF only has page images and no text. Please add a PDF whose text has been recognised (OCR).") }

/// PDF、文字起こし済みのテキスト（.txt）、文字起こしの結果（.json）のどれでも読む。
pub fn read(p: &Path) -> Result<Vec<Sheet>> {
    let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    let v = match ext.as_str() {
        "json" => from_json(&std::fs::read(p)?)?,
        "txt" | "md" => from_txt(&crate::raw::decode(&std::fs::read(p)?, None)),
        _ => from_pdf(p)?,
    };
    let full = v.iter().filter(|s| s.lines.iter().map(|l| l.t.chars().count()).sum::<usize>() > 50).count();
    if full == 0 || full * 10 < v.len() { bail!(no_text()); }
    Ok(v)
}

/// Azure の文字起こしの結果。
fn from_json(b: &[u8]) -> Result<Vec<Sheet>> {
    #[derive(serde::Deserialize)] struct A { #[serde(rename = "analyzeResult")] r: B }
    #[derive(serde::Deserialize)] struct B { pages: Vec<C> }
    #[derive(serde::Deserialize)] struct C { width: f64, height: f64, #[serde(default)] lines: Vec<D> }
    #[derive(serde::Deserialize)] struct D { content: String, polygon: Vec<f64> }
    let a: A = serde_json::from_slice(b)?;
    Ok(a.r.pages.into_iter().map(|p| Sheet { ratio: p.width / p.height, lines: p.lines.into_iter().map(|l| {
        let f = |o: usize, d: f64| { let v = l.polygon.iter().skip(o).step_by(2); (v.clone().copied().fold(f64::MAX, f64::min) / d, v.copied().fold(f64::MIN, f64::max) / d) };
        let ((x0, x1), (y0, y1)) = (f(0, p.width), f(1, p.height));
        Line { x0, y0, x1, y1, t: l.content }
    }).collect() }).collect())
}

re!(MARK, r"^\s*[-=#\[(<【]+\s*(?:p\.?|page|ページ|頁)?\s*\d{1,4}\s*(?:ページ|頁)?\s*[-=#\])>】]+\s*$");
/// 頁の区切り（改ページ文字か「--- 12 ---」の行）があるテキストだけを、頁に分けて返す。
pub(crate) fn paged(t: &str) -> Option<Vec<Sheet>> {
    let n = t.lines().filter(|l| MARK.is_match(l)).count();
    (t.contains('\x0c') || n > 1).then(|| from_txt(t))
}
/// テキスト。改ページ文字か「--- 12 ---」のような行で頁を分ける。無ければ全体を3000字ほどで区切る。
fn from_txt(t: &str) -> Vec<Sheet> {
    let mut pages: Vec<Vec<&str>> = vec![vec![]];
    for (i, f) in t.split('\x0c').enumerate() {
        if i > 0 { pages.push(vec![]); }
        for l in f.lines() {
            if MARK.is_match(l) { if pages.last().unwrap().iter().any(|x| !x.trim().is_empty()) { pages.push(vec![]); } } else { pages.last_mut().unwrap().push(l); }
        }
    }
    if pages.len() == 1 {
        let (mut out, mut n) = (vec![vec![]], 0);
        for l in pages.remove(0) { if n > 3000 { out.push(vec![]); n = 0; } n += l.chars().count(); out.last_mut().unwrap().push(l); }
        pages = out;
    }
    pages.into_iter().map(|p| {
        let n = p.len().max(1) as f64;
        // 空行の次の行と字下げの行は、段落の始まりとして少し右から置く
        let mut blank = true;
        let lines = p.iter().enumerate().filter_map(|(i, l)| {
            if l.trim().is_empty() { blank = true; return None; }
            let ind = blank || l.starts_with(['　', ' ', '\t']); blank = false;
            let y = 0.12 + 0.76 * i as f64 / n;
            Some(Line { x0: if ind { 0.15 } else { 0.1 }, y0: y, x1: 0.9, y1: y + 0.7 / n, t: l.trim().to_string() })
        }).collect();
        Sheet { ratio: 0.7, lines }
    }).collect()
}

struct Ch { c: char, x0: f64, y0: f64, x1: f64, y1: f64 }
fn from_pdf(p: &Path) -> Result<Vec<Sheet>> {
    let d = pdf_oxide::document::PdfDocument::open(p).map_err(|e| anyhow::anyhow!("{}: {e}", crate::l("PDFが開けません", "Cannot open the PDF")))?;
    let n = d.page_count().map_err(|e| anyhow::anyhow!("{e}"))?;
    let pages: Vec<(f64, f64, Vec<Ch>)> = (0..n).into_par_iter().map(|i| {
        crate::docs::halt::check();
        let (a, b, c, e) = d.get_page_media_box(i).unwrap_or((0., 0., 1., 1.));
        let (w, h) = (((c - a) as f64).abs().max(1.), ((e - b) as f64).abs().max(1.));
        let v = d.extract_chars(i).unwrap_or_default().into_iter().filter(|c| c.char != '\n' && c.char != '\r').map(|q| {
            let (x, y) = ((q.bbox.x - a) as f64, h - (q.bbox.y - b) as f64 - q.bbox.height as f64);
            Ch { c: q.char, x0: x, y0: y, x1: x + q.bbox.width as f64, y1: y + q.bbox.height as f64 }
        }).collect();
        (w, h, v)
    }).collect();
    // 縦書きか横書きかは、近くの字がどちらにあるかで本ごとに決める
    let (mut v, mut hz) = (0usize, 0usize);
    for (_, _, c) in pages.iter().skip(n / 5).take(60) { let (a, b) = way(c); v += a; hz += b; }
    let vert = v > hz * 3 / 2;
    Ok(pages.into_par_iter().map(|(w, h, c)| Sheet { ratio: w / h, lines: if vert { chain_v(c, h) } else { chain(c, false) }.into_iter().map(|l| Line { x0: l.x0 / w, y0: l.y0 / h, x1: l.x1 / w, y1: l.y1 / h, t: l.t }).collect() }).collect())
}
fn way(c: &[Ch]) -> (usize, usize) {
    let c: Vec<&Ch> = c.iter().filter(|c| is_ja(c.c)).collect();
    let (mut v, mut h) = (0, 0);
    for a in c.iter().step_by(5) {
        let s = (a.x1 - a.x0).max(a.y1 - a.y0).max(1.);
        let (ax, ay) = ((a.x0 + a.x1) / 2., (a.y0 + a.y1) / 2.);
        let (mut dv, mut dh) = (f64::MAX, f64::MAX);
        for b in &c {
            let (dx, dy) = ((b.x0 + b.x1) / 2. - ax, (b.y0 + b.y1) / 2. - ay);
            if dx.abs() < s * 0.35 && dy > s * 0.3 { dv = dv.min(dy); }
            if dy.abs() < s * 0.35 && dx > s * 0.3 { dh = dh.min(dx); }
        }
        if dv < dh { v += 1 } else if dh < dv { h += 1 }
    }
    (v, h)
}
/// 縦書きの本でも、上下の余白の柱やページ番号は横に並ぶ。余白に残った1、2字の切れ端は横につなぎ直す。
fn chain_v(c: Vec<Ch>, h: f64) -> Vec<Line> {
    // 余白で、すぐ横に字が並んでいるものは柱。本文の列どうしは、これより離れている
    let word = |c: char| c.is_alphanumeric();
    let flat = |a: &Ch| word(a.c) && (a.y1 < 0.13 * h || a.y0 > 0.87 * h) && c.iter().any(|b| word(b.c) && {
        let s = (a.x1 - a.x0).max(b.x1 - b.x0).max(a.y1 - a.y0).max(b.y1 - b.y0);
        let (dx, dy) = ((a.x0 + a.x1 - b.x0 - b.x1).abs() / 2., (a.y0 + a.y1 - b.y0 - b.y1).abs() / 2.);
        dx > 0.2 * s && dx < 1.15 * s && dy < 0.2 * s
    });
    let side: Vec<bool> = c.iter().map(flat).collect();
    let (mut out, mut rest, mut main) = (vec![], vec![], vec![]);
    for (q, f) in c.into_iter().zip(side) { if f { rest.push(q) } else { main.push(q) } }
    // 本文の中で横に並べた数字（縦中横）は、上か下に字が続くので本文に残す
    let mid: Vec<f64> = main.iter().map(|c| (c.y0 + c.y1) / 2.).collect();
    let (lo, hi) = if mid.is_empty() { (0., 0.) } else { (pct(mid.clone(), 0.01), pct(mid, 0.99)) };
    let near: Vec<bool> = rest.iter().map(|a| { let y = (a.y0 + a.y1) / 2.; if y < lo || y > hi { return false; } let s = (a.y1 - a.y0).max(a.x1 - a.x0); main.iter().any(|b| ((a.x0 + a.x1) - (b.x0 + b.x1)).abs() < 1.4 * s && (b.y0 - a.y1).max(a.y0 - b.y1) < 0.8 * s) }).collect();
    let (back, rest2): (Vec<_>, Vec<_>) = rest.into_iter().zip(near).partition(|x| x.1);
    main.extend(back.into_iter().map(|x| x.0));
    let mut rest: Vec<Ch> = rest2.into_iter().map(|x| x.0).collect();
    for l in chain(main, true) {
        let n = l.t.chars().count();
        if n <= 2 && (l.y1 < 0.12 * h || l.y0 > 0.87 * h) {
            let d = (l.y1 - l.y0) / n as f64;
            for (i, c) in l.t.chars().enumerate() { let y = l.y0 + d * i as f64; rest.push(Ch { c, x0: l.x0, x1: l.x1, y0: y, y1: y + d }); }
        } else { out.push(l); }
    }
    let mut m = chain(rest, false);
    // 「87 第二章」のように続いた頁番号を切り離す
    if !m.iter().any(|l| D3.is_match(&l.t)) {
        re!(ENDS, r"^(\d{1,3})(\D.*)$|^(.*\D)(\d{1,3})$");
        for i in 0..m.len() {
            let Some(g) = ENDS.captures(&m[i].t).map(|g| (g.get(1).or(g.get(4)).unwrap().as_str().to_string(), g.get(2).or(g.get(3)).unwrap().as_str().trim().to_string())) else { continue };
            m[i].t = g.1; let l = Line { t: g.0, ..m[i].clone() }; m.push(l);
        }
    }
    // 柱と頁番号の高さは本によって違うので、紙の端にあるものとしてそろえる
    for l in &mut m { let top = l.y1 < 0.5 * h; (l.y0, l.y1) = if top { (0.04 * h, 0.05 * h) } else { (0.95 * h, 0.96 * h) }; }
    out.append(&mut m);
    out
}
/// 字を、書く向きに隣り合うものどうしつないで行にする。
fn chain(mut c: Vec<Ch>, vert: bool) -> Vec<Line> {
    let spaces = c.iter().filter(|c| c.c == ' ').count() * 20 > c.len();
    if vert { c.retain(|c| !c.c.is_whitespace()); }
    // 向きをそろえる: a=書く向き、b=行の並ぶ向き
    let ax = |q: &Ch| if vert { (q.y0, q.y1, q.x0, q.x1) } else { (q.x0, q.x1, q.y0, q.y1) };
    c.sort_by(|p, q| ax(p).0.total_cmp(&ax(q).0));
    struct L { a0: f64, a1: f64, b0: f64, b1: f64, bc: f64, size: f64, t: String, sp: bool }
    let mut open: Vec<L> = vec![];
    for q in &c {
        let (a0, a1, b0, b1) = ax(q);
        let size = if vert { (a1 - a0).max(b1 - b0) } else { b1 - b0 }.max(0.5);
        let bc = (b0 + b1) / 2.;
        let gap = if vert { 2.4 } else if spaces { 1.2 } else { 0.9 };
        let hit = open.iter_mut().filter(|l| (l.bc - bc).abs() < 0.45 * l.size.max(size) && a0 - l.a1 < gap * l.size.max(size) && a0 > l.a0 - 0.1 && size < 1.7 * l.size && l.size < 1.7 * size)
            .min_by(|x, y| (x.bc - bc).abs().total_cmp(&(y.bc - bc).abs()));
        match hit {
            Some(l) => {
                if q.c == ' ' { l.sp = true; continue; }
                if !vert && (l.sp || !spaces && a0 - l.a1 > 0.22 * size) && !(is_ja(q.c) && l.t.chars().last().is_some_and(is_ja)) { l.t.push(' '); }
                l.sp = false;
                l.t.push(q.c); l.a1 = l.a1.max(a1); l.b0 = l.b0.min(b0); l.b1 = l.b1.max(b1); l.bc = if vert { bc } else { l.bc * 0.8 + bc * 0.2 };
                l.size = l.size * 0.8 + size * 0.2;
            }
            None => if !q.c.is_whitespace() { open.push(L { a0, a1, b0, b1, bc, size, t: q.c.to_string(), sp: false }) },
        }
    }
    open.into_iter().map(|l| if vert { Line { x0: l.b0, x1: l.b1, y0: l.a0, y1: l.a1, t: l.t } } else { Line { x0: l.a0, x1: l.a1, y0: l.b0, y1: l.b1, t: l.t } }).collect()
}

/// 1行の字数と、おかしな字の割合。取り込みは止めず、知らせるためだけに使う。
pub fn quality(s: &[Sheet], ja: bool) -> (bool, String) {
    let t: Vec<&str> = s.iter().flat_map(|s| s.lines.iter().map(|l| l.t.as_str())).collect();
    let n: usize = t.iter().map(|t| t.chars().count()).sum::<usize>().max(1);
    re!(BAD, "[〓\u{fffd}■□]|[Ａ-Ｚａ-ｚ]{2}"); re!(ODD, r"[A-Za-z][0-9*£§<>|\\^~][A-Za-z]|[a-z][A-Z][a-z]");
    let bad = t.iter().map(|t| BAD.find_iter(t).count()).sum::<usize>() as f64 / n as f64;
    let (mut w, mut o) = (1usize, 0usize);
    if !ja { for x in t.iter().flat_map(|t| t.split_whitespace()) { w += 1; o += ODD.is_match(x) as usize; } }
    let avg = n as f64 / t.len().max(1) as f64; let odd = o as f64 / w as f64;
    (avg > if ja { 8. } else { 20. } && bad < 0.001 && odd < 0.002, format!("1行平均{avg:.0}字 異常字{:.2}% 崩れ語{:.2}%", bad * 100., odd * 100.))
}

/// 前後の字から確かに言える読み違いだけを直す。
pub fn mend(t: &str, ja: bool) -> String {
    if !ja {
        re!(E1, r"([a-z])1([a-z])"); re!(E0, r"([a-z])0([a-z])"); re!(TH, r"\b([Tt])(?:b|li)e\b");
        return TH.replace_all(&E0.replace_all(&E1.replace_all(t, "${1}l$2"), "${1}o$2"), "${1}he").into_owned();
    }
    let c: Vec<char> = t.chars().collect();
    let mut o = String::with_capacity(t.len());
    for (i, &x) in c.iter().enumerate() {
        let (p, n) = (if i > 0 { c[i - 1] } else { ' ' }, c.get(i + 1).copied().unwrap_or(' '));
        let kata = |c: char| is_kata(c) && !"ニカロエタトハヘ".contains(c);
        o.push(match x {
            'ヽ' if is_ja(p) => '、',
            'ｏ' | 'Ｏ' | '０' if is_ja(p) && (is_ja(n) || n == ' ' || n == '」') => '。',
            '‐' | '－' | '−' if is_kata(p) => 'ー',
            '一' if kata(p) && (kata(n) || !is_kanji(n) && !is_kana(n)) => 'ー',
            '二' | '力' | '口' | '工' | '夕' | '卜' | '八' if kata(p) && !is_kanji(n) || kata(n) && !is_kanji(p) => match x { '二' => 'ニ', '力' => 'カ', '口' => 'ロ', '工' => 'エ', '夕' => 'タ', '卜' => 'ト', _ => 'ハ' },
            'ニ' | 'カ' | 'ロ' | 'エ' | 'タ' if is_kanji(p) && is_kanji(n) => match x { 'ニ' => '二', 'カ' => '力', 'ロ' => '口', 'エ' => '工', _ => '夕' },
            '間' if "題わう".contains(n) => '問',
            'ヘ' if ('ぁ'..='ん').contains(&p) || is_kanji(p) && ('ぁ'..='ん').contains(&n) => 'へ',
            _ => x,
        });
    }
    o
}

re!(JUNK, r"(?i)^(Cop[a-z]+ed material|CopyLighted material)$");
re!(NONW, r"[\W\d_]+");
re!(PN, r"^[\[({f|\- ]*(\d{1,3})[\])}|\- ]*$");
re!(D3, r"^\d{1,3}$");
re!(NEAR, r"^(\d{1,3}) +\D|\D +(\d{1,3})$");
re!(DIG, r"^[\d\s]+$");
re!(SP, r"\s+");
re!(NOTE, r"^[(（\[]\d+[)）\]]$");
re!(RUBY, r"^[ぁ-んァ-ヶー・、()（）\[\]〔〕\d*＊. ]+$");
re!(IXEND, r"\d[\d\s,.\-–]*[a-z]?$");

pub(crate) fn pct(mut v: Vec<f64>, p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    let k = (v.len() - 1) as f64 * p; let i = k.floor() as usize;
    if i + 1 < v.len() { v[i] + (v[i + 1] - v[i]) * (k - i as f64) } else { v[i] }
}
fn pn(t: &str) -> Option<i64> { PN.captures(t.trim()).and_then(|m| m[1].parse().ok()) }

struct Laid { vert: bool, body: Vec<Vec<Line>>, nums: Vec<Option<i64>>, heads: Vec<String> }

/// 柱、ページ番号、ルビ、書き込みを除く。
fn layout(s: &[Sheet], ja: bool) -> Laid {
    let all: usize = s.iter().map(|s| s.lines.len()).sum();
    let vert = ja && s.iter().map(|s| s.lines.iter().filter(|l| l.y1 - l.y0 > 1.5 * (l.x1 - l.x0) * (1. / s.ratio)).count()).sum::<usize>() as f64 > 0.5 * all as f64;
    let wid: Vec<f64> = s.iter().flat_map(|s| s.lines.iter()).filter(|l| l.y1 - l.y0 > 0.4).map(|l| l.x1 - l.x0).collect();
    let w0 = if vert && !wid.is_empty() { pct(wid, 0.5) } else { 0. };
    let hd = |t: &str| NONW.replace_all(&t.to_lowercase(), "").into_owned();
    // 何ページにも同じ形で出る端の行は柱とみなす
    let edge: Vec<Vec<&Line>> = s.iter().map(|s| {
        if vert { return vec![]; }
        let mut m: Vec<&Line> = s.lines.iter().filter(|l| !JUNK.is_match(l.t.trim())).collect();
        m.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        let n = m.len();
        m.iter().take(3).chain(m[n.saturating_sub(2)..].iter()).copied().collect()
    }).collect();
    let mut rep: HashMap<String, usize> = HashMap::new();
    for e in &edge { for k in e.iter().map(|l| hd(&l.t)).collect::<HashSet<_>>() { if k.chars().count() > 3 { *rep.entry(k).or_default() += 1; } } }
    let mut o = Laid { vert, body: vec![], nums: vec![], heads: vec![] };
    for (s, e) in s.iter().zip(&edge) {
        let mut num: Option<i64> = None;
        let mut drop: Vec<&Line> = e.iter().filter(|l| rep.get(&hd(&l.t)).copied().unwrap_or(0) >= 3).copied().collect();
        let n = e.len();
        for l in e.iter().skip(n.saturating_sub(1)).chain(e.iter().take(1)).chain(if n >= 2 { e[n - 2..n - 1].iter() } else { e[..0].iter() }) {
            if let Some(v) = pn(&l.t) { if num.is_none_or(|x| x == 0) { num = Some(v); } drop.push(l); }
        }
        let ls: Vec<&Line> = s.lines.iter().filter(|l| !JUNK.is_match(l.t.trim()) && !drop.contains(l)).collect();
        for l in &ls {
            let t = l.t.trim();
            if (l.y1 < 0.09 || l.y0 > 0.885) && D3.is_match(t) { num = t.parse().ok(); }
            if num.is_none() && l.y1 < 0.09 && !vert { if let Some(m) = NEAR.captures(t) { num = m.get(1).or(m.get(2)).and_then(|x| x.as_str().parse().ok()); } }
        }
        o.nums.push(num);
        let mut hh: Vec<&Line> = if vert { ls.iter().filter(|l| l.y1 < 0.092).copied().collect() } else {
            let mut u: Vec<&Line> = vec![]; for l in &drop { if l.y0 < 0.12 && pn(&l.t).is_none() && !u.contains(l) { u.push(l); } } u };
        hh.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let h = hh.iter().filter(|l| l.t.chars().count() < 60).map(|l| if DIG.is_match(&l.t) { "" } else { l.t.as_str() }).collect::<Vec<_>>().join(" ");
        o.heads.push(SP.replace_all(&h, " ").trim().chars().take(80).collect());
        let mut body: Vec<Line> = ls.into_iter().filter(|l| {
            let t = l.t.trim();
            if vert {
                if l.y1 < 0.092 || NOTE.is_match(t) || l.y0 > 0.895 { return false; }
                let (h, w) = (l.y1 - l.y0, l.x1 - l.x0);
                if w > h / s.ratio && l.t.chars().count() > 1 { return false; }           // 横書き＝書き込みか柱
                if w < 0.72 * w0 && RUBY.is_match(&l.t) || w < 0.5 * w0 { return false; }   // ルビ・注番号
                true
            } else { !(l.y1 < 0.078 || l.y0 > 0.955 || D3.is_match(t) && (l.y0 < 0.1 || l.y0 > 0.85)) }
        }).cloned().collect();
        body.sort_by(|a, b| if vert { (b.x0 + b.x1).total_cmp(&(a.x0 + a.x1)) } else { (a.y0 + a.y1).total_cmp(&(b.y0 + b.y1)) });
        o.body.push(body);
    }
    o
}

/// ページ番号の読み違いを、前後と同じずれかどうかで直す。番号のない頁も補う。
fn labels(nums: &[Option<i64>], toc: &Toc) -> (Vec<Option<i64>>, Vec<String>) {
    let n = nums.len();
    let off: Vec<Option<i64>> = nums.iter().enumerate().map(|(i, v)| v.map(|v| i as i64 - v)).collect();
    let mut lab: Vec<Option<i64>> = (0..n).map(|i| {
        let mut c: Vec<(i64, usize)> = vec![];
        for o in off[i.saturating_sub(6)..(i + 7).min(n)].iter().flatten() { match c.iter_mut().find(|x| x.0 == *o) { Some(x) => x.1 += 1, None => c.push((*o, 1)) } }
        let m = c.iter().map(|x| x.1).max()?;
        let o = c.iter().find(|x| x.1 == m)?.0;
        (m >= 3 && i as i64 - o >= 1).then(|| i as i64 - o)
    }).collect();
    // 読めなかった頁は、前と後ろで番号のずれが同じなら、その間を埋める
    let at: Vec<usize> = (0..n).filter(|&i| lab[i].is_some()).collect();
    for w in at.windows(2) { let o = w[0] as i64 - lab[w[0]].unwrap(); if w[1] as i64 - lab[w[1]].unwrap() == o { for i in w[0] + 1..w[1] { lab[i] = Some(i as i64 - o); } } }
    let mut seen: Vec<&str> = vec![];
    for r in toc { if !seen.contains(&r[0].as_str()) { seen.push(&r[0]); } }
    if seen.is_empty() { seen.push(""); }
    let (mut cur, mut prev) = (0, 0);
    let parts = lab.iter().map(|v| {
        if let Some(v) = v { if *v < prev - 20 && cur + 1 < seen.len() { cur += 1; } prev = *v; }
        seen[cur].to_string()
    }).collect();
    (lab, parts)
}

fn norm_ja(t: &str) -> String {
    let c: Vec<char> = t.replace('·', "・").replace('懷', "懐").replace("––", "――").chars().collect();
    let mut o = String::with_capacity(t.len()); let mut i = 0;
    while i < c.len() {
        if c[i] == ' ' {
            let j = (i..c.len()).find(|&j| c[j] != ' ').unwrap_or(c.len());
            if !(i > 0 && !c[i - 1].is_ascii() && j < c.len() && !c[j].is_ascii()) { o.extend(&c[i..j]); }
            i = j;
        } else { o.push(c[i]); i += 1; }
    }
    o
}

re!(ABBR, r"\b(Mr|Dr|St|vol|no|chap|p|pp|ed|trans|cf|e\.g|i\.e|op|cit|bk|vols|fol|ff|art|qu|Vol|Bk|Cf|Ibid|sec|Sec|[A-Z])\.$");
/// 文の区切り。(始まり, 終わり) を字の数で返す。
pub(crate) fn split(c: &[char], ja: bool) -> Vec<(usize, usize)> {
    let (mut out, mut s, mut i) = (vec![], 0, 1);
    let n = c.len();
    while i <= n {
        let hit = if ja {
            "。！？".contains(c[i - 1]).then(|| { let mut e = i; while e < n && "」』）)〕]”\"".contains(c[e]) { e += 1; } e })
        } else if ".!?".contains(c[i - 1]) {
            let mut e = i; while e < n && "\"”')]".contains(c[e]) { e += 1; }
            let q = e; while e < n && c[e].is_whitespace() { e += 1; }
            let ok = |k: usize| k < n && (c[k].is_ascii_uppercase() || c[k].is_ascii_digit());
            (e > q && (ok(e) || e < n && "\"“'([".contains(c[e]) && ok(e + 1))).then_some(e)
        } else { None };
        let Some(e) = hit else { i += 1; continue };
        let st = i;
        i = if e > i { e } else { i + 1 };
        if e <= s { continue; }
        if !ja {
            let q: String = c[s..st].iter().collect();
            if ABBR.is_match(q.trim_end_matches(['"', '”', '\'', ')', ']'])) { continue; }
        } else {
            let cnt = |x: char| c[s..e].iter().filter(|c| **c == x).count();
            if (cnt('「') > cnt('」') || e >= n || "」』と".contains(c[e])) && e - s < 220 { continue; }
        }
        out.push((s, e)); s = e;
    }
    if c[s..].iter().any(|c| !c.is_whitespace()) { out.push((s, n)); }
    out
}

pub fn index_pages(body: &[Vec<Line>]) -> HashSet<usize> {
    let ok: Vec<bool> = body.iter().map(|l| l.len() > 15 && l.iter().filter(|l| IXEND.is_match(&l.t)).count() as f64 > 0.6 * l.len() as f64).collect();
    let n = ok.len();
    (1..n).filter(|&i| i as f64 > n as f64 * 0.6 && ok[i] && (ok[i - 1] || i + 1 < n && ok[i + 1])).collect()
}

/// 行をつないで段落と文にする。toc があれば節の名前も付く。
pub fn book(s: &[Sheet], ja: bool, toc: &Toc, fix: bool) -> Book {
    let lay = layout(s, ja);
    let (lab, parts) = labels(&lay.nums, toc);
    let vert = lay.vert;
    let mut b = Book { heads: lay.heads, ..Default::default() };
    let mut p2: HashMap<(&str, i64), usize> = HashMap::new();
    for (i, (l, p)) in lab.iter().zip(&parts).enumerate() { if let Some(l) = l { p2.entry((p.as_str(), *l)).or_insert(i); } }
    for [pt, key, title, pg] in toc {
        match pg.trim().parse().ok().and_then(|g: i64| p2.get(&(pt.as_str(), g))) {
            Some(&i) => b.sections.push(Section { key: key.clone(), title: title.clone(), pdf: i as i64 + 1 }),
            None => b.missing.push(format!("{key} {pg}")),
        }
    }
    let tn = |t: &str| -> Vec<char> { NONW.replace_all(&t.to_lowercase(), "").chars().collect() };
    let has = |w: &[char], x: &[char]| x.is_empty() || w.windows(x.len()).any(|y| y == x);
    let mut raw: Vec<(String, Vec<(String, i64)>)> = vec![];
    let (mut cur, mut sec, mut prev): (Option<(String, Vec<(String, i64)>)>, String, bool) = (None, if b.sections.is_empty() { "" } else { "front" }.into(), false);
    let flush = |cur: &mut Option<(String, Vec<(String, i64)>)>, raw: &mut Vec<_>| if let Some(c) = cur.take() { if c.1.iter().map(|l| l.0.chars().count()).sum::<usize>() > 1 { raw.push(c); } };
    let ix = index_pages(&lay.body);
    for (i, l) in lay.body.iter().enumerate() {
        if l.is_empty() { continue; }
        if b.sections.is_empty() && ix.contains(&i) != (sec == "index") { flush(&mut cur, &mut raw); sec = if ix.contains(&i) { "index" } else { "" }.into(); }
        let long = |l: &Line| if vert { l.y1 - l.y0 } else { l.x1 - l.x0 };
        let top = |l: &Line| if vert { l.y0 } else { l.x0 };
        let mut main: Vec<f64> = l.iter().filter(|l| long(l) > 0.3).map(top).collect();
        if main.is_empty() { main = l.iter().map(top).collect(); }
        let edge = pct(main, 0.2) + if vert { 0.010 } else { 0.022 };
        let pend = b.sections.iter().rev().find(|s| s.pdf == i as i64 + 1);
        let hit = pend.map(|s| {
            let title = b.sections.iter().rev().find(|x| x.key == s.key).map(|x| x.title.as_str()).unwrap_or("");
            let want: Vec<char> = tn(title).into_iter().take(10).collect();
            l.iter().position(|x| { let a = tn(&x.t); a.len() >= 3 && (has(&want, &a[..a.len().min(8)]) || has(&a, &want[..want.len().min(6)])) && long(x) < 0.62 }).unwrap_or(0)
        });
        for (j, x) in l.iter().enumerate() {
            if hit == Some(j) { flush(&mut cur, &mut raw); sec = pend.unwrap().key.clone(); prev = false; }
            let ind = top(x) > edge;
            if cur.is_none() || ind && !prev { flush(&mut cur, &mut raw); cur = Some((sec.clone(), vec![])); }
            prev = ind;
            let t = if ja { norm_ja(&x.t) } else { x.t.clone() };
            cur.as_mut().unwrap().1.push((if fix { mend(&t, ja) } else { t }, i as i64 + 1));
        }
    }
    flush(&mut cur, &mut raw);
    re!(HYP, r"[a-z][-¬\u{ad}]$");
    let done: Vec<(Para, Vec<Sent>)> = raw.into_par_iter().enumerate().map(|(n, (sec, ls))| { crate::docs::halt::check();
        let (mut txt, mut marks, mut len) = (String::new(), vec![], 0usize);
        for (t, pg) in &ls {
            let t = t.trim();
            if !ja && !txt.is_empty() {
                if HYP.is_match(&txt) && t.chars().next().is_none_or(char::is_lowercase) && !t.is_empty() { txt.pop(); len -= 1; } else { txt.push(' '); len += 1; }
            }
            marks.push((len, *pg)); txt.push_str(t); len += t.chars().count();
        }
        let c: Vec<char> = txt.chars().collect();
        let at = |k: usize| marks[marks.partition_point(|m| m.0 <= k).max(1) - 1].1;
        let ss = split(&c, ja).into_iter().map(|(a, b)| Sent { para: n as i64, pdf: at(a), pdf_end: at(b - 1), text: c[a..b].iter().collect::<String>().trim().to_string() }).collect();
        (Para { sec, pdf: marks[0].1, pdf_end: marks[marks.len() - 1].1, text: txt }, ss)
    }).collect();
    for (p, s) in done { b.paras.push(p); b.sents.extend(s); }
    b.labels = lab; b.parts = parts;
    b
}

/// かなの割合で、日本語の本かどうかを決める。
pub fn guess_ja(s: &[Sheet]) -> bool {
    let (mut n, mut k) = (1usize, 0usize);
    for c in s.iter().skip(s.len() / 3).take(8).flat_map(|s| s.lines.iter()).flat_map(|l| l.t.chars()) { n += 1; k += is_kana(c) as usize; }
    k * 10 > n
}
