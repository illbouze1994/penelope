//! 一つの会の間だけ持つ覚え。最近の発言から話題を見て、多義語の意味を選ぶ。声での言い直しも、ここで見分ける。
//! 文は最後の数件だけを、言い直しを見るために持つ。どこにも書き出さない
use crate::{k, re::*, fixup, prep::{Kisoku, Prep, common}, rules::{self, key_of}, sound, store::{labels, lang, other}, style::Style};
use std::{collections::{HashMap, VecDeque}, sync::LazyLock};
const LS: [&str; 8] = ["ja", "en", "de", "fr", "es", "ru", "zh", "ko"];
const KEEP: usize = 24; /* 話題を見る発言の数 */ const SAID: usize = 60; /* 言い直しを見るために持つ発言の数 */ /** 言い直しをさかのぼる深さ。発言の数と、ミリ秒 */ pub const BACK: (usize, u64) = (3, 25_000); const FADE: f32 = 0.82; /* 一つ古くなるごとの重み */
struct Sense { fields: Vec<&'static str>, forms: Vec<Vec<&'static str>> }
/// 一つの形が指すもの。意味の番号か、話題
#[derive(Clone, Default)] struct Hit { senses: Vec<usize>, fields: Vec<&'static str> }
struct Table { senses: Vec<Sense>, ix: HashMap<&'static str, (HashMap<String, Hit>, usize)> }
static TABLE: LazyLock<Table> = LazyLock::new(|| {
    let rows = |n: &str| labels(n).lines().filter(|l| !l.is_empty() && !l.starts_with('#')).skip(1).map(|l| l.split('\t').collect::<Vec<_>>()).filter(|c| c.len() == 9).collect::<Vec<_>>();
    let senses: Vec<Sense> = rows("#senses").iter().map(|c| Sense { fields: c[0].split('+').collect(), forms: c[1..].iter().map(|x| x.split('|').collect()).collect() }).collect();
    let mut ix = HashMap::new();
    for (i, l) in LS.iter().enumerate() {
        let mut m: HashMap<String, Hit> = HashMap::new();
        for (n, s) in senses.iter().enumerate() { for f in &s.forms[i] { m.entry(key(f, l)).or_default().senses.push(n) } }
        for c in rows("#topics") { let e = m.entry(key(c[i + 1], l)).or_default(); if !e.fields.contains(&c[0]) { e.fields.push(c[0]) } }
        let long = m.keys().map(|k| if spaced(l) { k.split(' ').count() } else { k.chars().count() }).max().unwrap_or(0); ix.insert(*l, (m, long));
    }
    Table { senses, ix }
});
fn spaced(l: &str) -> bool { !["ja", "zh"].contains(&l) }
fn han(c: char) -> bool { ('一'..='龥').contains(&c) }
/// 語形をならした見出し
fn key(f: &str, l: &str) -> String {
    match l {
        "ja" => { let f = f.to_lowercase(); let n = f.chars().count(); if n > 1 && f.chars().any(han) && f.ends_with(['る', 'む', 'う', 'く', 'い', 'つ']) { f.chars().take(n - 1).collect() } else { f } }
        "en" => f.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| if w.chars().count() > 4 { let w = w.strip_suffix("ing").or(w.strip_suffix("ed")).unwrap_or(w); let w = w.strip_suffix('s').filter(|x| !x.ends_with('s')).unwrap_or(w); w.strip_suffix('e').unwrap_or(w).to_string() } else { w.strip_suffix('s').filter(|x| x.len() > 2 && !x.ends_with('s')).unwrap_or(w).to_string() }).collect::<Vec<_>>().join(" "),
        "zh" => f.to_lowercase(), "ko" => f.to_string(), _ => key_of(f, lang(l)),
    }
}
/// 文の中の見出しを、前から長い順に拾う。返すのは、聞こえた形と、指すもの
fn scan(t: &str, l: &str) -> Vec<(String, Hit)> {
    let Some((m, long)) = TABLE.ix.get(l) else { return vec![] }; let mut o: Vec<(String, Hit)> = vec![];
    if spaced(l) {
        let w: Vec<(usize, usize)> = { let mut v = vec![]; let mut s = None; for (i, c) in t.char_indices().chain([(t.len(), ' ')]) { if c.is_alphanumeric() { s.get_or_insert(i); } else if let Some(a) = s.take() { v.push((a, i)) } } v };
        let mut i = 0; while i < w.len() {
            let hit = if l == "ko" { let x = &t[w[i].0..w[i].1]; let cs: Vec<char> = x.chars().collect(); (1..=cs.len()).rev().map(|n| cs[..n].iter().collect::<String>()).find_map(|p| m.get(&p).map(|h| (1, p.clone(), h.clone()))).filter(|(_, p, _)| p.chars().count() > 1 || x.chars().count() <= 3) }
                else { (1..=(*long).min(w.len() - i)).rev().find_map(|n| { let r = &t[w[i].0..w[i + n - 1].1]; m.get(&key(r, l)).map(|h| (n, r.to_string(), h.clone())) }) };
            match hit { Some((n, r, h)) => { if noun(t, w[i].0, w[i + n - 1].1, l, &h) { o.push((r, h)) } i += n } None => i += 1 }
        }
    } else {
        let c: Vec<char> = t.chars().collect(); let mut i = 0; while i < c.len() {
            let hit = (1..=(*long).min(c.len() - i)).rev().find_map(|n| { let r: String = c[i..i + n].iter().collect(); let h = m.get(&r.to_lowercase())?;
                // 一字の漢字や片仮名は、ほかの字とつながっていないときだけ
                let kata = |c: char| ('ァ'..='ヺ').contains(&c) || c == 'ー'; let (a, b) = (i.checked_sub(1).map(|j| c[j]), c.get(i + n).copied()); let join = |x: Option<char>, y: char| x.is_some_and(|x| (n == 1 && han(x) && han(y) && l == "ja") || (kata(x) && kata(y)) || (x.is_ascii_alphanumeric() && y.is_ascii_alphanumeric())); if join(a, c[i]) || join(b, c[i + n - 1]) { None } else { Some((n, r, h.clone())) } });
            match hit { Some((n, r, h)) => { o.push((r, h)); i += n } None => i += 1 }
        }
    }
    o
}
/// 名詞として使われていそうか。多義の候補にするときだけ見る
fn noun(t: &str, a: usize, b: usize, l: &str, h: &Hit) -> bool {
    if h.senses.len() < 2 { return true } let r = lang(l); if l == "de" { return t[a..].starts_with(char::is_uppercase) }
    !r.pat(k!("sense.no")).is_some_and(|p| has(p, &format!("{}<{}>{}", &t[..a], &t[a..b], &t[b..])))
}
/// 声での言い直し。of は、その人の何回前の発言か（1が直前）。word が、組として覚えてよい「聞き違い → 正しい語」。sure は 0〜1
#[derive(Clone, Debug, PartialEq)]
pub struct Again { pub of: usize, pub word: Option<(String, String)>, pub sure: f32, pub cue: bool }
struct Said { who: String, l: String, text: String, at: u64, n: u64 }
/// 一つの発言から拾った目印
struct Mark { n: u64, w: f32, fields: Vec<(&'static str, f32)>, senses: Vec<usize> }
#[derive(Default)] pub struct Talk { n: u64, said: VecDeque<Said>, marks: VecDeque<Mark>, fixed: VecDeque<(String, String, String)>, back: Option<(usize, u64)> }
impl Talk {
    pub fn new() -> Self { Self::default() }
    /// 言い直しを、同じ人の何発言前まで、何ミリ秒前までさかのぼって見るか。発言の数が 0 なら見ない
    pub fn reach(&mut self, n: usize, ms: u64) { self.back = Some((n, ms)) }
    /// 言い終わった発言を一つ聞かせる。who は話した人、at はその時刻（ミリ秒）。言い直しなら、どの発言のものかを返す
    pub fn hear(&mut self, ks: &Kisoku, who: &str, text: &str, l: &str, at: u64, style: Option<&mut Style>) -> Option<Again> {
        self.n += 1; let t = fixup::clean_in(text, l); let again = self.find(ks, who, &t, l, at);
        let mut w = 1.; if let Some(a) = &again { w = 1.6; let old = self.said.iter().rev().filter(|s| s.who == who).nth(a.of - 1).map(|s| s.n); for m in self.marks.iter_mut().filter(|m| Some(m.n) == old) { m.w *= 0.3 } if let Some((x, y)) = &a.word { self.fixed.push_back((l.into(), x.clone(), y.clone())); if self.fixed.len() > 12 { self.fixed.pop_front(); } } }
        let (fields, senses) = cues(ks, &t, l); if !fields.is_empty() || !senses.is_empty() { self.marks.push_back(Mark { n: self.n, w, fields, senses }) } while self.marks.len() > KEEP { self.marks.pop_front(); }
        if let Some(s) = style { s.hear(ks, &t, l, again.as_ref()) }
        self.said.push_back(Said { who: who.into(), l: l.into(), text: t, at, n: self.n }); while self.said.len() > SAID { self.said.pop_front(); } again
    }
    /// 話題と、はっきり言われた意味の強さ。新しい発言ほど重い
    fn now(&self) -> (HashMap<&'static str, f32>, HashMap<usize, f32>) {
        let (mut f, mut s): (HashMap<&'static str, f32>, HashMap<usize, f32>) = Default::default();
        for m in &self.marks { let w = m.w * FADE.powi((self.n - m.n) as i32); if w < 0.03 { continue } for (x, v) in &m.fields { *f.entry(x).or_default() += w * v } for x in &m.senses { *s.entry(*x).or_default() += w } } (f, s)
    }
    /// 今の話題。強い順
    pub fn topics(&self) -> Vec<(&'static str, f32)> { let mut v: Vec<_> = self.now().0.into_iter().collect(); v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0))); v }
    fn find(&self, ks: &Kisoku, who: &str, t: &str, l: &str, at: u64) -> Option<Again> {
        let mut v = vec![]; for (i, s) in self.said.iter().rev().filter(|s| s.who == who).take(self.back.unwrap_or(BACK).0).enumerate() { if s.l != l || at.saturating_sub(s.at) > self.back.unwrap_or(BACK).1 { break } 
            // 題材の語が、言い直したあとの文にだけ、違う所にかかって現れたか
            let has = |t: &str, w: &str| ks.book.find_to(t, l, other(l)).iter().any(|x| !x.table && x.heard.to_lowercase().contains(w)); let book = |x: &str, y: &str| has(t, y) && !has(&s.text, x);
            if let Some(mut a) = resaid(&s.text, t, l, &book) { a.of = i + 1; if i > 0 { a.sure *= 0.9 }
            // 言い直した先が題材か話題の語なら、少し確からしい
            if let Some((x, y)) = &a.word { let known = |w: &str| !ks.book.find_to(w, l, other(l)).is_empty() || !scan(w, l).is_empty(); if known(y) && !known(x) { a.sure = (a.sure + 0.15).min(1.) } } v.push(a) } }
        v.into_iter().max_by(|a, b| a.sure.total_cmp(&b.sure).then(b.of.cmp(&a.of)))
    }
    /// 多義語の訳を、話題から選ぶ。はっきりしないときは何も返さず、翻訳モデルに任せる
    pub fn choose(&self, text: &str, l: &str, dest: &str, ks: &Kisoku, style: Option<&Style>) -> Vec<(String, String, &'static str)> {
        let (Some(i), Some(j)) = (LS.iter().position(|x| *x == l), LS.iter().position(|x| *x == dest)) else { return vec![] }; if i == j { return vec![] }
        let hits = scan(text, l); if !hits.iter().any(|h| h.1.senses.len() > 1) { return vec![] } let (mut f, s) = self.now(); for (x, v) in cues(ks, text, l).0 { *f.entry(x).or_default() += v * 1.2 }
        let mut o: Vec<(String, String, &'static str)> = vec![];
        for (w, h) in &hits { if h.senses.len() < 2 { continue } let v: Vec<(&str, f32, usize)> = h.senses.iter().map(|n| { let x = &TABLE.senses[*n]; (x.forms[j][0], x.fields.iter().map(|y| f.get(y).copied().unwrap_or(0.)).fold(0., f32::max) + 2. * s.get(n).copied().unwrap_or(0.).min(2.), *n) }).collect();
            let mut by: Vec<(&str, f32, usize)> = vec![]; for x in v { match by.iter_mut().find(|y| y.0 == x.0) { Some(y) => if x.1 > y.1 { *y = x }, None => by.push(x) } } if by.len() < 2 || o.iter().any(|x| x.0 == *w) { continue }
            by.sort_by(|a, b| b.1.total_cmp(&a.1)); let (a, b) = (by[0], by[1]); let id = |n: usize| TABLE.senses[n].fields[0];
            if a.1 >= 1. && a.1 >= b.1 * 1.6 + 0.3 { o.push((w.clone(), a.0.into(), id(a.2))) }
            // 話題の手がかりが無いときだけ、その人がいつも使う意味に寄せる
            else if a.1 < 0.5 && let Some(st) = style && let Some(x) = st.usual(l, &key(w, l), &by.iter().map(|y| id(y.2)).collect::<Vec<_>>()) && let Some(y) = by.iter().find(|y| id(y.2) == x) { o.push((w.clone(), y.0.into(), "")) } }
        o
    }
    /// 聞き取りに教える語。言い直しで直った語、その人がよく言う名前と語、題材の名前の順
    pub fn ear(&self, ks: &Kisoku, l: &str, n: usize, style: Option<&Style>) -> Vec<String> {
        let mut o: Vec<String> = vec![]; let mut add = |w: String| if o.len() < n && !o.contains(&w) { o.push(w) }; for x in self.fixed.iter().rev().filter(|x| x.0 == l) { add(x.2.clone()) }
        if let Some(s) = style { for w in s.words(l, n) { add(w) } } if l == "ja" { for w in ks.book.names(n) { add(w.split('=').next().unwrap_or("").into()) } } o
    }
    /// 聞き取りの候補二つのうち、話題と話し方に合う方（0か1）。差が小さければ None で、元の選び方に任せる
    pub fn pick(&self, ks: &Kisoku, a: &str, b: &str, l: &str, style: Option<&Style>) -> Option<usize> {
        let (f, s) = self.now(); let score = |t: &str, u: &str| { let (c, n) = cues(ks, t, l); let mut v: f32 = c.iter().map(|(x, w)| f.get(x).copied().unwrap_or(0.).min(4.) * w * 0.5).sum::<f32>() + n.iter().map(|x| s.get(x).copied().unwrap_or(0.).min(2.)).sum::<f32>();
            for x in self.fixed.iter().filter(|x| x.0 == l) { if t.contains(&x.2) && !u.contains(&x.2) && u.contains(&x.1) { v += 2. } } v += style.map_or(0., |s| s.fits(t, u, l)); v };
        let (x, y) = (score(a, b), score(b, a)); if (x - y).abs() < 0.8 { None } else { Some((y > x) as usize) }
    }
}
impl Kisoku {
    /// prep_to に、会話の話題と話し方の記録を足したもの。どちらも効かない文では prep_to と同じ
    pub fn prep_talk(&self, text: &str, l: &str, dest: &str, prev: &[String], talk: &Talk, mut style: Option<&mut Style>) -> Prep {
        let mut p = self.prep_to(text, l, dest, prev); if p.fixed.is_some() { return p }
        for (w, x, f) in talk.choose(&p.plain, l, dest, self, style.as_deref()) { if p.terms.len() < 7 && !p.terms.iter().any(|t| t.0.to_lowercase().contains(&w.to_lowercase())) { if let Some(s) = style.as_deref_mut() { if !f.is_empty() { s.chose(l, &key(&w, l), f) } } p.terms.push((w, x)); p.fixes.push("tp") } } p
    }
}
fn topic_of(f: &str) -> &'static str { match f { "astronomy" | "physics" => "phys", "biology" => "bio", "chemistry" => "chem", "computing" => "comp", "earth" => "earth", "economics" => "econ", "engineering" => "eng", "math" | "statistics" => "math", "medicine" => "med", "psychology" => "psy", _ => "" } }
/// 話題の目印と、意味が一つに決まる語
fn cues(ks: &Kisoku, t: &str, l: &str) -> (Vec<(&'static str, f32)>, Vec<usize>) {
    let (mut f, mut s): (Vec<(&'static str, f32)>, Vec<usize>) = (vec![], vec![]); let mut add = |x: &'static str, v: f32| match f.iter_mut().find(|y| y.0 == x) { Some(y) => y.1 = (y.1 + v).min(3.), None => f.push((x, v)) }; let hits = scan(t, l);
    for (w, h) in &hits { let v = if l == "zh" && w.chars().count() == 1 { 0.5 } else { 1. }; if h.senses.len() > 1 { continue } for x in &h.fields { add(x, v / h.fields.len() as f32) } if let [n] = h.senses[..] { if h.fields.is_empty() { let y = &TABLE.senses[n].fields; for x in y { add(x, v * 0.7 / y.len() as f32) } } s.push(n) } }
    for x in ks.book.find_to(t, l, other(l)) { let y = topic_of(&x.field); if !y.is_empty() && !common(&x, l) && !hits.iter().any(|h| h.0.contains(&x.heard) || x.heard.contains(&h.0)) { add(y, 0.7) } } (f, s)
}
/// 語に分ける。日本語は字の種類の変わり目、中国語は一字ずつ
fn toks(t: &str, l: &str) -> Vec<String> {
    let kind = |c: char| if !c.is_alphanumeric() && c != 'ー' { 0 } else if han(c) { 1 } else if ('ぁ'..='ん').contains(&c) { 2 } else if ('ァ'..='ヺ').contains(&c) || c == 'ー' { 3 } else { 4 }; let mut o: Vec<String> = vec![]; let mut p = 0;
    for c in t.to_lowercase().chars() { let k = if spaced(l) { (c.is_alphanumeric() || (c == '\'' && p > 0 && l != "fr")) as u8 } else { kind(c) }; if k == 0 { p = 0; continue } if k == p && !(l == "zh" && k == 1) { o.last_mut().unwrap().push(c) } else { o.push(c.into()) } p = k } o
}
/// p が、同じ人の直前の発言 s の言い直しか。間違って言い直しとみなさない方を優先する
fn resaid(s: &str, p: &str, l: &str, book: &dyn Fn(&str, &str) -> bool) -> Option<Again> {
    let r = lang(l); let body = r.pat(k!("re.cue")).map_or(p.to_string(), |x| sub(x, "", p)); let cue = body.len() < p.len() && !r.pat(k!("re.cue")).is_some_and(|x| has(x, s)); /* 前の発言も「いや」で始まっていれば、合図とみなさない */ let body0 = body.clone(); let body = if cue { r.pat(k!("re.end")).map_or(body.clone(), |x| sub(x, "", &body)) } else { body };
    let (a, b) = (toks(s, l), toks(&body0, l)); if a.is_empty() || b.is_empty() || a == b || a.len().max(b.len()) > 200 { return None }
    let len = |v: &[String]| v.iter().map(|x| x.chars().count()).sum::<usize>(); let glue = |v: &[String]| if spaced(l) { v.join(" ") } else { v.concat() };
    let small = |v: &[String]| { let w = r.word(k!("re.small")); v.iter().all(|x| w.split(' ').any(|y| y == x)) }; let num = |v: &[String]| !rules::numbers(&glue(v), l).is_empty(); let negs = |v: &[String]| r.pat(k!("negs")).is_some_and(|p| has(p, &glue(v)));
    // 組として覚えてよいか。数、否定、働きの語、語尾だけの違いは覚えない
    let pair = |x: &[String], y: &[String]| { let (g, h) = (glue(x), glue(y)); let stem = |s: &str| if spaced(l) { key(s, l) } else { s.chars().take_while(|c| !('ぁ'..='ん').contains(c)).collect() }; let (m, n) = (g.chars().count(), h.chars().count()); let kana = |s: &str| s.chars().all(|c| ('ぁ'..='ん').contains(&c));
        if g == h || (small(x) && small(y)) || ((small(x) || small(y)) && sound::alike(&g, &h, l) < 0.8) || num(x) || num(y) || negs(x) != negs(y) || (l == "ja" && (kana(&h) || !whole(&g, false) || !whole(&h, true))) || (spaced(l) && x.len().max(y.len()) > 2) || (l == "zh" && m.max(n) < 2) || (l != "ja" && l != "zh" && m.min(n) < 3) { return false } let (s1, s2) = (stem(&g), stem(&h)); !(s1 == s2 && !s1.is_empty()) && !(spaced(l) && x.len() + y.len() == 2 && same_word(&g, &h)) };
    // 一か所だけ違う文か
    let (n, m) = (a.len(), b.len()); let mut d = vec![vec![0usize; m + 1]; n + 1]; for i in (0..n).rev() { for j in (0..m).rev() { d[i][j] = if a[i] == b[j] { d[i + 1][j + 1] + a[i].chars().count() } else { d[i + 1][j].max(d[i][j + 1]) } } }
    let same = d[0][0]; // 「違う日に」のように続けて読める所は、ほかがほとんど同じときだけ合図とみなす
    let cue = cue && !(l == "ja" && body0.starts_with(han) && ["違う", "ちがう", "違った", "ちがった"].iter().any(|w| p[..p.len() - body0.len()].ends_with(w)) && (same as f32) < 0.7 * len(&a).max(len(&b)) as f32); let (mut i, mut j) = (0, 0); let mut gaps: Vec<(usize, usize, usize, usize)> = vec![]; let mut open: Option<(usize, usize)> = None;
    while i < n || j < m { if i < n && j < m && a[i] == b[j] { if let Some((x, y)) = open.take() { gaps.push((x, i, y, j)) } i += 1; j += 1 } else { open.get_or_insert((i, j)); if j >= m || (i < n && d[i + 1][j] >= d[i][j + 1]) { i += 1 } else { j += 1 } } } if let Some((x, y)) = open { gaps.push((x, i, y, j)) }
    let (la, lb) = (len(&a), len(&b)); let near = same as f32 / la.max(lb) as f32; let swap: Vec<_> = gaps.iter().filter(|g| g.0 < g.1 && g.2 < g.3).collect(); let extra: usize = gaps.iter().filter(|g| g.0 == g.1 || g.2 == g.3).map(|g| len(&a[g.0..g.1]) + len(&b[g.2..g.3])).sum();
    let least = if spaced(l) { 7 } else { 4 }; if same >= least && near >= 0.5 && (swap.len() == 1 || (cue && swap.len() == 2)) && extra * 4 <= la.max(lb) {
        // 合図があれば、二か所違ってもよい。音の近い方を、聞き違いの組の候補にする
        let far = |g: &(usize, usize, usize, usize)| sound::alike(&glue(&a[g.0..g.1]), &glue(&b[g.2..g.3]), l); let g = swap.iter().max_by(|x, y| far(x).total_cmp(&far(y))).unwrap();
        let mut g: (usize, usize, usize, usize) = **g; // 文頭の語を省いて言い直したときは、語の数を合わせる
        if cue && g.0 == 0 && g.2 == 0 && g.1 > g.3 { g.0 = g.1 - g.3 } let h = g; if l == "zh" { while (g.1 - g.0).min(g.3 - g.2) < 2 { let end = g.1 >= n || g.3 >= m || small(&a[g.1..g.1 + 1]); if !end && (known_zh(&a[g.0..g.1 + 1], &b[g.2..g.3 + 1]) || (g.0 > 0 && small(&a[g.0 - 1..g.0]))) { g.1 += 1; g.3 += 1 } else if g.0 > 0 && g.2 > 0 && a[g.0 - 1] == b[g.2 - 1] { g.0 -= 1; g.2 -= 1 } else if g.1 < n && g.3 < m { g.1 += 1; g.3 += 1 } else { break } } }
        let (x, y) = (&a[g.0..g.1], &b[g.2..g.3]); let cut = if l == "ja" { tail_kana(&glue(x), &glue(y)) } else { None }; let (x, y) = cut.as_ref().map_or((x, y), |c| (&c.0[..], &c.1[..])); let like = sound::alike(&glue(&a[h.0..h.1]), &glue(&b[h.2..h.3]), l); let ok = pair(x, y);
        let (u, v) = (glue(x), glue(y)); let n = sound::sounds(&v, l).first().map_or(0, |x| x.chars().count()); let inside = u.contains(&v) || v.contains(&u); // 合図が無いときは、音がよほど近くなければ、別の話とみなす
        if (!cue && !inside && like >= if book(&u, &v) { 0.55 } else if n < 6 || spaced(l) { 0.8 } else { 0.7 }) || (cue && like >= 0.45) { if ok { return Some(Again { of: 1, word: Some((glue(x), glue(y))), sure: if cue { 0.85 } else { 0.3 + 0.35 * like }, cue }) }
            // 数の言い直しは、合図があるか、音がとても近いときだけ
            if (num(x) || num(y)) && (cue || like >= 0.75) { return Some(Again { of: 1, word: None, sure: if cue { 0.8 } else { 0.4 }, cue }) } }
        // 合図があり、一か所だけ違う: 言い間違いの訂正。聞き違いの組にはしない
        if cue && near >= if swap.len() == 2 { 0.6 } else { 0.55 } && !small(x) && !small(y) && negs(x) == negs(y) { return Some(Again { of: 1, word: None, sure: 0.6, cue }) }
        return None
    }
    // 語だけを言い直した
    let c = toks(&body, l); let few = if spaced(l) { c.len() <= 3 } else { len(&c) <= 8 && c.len() <= 4 }; if few && !c.is_empty() && !small(&c) && len(&c) >= if spaced(l) { 4 } else { 2 } {
        let mut best: Option<(f32, usize, usize)> = None; for i in 0..n { for k in 1..=(c.len() + 1).min(n - i) { if glue(&a[i..i + k]) == glue(&c) { return None } let x = &a[i..i + k]; if x.len() != c.len() && (x[0] == c[0] || x[x.len() - 1] == c[c.len() - 1]) { continue } let (u, v) = (len(x) as f32, len(&c) as f32); if (spaced(l) && u.min(v) / u.max(v) < 0.5) || !pair(x, &c) { continue } let (u, v) = trim_same(x, &c); let s = sound::alike(&glue(u), &glue(v), l); if best.is_none_or(|b| s > b.0) { best = Some((s, i, k)) } } }
        if let Some((s, i, k)) = best { let long = sound::sounds(&glue(&c), l).iter().map(|x| x.chars().count()).max().unwrap_or(0); if (cue && s >= 0.6) || (s >= 0.85 && long >= 5) { let (x, y) = trim_same(&a[i..i + k], &c); return Some(Again { of: 1, word: Some((glue(x), glue(y))), sure: if cue { 0.8 } else { 0.5 }, cue }) } }
    }
    None
}
/// 広げた二つのどちらかが、知っている中国語の語か
fn known_zh(a: &[String], b: &[String]) -> bool { let m = &TABLE.ix["zh"].0; m.contains_key(&a.concat()) || m.contains_key(&b.concat()) }
/// 前の方が同じで、終わりだけ違う語（speak と speaks など）
fn same_word(a: &str, b: &str) -> bool { let n = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count(); let (x, y) = (a.chars().count(), b.chars().count()); n >= 4 && x.max(y) - n <= 2 }
/// 前と後ろの同じ語を落として、違う所だけにする
fn trim_same<'a>(mut x: &'a [String], mut y: &'a [String]) -> (&'a [String], &'a [String]) { while x.len() > 1 && y.len() > 1 && x[0] == y[0] { x = &x[1..]; y = &y[1..] } while x.len() > 1 && y.len() > 1 && x[x.len() - 1] == y[y.len() - 1] { x = &x[..x.len() - 1]; y = &y[..y.len() - 1] } (x, y) }
/// 終わりの同じ平仮名（助詞）を落とす
fn tail_kana(a: &str, b: &str) -> Option<(Vec<String>, Vec<String>)> { let (mut a, mut b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect()); let n = a.len(); while a.len() > 1 && b.len() > 1 && a.last() == b.last() && ('ぁ'..='ん').contains(&a[a.len() - 1]) { a.pop(); b.pop(); } (a.len() < n).then(|| (vec![a.into_iter().collect()], vec![b.into_iter().collect()])) }
/// 日本語の、語の境目が合っている一語か。right は直した後の側で、辞書にある漢字の語か片仮名の語だけを認める
fn whole(w: &str, right: bool) -> bool {
    let c: Vec<char> = w.chars().collect(); let kana = |c: &char| ('ぁ'..='ん').contains(c); if let Some(i) = c.iter().position(kana) { return !right && i > 0 && c.len() - i <= 1 } if !right { return true }
    let n = c.len(); if !c.iter().all(|c| han(*c)) || n < 2 { return true } let known = |v: &[char]| crate::prep::KANJI.words.contains(v.iter().collect::<String>().as_str()); // 二字の語の並びと、あれば終わりの一字（〜法、〜日）
    (0..n / 2).all(|i| known(&c[i * 2..i * 2 + 2])) && n <= 6
}
