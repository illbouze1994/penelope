//! 索引と事典から用語表を作る。訳は、訳書の対応する文で多く使われているものを採る。
use crate::{Shelf, add, emb::dot, text::{self, Line, Sheet, pct}};
use anyhow::Result;
use rayon::prelude::*;
use regex::Regex;
use rusqlite::{Connection, params};
use std::{collections::{BTreeSet, HashMap, HashSet}, sync::LazyLock};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

macro_rules! re { ($n:ident, $r:expr) => { static $n: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap()); } }
static STOP: LazyLock<HashSet<&str>> = LazyLock::new(|| "the of and to in a is that it as for be this not with which by are or from on but his was he an at we have has can its what who all if they their one no there i our my so than will would us only more were into these those when had them being been do does out cannot could may must itself up other such then because between though since through also about own very".split(' ').collect());
fn table(t: &'static str) -> HashMap<&'static str, f64> { t.lines().filter_map(|l| { let (a, b) = l.split_once('\t')?; Some((a, b.parse::<f64>().ok()? / 100.)) }).collect() }
/// ふつうの英語と日本語での、語の出やすさ（wordfreq から作った表）
static FEN: LazyLock<HashMap<&str, f64>> = LazyLock::new(|| table(include_str!("../assets/freq_en.tsv")));
pub(crate) static FJA: LazyLock<HashMap<&str, f64>> = LazyLock::new(|| table(include_str!("../assets/freq_ja.tsv")));

/// ふつうの英語での、語の出やすさ。表に無ければ 0
pub fn often(w: &str) -> f64 { FEN.get(key(w).as_str()).copied().unwrap_or(0.) }
fn key(t: &str) -> String { t.nfkd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase() }
/// 単数と複数を同じ形にそろえる（appearance / appearances）
fn stem(w: &str) -> String {
    let w = w.strip_suffix("'s").or(w.strip_suffix('\'')).unwrap_or(w);
    if w.len() <= 4 { return w.into(); }
    let mut o = match w.strip_suffix("ies") { Some(x) => format!("{x}y"), None => w.to_string() };
    if o.ends_with('s') && !o.ends_with("ss") { o.pop(); }
    if o.ends_with('e') { o.pop(); }
    o
}
pub(crate) fn stems(t: &str) -> String { key(t).split_whitespace().map(stem).collect::<Vec<_>>().join(" ") }
/// ふつうの英語でよく出る1語か（100語に1回から1万語に1回ほど）。
pub(crate) fn common(t: &str) -> bool { let t = key(t); !t.contains(' ') && (STOP.contains(t.as_str()) || FEN.get(t.as_str()).is_some_and(|x| *x >= 5.)) }
/// 用語らしい英語か、日本語か。
pub(crate) fn en_term(t: &str) -> bool {
    re!(E, r"^[A-Za-zÀ-ž][A-Za-zÀ-ž'’.\- ]*[A-Za-zÀ-ž.)]$"); re!(NO, r"(?i)\b(university|press|institute|inc|ltd|college|department|publishing|figure|fig|table|chapter|see|https?)\b");
    t.len() < 60 && t.split(' ').count() < 6 && E.is_match(t) && !NO.is_match(t)
}
pub(crate) fn ja_term(t: &str) -> bool { let n = t.chars().count(); (1..=20).contains(&n) && t.chars().any(|c| kanji(c) || kata(c) || hira(c)) && !t.contains(['。', '、', '？', '！', '|']) && !matches!(t, "英" | "独" | "仏" | "羅" | "希" | "英語" | "独語" | "仏語" | "日本語" | "原語" | "原題" | "原文" | "ドイツ語" | "フランス語" | "ラテン語" | "ギリシア語" | "ギリシャ語" | "イタリア語") }
pub(crate) const BESIDE: &str = "資料の中の併記";
/// 資料の中に「志向性（intentionality）」のように並べて書かれた語の組を、用語表に入れる。
/// 切れ目や訳が1つに決まらないものは入れない。table は、英語の列と日本語の列が並ぶ表から取った組。
pub fn beside(c: &Connection, id: &str, ja: bool, table: &[(String, String)]) -> Result<usize> {
    re!(JE, r"([「『]?)([一-龥々ァ-ヶー・ぁ-ん]{1,20})([」』]?)\s?[(（]\s*(?:英語?\s*[:：]\s*)?([A-Za-zÀ-ž][A-Za-zÀ-ž'’.\- ]{1,50})\s*[)）]");
    re!(EJ, r"(?:^|[.,:;。、：「“(/|\n]\s*|[ぁ-ん一-龥]\s*)([A-Za-zÀ-ž][A-Za-zÀ-ž'’\- ]{1,50}?)\s*[(（]([一-龥々ァ-ヶー・ぁ-ん]{1,20})[)）]");
    // 英語 → 日本語 → (数, 確かか, 出た所)
    let mut m: HashMap<String, (String, HashMap<String, (usize, bool, Vec<String>)>)> = HashMap::new();
    let mut put = |en: &str, jt: &str, sure: bool, at: &str| {
        let en = en.trim().trim_end_matches(['.', ' ']);
        if jt.is_empty() || !en_term(en) || !ja_term(jt) || common(en) { return; }
        let x = &mut m.entry(stems(en)).or_insert_with(|| (en.into(), HashMap::new())).1.entry(jt.into()).or_default();
        x.0 += 1; x.1 |= sure; if !at.is_empty() && !x.2.iter().any(|y| y == at) { x.2.push(at.into()); }
    };
    for (e, j) in table { put(e, j, true, ""); }
    let r: Vec<(String, String)> = c.prepare("select s.text,coalesce(p.label,'') from sents s join pages p on p.src=s.src and p.pdf=s.pdf where s.src=? order by s.n")?.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (t, at) in &r {
        for x in JE.captures_iter(t) {
            let (w, en) = (&x[2], &x[4]);
            if !x[1].is_empty() && !x[3].is_empty() { put(en, w, true, at); continue; }
            let v: Vec<char> = w.chars().collect();
            // 後ろから、漢字かカタカナが続く所までを語とみなす
            let a = v.iter().rposition(|c| hira(*c)).map_or(0, |i| i + 1);
            if a == v.len() || v.len() - a > 14 { continue; }
            let mut word: String = v[a..].iter().collect();
            // 「入門エトムント・フッサール（Edmund Husserl）」のように、前の語とつながった人名。音の合うカタカナの所だけを採る
            let k = v.iter().rposition(|c| !kata(*c) && *c != '・').map_or(0, |i| i + 1); let tail: String = v[k..].iter().collect(); let trim = k > a && v.len() - k > 2 && en.starts_with(char::is_uppercase) && sound(en, &tail) >= 0.5; if trim { word = tail; }
            let kat = word.chars().all(|c| kata(c) || c == '・');
            let before = if a > 0 { Some(v[a - 1]) } else { t[..x.get(2).unwrap().start()].chars().last() };
            let edge = before.is_none_or(|c| "はがをにもとやでる".contains(c) || !hira(c) && !kanji(c) && !kata(c));
            // 「ハイデガー（Being and Time）」のような著者と本、「田中（Being and Time）」を避ける
            // 大文字で始まるもの（人や雑誌の名前など）は、音が合うカタカナか、2度以上出たときだけ。略語（AI など）は訳ではないので採らない
            let caps = en.starts_with(char::is_uppercase);
            if en.split(' ').count() == 1 && en.chars().skip(1).any(char::is_uppercase) { continue; }
            if kat && sound(en, &word) < 0.5 { continue; }
            put(en, &word, (edge || trim) && v.len() - a > 1 && (kat || !caps), at);
        }
        for x in EJ.captures_iter(t) { let e = x[1].trim(); if e.split(' ').any(|w| STOP.contains(w.to_lowercase().as_str())) { continue; } let kat = x[2].chars().all(|c| kata(c) || c == '・'); if kat && sound(e, &x[2]) < 0.5 { continue; } put(e, &x[2], e.split(' ').count() < 4 && (kat || !e.starts_with(char::is_uppercase)), at); }
    }
    let t = c.unchecked_transaction()?;
    t.execute("delete from terms where src=? and how=?", params![id, BESIDE])?;
    let mut n = 0;
    {
        let mut q = t.prepare("insert into terms values(?,?,'','',?,?,?,?,?)")?;
        for (en, js) in m.into_values() {
            let mut v: Vec<_> = js.into_iter().collect();
            v.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(&b.0)));
            let (w, (k, sure, at)) = &v[0];
            if v.get(1).is_some_and(|x| x.1.0 * 2 > *k) || !sure && *k < 2 { continue; }      // 訳が割れるか、1度だけで切れ目も怪しい
            let (a, b, l) = if ja { (w.as_str(), en.as_str(), "en") } else { (en.as_str(), w.as_str(), "ja") };
            q.execute(params![id, a, at.iter().take(50).cloned().collect::<Vec<_>>().join(","), b, l, r2(2. + (*k as f64).log2()), BESIDE])?;
            n += 1;
        }
    }
    t.commit()?;
    Ok(n)
}
/// 訳どうしを比べるための形。
fn jn(t: &str) -> String {
    let mut s: String = t.chars().filter(|c| !c.is_whitespace() && !"・=＝()（）〈〉『』「」ー".contains(*c)).collect();
    for x in ["主義", "する", "なもの", "こと", "性", "論", "的", "派", "さ"] { if let Some(y) = s.strip_suffix(x) { s = y.into(); break; } }
    s.replace("ヴィ", "ウィ").replace('ヴ', "ブ").replace('ッ', "").replace('ュ', "ユ")
}
fn kanji(c: char) -> bool { ('一'..='龥').contains(&c) || c == '々' }
fn kata(c: char) -> bool { ('ァ'..='ヶ').contains(&c) || c == 'ー' }
fn hira(c: char) -> bool { ('ぁ'..='ん').contains(&c) }
fn r2(x: f64) -> f64 { (x * 100.).round() / 100. }

