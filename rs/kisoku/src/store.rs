//! 埋め込んだ規則を開き、言語ごとに引けるようにする。言語を足すときは rules/ に「言語.txt」と「pair_元_先.txt」を置くだけでよい。
use crate::{re::*, rules};
use std::{collections::HashMap, sync::LazyLock};
include!(concat!(env!("OUT_DIR"), "/k.rs"));
static R: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/r.bin"));
/// 規則の名前は、実行ファイルに字のまま残らないよう、数にして引く
pub const fn h(s: &str) -> u64 { let b = s.as_bytes(); let mut x = 0xcbf2_9ce4_8422_2325u64; let mut i = 0; while i < b.len() { x = (x ^ b[i] as u64).wrapping_mul(0x100_0000_01b3); i += 1 } x }
#[macro_export] macro_rules! k { ($s:literal) => { const { $crate::store::h($s) } } }
/// 決まった言い方を引くときの形
pub fn norm(s: &str) -> String { s.chars().filter(|c| !c.is_whitespace() && !"、。，．,.!！？?「」『』'’".contains(*c)).collect::<String>().to_lowercase() }
pub enum Cond { Has(bool, char, String), Q(bool), Tag(bool) }
pub struct Do { code: &'static str, pat: String, rep: Vec<(String, usize, String)>, tail: String, once: bool, when: Vec<Cond> }
pub struct Case { pub code: &'static str, pub pol: &'static str, when: Vec<Cond> }
#[derive(Default)]
pub struct Lang { pat: HashMap<u64, String>, steps: HashMap<u64, Vec<Do>>, pub pol: Vec<Case>, pub flag: Vec<Case>, pub say: HashMap<String, String>, word: HashMap<u64, String>, /** 数を表す言葉と値 */ pub nums: HashMap<String, i64>, /** 順番を表す言葉と値 */ pub ords: HashMap<String, i64>, /** 千より大きい位の言葉と値 */ pub big: HashMap<String, i64>, pub term: Vec<(String, String)>, /** 見つけた所に訳を指定する、口語の言い回し */ pub idi: Vec<(String, String)> }
/// 条件を見るときの、文のいろいろな切り取り方
#[derive(Default)]
pub struct View<'a> { pub p: &'a str, pub e: &'a str, pub t: &'a str, pub b: &'a str, pub m: &'a str, pub v: &'a str, pub q: bool, pub tag: bool }
impl Cond {
    fn new(s: &str) -> Self { let (n, s) = s.strip_prefix('!').map_or((false, s), |x| (true, x)); match s.split_once('~') { Some((v, p)) => Self::Has(!n, v.chars().next().unwrap_or('p'), p.into()), None if s == "q" => Self::Q(!n), _ => Self::Tag(!n) } }
    fn ok(&self, w: &View) -> bool { match self { Self::Has(y, v, p) => has(p, match v { 'e' => w.e, 't' => w.t, 'b' => w.b, 'm' => w.m, 'v' => w.v, _ => w.p }) == *y, Self::Q(y) => w.q == *y, Self::Tag(y) => w.tag == *y } }
}
impl Case { pub fn ok(&self, w: &View) -> bool { self.when.iter().all(|c| c.ok(w)) } }
impl Do {
    fn fill(&self, c: &Captures, l: &Lang) -> String { let mut o = String::new(); for (s, i, f) in &self.rep { o += s; o += &shape(f, g(c, *i), l) } o + &self.tail }
}
/// 置き換えの中で使える、小さな変換
fn shape(f: &str, x: &str, l: &Lang) -> String {
    match f { "" => x.into(), "cap" => cap1(x), "up" => up1(x), "num" => rules::small(x, l).to_string(), "min" => format!("{:02}", rules::small(x, l)), "less" => (60 - rules::small(x, l)).to_string(), "hour" => ((rules::small(x, l) + 10) % 12 + 1).to_string(),
        "poss" => match x.to_lowercase().as_str() { "he" => "his", "she" => "her", "they" => "their", _ => "your" }.into(),
        _ => x.into() }
}
impl Lang {
    pub fn pat(&self, k: u64) -> Option<&str> { self.pat.get(&k).map(String::as_str) }
    pub fn has(&self, k: u64, t: &str) -> bool { self.pat(k).is_some_and(|p| has(p, t)) }
    pub fn cap<'t>(&self, k: u64, t: &'t str) -> Option<Captures<'t>> { self.pat(k).and_then(|p| cap(p, t)) }
    pub fn word(&self, k: u64) -> &str { self.word.get(&k).map_or("", String::as_str) }
    pub fn on(&self, k: u64) -> bool { self.steps.contains_key(&k) }
    pub fn run(&self, k: u64, t: &str, used: &mut Vec<&'static str>) -> String { self.run_with(k, t, "", used) }
    /// 段の規則を上から順に一度ずつ当てる。v は、条件だけで見る別の文
    pub fn run_with(&self, k: u64, t: &str, v: &str, used: &mut Vec<&'static str>) -> String {
        let mut t = t.to_string();
        for d in self.steps.get(&k).into_iter().flatten() {
            if !d.when.is_empty() && !{ let w = View { p: &t, e: &t, v, ..Default::default() }; d.when.iter().all(|c| c.ok(&w)) } { continue }
            let x = subf(&d.pat, &t, d.once as usize, |c| d.fill(c, self)); if x != t { if !used.contains(&d.code) { used.push(d.code) } t = x }
        }
        t
    }
}
static OPEN: LazyLock<String> = LazyLock::new(|| {
    String::from_utf8(seal::open(&A, &B, std::hint::black_box(R))).unwrap_or_default()
});
/// 埋め込んだ、分野の用語表
pub fn table() -> &'static str { OPEN.split_once("\u{1}\u{2}\n").map_or("", |x| x.1.split_once("\u{1}\u{3}").map_or(x.1, |y| y.0)) }
/// 用語表の各行に当たる、ほかの言語の呼び方。行は「番号、呼び方、別の呼び方（| 区切り）、日常の語と同じ形なら 1」
pub fn labels(l: &str) -> &'static str { OPEN.split("\u{1}\u{3}").skip(1).filter_map(|s| s.split_once('\n')).find(|x| x.0 == l).map_or("", |x| x.1) }
/// 規則を持つ言語
pub fn langs() -> Vec<&'static str> { let mut v: Vec<&str> = ALL.keys().filter(|k| !k.contains('_')).map(String::as_str).collect(); v.sort(); v }
static ALL: LazyLock<HashMap<String, Lang>> = LazyLock::new(|| {
    let s = OPEN.split_once("\u{1}\u{2}\n").map_or("", |x| x.0); let mut o: HashMap<String, Lang> = HashMap::new(); let mut codes: HashMap<String, &'static str> = HashMap::new();
    let mut code = |c: &str| -> &'static str { codes.entry(c.into()).or_insert_with(|| Box::leak(c.to_string().into_boxed_str())) };
    for sec in s.split('\u{1}').skip(1) {
        let mut ls = sec.lines(); let l = o.entry(ls.next().unwrap_or("").into()).or_default();
        for x in ls { let c: Vec<&str> = x.split('\t').collect(); let cs = |n: usize| c.iter().skip(n).filter(|x| !matches!(**x, "all" | "once" | "")).map(|x| Cond::new(x)).collect::<Vec<_>>();
            match c[..] {
                ["pat", k, p] => { l.pat.insert(h(k), p.into()); }
                ["word", "nums" | "ords" | "big", v] => { let m = match c[1] { "nums" => &mut l.nums, "ords" => &mut l.ords, _ => &mut l.big }; m.extend(v.split(' ').filter_map(|x| { let (a, b) = x.split_once('=')?; Some((a.replace('_', " "), b.parse().ok()?)) })) }
                ["word", k, v] => { l.word.insert(h(k), v.into()); }
                ["say", a, b] => { l.say.insert(norm(a), b.into()); }
                ["idi", a, b] => l.idi.push((a.into(), b.into())),
                ["term", a, b] => l.term.push((a.into(), b.into())),
                ["pol", a, b, ..] => { let pol = code(b); l.pol.push(Case { code: code(a), pol, when: cs(3) }) }
                ["flag", a, ..] => l.flag.push(Case { code: code(a), pol: "", when: cs(2) }),
                ["do", s, a, p, r, ..] => {
                    let (mut rep, mut r) = (vec![], r); while let Some((a, b)) = r.split_once("${") { let Some((n, z)) = b.split_once('}') else { break }; let (i, f) = n.split_once(':').unwrap_or((n, "")); rep.push((a.to_string(), i.parse().unwrap_or(0), f.to_string())); r = z }
                    l.steps.entry(h(s)).or_default().push(Do { code: code(a), pat: p.into(), rep, tail: r.into(), once: c.get(5) == Some(&"once"), when: cs(5) });
                }
                _ => {}
            }
        }
    }
    o
});
static NONE: LazyLock<Lang> = LazyLock::new(Lang::default);
/// 言語の規則。無い言語なら空で、発言はそのまま訳に回る
pub fn lang(l: &str) -> &'static Lang { ALL.get(l).unwrap_or(&NONE) }
/// 元の言語から先の言語への規則
pub fn pair(a: &str, b: &str) -> &'static Lang { ALL.get(&format!("pair_{a}_{b}")).unwrap_or(&NONE) }
/// 相手の言語を言わなかったときの、日本語と英語の組
pub fn other(l: &str) -> &'static str { if l == "ja" { "en" } else { "ja" } }
