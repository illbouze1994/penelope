//! 知り合いの記録。2人の機器だけが持つ「2人の印」で、次に会ったときに同じ相手だと確かめる。
//! 世界共通のIDは作らない。印は相手ごとに別なので、ほかの人が見ても、だれとだれが知り合いかは分からない。
//! 確かめられるのは「前に会った、あの機器だ」まで。それを本人が持っているかは、人が確かめる。
use crate::{app::now, names::Pair};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as B};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::{Path, PathBuf}};

/// Hello に入れる、できることの版。0 は、印を知らない 1.0.0
pub const CAN: u8 = 1;
/// 接続ごとの値を取り出すときの名前
pub const ONCE: &[u8] = b"penelope pair v1";
/// いつも同じ数だけ送り、知り合いの数を隠す
const TAGS: usize = 256;
/// 相手ごとに残す言葉の数と、その場で使う数
const KEEP: usize = 300;
const USE: usize = 100;
/// 知り合いの記録を置くファイル
const FILE: &str = "知り合い.json";
pub type Key = [u8; 32];

/// 当てられない、新しい値
pub fn fresh() -> Key { let mut k = [0; 32]; getrandom::fill(&mut k).expect("OSから乱数を取れません"); k }
pub fn text(k: &Key) -> String { B.encode(k) }
pub fn key(s: &str) -> Option<Key> { B.decode(s).ok()?.try_into().ok() }
/// 両方が出した値から、2人の印を作る。どちらの機器で計算しても同じになる
pub fn bond(a: (&str, &Key), b: (&str, &Key)) -> Key {
    let (a, b) = if a.0 < b.0 { (a, b) } else { (b, a) }; let mut o = [0; 32];
    Hkdf::<Sha256>::new(None, &[&a.1[..], &b.1[..]].concat()).expand(format!("penelope pair v1|{}|{}", a.0, b.0).as_bytes(), &mut o).expect("32バイトは作れる長さ"); o
}
/// 印を持っていることを、印を見せずに示す値。接続と向きが違えば別の値になるので、写して使い回せない
fn tag(k: &Key, once: &Key, from: &str, to: &str) -> String {
    let mut m = Hmac::<Sha256>::new_from_slice(k).expect("鍵の長さは自由"); m.update(once); m.update(format!("|{from}|{to}").as_bytes()); B.encode(&m.finalize().into_bytes()[..16])
}

