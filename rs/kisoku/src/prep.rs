//! 一つの発言を、訳す前の材料に変える。決まった言い方ならここで訳まで決まる。
use crate::{fixup, k, re::*, rules::{self, Book}, store::{lang, norm, other, pair}, num, subject::Who};
use std::{collections::{HashMap, HashSet}, path::Path, sync::LazyLock};
#[derive(Default, Debug, Clone)]
pub struct Prep { pub fixed: Option<String>, pub plain: String, pub terms: Vec<(String, String)>, pub nums: Vec<i64>, pub pol: &'static str, pub flags: Vec<&'static str>, pub fixes: Vec<&'static str>, pub maybe_subject: Option<String> }
pub struct Kisoku { pub book: Book, names: Vec<(String, Vec<char>)>, kanji: HashMap<String, String>, /** 前の版との互換のために残す。録音に合わせた言葉はもう無いので、どちらでも同じに動く */ pub fit: bool }
const MAX: usize = 6;
impl Kisoku {
    /// book は取り込んだ題材の語（無ければ語なしで動く）
    pub fn new(book: &str) -> anyhow::Result<Self> { Self::with(book, &[]) }
    /// 日本語と英語のほかの言語も使うとき。langs に使う言語を並べる（例: ["de", "ja"]）
    pub fn with(book: &str, langs: &[&str]) -> anyhow::Result<Self> {
        let book = Book::with(book, langs)?; let names = book.names(200).iter().map(|x| x.split('=').next().unwrap_or("").to_string()).chain(book.people.iter().map(|x| x.0.clone())).map(|x| (x.clone(), plain(&x))).filter(|x| x.1.len() > 4 && x.1.iter().all(|c| ('ァ'..='ヶ').contains(c))).collect();
        let mut kanji = HashMap::new(); let mut twice = HashSet::new();
        for f in book.forms("ja").filter(|f| is_kanji(f)) { for y in KANJI.read(f) { if kanji.insert(y.clone(), f.clone()).is_some_and(|o| &o != f) { twice.insert(y); } } } kanji.retain(|y, _| !twice.contains(y));
        Ok(Self { fit: true, book, names, kanji })
    }
    pub fn load(p: &Path) -> anyhow::Result<Self> { Self::new(&std::fs::read_to_string(p).unwrap_or_else(|_| "{}".into())) }
    pub fn prep(&self, text: &str, l: &str, prev: &[String]) -> Prep { self.prep_to(text, l, other(l), prev) }
    /// l から dest への訳の材料を作る
    pub fn prep_to(&self, text: &str, l: &str, dest: &str, prev: &[String]) -> Prep {
        let (r, to) = (lang(l), pair(l, dest)); let mut fx = vec![];
        let text = fixup::clean_in(text, l); let text = self.near(&text, r); let text = r.run(k!("time"), &text, &mut fx); let text = num::digits(&text, r, false); let text = r.run(k!("early"), &text, &mut fx); let a = self.book.analyze_to(&text, l, dest);
        let p = r.run(k!("plain"), &a.plain, &mut fx); let p = r.run_with(k!("main"), &p, prev.last().map_or("", |x| x.as_str()), &mut fx); let p = self.subject(p, l, prev, &mut fx); let (p, maybe) = Who { l: r, people: &self.book.people, author: self.book.author.as_deref() }.fill(&p, prev, &mut fx); let p = r.run(k!("long"), &p, &mut fx); let mut p = r.run(k!("fin"), &p, &mut vec![]);
        let mut o = Prep { nums: a.nums, pol: a.pol, flags: a.flags, maybe_subject: maybe, ..Default::default() };
        if let (Some(m), Some(s)) = (r.cap(k!("page"), &p), to.say.get("page")) { fx.push("pg"); o.fixed = Some(s.replace("{}", &rules::kan(g(&m, 1)).to_string())); o.plain = p.clone(); o.fixes = fx; return o }
        if let Some(k) = r.pat(k!("arab")) { p = subf(k, &p, 0, |m| rules::kan(g(m, 1)).to_string()) }
        // 日本語と英語の数の言葉は、ほかの言語へ訳すと桁が崩れやすいので、先に数字にする
        if !["ja", "en"].contains(&dest) { p = num::digits(&p, match l { "ja" => lang("ja_num"), "en" => lang("en_num"), _ => lang("") }, false) }
        let l0 = l; let low = p.to_lowercase(); let mut t: Vec<(String, String)> = vec![]; let inn = |t: &Vec<(String, String)>, x: &str| t.iter().any(|u| u.0.to_lowercase().contains(&x.to_lowercase()));
        // 日常の語と同じ形の語は、形で見分けられるか、近くにほかの題材の語があるときだけ使う
        let found = self.book.find_to(&p, l, dest); let deep = |v: &[rules::Term]| v.iter().any(|x| x.weight > 4. && !x.table && !common(x, l)); let theme = LazyLock::new(|| deep(&found) || prev.iter().rev().take(2).any(|s| [l, dest].iter().any(|l| self.book.find_to(s, l, if *l == dest { l0 } else { dest }).iter().any(|x| x.weight > 4. && !x.table && !common(x, l)))));
        for (x, y) in &to.idi { if t.len() < 3 && let Some(m) = cap(x, &p) { let w = g(&m, 1).trim_end_matches(['.', '!', '?', '…', '。', '！', '？', ' ']); if !w.is_empty() && !inn(&t, w) { fx.push("id"); t.push((w.into(), y.clone())) } } }
        for x in &found { if x.targets.len() == 1 && x.weight > 4. && (!common(x, l) || x.sure || (x.near && *theme)) && !inn(&t, &x.heard) && t.len() < MAX && low.contains(&x.heard.to_lowercase()) { t.push((x.heard.clone(), x.targets[0].clone())) } }
        for (x, y) in &to.term { if low.contains(x.as_str()) && !to.has(k!("noterm"), &p) && !inn(&t, x) && t.len() <= MAX { t.push((x.clone(), y.clone())) } }
        if let Some(m) = to.cap(k!("pages"), &p) { let n = if m.get(1).is_some() { g(&m, 1) } else { g(&m, 2) }; t.push((format!("{n}{}", to.pat(k!("pages1")).unwrap_or("")), format!("{n}{}", to.pat(k!("pages2")).unwrap_or("")))) }
        o.fixed = to.say.get(&norm(&p)).or_else(|| to.say.get(&norm(&text))).map(|x| if to.has(k!("stop."), x) { x.clone() } else { format!("{x}{}", to.word(k!("dot"))) }); o.plain = p; o.terms = t; o.fixes = fx; o
    }
    /// 題材の語や名前の、聞き違いらしいものを直す。片仮名は一字違い、漢字は、辞書に無い並びで読みが同じもの
    fn near(&self, t: &str, r: &crate::store::Lang) -> String {
        let mut t = t.to_string(); let Some(p) = r.pat(k!("run.kana")) else { return t };
        if !self.names.is_empty() { t = subf(p, &t, 0, |m| { let w = plain(g(m, 0)); if self.names.iter().any(|n| n.1 == w) { return g(m, 0).into() } let mut hit: Vec<&String> = self.names.iter().filter(|n| edit(&n.1, &w) <= n.1.len() / 5).map(|n| &n.0).collect(); hit.dedup(); if let [n] = hit[..] { n.clone() } else { g(m, 0).into() } }) }
        if let (false, Some(p)) = (self.kanji.is_empty(), r.pat(k!("run.kanji"))) { t = subf(p, &t, 0, |m| { let w = g(m, 0); if !is_kanji(w) || KANJI.words.contains(w) || self.book.forms("ja").any(|f| f == w) { return w.into() } let mut hit: Vec<&String> = KANJI.read(w).iter().filter_map(|y| self.kanji.get(y)).filter(|f| f.chars().zip(w.chars()).any(|(a, b)| a == b)).collect(); hit.sort(); hit.dedup(); if let [n] = hit[..] { n.clone() } else { w.into() } }) }
        t
    }
    /// 主語を言わない言語で、直前の発言に題材の人が一人だけ出ていれば、その人を主語に足す
    fn subject(&self, p: String, l: &str, prev: &[String], used: &mut Vec<&'static str>) -> String {
        let r = lang(l); let (Some(m), Some(q)) = (r.cap(k!("ds"), &p), prev.last()) else { return p }; if self.book.people.iter().any(|(n, _)| p.contains(n.as_str())) { return p }
        let own = |n: &str| if l == "ko" { n.chars().any(|c| ('가'..='힣').contains(&c)) } else { true }; let who: Vec<&str> = self.book.people.iter().filter(|(n, _)| q.contains(n.as_str()) && own(n)).map(|x| x.0.as_str()).collect(); let Some(n) = who.iter().max_by_key(|n| n.len()).filter(|n| who.iter().all(|w| n.contains(w))) else { return p };
        used.push("s3"); let at = m.get(0).unwrap().end(); let rest = &p[at..]; let rest = if l == "zh" || at > 0 { rest.to_string() } else { let mut c = rest.chars(); c.next().map_or(String::new(), |f| f.to_lowercase().collect::<String>() + c.as_str()) }; format!("{}{n}{}{rest}", &p[..at], r.word(k!("ds.after")).replace('_', " "))
    }
    /// 訳したあとの手直しと点検
    pub fn after(&self, raw: &str, plain: &str, out: &str, l: &str, prev: &[String]) -> (String, Vec<String>) { self.after_to(raw, plain, out, l, other(l), prev) }
    pub fn after_to(&self, raw: &str, plain: &str, out: &str, l: &str, dest: &str, prev: &[String]) -> (String, Vec<String>) {
        let to = pair(l, dest); let mut o = out.to_string(); let who = Who { l: lang(l), people: &self.book.people, author: self.book.author.as_deref() };
        let to = if dest == "en" && l != "ja" { pair("ja", "en") } else { to }; if to.pat(k!("has.f")).is_none_or(|p| !has(p, &o) && who.she(plain, prev)) { o = to.run_with(k!("fix"), &o, raw, &mut vec![]) }
        let idiom = |(x, y): &(String, String)| (y.contains("one's") || y.starts_with("be ")) && cap(x, plain).is_some(); // 言い回しの訳を実際に使った文だけを直す
        let c = { if dest == "en" && l != "ja" && pair(l, dest).idi.iter().any(idiom) { o = own(&o) } rules::check_to(plain, l, &o, dest) }; (o, c)
    }
    /// 二つ目の耳と、否定か数字で食い違ったか
    pub fn differs(&self, a: &str, b: &str, l: &str) -> bool {
        let r = lang(l); let t = |s: &str| r.pat(k!("gap")).map_or(s.to_string(), |p| sub(p, "", s)); let n = |s: &str| { let mut n = rules::analyze(&t(s), l).nums; n.sort(); n };
        let w = |s: &str| r.pat(k!("negs")).map_or(0, |p| caps(p, &t(s).to_lowercase()).len()); n(a) != n(b) || w(a) != w(b)
    }
}
/// 言い回しの訳に残った one's を、訳の主語に合わせる
fn own(o: &str) -> String {
    let o = sub(r"(?i)\b(am|is|are|was|were|been|'m|'s|'re)( \w+)? be (?!\w+ing\b)", "${1}${2} ", &sub(r"(?i)('m|'s|'re) be ", "${1} ", o)); let o = sub(r"\b(?:was|were)( \w+)? have\b", "had", &sub(r"\b(?:is|'s)( \w+)? have\b", "${1} has", &o)).replace("  ", " ");
    let o = &sub(r"\b(I) be\b", "${1} am", &sub(r"\b([Hh]e|[Ss]he|[Ii]t|[Tt]his|[Tt]hat) be\b", "${1} is", &sub(r"\b([Ww]e|[Yy]ou|[Tt]hey) be\b", "${1} are", &o))); if !o.contains("one's") { return o.into() } let w = cap(r"(?i)\b(i|you|he|she|we|they)\b", o).map_or("your", |m| match g(&m, 1).to_lowercase().as_str() { "i" => "my", "he" => "his", "she" => "her", "we" => "our", "they" => "their", _ => "your" }); sub(r"\bone's\b", w, o) }
/// 日常の語と同じ形の、題材の語。訳を決めつけると、ふつうの意味で使った文が崩れる
pub(crate) fn common(x: &rules::Term, l: &str) -> bool { x.common || everyday(&x.heard, l) }
fn everyday(w: &str, l: &str) -> bool { let w = w.to_lowercase(); let d = lang(l).word(k!("everyday")); let d = |x: &str| d.split(' ').any(|y| !y.is_empty() && y == x); d(&w) || w.strip_suffix('s').is_some_and(d) }
fn is_kanji(s: &str) -> bool { (2..=4).contains(&s.chars().count()) && s.chars().all(|c| ('一'..='龥').contains(&c)) }
/// 漢字の音読みと、辞書に載っている二字の言葉
pub(crate) struct Kanji { on: HashMap<char, Vec<&'static str>>, pub(crate) words: HashSet<&'static str> }
pub(crate) static KANJI: LazyLock<Kanji> = LazyLock::new(|| Kanji { on: include_str!("../data/kanji_on.txt").lines().filter_map(|l| { let (a, b) = l.split_once('\t')?; Some((a.chars().next()?, b.split(' ').collect())) }).collect(), words: include_str!("../data/kanji_words.txt").split_whitespace().collect() });
impl Kanji { fn read(&self, w: &str) -> Vec<String> { let mut o = vec![String::new()]; for c in w.chars() { let Some(r) = self.on.get(&c) else { return vec![] }; o = o.iter().flat_map(|a| r.iter().map(move |b| format!("{a}{b}"))).collect(); if o.len() > 64 { return vec![] } } o } }
/// 片仮名の書き方の違いをならす
fn plain(s: &str) -> Vec<char> { let mut s = s.to_string(); for (a, b) in [("ヴァ", "バ"), ("ヴィ", "ビ"), ("ヴェ", "ベ"), ("ヴォ", "ボ"), ("ヴ", "ブ")] { s = s.replace(a, b) } s.chars().filter(|c| !"・ー".contains(*c)).collect() }
pub(crate) fn edit(a: &[char], b: &[char]) -> usize { let mut d: Vec<usize> = (0..=b.len()).collect(); for (i, x) in a.iter().enumerate() { let mut p = d[0]; d[0] = i + 1; for (j, y) in b.iter().enumerate() { let q = d[j + 1]; d[j + 1] = (p + (x != y) as usize).min(q + 1).min(d[j] + 1); p = q } } d[b.len()] }
