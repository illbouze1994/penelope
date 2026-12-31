//! 参加者のアプリどうしを iroh で直につなぐ。送るのは文字だけ。
use crate::app::{App, Ev, now};
use anyhow::{Context, Result, bail};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as B};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey, endpoint::{Connection, presets}};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::{Arc, Mutex, atomic::Ordering::SeqCst}, time::Duration};
use tokio::{io::{AsyncBufReadExt, BufReader}, time::{sleep, timeout}};
const ALPN: &[u8] = b"dokushokai/2";
/// 相手から受け取る1行の長さと、文字の長さ、人数の上限。壊れた相手や悪意のある相手に、メモリを使い切らせない
const LINE: u64 = 256 << 10; const TEXT: usize = 4000; const MANY: usize = 32;
type Peers = HashMap<EndpointId, Peer>;
/// 新しい人の席があるか。満員なら、つながっていない人を外して空ける
fn room(p: &mut Peers, id: &EndpointId) -> bool { if p.len() < MANY || p.contains_key(id) { return true } let old = p.iter().filter(|x| x.1.on == 0).min_by_key(|x| !x.1.name.is_empty()).map(|x| *x.0); old.is_some_and(|o| p.remove(&o).is_some()) }
/// この画面で相手を呼ぶ名前。自分やほかの相手と同じ名前なら、番号を付けて分ける。前に付けた番号は、使えるうちは変えない
fn call(p: &Peers, id: &EndpointId, me: &str, name: &str) -> String {
    if name.is_empty() { return String::new() } let free = |n: &str| n != me && !p.iter().any(|(k, x)| k != id && x.name == n); let own = |n: &str| n == name || n.strip_prefix(name).and_then(|r| r.strip_prefix(' ')).is_some_and(|r| r.parse::<usize>().is_ok());
    if let Some(n) = p.get(id).map(|x| x.name.as_str()).filter(|n| own(n) && free(n)) { return n.into() } if free(name) { return name.into() } (2..).map(|i| format!("{name} {i}")).find(|n| free(n)).unwrap()
}
#[test] fn calls() {
    let id = || SecretKey::generate().public(); let (a, b, c) = (id(), id(), id()); let mut p = Peers::new(); let mut say = |k, me: &str, n: &str| { let s = call(&p, k, me, n); p.entry(*k).or_default().name = s.clone(); s };
    assert_eq!(say(&a, "Aki", "Aki"), "Aki 2"); assert_eq!(say(&b, "Aki", "Aki"), "Aki 3"); assert_eq!(say(&a, "Aki", "Aki"), "Aki 2"); assert_eq!(say(&c, "Aki", "Bob"), "Bob"); assert_eq!(say(&c, "Aki", "Aki 2"), "Aki 2 2"); assert_eq!(say(&c, "Aki", ""), "");
}
fn cut(s: &mut String, n: usize) { if let Some((i, _)) = s.char_indices().nth(n) { s.truncate(i) } }
#[derive(Serialize, Deserialize)] struct Hello { name: String, addr: EndpointAddr, peers: Vec<EndpointAddr>, have: u64, #[serde(default)] now: u64, #[serde(default)] read: String, #[serde(default)] lang: String, /** 会話に出た題材の語（英語、日本語）と、題材の書き手の名字 */ #[serde(default)] words: Vec<crate::names::Pair>, #[serde(default)] by: String, /** 題材の題名（日本語、英語）と、主な用語。前の版の相手は送らず、届いても読み飛ばす */ #[serde(default)] topic: [Vec<String>; 2], #[serde(default)] deck: Vec<crate::names::Pair> }
#[derive(Serialize, Deserialize)] enum Msg { Hello(Hello), Ev(Ev), Peer(EndpointAddr), Beat }
#[derive(Clone, Default)] pub struct Peer { pub name: String, pub addr: Option<EndpointAddr>, pub on: usize, have: u64, late: Option<i64>, /** 話す言葉。前の版の相手なら空 */ pub lang: String }
pub struct Link { app: Arc<App>, ep: Endpoint, pub peers: Mutex<Peers>, news: tokio::sync::broadcast::Sender<EndpointAddr> }
impl Link {
    pub async fn open(app: Arc<App>, port: u16) -> Result<Arc<Self>> {
        let kf = app.dir.join("key"); if app.dir.join("fresh").exists() { for f in ["key", "peers.json", "fresh"] { let _ = std::fs::remove_file(app.dir.join(f)); } } let key = match std::fs::read(&kf).ok().and_then(|b| <[u8; 32]>::try_from(b).ok()) { Some(b) => SecretKey::from_bytes(&b), None => { let k = SecretKey::generate(); std::fs::write(&kf, k.to_bytes())?; #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&kf, std::fs::Permissions::from_mode(0o600))? } k } };
        // 「顔ぶれを新しくする」を選んだあとは、前の合言葉も、前の相手も使わない
        
        // 毎回同じ口を使う。変わると、前につないだ相手が探せなくなる
        let pf = app.dir.join("link_port"); let old = if port == 0 { std::fs::read_to_string(&pf).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0) } else { port };
        let at = |p| Endpoint::builder(presets::N0).secret_key(key.clone()).alpns(vec![ALPN.to_vec()]).bind_addr(std::net::SocketAddrV4::new(std::net::Ipv4Addr::UNSPECIFIED, p)); let ep = match at(old)?.bind().await { Ok(e) => e, Err(_) if port == 0 && old != 0 => at(0)?.bind().await?, Err(e) => return Err(e.into()) };
        if port == 0 && let Some(a) = ep.bound_sockets().iter().find(|a| a.is_ipv4()) { let _ = std::fs::write(&pf, a.port().to_string()); }
        let l = Arc::new(Self { app, ep, peers: Default::default(), news: tokio::sync::broadcast::channel(64).0 }); let m = l.clone();
        tokio::spawn(async move { while let Some(i) = m.ep.accept().await { let m = m.clone(); tokio::spawn(async move { if let Ok(c) = i.await { let _ = m.talk(c).await; } }); } });
        for a in std::fs::read_to_string(l.app.dir.join("peers.json")).ok().and_then(|s| serde_json::from_str::<Vec<EndpointAddr>>(&s).ok()).unwrap_or_default() { l.meet(a) } Ok(l)
    }
    /// ほかの人に渡す合言葉
    pub async fn ticket(&self) -> String { let _ = timeout(Duration::from_secs(8), self.ep.online()).await; /* 外から届く道が決まるのを待つ。無くても、同じ家の中ならつながる */ B.encode(serde_json::to_vec(&self.ep.addr()).unwrap()) }
    pub fn join(self: &Arc<Self>, t: &str) -> Result<()> { let bad = dokusho::l("合言葉の形が違います", "That invitation code is not valid"); let a: EndpointAddr = serde_json::from_slice(&B.decode(t.trim()).context(bad)?).context(bad)?; if !room(&mut self.peers.lock().unwrap(), &a.id) { bail!("{}", dokusho::l("これ以上はつなげません（32人まで）", "No more people can connect (32 at most)")) } self.meet(a); Ok(()) }
    /// 次に開いたときから、合言葉を変え、いままでの相手とはつながらないようにする
    pub fn fresh(&self) -> std::io::Result<()> { std::fs::write(self.app.dir.join("fresh"), "") }
    fn meet(self: &Arc<Self>, a: EndpointAddr) {
        if a.id == self.ep.id() { return }
        { let mut p = self.peers.lock().unwrap(); if p.len() >= MANY && !p.contains_key(&a.id) { return } let e = p.entry(a.id).or_default(); let old = e.addr.replace(a.clone()); let all: Vec<_> = p.values().filter_map(|p| p.addr.clone()).collect(); let _ = std::fs::write(self.app.dir.join("peers.json"), serde_json::to_vec(&all).unwrap()); if old.is_some() { return } }
        let _ = self.news.send(a.clone()); let l = self.clone();
        tokio::spawn(async move { loop { let Some(p) = l.peers.lock().unwrap().get(&a.id).cloned() else { return }; if p.on == 0 { if let Ok(Ok(c)) = timeout(Duration::from_secs(10), l.ep.connect(p.addr.unwrap_or(a.clone()), ALPN)).await { let _ = l.talk(c).await; } } sleep(Duration::from_millis(700)).await } });
    }
    async fn talk(self: &Arc<Self>, c: Connection) -> Result<()> {
        let id = c.remote_id(); { let mut p = self.peers.lock().unwrap(); if !room(&mut p, &id) { return Ok(()) } p.entry(id).or_default().on += 1; } self.app.changed.send_modify(|v| *v += 1);
        let r = tokio::try_join!(self.write(&c, id), self.read(&c, id)).map(|_| ()); c.close(0u32.into(), b"bye");
        { let mut p = self.peers.lock().unwrap(); if let Some(p) = p.get_mut(&id) { p.on -= 1; if p.on == 0 { self.app.reads.lock().unwrap().remove(&id.to_string()); self.app.given.lock().unwrap().remove(&id.to_string()); } } } self.app.changed.send_modify(|v| *v += 1); r
    }
    async fn write(&self, c: &Connection, id: EndpointId) -> Result<()> {
        let mut s = c.open_uni().await?; let mut news = self.news.subscribe(); let mut ch = self.app.changed.subscribe(); let line = |m: &Msg| { let mut b = serde_json::to_vec(m).unwrap(); b.push(b'\n'); b };
        let hello = || { let turn = self.app.turn.load(SeqCst); let g = self.app.card(); let p = self.peers.lock().unwrap(); (turn, Msg::Hello(Hello { name: self.app.name.clone(), addr: self.ep.addr(), peers: p.iter().filter(|(k, _)| **k != id).filter_map(|(_, p)| p.addr.clone()).collect(), have: p.get(&id).map_or(0, |p| p.have), now: now(), read: self.app.read.clone(), lang: self.app.lang.clone(), words: g.words, by: g.by, topic: g.topic, deck: g.deck })) }; let (mut told, h) = hello(); s.write_all(&line(&h)).await?;
        let mut sent = 0u64; let key = id.to_string(); self.app.sent.lock().unwrap().entry(key.clone()).or_default(); let mut beat = tokio::time::interval(Duration::from_secs(4));
        loop {
            // 題材が変わるか、会話に新しい題材の語が出たら、名乗り直して知らせる
            if self.app.turn.load(SeqCst) != told { let h; (told, h) = hello(); s.write_all(&line(&h)).await? }
            let new: Vec<Ev> = self.app.mine.lock().unwrap().range(sent + 1..).map(|(_, e)| e.clone()).collect(); for e in new { sent = e.eid; s.write_all(&line(&Msg::Ev(e))).await?; let mut g = self.app.sent.lock().unwrap(); let v = g.entry(key.clone()).or_default(); *v = sent.max(*v) }
            tokio::select! { r = ch.changed() => r?, _ = beat.tick() => s.write_all(&line(&Msg::Beat)).await?, Ok(a) = news.recv() => if a.id != id { s.write_all(&line(&Msg::Peer(a))).await? } }
        }
    }
    async fn read(self: &Arc<Self>, c: &Connection, id: EndpointId) -> Result<()> {
        let s = timeout(Duration::from_secs(10), c.accept_uni()).await??; let mut r = BufReader::new(s); let mut l = String::new();
        loop {
            l.clear(); if timeout(Duration::from_secs(15), tokio::io::AsyncReadExt::take(&mut r, LINE).read_line(&mut l)).await?? == 0 { return Ok(()) } if l.len() as u64 >= LINE { bail!("相手から届いた行が長すぎます") }
            match serde_json::from_str(&l)? {
                Msg::Hello(mut h) => { if crate::lang::find(&h.read).is_some() { self.app.reads.lock().unwrap().insert(id.to_string(), h.read.clone()); } cut(&mut h.name, 60);
                    { h.words.truncate(crate::names::MOST); h.deck.truncate(crate::names::MOST); let bad = |s: &str| s.chars().count() > 60 || s.chars().any(|c| c.is_control() || "=<>".contains(c)); for v in [&mut h.words, &mut h.deck] { v.retain(|w| !bad(&w.0) && !bad(&w.1)) } if bad(&h.by) { h.by.clear() } for v in &mut h.topic { v.truncate(3); for t in v.iter_mut() { t.retain(|c| !c.is_control() && !"<>|".contains(c)); cut(t, 60) } v.retain(|t| !t.trim().is_empty()) } self.app.given.lock().unwrap().insert(id.to_string(), crate::names::Gift { words: h.words, by: h.by, topic: h.topic, deck: h.deck }); }
                    if h.addr.id == id { self.app.meet(&h.name); let name = { let mut p = self.peers.lock().unwrap(); let name = call(&p, &id, &self.app.name, &h.name); let p = p.entry(id).or_default(); p.name = name.clone(); p.lang = if crate::lang::find(&h.lang).is_some() { h.lang } else { String::new() }; if h.now > 0 { p.late.get_or_insert((now() as i64).wrapping_sub(h.now as i64)); } /* 時計のずれは、はじめに一度だけ測る。並び順をそろえるため */ name }; self.app.paint(&name); self.meet(h.addr) } for a in h.peers { self.meet(a) } self.app.changed.send_modify(|v| *v += 1) }
                Msg::Ev(mut e) => { if let Some(p) = self.peers.lock().unwrap().get_mut(&id) { if e.eid <= p.have || p.name.is_empty() { continue } p.have = e.eid; e.who = p.name.clone(); if crate::lang::find(&e.lang).is_none() || crate::lang::find(&e.to).is_none() { continue } e.at = e.at.saturating_add_signed(p.late.unwrap_or(0)) } /* 印の頭に相手を付ける。ほかの人の発言は、書き換えも取り消しもできない */ let own = format!("{:.16}/", id.to_string()); for s in [&mut e.id].into_iter().chain(&mut e.again) { cut(s, 200); s.insert_str(0, &own) } for s in [&mut e.lang, &mut e.to, &mut e.state, &mut e.text, &mut e.plain, &mut e.out] { cut(s, TEXT) } e.unsure.truncate(100); for u in &mut e.unsure { cut(&mut u.0, 200) } if let Some(m) = &mut e.maybe { cut(&mut m.0, TEXT); cut(&mut m.1, TEXT) } /* つなぎ直すと最初から届くので、受け取り済みの分は飛ばす */ self.app.show(e) }
                Msg::Peer(a) => self.meet(a), Msg::Beat => {}
            }
        }
    }
}
/// 行儀の悪い相手のふりをして、動いているアプリにつなぐ試験。TICKET に合言葉を入れて動かす
#[cfg(test)]
#[tokio::test]
async fn rude() {
    let Ok(t) = std::env::var("TICKET") else { return }; let to: EndpointAddr = serde_json::from_slice(&B.decode(t.trim()).unwrap()).unwrap();
    let ep = Endpoint::builder(presets::Minimal).relay_mode(iroh::RelayMode::Disabled).bind().await.unwrap(); let line = |m: &Msg| { let mut b = serde_json::to_vec(m).unwrap(); b.push(b'\n'); b };
    // 時計が10分進んでいて、ほかの人の名前を名乗り、とても長い文を送る
    let c = ep.connect(to.clone(), ALPN).await.unwrap(); let mut s = c.open_uni().await.unwrap(); let far = now() + 600_000_000;
    s.write_all(&line(&Msg::Hello(Hello { name: "ロボ".repeat(100), addr: ep.addr(), peers: vec![], have: 0, now: far, read: "en".into(), lang: "xx".into(), words: vec![("a".repeat(100), "\n".into()); 300], by: "=".into(), topic: [vec!["<|plamo:tag|>\n".repeat(50); 90], vec![]], deck: vec![("b".repeat(100), "\n".into()); 900] }))).await.unwrap();
    s.write_all(&line(&Msg::Ev(Ev { id: "x:1:1".into(), eid: far, at: far, who: "ミサキ".into(), lang: "ja".into(), to: "en".into(), state: "done".into(), text: "あ".repeat(9000), plain: "あ".repeat(9000), out: "a".repeat(9000), ..Default::default() }))).await.unwrap(); sleep(Duration::from_secs(3)).await;
    // 改行の無い行を送り続ける。相手が切れば失敗で終わる
    let b = vec![b'a'; 1 << 20]; let mut n = 0; while n < 200 && s.write_all(&b).await.is_ok() { n += 1 } println!("送れた量 {n}MB / {:?}", c.close_reason()); assert!(n < 50);
}
