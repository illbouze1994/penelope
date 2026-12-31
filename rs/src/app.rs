//! 1人分のアプリの中身。声を区切り、聞き取り、訳し、字幕の状態を持つ。
use crate::names::{Gift, MOST, Names, Pair, mix};
use crate::{lang, ear::{self, Ear, Onnx}, mt::{self, Mt}};
use anyhow::Result;
use kisoku::{fixup, prep::{Kisoku, Prep}, style::Style, talk::Talk};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet, VecDeque}, io::Write, path::PathBuf, sync::{Arc, Mutex, RwLock, atomic::{AtomicBool, AtomicU64, Ordering::SeqCst}, mpsc::{Receiver, Sender, channel}}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use tokio::sync::watch;

/// 一つの発言のいまの姿。変わるたびに丸ごと送るので、届く順が前後しても eid の大きいほうが正しい
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Ev { pub id: String, pub eid: u64, pub who: String, pub lang: String, /** out の言葉 */ #[serde(default)] pub to: String, pub state: String, pub at: u64, pub text: String, #[serde(default)] pub plain: String, #[serde(default)] pub out: String, #[serde(default)] pub maybe: Option<(String, String)>, /** 本人が言い直した。値は、言い直したほうの発言 */ #[serde(default)] pub again: Option<String>, /** 聞き違いかもしれない語と、text の中の同じ語のうち何番目か */ #[serde(default)] pub unsure: Vec<ear::Doubt>, /** このPCに届いた時刻。相手の時計は当てにしない */ #[serde(skip)] pub got: u64 }
impl Ev {
    /// 見る人の言語での字幕
    pub fn line(&self, lang: &str) -> String { let s = if self.lang == lang { self.own() } else if self.to == lang { &self.out } else { "" }; if s.is_empty() { "…".into() } else { s.into() } }
    pub fn own(&self) -> &str { if self.plain.is_empty() { &self.text } else { &self.plain } }
    /// 訳すときに見せる姿。その言葉の文が無ければ、話したままの文
    fn told(&self, lang: &str) -> String { if self.lang == lang || self.to == lang { self.line(lang) } else { self.own().into() } }
    pub fn maybe(&self, lang: &str) -> Option<&str> { self.maybe.as_ref().map(|m| if self.lang == lang { m.0.as_str() } else { m.1.as_str() }) }
}
/// 同じ値を二度返さない時刻
fn stamp(a: &AtomicU64) -> u64 { let mut p = a.load(SeqCst); loop { let n = now().max(p + 1); match a.compare_exchange(p, n, SeqCst, SeqCst) { Ok(_) => return n, Err(x) => p = x } } }
pub fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_micros() as u64 }
pub struct App {
    /** 知り合いの記録 */ pub friends: Mutex<crate::pair::People>, /** いま入っている相手の、つなぐ鍵と、知り合いの番号 */ pub here: Mutex<BTreeMap<String, String>>,
    pub name: String, pub lang: String, pub read: String, /** つながっている相手が読む言葉 */ pub reads: Mutex<BTreeMap<String, String>>, todo: Mutex<Sender<Ev>>, pub dir: PathBuf, pub models: PathBuf, pub test: bool, pub keep: bool, pub seen: Mutex<BTreeMap<(u64, String), Ev>>, pub mine: Mutex<BTreeMap<u64, Ev>>, pub changed: watch::Sender<u64>, pub cuts: watch::Sender<u64>, pub log: Mutex<crate::log::Log>, pub sent: Mutex<BTreeMap<String, u64>>, last: AtomicU64, got: AtomicU64,
    pub kisoku: RwLock<Kisoku>, ear: Mutex<Ear>, ear2: Option<Mutex<Onnx>>, mt: Mt, pub topic: RwLock<(String, String)>, heard: Mutex<Heard>, /** 話し方の記録。このPCの外へは出さない */ pub style: Mutex<Style>, base: Mutex<Vec<String>>, pub feed: Mutex<Sender<Vec<f32>>>, pub busy: AtomicU64, n: AtomicU64, end: f32, pause: f32, gate: Arc<Mutex<()>>, line: Mutex<Option<Chain>>, waiting: AtomicU64, early: f32, people: Arc<Mutex<Vec<String>>>, pub look: RwLock<crate::look::Look>, pub mic: Mutex<Result<String, String>>, /** 声、何かの音、音の流れが、最後に届いた時刻 */ pub voice: AtomicU64, pub sound: AtomicU64, pub flow: AtomicU64, /** 画面に出すまでの間の、いちばん大きい音 */ pub peak: Mutex<f32>,
    /** 資料から取った名前 */ names: RwLock<Names>, /** 会話に出た題材の語。相手にも渡す */ pub said: Mutex<Vec<Pair>>, /** 相手から届いたコンテクスト */ pub given: Mutex<BTreeMap<String, Gift>>, /** 自分の題材の題名と主な用語 */ mine_too: Mutex<Gift>, /** 題材の題名や用語を相手に渡さない */ pub hide: AtomicBool, /** 相手に渡すコンテクストが変わった回数 */ pub turn: AtomicU64, /** 相手の言い直しで、聞き取りに教える語が増えた */ fresh: AtomicBool, /** あとの話で訳し直すために持つ、自分の最近の発言 */ past: Mutex<VecDeque<Past>>, /** 発言が増えたことを、訳し直す側に知らせる */ more: Mutex<Sender<()>>, /** あとの話で訳し直さない */ pub stay: AtomicBool, /** 聞き違いかもしれない語に印を付けない */ pub trust: AtomicBool, /** 続けて聞こえた、設定と違う言葉とその回数 */ pub other: Mutex<(String, u32)>,
}
/// 声のかたまり、話し終わった時刻、まだ話している途中か
type Part = (Vec<f32>, Instant, bool);
struct Parts(Sender<Part>, Arc<AtomicU64>, /** 言い終わりを待たずに、長さのために切ったか */ Arc<AtomicBool>);
impl Parts { fn send(&self, p: Part) { self.1.fetch_add(1, SeqCst); let _ = self.0.send(p); } }
/// 会の間だけの覚え。聞かせた発言の印を、全員分と自分の分で持つ
#[derive(Default)] struct Heard { talk: Talk, ids: VecDeque<String>, own: VecDeque<String> }
/// 話し方の記録を置くファイル
const STYLE: &str = "話し方.json";
fn manner(dir: &std::path::Path) -> Style { let mut s = Style::load(&std::fs::read_to_string(dir.join(STYLE)).unwrap_or_default()); s.start(); s }
/// 開くときに聞き取りへ教える語。話し方の記録にある語を、題材の語の前に置く
pub fn first(dir: &std::path::Path, k: &Kisoku, b: &[String]) -> Vec<String> { blend(Talk::new().ear(k, "ja", 40, Some(&manner(dir))), b) }
fn blend(v: Vec<String>, b: &[String]) -> Vec<String> { v.into_iter().filter(|w| !w.contains(['=', ' ']) && !b.iter().any(|x| x.split('=').any(|x| x == w))).map(|w| format!("{w}={w}")).chain(b.iter().cloned()).collect() }
/// あとの話で訳し直すときに要る、訳したときの材料。gain は、いま出している候補の支え
struct Past { id: String, text: String, plain: String, terms: Vec<Pair>, to: String, prev: Vec<(bool, String, String)>, out: String, /** 最後に見比べた発言 */ last: String, gain: f32 }
/// 訳し直しでさかのぼる発言の数と、秒数
const LOOK: (usize, u64) = (6, 40);
/// 訳し直すのは短い発言だけ。長い文は、それだけで意味が決まりやすく、言い回しの違うだけの訳が増える
fn brief(t: &str, l: &str) -> bool { if ["ja", "zh-hans", "zh-hant", "ko"].contains(&l) { t.chars().count() <= 36 } else { t.split_whitespace().count() <= 14 } }
/// 途中で切れて、続きを待っている文
struct Chain { text: String, ev: Ev, prev: Vec<(bool, String, String)>, n: usize, at: Instant, open: bool }
/// これより長く話したら、次の息継ぎでいったん区切る。切れた文はつなぎ直すので、短めでよい
const MAX: f32 = 6.;
impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(name: String, lang: String, read: String, dir: PathBuf, models: PathBuf, test: bool, keep: bool, kisoku: Kisoku, ear: Ear, ear2: Option<Onnx>, mt: Mt, topic: (String, String), pause: f32, end: f32, early: f32, gate: Arc<Mutex<()>>) -> Result<(Arc<Self>, Receiver<Vec<f32>>)> {
        let set = crate::start::Set::load(&dir); let mut heard = Heard::default(); if let Some((n, s)) = set.back { heard.talk.reach(n, s * 1000) } let topic = RwLock::new(topic); let style = Mutex::new(manner(&dir));
        let (tx, rx) = channel(); let (todo, jobs) = channel(); let (more, news) = channel(); std::fs::create_dir_all(&dir)?; let people = if let Ear::Ja(h) = &ear { h.people.clone() } else { Default::default() }; let mut look = crate::look::Look::load(&dir); look.meet(&name);
        let log = Mutex::new(crate::log::Log::new(&dir)); let a = Arc::new(Self { friends: Mutex::new(crate::pair::People::load(&dir)), here: Default::default(), read, reads: Default::default(), todo: Mutex::new(todo), log, sent: Default::default(), cuts: watch::channel(0).0, name, lang, dir, models, test, keep, seen: Default::default(), mine: Default::default(), changed: watch::channel(0).0, last: AtomicU64::new(0), got: AtomicU64::new(0), kisoku: RwLock::new(kisoku), ear: Mutex::new(ear), ear2: ear2.map(Mutex::new), mt, topic, heard: Mutex::new(heard), style, base: Default::default(), feed: Mutex::new(tx), busy: AtomicU64::new(0), n: AtomicU64::new(0), pause, end, gate, line: Mutex::new(None), waiting: AtomicU64::new(0), early, people, look: RwLock::new(look), mic: Mutex::new(Ok(if test { "試験用の音".into() } else { String::new() })), voice: AtomicU64::new(0), sound: AtomicU64::new(0), flow: AtomicU64::new(0), peak: Default::default(), names: Default::default(), said: Default::default(), given: Default::default(), mine_too: Default::default(), hide: AtomicBool::new(set.hide), turn: AtomicU64::new(0), fresh: AtomicBool::new(false), past: Default::default(), more: Mutex::new(more), stay: AtomicBool::new(set.stay), trust: AtomicBool::new(set.trust), other: Default::default() }); let (b, c) = (a.clone(), a.clone()); std::thread::spawn(move || b.render(jobs)); std::thread::spawn(move || c.review(news)); Ok((a, rx))
    }
    /// 調べるための記録。ふだんは失敗だけを残し、話した内容は残さない
    pub fn put(&self, file: &str, v: &impl Serialize) { if !self.test && !self.keep && file != "errors.jsonl" { return } if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join(file)) { let _ = writeln!(f, "{}", serde_json::to_string(v).unwrap_or_default()); } }
    /// 参加者の名前を、聞き取りにも教える
    pub fn meet(&self, n: &str) { let y = fixup::kana(n); let w = format!("{y}さん={y}サン"); let mut p = self.people.lock().unwrap(); if kisoku::re::has("^[ァ-ヶー]{2,}$", &y) && !p.contains(&w) { p.push(w) } }
    /// 話していない間に、用意のできた聞き取りの予備へ替える
    pub fn tick(&self) { if let Ok(mut e) = self.ear.try_lock() { e.tick() } if self.fresh.swap(false, SeqCst) { self.teach() } }
    /// 本棚の中身を、訳と聞き取りに使う
    pub fn learn(&self, k: Kisoku, topic: (String, String), n: Vec<String>) { *self.kisoku.write().unwrap() = k; *self.topic.write().unwrap() = topic; self.base(n) }
    /// 名前の一覧を入れ替える
    pub fn call(&self, n: Names) { *self.names.write().unwrap() = n }
    /// 相手から届いたコンテクストと、いる人との言葉を、全員分まとめたもの。会話に出た語は deck に重ねない
    pub fn gifts(&self) -> Gift { let own = { let h = self.here.lock().unwrap(); self.friends.lock().unwrap().words(h.values()) }; let g = self.given.lock().unwrap(); let all = |f: fn(&Gift) -> &Vec<Pair>| mix(&g.values().map(f).collect::<Vec<_>>(), MOST); let words = mix(&[&all(|x| &x.words), &mix(&own.iter().collect::<Vec<_>>(), MOST)], MOST); let mut deck = all(|x| &x.deck); deck.retain(|p| !words.contains(p)); Gift { by: g.values().map(|x| x.by.clone()).find(|x| !x.is_empty()).unwrap_or_default(), topic: [0, 1].map(|i| mix(&g.values().map(|x| &x.topic[i]).collect::<Vec<_>>(), 4)), words, deck } }
    /// 自分の題材の題名と主な用語を入れ替え、変わっていれば相手に知らせる
    pub fn hold(&self, topic: [Vec<String>; 2], deck: Vec<Pair>) { { let mut m = self.mine_too.lock().unwrap(); if m.topic == topic && m.deck == deck { return } if m.topic.iter().flatten().any(|t| !topic.iter().flatten().any(|x| x == t)) { self.said.lock().unwrap().clear() } /* 題材を外したら、その題材の語はもう渡さない */ m.topic = topic; m.deck = deck } self.tell() }
    /// 相手に渡すコンテクストが変わったことを知らせる
    pub fn tell(&self) { self.turn.fetch_add(1, SeqCst); self.changed.send_modify(|v| *v += 1) }
    /// 相手に渡すコンテクスト。渡さない設定なら空
    pub fn card(&self) -> Gift { if self.hide.load(SeqCst) { return Gift::default() } let mut g = self.mine_too.lock().unwrap().clone(); g.words = self.said.lock().unwrap().clone(); if !g.words.is_empty() || !g.deck.is_empty() { g.by = self.names.read().unwrap().by.clone() } g }
    /// 言い直しをさかのぼる深さを変える
    pub fn reach(&self, n: usize, s: u64) { self.heard().talk.reach(n, s * 1000) }
    /// 英語の文の、題材の名前の聞き違いを直す
    fn right(&self, t: &str, lang: &str) -> String { if lang == "en" { self.names.read().unwrap().fix(t) } else { t.into() } }
    /// 言い終わった発言に出た題材の語を覚える。相手からもらった語と、ふつうの語は入れない
    fn note_words(&self, e: &Ev) {
        if !["ja", "en"].contains(&e.lang.as_str()) { return } let t = self.right(&e.text, &e.lang); let en = e.lang == "en"; let mut v: Vec<Pair> = vec![];
        { let k = self.kisoku.read().unwrap(); for x in k.book.find(&t, &e.lang) { if x.weight > 4. && !x.table && !x.common && x.targets.len() == 1 && x.heard.chars().count() > 2 && !(en && !x.heard.contains(' ') && dokusho::terms::often(&x.heard) >= 4.) { let (a, b) = (x.heard.clone(), x.targets[0].clone()); v.push(if en { (a, b) } else { (b, a) }) } } }
        if en { for n in self.names.read().unwrap().seen(&t) { if !v.iter().any(|p| p.0 == n) { v.push((n, String::new())) } } } else { for w in self.base.lock().unwrap().iter().filter_map(|w| w.split_once('=')).map(|w| w.0).filter(|w| w.chars().count() > 3 && t.contains(w)) { if !v.iter().any(|p| p.1.contains(w)) { v.push((String::new(), w.into())) } } }
        // 用語と訳のそろった組は、いる人との記録にも数える。前の2人の言葉は、ここで出るまで、ほかの人には送らない
        { let two: Vec<Pair> = v.iter().filter(|p| !p.0.is_empty() && !p.1.is_empty()).cloned().collect(); let h = self.here.lock().unwrap(); if !two.is_empty() && !h.is_empty() { self.friends.lock().unwrap().said(h.values(), &two); drop(h); self.changed.send_modify(|v| *v += 1) } }
        let g = self.given.lock().unwrap().clone(); let has = |p: &Pair| g.values().any(|x| x.words.contains(p) || x.deck.contains(p)); let mut s = self.said.lock().unwrap(); let n = s.len(); if let Some(t) = self.names.read().unwrap().title.clone() && !v.is_empty() { v.push(t) } for p in v { if s.len() < MOST && !s.contains(&p) && !has(&p) { s.push(p) } } if s.len() > n { drop(s); self.tell() }
    }
    /// 題材の語を覚え、聞き取りに渡し直す
    pub fn base(&self, n: Vec<String>) { *self.base.lock().unwrap() = n; self.teach() }
    /// 聞き取りに教える語を渡す。言い直しで直った語、よく言う語、題材の語の順
    pub fn teach(&self) { if self.lang != "ja" { return } let v: Vec<String> = { let k = self.kisoku.read().unwrap(); self.heard().talk.ear(&k, "ja", 40, Some(&self.style.lock().unwrap())) }; let v = blend(v, &self.base.lock().unwrap()); if let Ear::Ja(h) = &mut *self.ear.lock().unwrap() { h.learn(v) } }
    fn heard(&self) -> std::sync::MutexGuard<'_, Heard> { self.heard.lock().unwrap_or_else(|e| e.into_inner()) }
    /// 話し方の記録を書く。変わっていなければ書かない
    pub fn note(&self) { let s = self.style.lock().unwrap(); let t = s.save(); let p = self.dir.join(STYLE); if std::fs::read_to_string(&p).unwrap_or_default() != t && let Err(e) = crate::log::write(&p, &t) { eprintln!("話し方の記録を書けません: {e}") } }
    /// 言い終わった発言を、一度だけ覚えに聞かせる。自分の言い直しなら、前の発言の印を返す
    fn heed(&self, e: &Ev, own: bool) -> Option<String> {
        if !matches!(e.state.as_str(), "done" | "maybe") || e.text.is_empty() { return None } let l = lang::rule(&e.lang); let k = self.kisoku.read().unwrap(); let mut h = self.heard(); if h.ids.contains(&e.id) { return None }
        h.ids.push_back(e.id.clone()); if h.ids.len() > 300 { h.ids.pop_front(); } if !own { if h.talk.hear(&k, &e.who, &e.text, l, e.at / 1000, None).is_some_and(|r| r.word.is_some()) && e.lang == self.lang { self.fresh.store(true, SeqCst) } drop(h); drop(k); self.note_words(e); return None }
        let mut s = self.style.lock().unwrap(); k.prep_talk(&e.text, l, lang::rule(&e.to), &[], &h.talk, Some(&mut s)); let r = h.talk.hear(&k, &e.who, &e.text, l, e.at / 1000, Some(&mut s)); drop(s);
        let old = r.as_ref().and_then(|r| h.own.iter().rev().nth(r.of - 1).cloned()); h.own.push_back(e.id.clone()); if h.own.len() > 30 { h.own.pop_front(); } drop(h); drop(k); self.note_words(e);
        if self.test && let Some(r) = &r { self.put("again.jsonl", &serde_json::json!({"id": e.id, "text": e.text, "of": r.of, "word": r.word, "sure": r.sure, "cue": r.cue, "old": old})) } if self.lang == "ja" && r.is_some_and(|r| r.word.is_some()) { self.teach() } old
    }
    /// 話者の名前の色を決める
    pub fn paint(&self, who: &str) { if !self.look.read().unwrap().known(who) { self.look.write().unwrap().meet(who) } }
    /// 自分か相手の発言を字幕に入れる
    pub fn show(&self, e: Ev) { let _ = calm(|| self.heed(&e, false)); let done = matches!(e.state.as_str(), "done" | "maybe"); self.put_in(e); if done { let _ = self.more.lock().unwrap().send(()); } }
    fn put_in(&self, mut e: Ev) { if self.trust.load(SeqCst) { e.unsure.clear() } let k = (e.at, e.id.clone()); let need = e.lang != self.read && e.to != self.read && e.state != "gone"; let mut job = None;
        // 相手の英語にも、このPCの資料の名前を当てる。相手の訳がその名前を取り違えていれば、訳もここで直す
        if !need && e.who != self.name && e.lang == "en" && matches!(e.state.as_str(), "open" | "done" | "maybe") && !e.text.is_empty() { let t = self.right(e.own(), "en"); let new = t != e.own(); if new { e.plain = t } if e.to == self.read && !e.out.is_empty() && (new || self.kisoku.read().unwrap().book.find_to(e.own(), "en", lang::rule(&self.read)).iter().any(|x| x.weight > 4. && !x.table && x.targets.len() == 1 && x.heard.split(' ').all(|w| w.starts_with(char::is_uppercase) || w.len() < 4) && !e.out.contains(&x.targets[0]))) { job = Some(e.clone()) } } { let mut s = self.seen.lock().unwrap(); if s.get(&k).is_some_and(|o| o.eid >= e.eid) || s.len() >= crate::log::ROOM && e.who != self.name && !s.contains_key(&k) { return } if self.test { self.put("screen.jsonl", &serde_json::json!({"now": now(), "ev": e})) } if e.state == "gone" { s.remove(&k); } else { let w = e.who.clone(); e.got = stamp(&self.got);
            // 自分の読む言葉の訳が付いていなければ、ここで訳す。できるまでは、前に出した訳を出しておく
            if need { if e.state != "failed" && !e.text.is_empty() { job = Some(e.clone()); e.out = s.get(&k).map_or(String::new(), |o| o.out.clone()); e.maybe = None } e.to = self.read.clone() } s.insert(k, e); drop(s); self.paint(&w) } } if let Some(j) = job { self.busy.fetch_add(1, SeqCst); let _ = self.todo.lock().unwrap().send(j); } self.changed.send_modify(|v| *v += 1) }
    /// この会に出ている言葉のうち、用語を足すもの
    pub fn tongues(&self) -> BTreeSet<String> { let mut v = lang::extra([self.lang.as_str(), &self.read]); let r = self.reads.lock().unwrap(); v.extend(lang::extra(r.values().map(String::as_str))); drop(r); v.extend(lang::extra(self.recent(20, |_| true).iter().map(|e| e.lang.as_str()))); v }
    /// 次の発言をどの言葉に訳すか。読む人のいちばん多い言葉にする。ほかの言葉で読む人は、受け取った側で訳す
    fn goal(&self) -> String { let g = self.reads.lock().unwrap(); let mut n = BTreeMap::new(); for r in g.values().chain([&self.read]).filter(|r| **r != self.lang) { *n.entry(r).or_insert(0) += 1 } n.into_iter().max_by_key(|x| (x.1, match x.0.as_str() { "en" => 2, "ja" => 1, _ => 0 })).map_or(if self.lang == "ja" { "en" } else { "ja" }.into(), |x| x.0.clone()) }
    /// 自分の読む言葉へ訳し続ける。同じ発言が変わったら、新しいほうだけを訳す
    fn render(self: Arc<Self>, rx: Receiver<Ev>) {
        let mut wait: BTreeMap<(u64, String), Ev> = BTreeMap::new(); let mut done: BTreeMap<String, (String, String)> = BTreeMap::new();
        while let Ok(e) = rx.recv() {
            let mut n = 1; wait.insert((e.at, e.id.clone()), e); while let Ok(e) = rx.try_recv() { n += 1; wait.insert((e.at, e.id.clone()), e); }
            while let Some((k, e)) = wait.pop_last() {
                let prev: Vec<_> = self.seen.lock().unwrap().range(..k.clone()).rev().filter(|(_, p)| p.again.is_none()).take(2).map(|(_, p)| (p.who == e.who, p.who.clone(), p.told(&e.lang))).filter(|p| !p.2.starts_with('…')).collect(); let prev: Vec<_> = prev.into_iter().rev().collect();
                let old = done.get(&e.id).cloned().unwrap_or_else(|| if e.to == self.read { (String::new(), e.out.clone()) } else { Default::default() }); let same = |s: &App, f: &mut dyn FnMut(&mut Ev)| { let ok = s.seen.lock().unwrap().get_mut(&k).filter(|o| o.text == e.text).map(|o| { f(o); o.got = stamp(&s.got) }).is_some(); if ok { s.changed.send_modify(|v| *v += 1) } ok };
                let out = if old.0 == e.text { old.1.clone() } else { let (mut long, mut i) = (old.1.chars().count(), 0); let (s, k2, t) = (self.clone(), k.clone(), e.text.clone());
                    let mut r = calm(|| self.convert(false, &e.text, &e.lang, &self.read, &prev, &old.1, Some(Box::new(move |x| { i += 1; let mut g = s.seen.lock().unwrap(); let Some(o) = g.get_mut(&k2).filter(|o| o.text == t) else { return false }; if i % 3 == 0 && x.chars().count() > long { long = x.chars().count(); o.out = x.into(); o.got = stamp(&s.got); drop(g); s.changed.send_modify(|v| *v += 1) } true }))));
                    if r.is_err() { r = calm(|| self.convert(false, &e.text, &e.lang, &self.read, &[], "", None)) } // 一度だけ、前の発言を見せずにやり直す
                    match r { Ok(r) => r.1, Err(x) => { self.put("errors.jsonl", &x.to_string()); lost(&self.read).into() } } };
                if done.len() > 500 { done.pop_first(); } if !same(&self, &mut |o| o.out = out.clone()) { continue } done.insert(e.id.clone(), (e.text.clone(), out.clone()));
                if let Some(m) = &e.maybe && let Ok((_, x, _)) = calm(|| self.convert(false, &m.0, &e.lang, &self.read, &prev, &out, None)) && x != out { same(&self, &mut |o| o.maybe = Some((m.0.clone(), x.clone()))); }
                while let Ok(e) = rx.try_recv() { n += 1; wait.insert((e.at, e.id.clone()), e); }
            }
            self.busy.fetch_sub(n, SeqCst);
        }
    }
    fn say(&self, mut e: Ev) {
        let old = self.heed(&e, true); e.eid = stamp(&self.last); { let mut m = self.mine.lock().unwrap(); m.retain(|_, o| { let x = o.id == e.id; if x && e.again.is_none() { e.again = o.again.take() } !x }); m.insert(e.eid, e.clone()); }
        let new = e.id.clone(); self.put_in(e); // 言い直した発言は消さず、印を付けて送り直す
        if let Some(mut o) = old.and_then(|i| self.mine.lock().unwrap().values().find(|o| o.id == i).cloned()) { o.again = Some(new); self.say(o) }
    }
    pub fn recent(&self, n: usize, f: impl Fn(&Ev) -> bool) -> Vec<Ev> { let s = self.seen.lock().unwrap(); let mut v: Vec<Ev> = s.values().rev().filter(|e| f(e)).take(n).cloned().collect(); v.reverse(); v }
    /// 訳す。返すのは材料、訳、点検で見つかった食い違い
    pub fn convert(&self, own: bool, text: &str, lang: &str, to: &str, prev: &[(bool, String, String)], guess: &str, seen: Option<mt::Seen>) -> Result<(Prep, String, Vec<String>)> {
        let bare: Vec<String> = prev.iter().map(|p| p.2.clone()).collect(); let (l, r) = (lang::rule(lang), lang::rule(to));
        let mut st = own.then(|| self.style.lock().unwrap().clone()); let text = &self.right(text, lang); let mut p = { let k = self.kisoku.read().unwrap(); k.prep_talk(text, l, r, &bare, &self.heard().talk, st.as_mut()) }; if p.plain.is_empty() { p.plain = text.into() }
        // 英語でとてもよく出る語（are など）に、用語の訳を当てない。題材に無い語は、life くらいの語でも当てない。means は、動詞のとき
        if lang == "en" { let base: Vec<String> = self.kisoku.read().unwrap().book.find_to(&p.plain, l, r).into_iter().filter(|x| x.table).map(|x| x.heard).collect(); p.terms.retain(|t| t.0.contains([' ', '\'']) || dokusho::terms::often(&t.0) < if base.contains(&t.0) { 5. } else { 6. } && !(t.0.eq_ignore_ascii_case("means") && kisoku::re::has(r"(?i)\b(it|that|this|which|what|who|he|she|\w+ing) means\b", &p.plain))) }
        if let Some(f) = p.fixed.clone() { return Ok((p, f, vec![])) }
        let o = self.mt.ask(self.mt.prompt(&p.plain, &p.terms, lang, to, &ctx(prev), &self.topic.read().unwrap()), guess, seen)?;
        // まれに、訳に日本語の字が混ざる。前の発言を見せずに訳し直すと消える
        let odd = match to { "ja" => "[^\\s\\S]", "zh-hans" | "zh-hant" => "[ぁ-んァ-ヶ]", _ => "[ぁ-んァ-ヶ一-龥]" };
        let o = if kisoku::re::has(odd, &o) { self.mt.ask(self.mt.prompt(&p.plain, &p.terms, lang, to, &[], &self.topic.read().unwrap()), "", None).ok().filter(|x| !kisoku::re::has(odd, x)).unwrap_or(o) } else { o }; let (o, c) = self.kisoku.read().unwrap().after_to(text, &p.plain, &o, l, r, &bare); Ok((p, o, c))
    }
    /// 訳の計算が空いているか。だれかの訳を待たせないよう、自分が話している間も空いていないことにする
    fn idle(&self) -> bool { self.busy.load(SeqCst) == 0 && now().saturating_sub(self.voice.load(SeqCst)) > 400_000 && !self.stay.load(SeqCst) }
    /// 発言が増えるたびに、手前の自分の発言を、そこまでの話を見せて訳し直す。前提のおかげで訳が変わったら、元の字幕は残したまま「もしかすると」に出す
    fn review(self: Arc<Self>, rx: Receiver<()>) {
        while rx.recv().is_ok() {
            // 途中で話し始めたら、そこでやめる。黙ったら、増えた分も入れて残りから続ける
            'a: loop { while rx.try_recv().is_ok() {} if self.stay.load(SeqCst) { break } if !self.idle() { std::thread::sleep(Duration::from_millis(100)); continue }
                let all = self.recent(40, |e| matches!(e.state.as_str(), "done" | "maybe" | "open") && !e.text.is_empty()); let Some(new) = all.last().filter(|e| e.state != "open") else { break };
                let ids: Vec<String> = self.past.lock().unwrap().iter().rev().filter(|p| p.last != new.id && p.id != new.id).map(|p| p.id.clone()).collect();
                for id in ids { let Some(i) = all.iter().position(|e| e.id == id) else { continue }; let e = &all[i]; if all.len() - 1 - i > LOOK.0 || new.at.saturating_sub(e.at) > LOOK.1 * 1_000_000 || e.again.is_some() { continue }
                    let late: Vec<_> = all[i + 1..].iter().filter(|x| x.again.is_none()).map(|x| (x.who == self.name, x.who.clone(), x.told(&self.lang))).filter(|x| !x.2.starts_with('…')).collect();
                    let (x, lang, to, was, text, plain, prev, gain) = { let g = self.past.lock().unwrap(); let Some(p) = g.iter().find(|p| p.id == id && p.text == e.text) else { continue }; if e.maybe.is_some() && p.gain == 0. { continue } // 聞き取りの迷いで出した候補は、そのままにする
                        let t = self.topic.read().unwrap(); let ask = |v: &[(bool, String, String)]| self.mt.prompt(&p.plain, &p.terms, &self.lang, &p.to, &ctx(v), &t); let both: Vec<_> = p.prev.iter().cloned().chain(late).collect(); ((ask(&p.prev), ask(&both)), lang::rule(&self.lang), p.to.clone(), p.out.clone(), p.text.clone(), p.plain.clone(), p.prev.iter().map(|x| x.2.clone()).collect::<Vec<_>>(), p.gain) };
                    let a = self.clone(); let t0 = Instant::now(); let r = calm(|| self.mt.again(&mt::Again { old: x.0, new: x.1, was: &was }, move || a.idle())); if !self.idle() { continue 'a }
                    if let Some(p) = self.past.lock().unwrap().iter_mut().find(|p| p.id == id) { p.last = new.id.clone() } if self.test { self.put("late.jsonl", &serde_json::json!({"id": id, "new": new.id, "was": was, "got": r.as_ref().ok(), "ms": t0.elapsed().as_millis() as u64})) }
                    let Ok(Some((y, v))) = r else { continue }; let Some(a) = mt::turned(&v).filter(|a| *a > gain) else { continue };
                    let Ok(y) = calm(|| Ok(self.kisoku.read().unwrap().after_to(&text, &plain, &y, lang, lang::rule(&to), &prev).0)) else { continue }; if y == was { continue }
                    let Some(mut e) = self.mine.lock().unwrap().values().find(|o| o.id == id && o.text == text && o.out == was && o.again.is_none()).cloned() else { continue };
                    if let Some(p) = self.past.lock().unwrap().iter_mut().find(|p| p.id == id) { p.gain = a } e.maybe = Some((e.own().into(), y)); e.state = "maybe".into(); self.say(e)
                } break }
        }
    }
    /// 声を受け取り続け、息継ぎごとに先に訳しておき、黙ったら確定する
    pub fn listen(self: &Arc<Self>, rx: Receiver<Vec<f32>>) -> Result<()> {
        let v = ear::vad(&self.models, self.pause)?; let (mut buf, mut off, mut fed): (Vec<f32>, usize, usize) = (vec![], 0, 0); let mut cur: Option<(usize, usize, Parts)> = None; let (mut on, mut from, mut told, mut past, mut real) = (false, 0usize, 0usize, 0usize, false);
        while let Ok(x) = rx.recv() {
            self.flow.store(now(), SeqCst); if x.iter().any(|v| v.abs() > 1e-5) { self.sound.store(now(), SeqCst) } { let p = x.iter().fold(0f32, |a, v| a.max(v.abs())); let mut g = self.peak.lock().unwrap(); *g = g.max(p) } buf.extend(x);
            while off + buf.len() >= fed + 512 {
                v.accept_waveform(&buf[fed - off..fed - off + 512]); fed += 512; if v.detected() { self.voice.store(now(), SeqCst) }
                if v.detected() != on { on = !on; from = fed.saturating_sub(8000).max(past); told = fed; if on && cur.is_none() { self.mt.warm(&self.lang, &self.goal(), &ctx(&self.prev()), &self.topic.read().unwrap()) } } // 話し始めたら、訳の文脈だけ先に読ませる
                while let Some(g) = v.front() {
                    v.pop(); let (a, b) = (g.start() as usize, g.start() as usize + g.n() as usize); let c = cur.get_or_insert_with(|| { real = true; (a, b, self.utter()) }); if !real { c.0 = a; real = true } c.1 = b;
                    let at = |i: usize| i.clamp(off, off + buf.len()) - off; told = fed; c.2.send((buf[at(c.0.saturating_sub(1600).max(past.min(c.0)))..at(b + 1600)].to_vec(), Instant::now() - Duration::from_secs_f32((fed.saturating_sub(b)) as f32 / 16000.), false));
                    if (b - c.0) as f32 / 16000. > MAX * 2. { past = b; if let Some(c) = cur.take() { c.2.2.store(true, SeqCst) } }
                }
                // 話している途中でも、少したまるごとに先に聞き取って訳しておく
                if self.early > 0. && on && (fed - told) as f32 / 16000. >= self.early.max(cur.as_ref().map_or(0., |c| (fed - c.0) as f32 / 16000. * 0.3)) && loud(&buf, fed - off) { told = fed; let c = cur.get_or_insert_with(|| { real = false; (from, fed, self.utter()) }); c.1 = fed; let at = |i: usize| i.clamp(off, off + buf.len()) - off; c.2.send((buf[at(c.0.saturating_sub(1600).max(past.min(c.0)))..at(fed)].to_vec(), Instant::now(), true)) }
                if cur.as_ref().is_some_and(|c| !v.detected() && (fed.saturating_sub(c.1)) as f32 / 16000. >= if (c.1 - c.0) as f32 / 16000. > MAX { 0.3 } else { self.end }) { let c = cur.take().unwrap(); past = c.1; c.2.2.store((fed.saturating_sub(c.1)) as f32 / 16000. < self.end, SeqCst) }
            }
            let keep = cur.as_ref().map_or(fed.saturating_sub(16000 * 32), |c| c.0.saturating_sub(1600)); if keep > off + 16000 * 10 { buf.drain(..keep - off); off = keep }
        }
        Ok(())
    }
    fn utter(self: &Arc<Self>) -> Parts {
        let (tx, rx) = channel(); let sent = Arc::new(AtomicU64::new(0)); let s2 = sent.clone(); let short = Arc::new(AtomicBool::new(false)); let h2 = short.clone(); let a = self.clone(); let n = a.n.fetch_add(1, SeqCst) + 1; a.busy.fetch_add(1, SeqCst);
        std::thread::spawn(move || { if let Err(e) = a.work(rx, s2, h2, n) { a.put("errors.jsonl", &e.to_string()) } a.busy.fetch_sub(1, SeqCst); }); Parts(tx, sent, short)
    }
    /// 訳すときに見せる、直前の2つの発言
    fn prev(&self) -> Vec<(bool, String, String)> { self.recent(2, |e| e.again.is_none() && !e.told(&self.lang).starts_with('…')).iter().map(|e| (e.who == self.name, e.who.clone(), e.told(&self.lang))).collect() }
    fn work(self: &Arc<Self>, rx: Receiver<Part>, sent: Arc<AtomicU64>, short: Arc<AtomicBool>, n: u64) -> Result<()> {
        let at = now(); let ms = |t: Instant, e: Instant| t.saturating_duration_since(e).as_millis() as u64; self.waiting.fetch_add(1, SeqCst);
        // 前の発言が終わるまで待つ。前の文が途中で切れていれば、その字幕の続きとして扱う
        let mut line = self.line.lock().unwrap(); self.waiting.fetch_sub(1, SeqCst); let first = Arc::new(Mutex::new(None::<Instant>));
        let mut head = line.take().filter(|c| c.at.elapsed() < Duration::from_secs(if lang::known(&self.lang) || lang::unfinished(&c.text, &self.lang) { 6 } else { 3 }) && self.recent(1, |_| true).first().is_none_or(|e| e.who == self.name));
        // 言い終わったように聞こえた文は、続きらしい言葉で始まったときだけつなぐ
        let mut soft = head.take_if(|c| !c.open).filter(|c| c.at.elapsed() < Duration::from_secs(3) && c.n < 8 && c.text.chars().count() < 70);
        // 長くなりすぎたら字幕を分ける。言葉の途中で切れていたら、その句だけは次の字幕へ持ち越す
        if let Some(c) = head.take_if(|c| c.n >= 8 || c.text.chars().count() >= lang::long(&self.lang)) { if self.lang == "ja" { let t = fixup::tail(&c.text); if !t.is_empty() { head = Some(Chain { text: t, ev: Ev { id: format!("{}:{at}:{n}", self.name), at, who: self.name.clone(), lang: self.lang.clone(), to: self.goal(), ..Default::default() }, prev: self.prev(), n: 1, at: c.at, open: true }) } } }
        let pick = |head: &Option<Chain>, prev: Option<Vec<(bool, String, String)>>| match head { Some(c) => (Ev { state: "hearing".into(), maybe: None, ..c.ev.clone() }, c.prev.clone()), None => (Ev { id: format!("{}:{at}:{n}", self.name), at, who: self.name.clone(), lang: self.lang.clone(), to: self.goal(), ..Default::default() }, prev.unwrap_or_else(|| self.prev())) }; let (mut ev, mut prev) = pick(&head, None);
        let (mut last, mut next, mut parts): (Option<(Ev, Prep, Vec<String>, Vec<f32>, Instant, Instant, Instant, Instant, String, Option<String>)>, Option<Part>, u64) = (None, None, 0); let mut guess = String::new(); let mut half = None::<Ev>; // 字幕に出したが、まだ言い終わっていない姿
        loop {
            let Some((mut x, mut end, mut early)) = next.take().or_else(|| rx.recv().ok()) else { break }; parts += 1; while let Ok(y) = rx.try_recv() { (x, end, early) = y; parts += 1 }
            let t0 = Instant::now(); let r = { let mut e = self.ear.lock().unwrap(); let _g = self.gate.lock(); e.hear(&x) };
            let (mut bit, mut doubt) = match r { Ok(t) => t, Err(e) => { self.put("errors.jsonl", &e.to_string()); self.say(Ev { state: "failed".into(), text: miss(&self.lang).into(), out: miss(&ev.to).into(), ..ev.clone() }); half = None; continue } };
            // 短い声は化けやすいので、二つ目の耳が相づちだと言えばそちらを採る
            let mut alt = None; if !early && x.len() < 16000 * 14 / 10 { let a = self.second(&x); if fixup::nod(&a) && self.lang == "ja" { bit = a.clone(); doubt.clear() } else if self.lang == "ja" && x.len() < 16000 * 12 / 10 && fixup::alike(&bit, &a) < 0.3 { self.put("dropped.jsonl", &(&bit, &a)); continue } alt = Some(a) } // 二つの耳が全く違うなら、字幕にしない
            let heard = Instant::now(); if !bit.chars().any(char::is_alphanumeric) { continue }
            // 自分の話の途中の相づちは、字幕にしない
            if self.lang == "ja" && fixup::nod(&bit) && self.recent(1, |_| true).first().is_some_and(|e| e.who == self.name) { continue }
            if head.is_none() && soft.as_ref().is_some_and(|_| fixup::follows(&bit, &self.lang)) { head = soft.take(); (ev, prev) = pick(&head, None) } else { soft = None }
            let text = head.as_ref().map_or(bit.clone(), |c| lang::join(&c.text, &bit, &self.lang)); let old: Ev = last.as_ref().map_or(ev.clone(), |l| l.0.clone());
            // つないだ文では、前の分にある同じ語の数だけ番号がずれる
            let unsure: Vec<_> = if ear::solid(&self.lang) { let off = text.len().saturating_sub(bit.trim().len()); head.iter().flat_map(|c| c.ev.unsure.clone()).chain(doubt.into_iter().filter_map(|(w, n)| { let at = off + ear::spots(bit.trim(), &w).nth(n)?; let k = ear::spots(&text, &w).take_while(|x| *x < at).count(); Some((w, k)) })).collect() } else { let had: Vec<String> = head.as_ref().map_or(vec![], |c| c.text.split_whitespace().map(ear::bare).collect()); head.iter().flat_map(|c| c.ev.unsure.clone()).chain(doubt.into_iter().map(|(w, n)| { let k = had.iter().filter(|x| **x == w).count(); (w, n + k) })).collect() };
            half = Some(ev.clone()); self.say(Ev { state: "hearing".into(), text: text.clone(), plain: String::new(), unsure: vec![], ..old.clone() }); if let Ok(y) = rx.try_recv() { next = Some(y); continue } // もっと新しい声が来ていれば、古い分は訳さない
            let (p, out, bad) = if old.text == text && last.is_some() { *first.lock().unwrap() = None; let l = last.take().unwrap(); (l.1, l.0.out, l.2) } else {
                // 訳は、できた所から字幕に出す。前に出した訳より短いうちは出さない
                *first.lock().unwrap() = None; if !old.out.is_empty() { guess = old.out.clone() } let (sent, done) = (sent.clone(), parts); let (a, f, b, mut long, mut k) = (self.clone(), first.clone(), Ev { state: "typing".into(), text: text.clone(), unsure: vec![], ..old.clone() }, old.out.chars().count(), 0);
                self.convert(true, &text, &self.lang, &old.to, &prev, &guess, Some(Box::new(move |s| { k += 1; if k % 3 == 0 && s.chars().count() > long { long = s.chars().count(); f.lock().unwrap().get_or_insert_with(Instant::now); a.say(Ev { out: s.into(), ..b.clone() }) } sent.load(SeqCst) <= done }))).unwrap_or_else(|e| { self.put("errors.jsonl", &e.to_string()); (Prep { plain: text.clone(), ..Default::default() }, lost(&old.to).into(), vec![]) }) };
            if let Ok(y) = rx.try_recv() { guess = out; next = Some(y); continue }
            let e = Ev { state: "draft".into(), text, plain: p.plain.clone(), out, unsure, ..ev.clone() }; self.say(e.clone()); last = Some((e, p, bad, x, end, t0, heard, Instant::now(), bit, alt));
        }
        let Some((mut e, p, bad, x, end, t0, heard, made, bit, alt)) = last else {
            // 出しかけた字幕は、つなぐ前の姿に戻すか、取り下げる
            if let Some(o) = half { self.say(match &head { Some(c) if !c.ev.out.is_empty() => c.ev.clone(), _ => Ev { state: "gone".into(), ..o } }) } *line = head; return Ok(())
        }; let fin = Instant::now(); let open = lang::unfinished(&e.text, &self.lang) || !lang::known(&self.lang) && short.load(SeqCst);
        e.state = if open { "open" } else { "done" }.into(); self.say(e.clone()); { *line = Some(Chain { open, text: e.text.clone(), ev: e.clone(), prev: prev.clone(), n: head.as_ref().map_or(1, |c| c.n + 1), at: Instant::now() }) } drop(line);
        if self.keep { ear::save(&self.dir.join(format!("{at}.wav")), &x)? } // 録音を調べるときだけ声を残す
        // 二つ目の耳と、否定か数字が食い違ったときだけ「もしかすると」を出す。続きを待っている文と、もう次の声が来ているときは調べない
        let alt = match alt { Some(a) => a, None if open || self.waiting.load(SeqCst) > 0 => String::new(), None => self.second(&x) }; let whole = head.as_ref().map_or(alt.clone(), |c| lang::join(&c.text, &alt, &self.lang)); let k = !open && !alt.is_empty() && self.kisoku.read().unwrap().differs(&bit, &alt, lang::rule(&self.lang));
        let m = if open { None } else if k { let (p, o, _) = self.convert(true, &whole, &self.lang, &e.to, &prev, &e.out, None)?; Some((p.plain, o)) } else if let Some(s) = &p.maybe_subject { Some((s.clone(), self.mt.ask(self.mt.prompt(s, &p.terms, &self.lang, &e.to, &ctx(&prev), &self.topic.read().unwrap()), &e.out, None)?)) } else { None };
        if m.as_ref().is_some_and(|m| m.0 != e.plain && m.1 != e.out) { e.maybe = m; e.state = "maybe".into(); self.say(e.clone()) }
        if !open && p.fixed.is_none() && brief(&e.plain, &self.lang) { let mut g = self.past.lock().unwrap(); g.retain(|x| x.id != e.id); g.push_back(Past { id: e.id.clone(), text: e.text.clone(), plain: e.plain.clone(), terms: p.terms.clone(), to: e.to.clone(), prev: prev.clone(), out: e.out.clone(), last: String::new(), gain: 0. }); while g.len() > LOOK.0 { g.pop_front(); } } if !open { let _ = self.more.lock().unwrap().send(()); }
        #[cfg(target_os = "macos")] eprintln!("字幕 {} {}ms", e.lang, ms(made, end));
        self.put("turns.jsonl", &serde_json::json!({"id": e.id, "who": e.who, "lang": e.lang, "bit": bit, "open": open, "text": e.text, "plain": e.plain, "out": e.out, "maybe": e.maybe, "alt": alt, "fixes": p.fixes, "flags": p.flags, "terms": p.terms, "check": bad, "sec": x.len() as f32 / 16000., "parts": parts, "hear_ms": ms(heard, t0), "mt_ms": ms(made, heard), "first_ms": first.lock().unwrap().map_or(ms(made, end), |f| ms(f, end)), "draft_ms": ms(made, end), "shown_ms": ms(fin, end), "prev": prev.iter().map(|p| &p.2).collect::<Vec<_>>()})); Ok(())
    }
    fn second(&self, x: &[f32]) -> String { let Some(e) = &self.ear2 else { return String::new() }; let (a, say) = { let e = e.lock().unwrap(); let _g = self.gate.lock(); e.told(x) };
        // 設定と違う言葉が、長めの声で3回続いたら、画面で知らせる
        if x.len() > 32000 { let say = match say.as_str() { "zh" => "zh-hans", s => s }; let mut o = self.other.lock().unwrap(); *o = if say == self.lang || lang::find(say).is_none_or(|x| x.ear.is_empty()) { Default::default() } else if o.0 == say { (say.into(), o.1 + 1) } else { (say.into(), 1) }; }
         if self.lang == "ja" { ear::tidy(&a) } else { a } }
    /// 声を、話した速さのまま聞かせる
    pub fn play(&self, x: &[f32]) { let tx = self.feed.lock().unwrap().clone(); let t = Instant::now(); let quiet = vec![0f32; 24000]; for (i, c) in x.chunks(512).chain(quiet.chunks(512)).enumerate() { std::thread::sleep((Duration::from_micros((i as u64 + 1) * 32000)).saturating_sub(t.elapsed())); let _ = tx.send(c.to_vec()); } while self.busy.load(SeqCst) > 0 { std::thread::sleep(Duration::from_millis(30)) } }
}
fn lost(l: &str) -> &'static str { if l == "ja" { "（訳せませんでした）" } else { "(could not translate)" } }
/// 相手から届いた文で規則の側が落ちても、字幕を止めない
fn calm<T>(f: impl FnOnce() -> T) -> T where T: Calm { std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| T::none()) }
trait Calm { fn none() -> Self; }
impl<T> Calm for Option<T> { fn none() -> Self { None } }
impl<T> Calm for Result<T> { fn none() -> Self { Err(anyhow::anyhow!("規則が途中で止まりました")) } }
fn miss(l: &str) -> &'static str { if l == "ja" { "（聞き取れませんでした）" } else { "(not heard)" } }
/// いま声が出ているか。息継ぎに入りかけなら、先の聞き取りは始めずに区切りを待つ
fn loud(b: &[f32], n: usize) -> bool { let e = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32; let n = n.min(b.len()); e(&b[n.saturating_sub(1600)..n]) > 0.1 * e(&b[n.saturating_sub(16000)..n]) }
fn ctx(p: &[(bool, String, String)]) -> Vec<String> { p.iter().map(|(me, w, t)| if *me { format!("(same speaker) {t}") } else { format!("{w}: {t}") }).collect() }