/// 2人の間で使われた用語と訳の組。英語、日本語、出た回数、最後に出た時刻（秒）
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)] pub struct Word { pub e: String, pub j: String, pub n: u32, pub at: u64 }
/// 相手の機器。いまは1台だけで、番号は空。機器を足せるようにしたとき、ここに増やす
#[derive(Serialize, Deserialize, Clone, Default)] #[serde(default)] pub struct Dev { no: String, /** この機器が使った、つなぐ鍵 */ ends: Vec<String> }
#[derive(Serialize, Deserialize, Clone, Default)] #[serde(default)]
pub struct Friend {
    /// このPCの中だけの番号
    pub id: String, /** はじめに名乗った名前 */ pub name: String, /** 2人の印。1.0.0の相手なら空 */ key: String, /** 作ったあとの別の接続で、印が合ったことがある */ met: bool, /** 番号を比べた */ pub sure: bool,
    pub born: u64, pub last: u64, devs: Vec<Dev>, pub words: Vec<Word>, /** 消した言葉。相手から届いても戻さない */ cut: Vec<Pair>, /** 機器をなくして代わった、新しいほうの番号 */ pub was: String,
}
impl Friend {
    fn end(&self, e: &str) -> bool { self.devs.iter().any(|d| d.ends.iter().any(|x| x == e)) }
    fn seen(&mut self, e: &str) { self.last = now() / 1_000_000; if !self.end(e) { if self.devs.is_empty() { self.devs.push(Dev::default()) } let v = &mut self.devs[0].ends; v.push(e.into()); if v.len() > 20 { v.remove(0); } } }
    pub fn ends(&self) -> impl Iterator<Item = &String> { self.devs.iter().flat_map(|d| &d.ends) }
    /// 数えるたびに並びが変わると用語表を作り直すことになるので、覚えた順のまま、よく出るものを選ぶ
    fn pick(&self) -> Vec<Pair> { let mut n: Vec<(u32, u64)> = self.words.iter().map(|w| (w.n, w.at)).collect(); n.sort_by(|a, b| b.cmp(a)); let low = n.get(USE - 1).copied().unwrap_or((0, 0)); self.words.iter().filter(|w| (w.n, w.at) >= low).take(USE).map(|w| (w.e.clone(), w.j.clone())).collect() }
    fn add(&mut self, w: &Word) -> bool {
        if self.cut.iter().any(|c| c.0 == w.e && c.1 == w.j) { return false }
        // 2人とも同じ会話を聞いて数えているので、足さずに大きいほうを取る
        if let Some(o) = self.words.iter_mut().find(|o| o.e == w.e && o.j == w.j) { let (n, at) = (o.n.max(w.n), o.at.max(w.at)); let new = (n, at) != (o.n, o.at); (o.n, o.at) = (n, at); return new }
        if self.words.len() >= KEEP { let (i, low) = self.words.iter().enumerate().map(|(i, o)| (i, (o.n, o.at))).min_by_key(|x| x.1).unwrap(); if low >= (w.n, w.at) { return false } self.words.remove(i); }
        self.words.push(w.clone()); true
    }
}
/// 名前の見比べ。大文字と小文字、前後と間の空白の違いは見ない
fn plain(n: &str) -> String { n.split_whitespace().collect::<String>().to_lowercase() }
/// 相手から届いた言葉のうち、用語表に入れられる形のもの
fn good(w: &Word) -> bool { [&w.e, &w.j].iter().all(|s| !s.trim().is_empty() && s.chars().count() <= 60 && !s.chars().any(|c| c.is_control() || "=<>".contains(c))) }