/// 文を語に切る。よく出る語の表だけを使う軽いもの。
fn cut(t: &str) -> Vec<String> {
    let c: Vec<char> = t.chars().collect();
    let n = c.len();
    let mut best = vec![(f64::MAX, 0usize); n + 1];
    best[0] = (0., 0);
    let mut s = String::new();
    for i in 0..n {
        if best[i].0 == f64::MAX { continue; }
        let run = if kata(c[i]) && (i == 0 || !kata(c[i - 1])) { c[i..].iter().take_while(|c| kata(**c)).count() } else { 0 };
        for l in 1..=(n - i).min(10).max(run) {
            s.clear(); s.extend(&c[i..i + l]);
            let w = match FJA.get(s.as_str()) { Some(z) => 9.5 - z, None if l == run => 6. + 0.3 * l as f64, None if l == 1 => 9.5, None => continue };
            let v = best[i].0 + w;
            if v < best[i + l].0 { best[i + l] = (v, i); }
        }
    }
    let (mut i, mut o) = (n, vec![]);
    while i > 0 { let j = best[i].1; o.push(c[j..i].iter().collect()); i = j; }
    o.reverse();
    o
}
/// 名詞とみなせる語か。送り仮名のある語は、助詞の前にあるときだけ。
fn noun(w: &str, next: &str) -> bool {
    let c: Vec<char> = w.chars().collect();
    let last = c[c.len() - 1];
    if c.iter().all(|c| "一二三四五六七八九十百千〇".contains(*c)) { return false; }
    let part = next.is_empty() || next.starts_with(|c| "をがのはにとでもへや、。，．」』）)〉".contains(c)) && !next.starts_with("のり");
    if c.iter().all(|c| kanji(*c) || kata(*c)) { return c.len() > 1 || !next.starts_with(hira) || part; }
    kanji(c[0]) && c.len() > 1 && "きみりいえけせちしれめぎびさ".contains(last) && part
}
/// 文にある名詞と、続いた名詞の組。
fn nouns(t: &str) -> BTreeSet<String> {
    re!(LAT, r"[(（][^)）]*[A-Za-z][^)）]*[)）]");
    let t = LAT.replace_all(t, "");
    let w = cut(&t);
    let (mut o, mut run): (BTreeSet<String>, Vec<&str>) = (BTreeSet::new(), vec![]);
    for i in 0..=w.len() {
        let x = w.get(i).map(String::as_str).unwrap_or("。");
        let next = w.get(i + 1).map(String::as_str).unwrap_or("");
        let dot = matches!(x, "・" | "=" | "＝");
        if dot && !run.is_empty() || !dot && noun(x, next) { run.push(x); if !x.ends_with(hira) { continue; } }
        while run.last().is_some_and(|x| matches!(*x, "・" | "=" | "＝")) { run.pop(); }
        for a in 0..run.len() { for b in a + 1..=(a + 7).min(run.len()) {
            let s: String = run[a..b].concat();
            let (f, n) = (s.chars().next().unwrap(), s.chars().count());
            if (n > 1 || kanji(f) && run.len() == 1) && !"・=＝的性論化上者派等さー".contains(f) && !s.ends_with(['・', '=', '＝']) { o.insert(s); }
        } }
        run.clear();
    }
    o
}

