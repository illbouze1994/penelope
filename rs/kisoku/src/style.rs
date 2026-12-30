//! 一人の話し方の記録。会をまたいで残す。持つのは語と数だけで、文は持たない。本人のPCの中だけに置き、ほかの人へ送らない。
//! どの数も「寄せる」だけに使い、聞き取りや訳を書き換えない。今の話題がいつも優先
use crate::{k, prep::Kisoku, store::{lang, other}, talk::Again};
use serde_json::{Value, json};
use std::collections::BTreeMap;
type Count = BTreeMap<String, f32>;
#[derive(Default, Clone, Debug)] struct Lean { words: Count, phrases: Count, names: Count, senses: Count, heard: Count }
#[derive(Default, Clone, Debug)] pub struct Style { langs: BTreeMap<String, Lean> }
const KINDS: [(&str, usize, f32); 5] = [("words", 300, 2.), ("phrases", 150, 3.), ("names", 100, 2.), ("senses", 150, 1.), ("heard", 100, 0.3)]; // 名前、上限、残す最小の数
/// 組の区切り
const TO: &str = " → ";
impl Lean { fn part(&mut self, k: &str) -> &mut Count { match k { "words" => &mut self.words, "phrases" => &mut self.phrases, "names" => &mut self.names, "senses" => &mut self.senses, _ => &mut self.heard } } }
fn trim(c: &mut Count, max: usize) { if c.len() > max + max / 4 { let mut v: Vec<(String, f32)> = std::mem::take(c).into_iter().collect(); v.sort_by(|a, b| b.1.total_cmp(&a.1)); v.truncate(max); *c = v.into_iter().collect() } }
impl Style {
    pub fn new() -> Self { Self::default() }
    /// 保存した記録を読む。壊れていれば空から始める
    pub fn load(s: &str) -> Self {
        let mut o = Self::default(); let v: Value = serde_json::from_str(s).unwrap_or_default();
        for (l, x) in v["langs"].as_object().into_iter().flatten() { let e = o.langs.entry(l.clone()).or_default(); for (k, max, _) in KINDS { let p = e.part(k); for (w, n) in x[k].as_object().into_iter().flatten() { if let Some(n) = n.as_f64() && n.is_finite() && w.chars().count() <= 60 { p.insert(w.clone(), n.clamp(0., 1000.) as f32); } } trim(p, max) } } o
    }
    /// 保存する形。一度しか言っていない語は書かないので、読み返しても発言は分からない
    pub fn save(&self) -> String {
        let mut ls = serde_json::Map::new(); for (l, x) in &self.langs { let mut x = x.clone(); let mut m = serde_json::Map::new(); for (k, max, min) in KINDS { let mut v: Vec<(String, f32)> = std::mem::take(x.part(k)).into_iter().filter(|y| y.1 >= min).collect(); v.sort_by(|a, b| b.1.total_cmp(&a.1)); v.truncate(max); m.insert(k.into(), v.into_iter().map(|(w, n)| (w, json!((n * 100.).round() as f64 / 100.))).collect::<serde_json::Map<_, _>>().into()); } ls.insert(l.clone(), m.into()); }
        json!({"version": 1, "langs": ls}).to_string()
    }
    /// 新しい会の始めに一度呼ぶ。古い数を少しずつ減らす
    pub fn start(&mut self) { for x in self.langs.values_mut() { for (k, _, _) in KINDS { let p = x.part(k); for v in p.values_mut() { *v *= if k == "heard" { 0.95 } else { 0.9 } } p.retain(|_, v| *v >= 0.2) } } }
    /// 本人に見せる一覧。種類、言語、語、数
    pub fn list(&self) -> Vec<(&'static str, String, String, f32)> { let mut o = vec![]; for (l, x) in &self.langs { let mut x = x.clone(); for (k, _, min) in KINDS { let mut v: Vec<_> = std::mem::take(x.part(k)).into_iter().filter(|y| y.1 >= min).collect(); v.sort_by(|a, b| b.1.total_cmp(&a.1)); o.extend(v.into_iter().map(|(w, n)| (k, l.clone(), w, n))) } } o }
    /// 本人が一つ消す。語は list が返した形で渡す
    pub fn forget(&mut self, kind: &str, l: &str, w: &str) -> bool { KINDS.iter().any(|k| k.0 == kind) && self.langs.get_mut(l).is_some_and(|x| x.part(kind).remove(w).is_some()) }
    pub fn clear(&mut self) { self.langs.clear() }
    pub(crate) fn hear(&mut self, ks: &Kisoku, t: &str, l: &str, again: Option<&Again>) {
        let e = self.langs.entry(l.into()).or_default(); let r = lang(l); let small = r.word(k!("re.small")); let dull = |w: &str| w.chars().any(|c| c.is_ascii_digit()) || small.split(' ').any(|x| x == w);
        // 言い直しは、聞き違いの組を強くし、間違って聞こえた語の数は戻す
        if let Some(Again { word: Some((x, y)), sure, .. }) = again { *e.heard.entry(format!("{x}{TO}{y}")).or_default() += if *sure >= 0.7 { 1. } else { 0.4 }; e.heard.remove(&format!("{y}{TO}{x}")); if let Some(v) = e.words.get_mut(x) { *v -= 1. } *e.words.entry(y.clone()).or_default() += 1.; }
        let mut seen: Vec<String> = vec![]; for x in ks.book.find_to(t, l, other(l)) { if !dull(&x.heard) && !seen.contains(&x.heard) { seen.push(x.heard.clone()); *(if ks.book.people.iter().any(|p| p.0 == x.heard) { &mut e.names } else { &mut e.words }).entry(x.heard).or_default() += 1. } }
        if ["ja", "zh"].contains(&l) { if l == "ja" { let mut w = String::new(); for c in t.chars().chain([' ']) { let k = |c: char| if ('一'..='龥').contains(&c) { 1 } else if ('ァ'..='ヺ').contains(&c) || c == 'ー' { 2 } else { 0 }; if w.chars().next().is_some_and(|x| k(x) != k(c)) { let n = w.chars().count(); if (2..=12).contains(&n) && !dull(&w) && !seen.contains(&w) { *e.words.entry(w.clone()).or_default() += 0.5; seen.push(w.clone()) } w.clear() } if k(c) > 0 { w.push(c) } } } }
        else { let ws: Vec<&str> = t.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’')).filter(|w| !w.is_empty()).collect(); let first = |i: usize| i == 0;
            for (i, w) in ws.iter().enumerate() { let n = w.chars().count(); let up = w.chars().next().is_some_and(char::is_uppercase); let x = w.to_lowercase(); if n >= 3 && up && !first(i) && l != "de" && !dull(&x) && *w != "I" { if !seen.contains(&w.to_string()) { *e.names.entry(w.to_string()).or_default() += 1.; seen.push(w.to_string()) } } else if n >= 5 && !dull(&x) && !seen.iter().any(|y| y.to_lowercase() == x) { *e.words.entry(if l == "de" { w.to_string() } else { x.clone() }).or_default() += 0.5; seen.push(x) } }
            for n in 2..=3 { for v in ws.windows(n) { let p = v.join(" ").to_lowercase(); if v.iter().all(|w| w.chars().all(|c| !c.is_ascii_digit())) && p.chars().count() >= 7 && !v[1..].iter().any(|w| w.chars().next().is_some_and(char::is_uppercase) && *w != "I") { *e.phrases.entry(p).or_default() += 1. } } } }
        for (k, max, _) in KINDS { trim(e.part(k), max * 3) }
    }
    /// 話題から意味を選べた多義語を覚える。sense は話題の名前
    pub fn chose(&mut self, l: &str, w: &str, sense: &str) { *self.langs.entry(l.into()).or_default().senses.entry(format!("{w}{TO}{sense}")).or_default() += 1. }
    pub(crate) fn usual<'a>(&self, l: &str, w: &str, of: &[&'a str]) -> Option<&'a str> { let s = &self.langs.get(l)?.senses; let n = |x: &str| s.get(&format!("{w}{TO}{x}")).copied().unwrap_or(0.); let all: f32 = of.iter().map(|x| n(x)).sum(); of.iter().find(|x| n(x) >= 4. && n(x) >= all * 0.85).copied() }
    /// 聞き取りに教える語
    pub fn words(&self, l: &str, n: usize) -> Vec<String> {
        let Some(x) = self.langs.get(l) else { return vec![] }; let mut o: Vec<String> = vec![]; let top = |c: &Count, min: f32| { let mut v: Vec<_> = c.iter().filter(|y| *y.1 >= min).map(|y| (y.0.clone(), *y.1)).collect(); v.sort_by(|a, b| b.1.total_cmp(&a.1)); v.into_iter().map(|y| y.0).collect::<Vec<_>>() };
        for w in top(&x.heard, 1.).into_iter().filter_map(|w| w.split_once(TO).map(|y| y.1.to_string())).chain(top(&x.names, 2.)).chain(top(&x.words, 3.)) { if o.len() < n && !o.contains(&w) { o.push(w) } } o
    }
    /// 候補 a が、もう一つの候補 b より、どれだけこの人らしいか
    pub(crate) fn fits(&self, a: &str, b: &str, l: &str) -> f32 {
        let Some(x) = self.langs.get(l) else { return 0. }; let mut v = 0.; for (p, n) in x.heard.iter().filter(|p| *p.1 >= 1.) { if let Some((w, r)) = p.split_once(TO) { if a.contains(r) && !b.contains(r) && b.contains(w) { v += 0.7 + 0.2 * n.min(4.) } } }
        let more: f32 = x.words.iter().chain(&x.names).filter(|y| *y.1 >= 3. && y.0.chars().count() >= 2 && a.contains(y.0.as_str()) && !b.contains(y.0.as_str())).map(|y| 0.1 + 0.04 * y.1.min(10.)).sum(); v + more.min(1.)
    }
}
