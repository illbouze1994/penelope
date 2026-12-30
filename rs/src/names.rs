//! 題材に出る名前。英語の聞き違いを直し、会話に出た語を、つないだ相手と分け合う。
use kisoku::{re::*, sound::alike};
use dokusho::terms::often;
/// 相手と分け合う語の数と、長さの上限
pub const MOST: usize = 200;
/// 英語での名前と、日本語での名前。片方しか分からないときは空
pub type Pair = (String, String);
/// 相手と分け合うコンテクスト
#[derive(Default, Clone, PartialEq)]
pub struct Gift { /** 会話に出た題材の語 */ pub words: Vec<Pair>, /** 題材の書き手の名字 */ pub by: String, /** 題材の題名。日本語と英語 */ pub topic: [Vec<String>; 2], /** 題材の主な用語と人名。まだ会話に出ていないもの */ pub deck: Vec<Pair> }
/// 何人分かの一覧を、一つずつ順に取ってまとめる。同じものは一度だけ
pub fn mix<T: PartialEq + Clone>(v: &[&Vec<T>], n: usize) -> Vec<T> { let mut o: Vec<T> = vec![]; for i in 0..v.iter().map(|x| x.len()).max().unwrap_or(0) { for x in v.iter().filter_map(|x| x.get(i)) { if o.len() < n && !o.contains(x) { o.push(x.clone()) } } } o }
#[test] fn mixed() { assert_eq!(mix(&[&vec![1, 2, 3], &vec![4, 2], &vec![]], 4), [1, 4, 2, 3]) }
#[derive(Default, Clone)]
pub struct Names { last: Vec<String>, full: Vec<(String, String)>, /** 題材の書き手の名字 */ pub by: String, /** 題材の書名 */ pub title: Option<Pair> }
/// 声では落ちやすい違いか。書き方の近さと音の近さの、よいほう
fn near(a: &str, b: &str) -> f32 { alike(a, b, "en") }
fn up(w: &str) -> bool { w.chars().next().is_some_and(char::is_uppercase) }
impl Names {
    pub fn new(v: impl IntoIterator<Item = String>, by: String) -> Self {
        let mut n = Self { by, ..Default::default() };
        for w in v { match w.split(' ').collect::<Vec<_>>()[..] { [a, b] if up(a) && up(b) && often(b) < 3.9 => { n.last.push(b.into()); n.full.push((a.into(), b.into())) } [a] if up(a) && a.len() > 3 && often(a) < 3.9 => n.last.push(a.into()), _ => {} } }
        if !n.by.is_empty() { n.last.push(n.by.clone()) } n.last.sort(); n.last.dedup(); n
    }
    fn has(&self, w: &str) -> bool { self.last.binary_search_by(|x| x.as_str().cmp(w)).is_ok() }
    /// 文に出ている名前
    pub fn seen(&self, t: &str) -> Vec<String> {
        let w: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect(); let mut o = vec![];
        for (i, x) in w.iter().enumerate() { if self.has(x) { o.push(match i.checked_sub(1).and_then(|j| self.full.iter().find(|f| f.0 == w[j] && f.1 == *x)) { Some(f) => format!("{} {}", f.0, f.1), None => x.to_string() }) } } o
    }
    /// 英語の文の、名前の聞き違いを直す。ふつうの語には触らない
    pub fn fix(&self, t: &str) -> String {
        if self.last.is_empty() { return t.into() } let mut t = t.to_string();
        // 名と姓が並ぶ所。片方が合っていて、もう片方の音が近ければ直す
        t = subf(r"\b([A-Z][\p{L}]+) ([A-Z][\p{L}]{2,})\b", &t, 0, |m| { let (a, b) = (g(m, 1), g(m, 2)); if self.full.iter().any(|f| f.0 == a && f.1 == b) { return g(m, 0).into() }
            let mut v: Vec<(f32, &(String, String))> = self.full.iter().filter_map(|f| { let s = if f.1 == b && !self.has(a) { near(a, &f.0) } else if f.0 == a && !self.has(b) && often(b) < 3. { near(b, &f.1) } else { 0. }; (s >= 0.5).then_some((s, f)) }).collect(); v.sort_by(|a, b| b.0.total_cmp(&a.0));
            match v[..] { [(_, f)] => format!("{} {}", f.0, f.1), [(x, f), (y, _), ..] if x > y => format!("{} {}", f.0, f.1), _ => g(m, 0).into() } });
        // 一語だけの名前。大文字で始まり、ふつうの英語の表に無い語だけを見る
        t = subf(r"\b[A-Z][\p{L}]{4,}\b", &t, 0, |m| { let w = g(m, 0); if self.has(w) || often(w) > 0. || self.full.iter().any(|f| f.0 == w) { return w.into() }
            let mut v: Vec<(f32, &String)> = self.last.iter().map(|n| (near(w, n), n)).filter(|x| x.0 >= 0.72).collect(); v.sort_by(|a, b| b.0.total_cmp(&a.0)); match v[..] { [(_, n)] => n.clone(), [(x, n), (y, _), ..] if x > y => n.clone(), _ => w.into() } });
        if self.by.is_empty() { return t } let by = &self.by; let c: Vec<char> = by.to_lowercase().chars().collect();
        // 書き手の名前は何度も出るので、字を並べて読んだ形（RN）と、二語に割れた形（our rent）も見る
        t = subf(r"(?<![.\w])[A-Z]{2,3}(?![.\w])", &t, 0, |m| { let w = g(m, 0); let s: String = w.chars().map(|c| match c { 'R' => "ar".into(), 'N' => "en".into(), 'M' => "em".into(), 'L' => "el".into(), 'S' => "es".into(), 'F' => "ef".into(), 'X' => "ex".into(), c => c.to_lowercase().to_string() }).collect(); if near(&s, by) >= 0.66 { by.clone() } else { w.into() } });
        if c.len() > 4 && "aeiou".contains(c[0]) { t = subf(r"(?i)\b(?:our|a|are|or) ([a-z]{4,})\b", &t, 0, |m| { let w = g(m, 1).to_lowercase(); if w.starts_with(c[1]) && near(&format!("{}{w}", c[0]), by) >= 0.8 { by.clone() } else { g(m, 0).into() } }) } t
    }
}
#[test] fn fixes() {
    let n = Names::new(["Hannah Arendt", "Martin Heidegger", "Heidegger", "Plato", "Kant", "Karl Jaspers", "Nietzsche", "Mary McCarthy", "Aquinas"].map(String::from), "Arendt".into());
    for (a, b) in [("We read Han Arendt today", "We read Hannah Arendt today"), ("This idea is Martin Higer's.", "This idea is Martin Heidegger's."), ("the letters that RN sent", "the letters that Arendt sent"), ("As for our rent.", "As for Arendt."), ("And Heideger is", "And Heidegger is"),
        ("They aren't here. We are and will be.", ""), ("Martin Luther said so", ""), ("Clark Kent and Immanuel Kant", ""), ("the USA and the EU, an AI", ""), ("our friend, a trend, our reason, a rental", ""), ("Hannah went to Paris with Karl Marx.", ""), ("Our end is near. Are ended.", ""), ("Platonic love and Mary Shelley", "")] { assert_eq!(n.fix(a), if b.is_empty() { a } else { b }) }
}