struct Entry { term: String, sub: String, part: String, pages: Vec<(i64, i64)>, weight: Option<f64> }

/// 索引の頁から見出し、細目、ページを取り出す。二段組みとみなす。
fn index_entries(s: &[Sheet], a: usize, b: usize, part: &str, max: i64) -> Vec<Entry> {
    re!(HEAD, r"(?i)^(?:index|\d+$)"); re!(NUM, r"^[\d., -]+$"); re!(IX, r"(?i)^\s*index\b");
    re!(ENT, r"^(.*?)[,.\s]+([\dLI\[]{1,4}(?:$|\W[\d\s.,\-LIZSTm\[\]&]*))$"); re!(HY, r"-\s+"); re!(PG, r"(\d{1,3})(?:-(\d{1,3}))?");
    let mut out: Vec<(Option<usize>, String)> = vec![];
    let mut last = None;
    for sh in s.iter().take(b).skip(a.saturating_sub(1)) {
        for col in [false, true] {
            let mut c: Vec<&Line> = sh.lines.iter().filter(|l| {
                let t = l.t.trim();
                (l.x0 >= 0.47) == col && l.y0 > 0.1 && l.y0 < 0.945 && (!HEAD.is_match(&t.chars().take(6).collect::<String>()) || NUM.is_match(t)) && !IX.is_match(&l.t)
            }).collect();
            if c.is_empty() { continue; }
            c.sort_by(|a, b| a.y0.total_cmp(&b.y0));
            let left = pct(c.iter().map(|l| l.x0).collect(), 0.08);
            for l in c {
                let (k, t) = (((l.x0 - left) / 0.033).round() as i64, l.t.trim());
                if k >= 2 || NUM.is_match(t) { if let Some(x) = out.last_mut() { x.1.push(' '); x.1.push_str(t); } }
                else if k == 1 { out.push((last, t.into())); }
                else { out.push((None, t.into())); last = Some(out.len() - 1); }
            }
        }
    }
    let v: Vec<(String, Vec<(i64, i64)>)> = out.iter().map(|(_, t)| {
        let (name, pg) = match ENT.captures(t) { Some(m) => (m[1].to_string(), m[2].to_string()), None => (t.clone(), String::new()) };
        let pg = HY.replace_all(&pg, "-");
        let p = PG.captures_iter(&pg).filter_map(|m| {
            let a: i64 = m[1].parse().ok()?; let b = m.get(2).and_then(|x| x.as_str().parse().ok()).unwrap_or(a);
            let b = if b < a || b - a > 60 { a } else { b };
            (1..=max).contains(&a).then_some((a, b))
        }).collect();
        (name.trim_matches([' ', ',', '.']).to_string(), p)
    }).collect();
    out.iter().zip(&v).map(|((par, _), (name, p))| {
        let (term, sub) = match par { Some(i) => (v[*i].0.clone(), name.clone()), None => (name.clone(), String::new()) };
        Entry { term, sub, part: part.into(), pages: p.clone(), weight: None }
    }).filter(|e| e.term.chars().count() > 1).collect()
}