/// 知り合い全員
#[derive(Default)] pub struct People { file: PathBuf, pub list: Vec<Friend>, /** このアプリを開いた時刻。これより前からの知り合いなら「前と同じ」 */ open: u64, /** 前の記録をまだ読めていない。読めるまでは、上に書かない */ blind: bool, /** 書けずに残っている変更がある */ late: bool }
impl People {
    /// Windowsでは、ほかのソフトがファイルをつかんでいる間、読むことも置き換えることもできない。少し待って、やり直す
    pub fn load(dir: &Path) -> Self {
        let mut p = Self { file: dir.join(FILE), open: now() / 1_000_000, blind: true, ..Default::default() }; for i in 0..5 { if i > 0 { std::thread::sleep(std::time::Duration::from_millis(200)) } if p.look() { break } } p
    }
    /// 前の記録を読み、いまの分の前に足す。無いのか、読めないのかを分ける。読めないのを「いない」とみなすと、次に書くときに消してしまう
    fn look(&mut self) -> bool {
        let old: Vec<Friend> = match std::fs::read(&self.file) { Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![], Err(e) => { eprintln!("知り合いの記録をまだ読めません: {e}"); return false }
            Ok(b) => match serde_json::from_slice(&b) { Ok(v) => v, Err(e) => { eprintln!("知り合いの記録が壊れているので、別の名前で残します: {e}"); if let Err(e) = std::fs::rename(&self.file, self.file.with_file_name(format!("知り合い_{}.json", now()))) { eprintln!("別の名前にできません: {e}"); return false } vec![] } } };
        self.list.splice(0..0, old); self.blind = false; true
    }
    /// 印は鍵と同じなので、ほかの利用者には読めない形で書く
    fn save(&mut self) {
        if self.file.as_os_str().is_empty() { return } self.late = true; if self.blind && !self.look() { return } let q = self.file.with_extension("tmp"); let put = || -> std::io::Result<()> { use std::io::Write; let _ = std::fs::remove_file(&q); let mut o = std::fs::OpenOptions::new(); o.write(true).create_new(true); #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; o.mode(0o600); } let mut f = o.open(&q)?; f.write_all(&serde_json::to_vec_pretty(&self.list)?)?; f.sync_all()?; drop(f); std::fs::rename(&q, &self.file) };
        match put() { Ok(()) => self.late = false, Err(e) => eprintln!("知り合いの記録を書けません。あとでやり直します: {e}") }
    }
    /// 読めなかった記録と、書けなかった変更を、やり直す。1秒ごとと、アプリを終えるときに呼ぶ
    pub fn again(&mut self) { if self.late { self.save() } else if self.blind { self.look(); } }
    /// 記録を読めないか、書けないままか
    pub fn stuck(&self) -> (bool, bool) { (self.blind, self.late) }
    pub fn get(&self, id: &str) -> Option<&Friend> { self.list.iter().find(|f| f.id == id) }
    fn at(&mut self, id: &str) -> Option<&mut Friend> { self.list.iter_mut().find(|f| f.id == id) }
    /// 前の回からの知り合いか
    pub fn old(&self, f: &Friend) -> bool { f.born < self.open }
    /// 接続のはじめに送る値。足りない分は乱数で埋め、並べ替えて、どれが本物か分からなくする
    pub fn tags(&self, once: &Key, me: &str, to: &str) -> Vec<String> {
        let mut f: Vec<&Friend> = self.list.iter().filter(|f| !f.key.is_empty()).collect(); f.sort_by_key(|f| std::cmp::Reverse(f.last)); let mut v: Vec<String> = f.iter().take(TAGS).filter_map(|f| Some(tag(&key(&f.key)?, once, me, to))).collect();
        while v.len() < TAGS { v.push(B.encode(&fresh()[..16])) } v.sort(); v
    }
    /// 届いた値に合う印を持つ知り合い
    pub fn find(&mut self, tags: &[String], once: &Key, from: &str, me: &str) -> Option<String> {
        let v: HashSet<&str> = tags.iter().take(TAGS).map(String::as_str).collect(); let f = self.list.iter_mut().find(|f| key(&f.key).is_some_and(|k| v.contains(tag(&k, once, from, me).as_str())))?;
        f.met = true; f.seen(from); let id = f.id.clone(); self.save(); Some(id)
    }
    /// 印を知らない 1.0.0 の相手を、つなぐ鍵で見分ける。はじめてなら、用語を残すために加える
    pub fn known(&mut self, end: &str) -> Option<String> { let i = self.list.iter().position(|f| f.end(end) && f.was.is_empty()).or_else(|| self.list.iter().position(|f| f.end(end)))?; let f = &mut self.list[i]; f.seen(end); let id = f.id.clone(); self.save(); Some(id) }
    fn new(&mut self, name: &str, key: String, end: &str) -> String { let mut f = Friend { id: text(&fresh())[..12].into(), name: name.into(), key, born: now() / 1_000_000, ..Default::default() }; f.seen(end); let id = f.id.clone(); self.list.push(f); self.save(); id }
    pub fn plain(&mut self, name: &str, end: &str) -> String { self.known(end).unwrap_or_else(|| self.new(name, String::new(), end)) }
    /// 新しい印を残す。1.0.0 だった相手か、前に作りかけた相手なら、その人に付ける。
    /// 一度でも印が合ったことのある相手には付けない。つなぐ鍵だけを見て、2人の言葉を渡すことになるため
    pub fn bond(&mut self, k: &Key, name: &str, end: &str) -> String {
        let k = text(k); if let Some(f) = self.list.iter().find(|f| f.key == k) { return f.id.clone() }
        if let Some(f) = self.list.iter_mut().find(|f| f.end(end) && !f.met && f.was.is_empty()) { f.key = k; f.sure = false; f.seen(end); let id = f.id.clone(); self.save(); return id } self.new(name, k, end)
    }
    /// 同じ名前の、別の知り合い
    pub fn like(&self, name: &str, id: &str) -> Option<&Friend> { let n = plain(name); self.list.iter().find(|f| f.id != id && f.was.is_empty() && plain(&f.name) == n) }
    /// 用語が会話に出た。その場にいる知り合いの記録に数える
    pub fn said<'a>(&mut self, who: impl Iterator<Item = &'a String>, v: &[Pair]) {
        let at = now() / 1_000_000; let mut new = false; for id in who { let Some(f) = self.at(id).filter(|f| f.was.is_empty()) else { continue }; for p in v { let n = f.words.iter().find(|w| w.e == p.0 && w.j == p.1).map_or(0, |w| w.n); let w = Word { e: p.0.clone(), j: p.1.clone(), n: n.saturating_add(1), at }; if good(&w) { new |= f.add(&w) } } } if new { self.save() }
    }
    /// 相手の手元にある2人の言葉を足し合わせる
    pub fn merge(&mut self, id: &str, v: &[Word]) -> bool { let top = now() / 1_000_000 + 86400; let Some(f) = self.at(id).filter(|f| f.was.is_empty()) else { return false }; let mut new = false; for w in v.iter().take(KEEP).filter(|w| good(w) && w.at < top && w.n < 1_000_000) { new |= f.add(w) } if new { self.save() } new }
    /// いま一緒にいる人との言葉
    pub fn words<'a>(&self, who: impl Iterator<Item = &'a String>) -> Vec<Vec<Pair>> { who.filter_map(|id| self.get(id)).filter(|f| f.was.is_empty()).map(Friend::pick).collect() }
    pub fn unword(&mut self, id: &str, e: &str, j: &str) { if let Some(f) = self.at(id) { f.words.retain(|w| w.e != e || w.j != j); f.cut.push((e.into(), j.into())); if f.cut.len() > KEEP { f.cut.remove(0); } self.save() } }
    pub fn sure(&mut self, id: &str) { if let Some(f) = self.at(id) { f.sure = true; self.save() } }
    pub fn forget(&mut self, id: &str) { self.list.retain(|f| f.id != id); for f in &mut self.list { if f.was == id { f.was.clear() } } self.save() }
    /// 番号が合わなかった。印を捨て、言葉だけを残す。次に会ったときは「はじめて」になる
    pub fn doubt(&mut self, id: &str) { if let Some(f) = self.at(id) { f.key.clear(); f.devs.clear(); (f.met, f.sure) = (true, false); self.save() } }
    /// 「この人は前のBen」。番号を比べた相手にだけ、前の言葉を渡す
    pub fn claim(&mut self, id: &str, old: &str) -> bool {
        if id == old || !self.get(id).is_some_and(|f| f.sure && f.was.is_empty() && !f.key.is_empty()) { return false } let Some(o) = self.get(old).filter(|o| o.was.is_empty()).cloned() else { return false };
        let f = self.at(id).unwrap(); f.name = o.name; f.cut.extend(o.cut); for w in &o.words { f.add(w); } let o = self.at(old).unwrap(); o.was = id.into(); self.save(); true
    }
    /// 「前からの機器のほうが本物」。代わった相手を外して、前のほうに戻す
    pub fn real(&mut self, old: &str) -> Option<String> { let new = std::mem::take(&mut self.at(old)?.was); if new.is_empty() { return None } if let Some(n) = self.at(&new) { n.was = old.into() } self.save(); Some(new) }
}