/// 事典にある語を本文から拾い、出る頁と重みを付ける。訳は事典のもの（この本での訳は未確認）。
pub fn quick(s: &Shelf, c: &Connection, id: &str, ja: bool) -> Result<()> {
    let Some(j) = s.dict() else { c.execute("delete from terms where src=? and how='事典'", [id])?; return Ok(()) };
    let r: Vec<(String, Option<String>)> = c.prepare("select s.text,p.label from sents s join pages p on p.src=s.src and p.pdf=s.pdf where s.src=? order by s.n")?.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let mut rows: Vec<(String, String, Vec<usize>)> = vec![];
    if ja {
        let h: Vec<(String, String)> = j.heads()?.into_iter().filter(|x| x.0.chars().count() > 1).collect();
        if h.is_empty() { c.execute("delete from terms where src=? and how='事典'", [id])?; return Ok(()); }
        let ac = aho_corasick::AhoCorasick::new(h.iter().map(|x| &x.0))?;
        let mut hit = vec![vec![]; h.len()];
        for (i, (t, _)) in r.iter().enumerate() { for m in ac.find_overlapping_iter(t) { hit[m.pattern().as_usize()].push(i); } }
        for ((w, o), v) in h.into_iter().zip(hit) { if !v.is_empty() && (v.len() as f64) < 0.15 * r.len() as f64 { rows.push((w, o, v)); } }
    } else {
        re!(W, "[a-z]+");
        let g = j.gloss()?;
        let mut hit: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, (t, _)) in r.iter().enumerate() {
            let t = key(t); let w: Vec<&str> = W.find_iter(&t).map(|m| m.as_str()).collect();
            for a in 0..w.len() { for n in 1..=3.min(w.len() - a) {
                let k = w[a..a + n].join(" ");
                if k.len() > 3 && !STOP.contains(k.as_str()) && g.contains_key(&k) { hit.entry(k).or_default().push(i); }
            } }
        }
        for (k, v) in hit { if (v.len() as f64) < 0.06 * r.len() as f64 { let (o, ja) = g[&k].clone(); rows.push((o, ja, v)); } }
    }
    rows.sort_by(|a, b| b.2.len().cmp(&a.2.len()).then(a.0.cmp(&b.0)));
    let t = c.unchecked_transaction()?;
    t.execute("delete from terms where src=? and how='事典'", [id])?;
    {
        let mut q = t.prepare("insert into terms values(?,?,'','',?,?,?,?,'事典')")?;
        let have: HashSet<String> = t.prepare("select lower(term) from terms where src=? and sub=''")?.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;      // 索引から作った語を優先する
        for (a, b, v) in rows {
            if have.contains(&a.to_lowercase()) { continue; }
            let mut p: Vec<&str> = vec![];
            for x in v.iter().filter_map(|i| r[*i].1.as_deref()) { if p.last() != Some(&x) && p.len() < 50 { p.push(x); } }
            q.execute(params![id, a, p.join(","), b, if ja { "en" } else { "ja" }, r2(1. + (1. + v.len() as f64).log2())])?;
        }
    }
    t.commit()?;
    Ok(())
}

struct Pool { n: usize, cs: Vec<(String, f64)>, head: String, person: bool, cc: HashMap<String, usize> }