/// 6桁の番号を比べるために送り合う値
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)] #[serde(default)] pub struct Num { /** 始めた側の、中身のハッシュ */ lock: String, /** 受けた側が、どのハッシュへの答えか */ of: String, /** 受けた側の値 */ back: String, /** 始めた側が、答えを見たあとで明かす中身 */ open: String }
/// 番号を比べる途中の様子。始めた側が先に中身のハッシュを出すので、割り込む側は、答えを見てから番号を合わせられない（ZRTP や Matrix と同じ考え方）。
/// 答えるのは、ボタンを1回押すごとに1回だけ。押さないうちに何度も試されることがない
#[derive(Clone, Default)] pub struct Match { want: bool, key: Option<Key>, mine: Num, spent: String, theirs: Num, /** 画面に出す番号 */ pub show: Option<u32>, pub bad: bool, /** この接続で比べて、同じだった */ pub same: bool }
fn lock(k: &Key, a: &str, b: &str) -> String { B.encode(Sha256::digest([b"penelope lock v1|", a.as_bytes(), b"|", b.as_bytes(), b"|", &k[..]].concat())) }
/// 始めた側 a と、受けた側 b
fn digits(a: (&str, &Key), b: (&str, &Key)) -> u32 { let h = Sha256::digest([b"penelope number v1|", a.0.as_bytes(), b"|", b.0.as_bytes(), b"|", &a.1[..], &b.1[..]].concat()); (u64::from_be_bytes(h[..8].try_into().unwrap()) % 1_000_000) as u32 }
impl Match {
    pub fn say(&self) -> Num { self.mine.clone() }
    /// 相手が始めていて、こちらのボタンを待っている
    pub fn asked(&self) -> bool { self.show.is_none() && !self.want && self.key.is_none() && !self.theirs.lock.is_empty() && self.theirs.lock != self.spent }
    /// こちらが押して、相手を待っている
    pub fn waits(&self) -> bool { self.show.is_none() && (self.want || self.key.is_some()) }
    pub fn press(&mut self, me: &str, you: &str) { (self.show, self.bad, self.key) = (None, false, None); self.mine.lock.clear(); self.mine.open.clear(); self.want = true; self.step(me, you); if self.want { let k = fresh(); self.want = false; self.mine = Num { lock: lock(&k, me, you), ..Default::default() }; self.key = Some(k) } }
    pub fn hear(&mut self, n: &Num, me: &str, you: &str) { self.theirs = n.clone(); self.step(me, you) }
    /// 見比べ終わった
    pub fn end(&mut self) { (self.show, self.key, self.want, self.bad) = (None, None, false, false) }
    fn step(&mut self, me: &str, you: &str) {
        let t = self.theirs.clone(); let start = self.key.is_some() && !self.mine.lock.is_empty();
        // 2人が同時に始めたら、鍵の字の並びで先になる側が始めた側になる
        if !t.lock.is_empty() && t.lock != self.spent && (self.want || start && you < me && self.mine.open.is_empty()) { let k = fresh(); self.spent = t.lock.clone(); self.mine = Num { of: t.lock.clone(), back: text(&k), ..Default::default() }; (self.key, self.want) = (Some(k), false); }
        let Some(k) = self.key else { return };
        if !self.mine.lock.is_empty() { if t.of == self.mine.lock && self.mine.open.is_empty() && let Some(b) = key(&t.back) { self.mine.open = text(&k); self.show = Some(digits((me, &k), (you, &b))); self.key = None } }
        else if t.lock != self.mine.of { self.end(); self.bad = true } // 答えたあとで、相手が中身を差し替えた
        else if let Some(a) = key(&t.open) { self.key = None; if lock(&a, you, me) == t.lock { self.show = Some(digits((you, &a), (me, &k))) } else { self.bad = true } }
    }
}

/// 1.1.0どうしで送り合う様子。変わるたびに丸ごと送る。接続が2本あっても、run と v で新しいほうが分かる
#[derive(Serialize, Deserialize, Clone, Default, PartialEq)] #[serde(default)] pub struct Say { pub run: u64, pub v: u64, /** 印のもとになる値 */ pub share: String, pub num: Num, pub words: Vec<Word> }

#[cfg(test)]
mod tests {
    use super::*;
    fn w(e: &str, j: &str, n: u32) -> Word { Word { e: e.into(), j: j.into(), n, at: 1 } }
    fn both() -> (People, People, Key, String, String) { let (mut a, mut b) = (People::default(), People::default()); let (x, y) = (fresh(), fresh()); let k = bond(("A", &x), ("B", &y)); assert_eq!(k, bond(("B", &y), ("A", &x))); let (f, g) = (a.bond(&k, "Ben", "B"), b.bond(&k, "Aki", "A")); (a, b, k, f, g) }
    #[test] fn same_person_is_found_with_new_link_keys() { let (mut a, b, _, f, _) = both(); let once = fresh(); assert_eq!(a.find(&b.tags(&once, "B9", "A9"), &once, "B9", "A9"), Some(f)) }
    #[test] fn tags_cannot_be_reused() {
        let (mut a, b, ..) = both(); let (once, next) = (fresh(), fresh()); let t = b.tags(&once, "B", "A");
        assert_eq!(a.find(&t, &next, "B", "A"), None, "別の接続"); assert_eq!(a.find(&t, &once, "M", "A"), None, "別の機器"); let own = a.tags(&once, "A", "B"); assert_eq!(a.find(&own, &once, "B", "A"), None, "送り返し");
    }
    #[test] fn strangers_learn_nothing() { let (a, _, ..) = both(); let once = fresh(); let mut c = People::default(); c.bond(&fresh(), "Ben", "B"); let t = a.tags(&once, "A", "C"); assert_eq!((t.len(), People::default().tags(&once, "A", "C").len()), (TAGS, TAGS)); assert_eq!(c.find(&t, &once, "A", "C"), None); assert!(t.iter().all(|x| x.len() == 22)) }
    #[test] fn a_name_or_a_link_key_does_not_open_the_words() {
        let (mut a, b, _, f, _) = both(); a.merge(&f, &[w("natality", "出生性", 3)]); let once = fresh(); a.find(&b.tags(&once, "B", "A"), &once, "B", "A");
        let n = a.bond(&fresh(), "Ben", "B"); assert_ne!(n, f); assert!(a.get(&n).unwrap().words.is_empty()); assert_eq!(a.like("ben ", &n).map(|x| x.id.clone()), Some(f))
    }
    #[test] fn half_made_marks_are_repaired() { let mut a = People::default(); let f = a.plain("Ben", "B"); a.said([f.clone()].iter(), &[("thinking".into(), "思考".into())]); assert_eq!(a.bond(&fresh(), "Ben", "B"), f); assert_eq!(a.bond(&fresh(), "Ben", "B"), f); assert_eq!(a.list.len(), 1); assert_eq!(a.list[0].words.len(), 1) }
    #[test] fn words_stay_between_two() {
        let mut a = People::default(); let (b, c) = (a.bond(&fresh(), "Ben", "B"), a.bond(&fresh(), "Carol", "C")); a.said([b.clone()].iter(), &[("natality".into(), "出生性".into())]);
        assert_eq!(a.words([b.clone()].iter()).concat().len(), 1); assert!(a.words([c.clone()].iter()).concat().is_empty()); assert!(a.get(&c).unwrap().words.is_empty())
    }
    #[test] fn merging_settles_and_removed_words_stay_away() {
        let mut a = People::default(); let b = a.bond(&fresh(), "Ben", "B"); assert!(a.merge(&b, &[w("a", "あ", 2), w("b<", "い", 1), w("", "う", 1)])); assert!(!a.merge(&b, &[w("a", "あ", 2)])); assert_eq!(a.get(&b).unwrap().words.len(), 1);
        a.unword(&b, "a", "あ"); assert!(!a.merge(&b, &[w("a", "あ", 9)])); assert!(a.get(&b).unwrap().words.is_empty());
        for i in 0..KEEP as u32 + 50 { a.merge(&b, &[w(&format!("w{i}"), "x", i + 1)]); } let f = a.get(&b).unwrap(); assert_eq!((f.words.len(), f.pick().len()), (KEEP, USE)); assert!(f.pick().contains(&("w349".into(), "x".into())))
    }
    #[test] fn coming_back_after_losing_everything() {
        let (mut a, b, _, old, _) = both(); a.merge(&old, &[w("natality", "出生性", 3)]); let new = a.bond(&fresh(), "Ben?", "N");
        assert!(!a.claim(&new, &old), "番号を比べる前"); assert!(a.get(&new).unwrap().words.is_empty()); a.sure(&new); assert!(a.claim(&new, &old)); assert_eq!((a.get(&new).unwrap().words.len(), a.get(&new).unwrap().name.as_str()), (1, "Ben"));
        // 前の機器が現れても、言葉は渡さない。人が選び直せる
        let once = fresh(); let f = a.find(&b.tags(&once, "B", "A"), &once, "B", "A").unwrap(); assert_eq!(a.get(&f).unwrap().was, new); assert!(a.words([f.clone()].iter()).is_empty()); assert!(!a.merge(&f, &[w("x", "y", 1)]));
        assert_eq!(a.real(&old), Some(new.clone())); assert!(a.get(&old).unwrap().was.is_empty()); assert!(a.words([new].iter()).is_empty())
    }
    #[test] fn a_failed_number_drops_the_mark() { let (mut a, b, _, f, _) = both(); a.sure(&f); a.doubt(&f); let once = fresh(); assert_eq!(a.find(&b.tags(&once, "B", "A"), &once, "B", "A"), None); assert_ne!(a.bond(&fresh(), "Ben", "B"), f) }
    #[test] fn forgetting_leaves_nothing() { let (mut a, b, _, f, _) = both(); a.forget(&f); let once = fresh(); assert!(a.list.is_empty()); assert_eq!(a.find(&b.tags(&once, "B", "A"), &once, "B", "A"), None) }
    #[test] fn the_file_survives_and_is_private() {
        let d = std::env::temp_dir().join(format!("pp{}", std::process::id())); std::fs::create_dir_all(&d).unwrap(); let mut a = People::load(&d); let f = a.bond(&fresh(), "Ben", "B"); a.merge(&f, &[w("a", "あ", 1)]); let b = People::load(&d); assert_eq!(b.get(&f).unwrap().words, a.get(&f).unwrap().words);
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; assert_eq!(std::fs::metadata(d.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600) }
        std::fs::write(d.join(FILE), "{壊れた").unwrap(); assert!(People::load(&d).list.is_empty()); assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "壊れた記録も消さずに残す"); let _ = std::fs::remove_dir_all(&d);
    }
    /// ほかのソフトがファイルをつかんでいる間の代わりに、同じ名前のフォルダを置いて、読めず、書けないようにする
    #[test] fn a_locked_file_is_not_overwritten() {
        let d = std::env::temp_dir().join(format!("pl{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); let (f, away) = (d.join(FILE), d.join("away")); let mut a = People::load(&d); assert_eq!(a.stuck(), (false, false)); let ben = a.bond(&fresh(), "Ben", "B"); a.merge(&ben, &[w("a", "あ", 1)]);
        let block = || { std::fs::create_dir(&f).unwrap(); std::fs::write(f.join("x"), "").unwrap() };
        // 開くときに読めない。その間に会った人がいても、前の記録の上には書かず、読めるようになったら合わせる
        std::fs::rename(&f, &away).unwrap(); block(); let mut b = People::load(&d); assert!(b.stuck().0); let carol = b.bond(&fresh(), "Carol", "C"); assert_eq!(b.stuck(), (true, true)); assert!(f.is_dir()); b.again(); assert_eq!(b.stuck(), (true, true));
        std::fs::remove_dir_all(&f).unwrap(); std::fs::rename(&away, &f).unwrap(); b.again(); assert_eq!(b.stuck(), (false, false)); let c = People::load(&d); assert_eq!(c.list.len(), 2); assert_eq!(c.get(&ben).unwrap().words.len(), 1); assert!(c.get(&carol).is_some());
        // 書けない。変更は手元に残り、書けるようになったら書く
        std::fs::remove_file(&f).unwrap(); block(); b.merge(&carol, &[w("b", "い", 1)]); assert_eq!(b.stuck(), (false, true)); std::fs::remove_dir_all(&f).unwrap(); b.again(); assert_eq!(b.stuck(), (false, false)); assert_eq!(People::load(&d).get(&carol).unwrap().words.len(), 1); let _ = std::fs::remove_dir_all(&d);
    }
    /// Windowsで、ほかのソフトが本当にファイルをつかんでいる間。0 は読むことも、1 は置き換えることもできない
    #[cfg(windows)] #[test] fn a_file_held_by_another_program_is_not_overwritten() {
        use std::os::windows::fs::OpenOptionsExt; let d = std::env::temp_dir().join(format!("pw{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); let f = d.join(FILE); let hold = |n| std::fs::OpenOptions::new().read(true).share_mode(n).open(&f).unwrap(); let mut a = People::load(&d); let ben = a.bond(&fresh(), "Ben", "B"); a.merge(&ben, &[w("a", "あ", 1)]);
        let h = hold(0); assert_eq!(std::fs::read(&f).unwrap_err().raw_os_error(), Some(32)); let mut b = People::load(&d); assert!(b.stuck().0); let carol = b.bond(&fresh(), "Carol", "C"); assert_eq!(b.stuck(), (true, true)); drop(h); b.again(); assert_eq!(b.stuck(), (false, false)); assert_eq!(People::load(&d).list.len(), 2);
        let h = hold(1); b.merge(&carol, &[w("b", "い", 1)]); assert_eq!(b.stuck(), (false, true)); assert!(People::load(&d).get(&carol).unwrap().words.is_empty()); drop(h); b.again(); assert_eq!(b.stuck(), (false, false)); let c = People::load(&d); assert_eq!((c.get(&ben).unwrap().words.len(), c.get(&carol).unwrap().words.len()), (1, 1)); let _ = std::fs::remove_dir_all(&d);
    }
    /// 送り合いが落ち着くまで進める
    fn run(a: &mut Match, b: &mut Match) { for _ in 0..4 { let (x, y) = (a.say(), b.say()); a.hear(&y, "A", "B"); b.hear(&x, "B", "A") } }
    #[test] fn numbers_agree() {
        for order in 0..3 { let (mut a, mut b) = (Match::default(), Match::default());
            for _ in 0..3 { match order { 0 => { a.press("A", "B"); run(&mut a, &mut b); assert!(b.asked() && a.waits() && a.show.is_none()); b.press("B", "A") } 1 => { b.press("B", "A"); run(&mut a, &mut b); assert!(a.asked()); a.press("A", "B") } _ => { a.press("A", "B"); b.press("B", "A") } } run(&mut a, &mut b); assert!(a.show.is_some(), "{order}"); assert_eq!(a.show, b.show); a.end(); run(&mut a, &mut b); assert!(b.show.is_some(), "片方が押し終えても残る"); b.end(); run(&mut a, &mut b); assert!(!a.asked() && !b.asked() && !a.waits() && !b.waits()) } }
    }
    #[test] fn a_man_in_the_middle_gets_one_guess() {
        // 間に入った M は、A とも B とも番号を出せるが、2つの番号はそろわない
        let mut same = 0; for _ in 0..200 { let (mut a, mut ma, mut mb, mut b) = (Match::default(), Match::default(), Match::default(), Match::default()); a.press("A", "M"); b.press("B", "M"); ma.press("M", "A"); mb.press("M", "B");
            for _ in 0..4 { let (x, y) = (a.say(), ma.say()); a.hear(&y, "A", "M"); ma.hear(&x, "M", "A"); let (x, y) = (b.say(), mb.say()); b.hear(&y, "B", "M"); mb.hear(&x, "M", "B") } same += (a.show.unwrap() == b.show.unwrap()) as u32 } assert!(same <= 1);
        // 答えをもらってから、中身を差し替えてやり直そうとしても、もう答えない
        let mut b = Match::default(); let k = fresh(); b.hear(&Num { lock: lock(&k, "M", "B"), ..Default::default() }, "B", "M"); assert!(b.asked() && b.say().back.is_empty(), "押すまで答えない"); b.press("B", "M"); let first = b.say().back; assert!(!first.is_empty());
        let k2 = fresh(); b.hear(&Num { lock: lock(&k2, "M", "B"), ..Default::default() }, "B", "M"); assert!(b.bad && b.show.is_none()); assert_eq!(b.say().back, first); b.hear(&Num { lock: lock(&k2, "M", "B"), open: text(&k2), ..Default::default() }, "B", "M"); assert!(b.show.is_none());
        // ハッシュと違う中身を明かしても、番号は出ない
        let mut b = Match::default(); b.hear(&Num { lock: lock(&k, "M", "B"), ..Default::default() }, "B", "M"); b.press("B", "M"); b.hear(&Num { lock: lock(&k, "M", "B"), open: text(&k2), ..Default::default() }, "B", "M"); assert!(b.bad && b.show.is_none());
    }
    #[test] fn names_are_compared_loosely() { let mut a = People::default(); a.plain("Ben Ito", "B"); assert!(a.like("ben  ito", "").is_some()); assert!(a.like("Benn", "").is_none()); }
}