/// 人名の音の近さ（0から1）。つづりとカタカナを、大まかな子音の並びにして比べる。
fn sound(en: &str, ja: &str) -> f64 {
    let mut a: Vec<char> = vec![];
    let e = key(en).replace("ph", "f").replace("ch", "k").replace("sh", "s").replace("th", "t").replace("wh", "h").trim_end_matches('r').to_string();
    for c in e.chars() { let c = match c { 'c' | 'q' | 'g' | 'x' => 'k', 'l' => 'r', 'z' | 'j' => 's', 'd' => 't', 'v' | 'p' | 'f' | 'h' => 'b', 'm' => 'n', 'b' | 'k' | 'n' | 'r' | 's' | 't' => c, _ => continue }; if a.last() != Some(&c) { a.push(c); } }
    let mut b: Vec<char> = vec![];
    for c in ja.chars() {
        let c = match c { 'カ'..='ゴ' => 'k', 'サ'..='ゾ' => 's', 'タ'..='ヂ' | 'ツ'..='ド' => 't', 'ナ'..='ノ' | 'マ'..='モ' | 'ン' => 'n', 'ハ'..='ポ' | 'ヴ' => 'b', 'ラ'..='ロ' => 'r', _ => continue };
        if b.last() != Some(&c) { b.push(c); }
    }
    if a.is_empty() || b.is_empty() { return 0.; }
    let mut t = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 0..a.len() { for j in 0..b.len() { t[i + 1][j + 1] = if a[i] == b[j] { t[i][j] + 1 } else { t[i][j + 1].max(t[i + 1][j]) }; } }
    let pure = ja.chars().filter(|c| kata(*c) || *c == '・').count() as f64 / ja.chars().count() as f64;      // 「ナポレオン自身」より「ナポレオン」
    pure * 2. * t[a.len()][b.len()] as f64 / (a.len() + b.len()) as f64
}

/// 訳書の対応文で最も多く使われている訳を採る。意味の近さと事典は、訳とみなせる語を絞るためだけに使い、
/// どれを採るかは数で決める。事典の訳だからといって優先しない。
fn choose(tm: &str, p: &Pool, sim: &HashMap<&str, f64>, total: usize, jw: &HashMap<String, usize>, jd: &[String], w: f64) -> Vec<(f64, String)> {
    re!(CUT, r"[,(]");
    let mut r: Vec<(f64, String)> = p.cs.iter().map(|(x, d)| (d * 0.6 + sim[x.as_str()] * 0.6 + if p.person && x.starts_with(kata) { 0.15 + sound(&p.head, x) } else { 0. }, x.clone())).collect();
    r.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
    if r.is_empty() || p.person || p.n < 3 || CUT.split(tm).next().unwrap_or("").trim().contains(' ') { return r; }
    let top = sim.values().copied().fold(f64::MIN, f64::max);
    let d: HashSet<String> = jd.iter().map(|x| jn(x)).collect();
    // 「時間性」の中の「時間」は数えない
    let own = |x: &str| -> f64 {
        let l: Vec<&str> = sim.keys().copied().filter(|y| *y != x && y.contains(x)).collect();
        (p.cc[x] as f64 - l.iter().filter(|y| !l.iter().any(|z| z != *y && z.contains(**y))).map(|y| p.cc[*y] as f64).sum::<f64>()).max(0.)
    };
    let exc = |x: &str| own(x) - p.n as f64 * jw[x] as f64 / total as f64;       // どの文にも出る語は差し引く
    let teki = |x: &str| x.ends_with('的');
    let mut ex: HashMap<String, f64> = sim.iter().filter(|(x, s)| (**s >= top - w || d.contains(&jn(x)) || **x == r[0].1 || **x == p.cs[0].0 && **s >= top - 2. * w) && (!teki(x) || sim.len() == 1)).map(|(x, _)| (x.to_string(), exc(x))).collect();
    if ex.is_empty() { return r; }
    let mx = ex.values().copied().fold(f64::MIN, f64::max);
    // ほぼ同数のときだけ、意味の近い方
    let mut best = r.iter().find(|x| ex.get(&x.1).is_some_and(|v| *v >= if mx > 0. { 0.75 * mx } else { mx })).map(|x| x.1.clone()).unwrap();
    // 意味は少し遠くても、数が3倍以上なら数を採る
    let far = sim.iter().filter(|(x, s)| **s >= top - 2. * w && !teki(x) && own(x) >= 5. && exc(x) >= 3. * ex[&best].max(1.)).max_by(|a, b| exc(a.0).total_cmp(&exc(b.0)).then(a.0.cmp(b.0)));
    if let Some((x, _)) = far { best = x.to_string(); ex.insert(best.clone(), own(&best)); }
    r.sort_by(|a, b| (a.1 != best).cmp(&(b.1 != best)).then(ex.contains_key(&b.1).cmp(&ex.contains_key(&a.1))).then(ex.get(&b.1).unwrap_or(&0.).total_cmp(ex.get(&a.1).unwrap_or(&0.))));
    r
}

/// 原書 id の用語表を作る。索引があればその語を、無ければ事典から拾った語を見出しにする。
pub fn run(s: &Shelf, c: &Connection, id: &str) -> Result<usize> {
    let ip = s.dir.join("toc").join(format!("{id}.index"));
    let ix: Vec<(String, usize, usize)> = if ip.exists() {
        std::fs::read_to_string(ip)?.split_whitespace().filter_map(|x| { let (p, r) = x.split_once(':')?; let (a, b) = r.split_once('-')?; Some((p.into(), a.parse().ok()?, b.parse().ok()?)) }).collect()
    } else {
        let mut o: Vec<(String, usize, usize)> = vec![];
        for p in c.prepare("select distinct pdf from paras where src=? and sec like '%index' order by pdf")?.query_map([id], |r| r.get::<_, i64>(0))? { let p = p? as usize; match o.last_mut() { Some(x) if p - x.2 <= 1 => x.2 = p, _ => o.push((String::new(), p, p)) } }
        o
    };
    let max: i64 = c.query_row("select coalesce(max(cast(label as int)),0) from pages where src=?", [id], |r| r.get(0))?;
    let mut e: Vec<Entry> = vec![];
    if !ix.is_empty() { if let Some(f) = add::file(&s.dir, id) { let sh = text::read(&f)?; for (p, a, b) in &ix { e.extend(index_entries(&sh, *a, *b, p, if max > 0 { max } else { 999 })); } } }
    // 対応する文の組
    let sents = |x: &str| -> Result<Vec<String>> { Ok(c.prepare("select text from sents where src=? order by n")?.query_map([x], |r| r.get(0))?.collect::<Result<_, _>>()?) };
    let en = sents(id)?;
    let tr: Vec<String> = c.prepare("select id from sources where translation_of=? and lang='ja'")?.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut beads: Vec<(String, String)> = vec![];
    for t in &tr {
        let js = sents(t)?;
        for r in c.prepare("select s0,s1,t0,t1 from align where src=? and tr=? and score>.45")?.query_map([id, t], |r| { let g = |i| r.get::<_, i64>(i).map(|x| x as usize); Ok((g(0)?, g(1)?, g(2)?, g(3)?)) })? { let (a, b, x, y) = r?; beads.push((en[a..=b].join(" "), js[x..=y].concat())); }
    }
    if e.is_empty() && !beads.is_empty() {
        e = c.prepare("select term,weight,pages from terms where src=? and how='事典' and term not like '%-' order by weight desc limit 600")?.query_map([id], |r| Ok(Entry { term: r.get(0)?, sub: String::new(), part: String::new(), weight: Some(r.get(1)?), pages: r.get::<_, String>(2)?.split(',').filter_map(|x| x.parse().ok()).map(|x| (x, x)).collect() }))?.collect::<Result<_, _>>()?;
    }
    if e.is_empty() { return Ok(0); }
    // 手で直した訳（原語、訳、直した見出し）
    let mut fix: HashMap<String, String> = HashMap::new();
    if let Ok(f) = std::fs::read_to_string(s.dir.join("terms_fix.tsv")) {
        let mut ren: HashMap<String, String> = HashMap::new();
        for l in f.lines() { let v: Vec<&str> = l.split('\t').collect(); if v.len() > 1 && !v[1].is_empty() { fix.insert(key(v[0]), v[1].into()); } if v.len() > 2 && !v[2].is_empty() { ren.insert(v[0].into(), v[2].into()); } }
        for x in &mut e { if let Some(n) = ren.get(&x.term) { if let Some(t) = fix.get(&key(&x.term)).cloned() { fix.insert(key(n), t); } x.term = n.clone(); } }
    }
    let cand: Vec<BTreeSet<String>> = beads.par_iter().map(|x| nouns(&x.1)).collect();
    let mut jw: HashMap<String, usize> = HashMap::new();
    for x in cand.iter().flatten() { *jw.entry(x.clone()).or_default() += 1; }
    re!(PAR, r"([一-龥々ァ-ヶー・ぁ-ん]{2,14})[〕」』]?[(（]([A-Za-zÀ-ÿ][^)）]{2,40})[)）]");
    let mut paren: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for (_, j) in &beads { for m in PAR.captures_iter(j) {
        let v: Vec<char> = m[1].chars().collect();
        let a = (1..v.len()).rev().find(|&i| hira(v[i - 1]) && (kanji(v[i]) || kata(v[i]))).unwrap_or(0);
        *paren.entry(key(m[2].split(',').next().unwrap_or(""))).or_default().entry(v[a..].iter().collect()).or_default() += 1;
    } }
    re!(EW, "[a-z']+"); re!(PERSON, r"^[A-Z][\w'-]+(, | of | the )"); re!(CUT, r"[,(]"); re!(PA, r"\(.*?\)");
    let stems = |t: &str| format!(" {} ", EW.find_iter(t).map(|m| stem(m.as_str())).collect::<Vec<_>>().join(" "));
    let es: Vec<String> = beads.par_iter().map(|x| stems(&key(&x.0))).collect();
    let mut names: Vec<&str> = vec![];
    { let mut seen = HashSet::new(); for x in &e { if x.sub.is_empty() && seen.insert(&x.term) { names.push(&x.term); } } }
    let pool: Vec<Pool> = names.par_iter().map(|tm| {
        let w = key(tm); let head = CUT.split(&w).next().unwrap_or("").to_string(); let q = stems(&head);
        let f = memchr::memmem::Finder::new(&q);
        let hit: Vec<usize> = if q.trim().is_empty() { vec![] } else { (0..es.len()).filter(|&i| f.find(es[i].as_bytes()).is_some()).collect() };
        let mut cc: HashMap<String, usize> = HashMap::new();
        for i in &hit { for x in &cand[*i] { *cc.entry(x.clone()).or_default() += 1; } }
        let mut cs: Vec<(String, f64)> = cc.iter().filter(|x| *x.1 >= hit.len().min(2)).map(|(x, n)| (x.clone(), 2. * *n as f64 / (hit.len() + jw[x]) as f64)).collect();
        cs.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.chars().count().cmp(&a.0.chars().count())).then(a.0.cmp(&b.0)));
        // 人名は1回しか出ないことも多いので、音の近い語を先に残す
        let mut person = PERSON.is_match(tm);
        if tm.starts_with(char::is_uppercase) && !beads.iter().any(|b| b.0.contains(&head)) { let near = |x: &str| sound(&head, x) >= 0.7; person |= cs.iter().any(|x| near(&x.0)); cs.sort_by_key(|x| !near(&x.0)); }
        cs.truncate(15);
        Pool { n: hit.len(), cs, head, person, cc }
    }).collect();
    let mut words: Vec<&str> = pool.iter().flat_map(|p| p.cs.iter().map(|x| x.0.as_str())).collect::<BTreeSet<_>>().into_iter().collect();
    let at: HashMap<&str, usize> = words.iter().enumerate().map(|(i, x)| (*x, i)).collect();
    let nw = words.len();
    words.extend(pool.iter().map(|p| p.head.as_str()));
    let dim = s.conf.dim;
    let v = match s.emb() { Some(m) if nw > 0 => m.passages(&words, |_| {})?, _ => vec![0.; words.len() * dim] };
    let mut best: HashMap<&str, (String, &str, usize, String, f64, String)> = HashMap::new();
    for (i, (tm, p)) in names.iter().zip(&pool).enumerate() {
        let mut jd: Vec<String> = vec![];
        if let Some(j) = s.dict() {
            let b = PA.replace_all(tm, "").trim().to_string();
            for x in [b.as_str(), b.strip_suffix('s').unwrap_or(&b), b.split(',').next().unwrap_or("")] { for y in j.tr(x)? { if !jd.contains(&y.ja) { jd.push(y.ja); } } }
        }
        let q = &v[(nw + i) * dim..(nw + i + 1) * dim];
        let sim: HashMap<&str, f64> = p.cs.iter().map(|(x, _)| (x.as_str(), { let k = at[x.as_str()]; dot(q, &v[k * dim..(k + 1) * dim]) as f64 })).collect();
        let r = choose(tm, p, &sim, beads.len(), &jw, &jd, if s.conf.even { 0.2 } else { 0.1 });
        let (mut t, mut how) = (r.first().map(|x| x.1.clone()).unwrap_or_default(), "対応文で多い訳");
        if !t.is_empty() && jd.iter().any(|x| jn(x) == jn(&t)) { how = "対応文で多い訳・事典とも一致"; } else if t.is_empty() && !jd.is_empty() { t = jd[0].clone(); how = "事典の訳"; }
        if let Some((x, n)) = paren.get(&p.head).and_then(|m| m.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))) { if t.is_empty() || *n > 1 && r.iter().take(4).any(|y| y.1 == *x) { t = x.clone(); how = "訳文の括弧書き"; } }
        if let Some(x) = fix.get(&key(tm)) { t = x.clone(); how = "確認済み"; }
        best.insert(tm, (t, how, p.n, r.iter().take(5).map(|x| format!("{} {}", x.1, p.cc[&x.1])).collect::<Vec<_>>().join(" / "), r.first().map_or(0., |x| x.0), jd.join(" / ")));
    }
    let mut f = String::from("\u{feff}用語\t細目\t訳\t重み\t部\t原書の頁\t訳の決め方\t出た文の数\t確かさ\t対応文での数\t事典の訳（別候補）\n");
    let t = c.unchecked_transaction()?;
    t.execute("delete from terms where src=? and how not in ('事典',?)", params![id, BESIDE])?;
    {
        let mut del = t.prepare("delete from terms where src=? and how='事典' and lower(term)=lower(?)")?;
        for n in &names { del.execute([id, n])?; }
        let mut q = t.prepare("insert into terms values(?,?,?,?,?,?,'ja',?,?)")?;
        for x in &e {
            let no = (String::new(), "", 0, String::new(), 0., String::new());
            let (tr, how, n, alt, sc, jd) = best.get(x.term.as_str()).unwrap_or(&no);
            let np = x.pages.iter().map(|p| p.1 - p.0 + 1).sum::<i64>() as f64;
            let main = x.sub.is_empty();
            let w = x.weight.unwrap_or_else(|| r2(1. + (1. + np).log2() + if main { 0.5 * (1. + *n as f64).log2() } else { 0. }));
            let pg = x.pages.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") }).collect::<Vec<_>>().join(",");
            let tr = if main { tr.as_str() } else { "" };
            q.execute(params![id, x.term, x.sub, x.part, pg, tr, w, how])?;
            f += &format!("{}\t{}\t{tr}\t{w}\t{}\t{pg}\t{how}\t{n}\t{}\t{alt}\t{}\n", x.term, x.sub, x.part, r2(*sc), if main { jd.as_str() } else { "" });
        }
    }
    t.commit()?;
    std::fs::write(s.dir.join("terms.tsv"), f)?;
    expressions(s, c, id, &tr, &jw)?;
    Ok(e.len())
}

/// ふつうの文章より、この本に多い語と連なり。
fn expressions(s: &Shelf, c: &Connection, id: &str, tr: &[String], jw: &HashMap<String, usize>) -> Result<()> {
    re!(SKIP, "front|index|notes|kaisetsu|atogaki"); re!(W, "[a-zà-ÿ][a-zà-ÿ'-]+");
    let main = |x: &str| -> Result<Vec<String>> { Ok(c.prepare("select s.text,p.sec from sents s join paras p on p.src=s.src and p.n=s.para where s.src=? order by s.n")?.query_map([x], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))?.filter_map(|r| r.ok()).filter(|r| !SKIP.is_match(&r.1)).map(|r| r.0).collect()) };
    let dump = |name: &str, u: HashMap<String, usize>, b: HashMap<String, usize>, fr: &HashMap<&str, f64>, en: bool, tot: usize| -> Result<()> {
        let k = |n: usize| (n as f64 / tot.max(1) as f64 * 1e9).log10();
        let mut r: Vec<(f64, String, usize, f64)> = vec![];
        for (w, n) in u { if n >= 5 && !STOP.contains(w.as_str()) { if let Some(z) = fr.get(w.as_str()) { let k = k(n) - z; r.push((r2(k * (n as f64).log2()), w, n, r2(k))); } } }
        for (w, n) in b { if n >= 5 { let k = if en { k(n) - (w.split(' ').map(|x| fr.get(x).copied().unwrap_or(0.)).fold(9., f64::min) - 1.5).max(1.5) } else { 1.5 }; r.push((r2(k * (n as f64).log2()), w, n, r2(k))); } }
        r.retain(|x| x.3 > 0.6);
        r.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        r.truncate(3000);
        Ok(std::fs::write(s.dir.join(name), "\u{feff}重み\t表現\t回数\t一般との差\n".to_string() + &r.iter().map(|x| format!("{}\t{}\t{}\t{}\n", x.0, x.1, x.2, x.3)).collect::<String>())?)
    };
    let (mut u, mut b, mut tot): (HashMap<String, usize>, HashMap<String, usize>, usize) = Default::default();
    for t in main(id)? {
        let t = t.to_lowercase(); let w: Vec<&str> = W.find_iter(&t).map(|m| m.as_str()).collect();
        tot += w.len();
        for x in &w { *u.entry(x.to_string()).or_default() += 1; }
        for n in 2..=3 { for x in w.windows(n) { if !STOP.contains(x[0]) && !STOP.contains(x[n - 1]) { *b.entry(x.join(" ")).or_default() += 1; } } }
    }
    dump("expressions_en.tsv", u, b, &FEN, true, tot)?;
    let (mut u, mut tot): (HashMap<String, usize>, usize) = Default::default();
    for x in tr {
        let v: Vec<Vec<String>> = main(x)?.par_iter().map(|t| cut(t)).collect();
        for w in v { tot += w.len(); for x in w { if x.chars().count() > 1 && x.starts_with(|c| kanji(c) || kata(c)) { *u.entry(x).or_default() += 1; } } }
    }
    if tot > 0 { let b = jw.iter().filter(|x| *x.1 >= 5 && x.0.chars().count() >= 4 && !u.contains_key(x.0)).map(|x| (x.0.clone(), *x.1)).collect(); dump("expressions_ja.tsv", u, b, &FJA, false, tot)?; }
    Ok(())
}

/// 題名や前の語とつながった人名は、名前の所だけを採る
#[test] fn names_beside() {
    let c = Connection::open_in_memory().unwrap(); c.execute_batch("create table pages(src,pdf,label); create table sents(src,n,pdf,text); create table terms(src text,term text,sub text,part text,pages text,tr text,tr_src text,weight real,how text); insert into pages values('a',1,'1');").unwrap();
    for (i, t) in ["現象学の入門エトムント・フッサール（Edmund Husserl）は、現象学を始めた人だ。", "哲学者マルティン・ハイデガー（Martin Heidegger）の本を読む。", "志向性（intentionality）を考える。"].iter().enumerate() { c.execute("insert into sents values('a',?,1,?)", params![i as i64, t]).unwrap(); }
    beside(&c, "a", true, &[]).unwrap(); let mut v: Vec<String> = c.prepare("select term from terms").unwrap().query_map([], |r| r.get(0)).unwrap().map(|x| x.unwrap()).collect(); v.sort(); assert_eq!(v, ["エトムント・フッサール", "マルティン・ハイデガー", "志向性"]);
}
