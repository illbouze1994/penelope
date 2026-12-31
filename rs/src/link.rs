//! 参加者のアプリどうしを iroh で直につなぐ。送るのは文字だけ。
use crate::app::{App, Ev, now};
use anyhow::{Context, Result, bail};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as B};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey, endpoint::{Connection, presets}};
use serde::{Deserialize, Serialize};
use crate::pair::{self, Match, Say};
use std::{collections::{HashMap, HashSet}, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering::SeqCst}}, time::Duration};
use tokio::{io::{AsyncBufReadExt, BufReader}, time::{sleep, timeout}};
const ALPN: &[u8] = b"dokushokai/2";
/// 相手から受け取る1行の長さと、文字の長さ、人数の上限。壊れた相手や悪意のある相手に、メモリを使い切らせない
const LINE: u64 = 256 << 10; const TEXT: usize = 4000; const MANY: usize = 32;
/// 「入れる」を待てる人数。知らない人が大勢つないできても、知っている人の席は減らない
const WAIT: usize = 8;
type Peers = HashMap<EndpointId, Peer>;
/// 新しい人の席があるか。満員なら、つながっていない人を外して空ける。「入れる」を待っている人は数えない
fn room(p: &mut Peers, id: &EndpointId) -> bool { if p.values().filter(|x| x.ok).count() < MANY || p.get(id).is_some_and(|x| x.ok) { return true } let old = p.iter().filter(|x| x.1.ok && x.1.on == 0).min_by_key(|x| !x.1.name.is_empty()).map(|x| *x.0); old.is_some_and(|o| p.remove(&o).is_some()) }
/// この画面で相手を呼ぶ名前。自分やほかの相手と同じ名前なら、番号を付けて分ける。前に付けた番号は、使えるうちは変えない
fn call(p: &Peers, id: &EndpointId, me: &str, name: &str) -> String {
    if name.is_empty() { return String::new() } let free = |n: &str| n != me && !p.iter().any(|(k, x)| k != id && x.name == n); let own = |n: &str| n == name || n.strip_prefix(name).and_then(|r| r.strip_prefix(' ')).is_some_and(|r| r.parse::<usize>().is_ok());
    if let Some(n) = p.get(id).map(|x| x.name.as_str()).filter(|n| own(n) && free(n)) { return n.into() } if free(name) { return name.into() } (2..).map(|i| format!("{name} {i}")).find(|n| free(n)).unwrap()
}
#[test] fn calls() {
    let id = || SecretKey::generate().public(); let (a, b, c) = (id(), id(), id()); let mut p = Peers::new(); let mut say = |k, me: &str, n: &str| { let s = call(&p, k, me, n); p.entry(*k).or_default().name = s.clone(); s };
    assert_eq!(say(&a, "Aki", "Aki"), "Aki 2"); assert_eq!(say(&b, "Aki", "Aki"), "Aki 3"); assert_eq!(say(&a, "Aki", "Aki"), "Aki 2"); assert_eq!(say(&c, "Aki", "Bob"), "Bob"); assert_eq!(say(&c, "Aki", "Aki 2"), "Aki 2 2"); assert_eq!(say(&c, "Aki", ""), "");
}
/// 「入れる」を待つ席があるか
fn seat(p: &Peers) -> bool { p.values().filter(|x| !x.ok).count() < WAIT }
fn cut(s: &mut String, n: usize) { if let Some((i, _)) = s.char_indices().nth(n) { s.truncate(i) } }
#[derive(Serialize, Deserialize)] struct Hello { name: String, addr: EndpointAddr, peers: Vec<EndpointAddr>, have: u64, #[serde(default)] now: u64, #[serde(default)] read: String, #[serde(default)] lang: String, /** 会話に出た題材の語（英語、日本語）と、題材の書き手の名字 */ #[serde(default)] words: Vec<crate::names::Pair>, #[serde(default)] by: String, /** 題材の題名（日本語、英語）と、主な用語。前の版の相手は送らず、届いても読み飛ばす */ #[serde(default)] topic: [Vec<String>; 2], #[serde(default)] deck: Vec<crate::names::Pair>, /** ここから下は1.1.0で足した。1.0.0の相手は読み飛ばす。できることの版 */ #[serde(default)] can: u8, /** 2人の印を持っていることを示す値。接続のはじめの一度だけ */ #[serde(default)] tags: Option<Vec<String>>, /** こちらの人が「入れる」を押すのを待っている */ #[serde(default)] wait: bool, /** 開くたびに変わる数。開き直した相手を、前の様子と混ぜない */ #[serde(default)] run: u64 }
/// Say は、印を知っている版の相手にだけ送る。1.0.0は、知らない種類が届くと接続を切る
#[derive(Serialize, Deserialize)] enum Msg { Hello(Hello), Ev(Ev), Peer(EndpointAddr), Beat, Say(Box<Say>) }
#[derive(Clone, Default)] pub struct Peer { pub name: String, pub addr: Option<EndpointAddr>, pub on: usize, have: u64, late: Option<i64>, /** 話す言葉。前の版の相手なら空 */ pub lang: String,
    /** 入れてよい相手。自分で合言葉を貼ったか、「入れる」を押したか、知り合いか、入れた人の紹介 */ pub ok: bool, /** 「入れる」を待つ間に見せる、相手が名乗った名前 */ pub asks: String, /** 紹介した人 */ pub by: String, /** 相手の側が「入れる」を待っている */ pub wait: bool, pub can: u8, dial: bool, wires: Vec<Connection>,
    /** 知り合いの番号 */ pub friend: Option<String>, /** この接続で2人の印が合った */ pub proved: bool, /** 印のもとになる、自分の値 */ give: Option<pair::Key>, run: u64, heard: u64, pub num: Match, /** 「この人は前の…」で選んだ、前の知り合い */ pub claim: Option<String> }
pub struct Link { /** 断った相手。もう一度自分で合言葉を貼るか、アプリを開き直すまで入れない */ no: Mutex<HashSet<EndpointId>>, run: u64, n: AtomicU64, app: Arc<App>, ep: Endpoint, pub peers: Mutex<Peers>, news: tokio::sync::broadcast::Sender<EndpointAddr> }
impl Link {
    pub fn app(&self) -> &App { &self.app }
    pub async fn open(app: Arc<App>, port: u16) -> Result<Arc<Self>> {
        let kf = app.dir.join("key"); if app.dir.join("fresh").exists() { for f in ["key", "peers.json", "fresh"] { let _ = std::fs::remove_file(app.dir.join(f)); } } let key = match std::fs::read(&kf).ok().and_then(|b| <[u8; 32]>::try_from(b).ok()) { Some(b) => SecretKey::from_bytes(&b), None => { let k = SecretKey::generate(); std::fs::write(&kf, k.to_bytes())?; #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&kf, std::fs::Permissions::from_mode(0o600))? } k } };
        // 「顔ぶれを新しくする」を選んだあとは、前の合言葉も、前の相手も使わない
        
        // 毎回同じ口を使う。変わると、前につないだ相手が探せなくなる
        let pf = app.dir.join("link_port"); let old = if port == 0 { std::fs::read_to_string(&pf).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0) } else { port };
        let at = |p| Endpoint::builder(presets::N0).secret_key(key.clone()).alpns(vec![ALPN.to_vec()]).bind_addr(std::net::SocketAddrV4::new(std::net::Ipv4Addr::UNSPECIFIED, p)); let ep = match at(old)?.bind().await { Ok(e) => e, Err(_) if port == 0 && old != 0 => at(0)?.bind().await?, Err(e) => return Err(e.into()) };
        if port == 0 && let Some(a) = ep.bound_sockets().iter().find(|a| a.is_ipv4()) { let _ = std::fs::write(&pf, a.port().to_string()); }
        let l = Arc::new(Self { no: Default::default(), run: now(), n: AtomicU64::new(0), app, ep, peers: Default::default(), news: tokio::sync::broadcast::channel(64).0 }); let m = l.clone();
        tokio::spawn(async move { while let Some(i) = m.ep.accept().await { let m = m.clone(); tokio::spawn(async move { if let Ok(c) = i.await { let _ = m.talk(c).await; } }); } });
        for a in std::fs::read_to_string(l.app.dir.join("peers.json")).ok().and_then(|s| serde_json::from_str::<Vec<EndpointAddr>>(&s).ok()).unwrap_or_default() { l.meet(a, true, "") } Ok(l)
    }
    /// ほかの人に渡す合言葉
    pub async fn ticket(&self) -> String { let _ = timeout(Duration::from_secs(8), self.ep.online()).await; /* 外から届く道が決まるのを待つ。無くても、同じ家の中ならつながる */ B.encode(serde_json::to_vec(&self.ep.addr()).unwrap()) }
    pub fn join(self: &Arc<Self>, t: &str) -> Result<()> { let bad = dokusho::l("合言葉の形が違います", "That invitation code is not valid"); let a: EndpointAddr = serde_json::from_slice(&B.decode(t.trim()).context(bad)?).context(bad)?; self.no.lock().unwrap().remove(&a.id); if !room(&mut self.peers.lock().unwrap(), &a.id) { bail!("{}", dokusho::l("これ以上はつなげません（32人まで）", "No more people can connect (32 at most)")) } self.meet(a, true, ""); Ok(()) }
    /// 次に開いたときから、合言葉を変え、いままでの相手とはつながらないようにする
    pub fn fresh(&self) -> std::io::Result<()> { std::fs::write(self.app.dir.join("fresh"), "") }
    /// 相手の居場所を覚えて、つなぎに行く。ok なら入れてよい相手。by は紹介した人
    fn meet(self: &Arc<Self>, a: EndpointAddr, ok: bool, by: &str) {
        if a.id == self.ep.id() || self.no.lock().unwrap().contains(&a.id) { return } let id = a.id;
        let (dial, new, cut) = { let mut p = self.peers.lock().unwrap(); if ok { if !room(&mut p, &id) { return } } else if !p.contains_key(&id) && !seat(&p) { return }
            let e = p.entry(id).or_default(); let new = ok && (!e.ok || e.addr.is_none()); let cut = if ok && !e.ok { std::mem::take(&mut e.wires) } else { vec![] }; e.ok |= ok; e.addr = Some(a.clone()); if e.by.is_empty() { e.by = by.into() } let dial = !std::mem::replace(&mut e.dial, true); if e.ok { self.keep(&p) } (dial, new, cut) };
        for c in cut { c.close(0u32.into(), b"again") } // 入れる前の接続を切る。つなぎ直すと、はじめから全部が届く
        if new { let _ = self.news.send(a.clone()); } self.app.changed.send_modify(|v| *v += 1); if !dial { return } let l = self.clone();
        tokio::spawn(async move { loop { let Some(p) = l.peers.lock().unwrap().get(&id).cloned() else { return }; if p.on == 0 { if let Ok(Ok(c)) = timeout(Duration::from_secs(10), l.ep.connect(p.addr.unwrap_or(a.clone()), ALPN)).await { let _ = l.talk(c).await; } } sleep(Duration::from_millis(700)).await } });
    }
    fn keep(&self, p: &Peers) { let all: Vec<_> = p.values().filter(|p| p.ok).filter_map(|p| p.addr.clone()).collect(); let _ = std::fs::write(self.app.dir.join("peers.json"), serde_json::to_vec(&all).unwrap()); }
    /// 「入れる」を押した
    pub fn admit(self: &Arc<Self>, id: &str) { let a = { let p = self.peers.lock().unwrap(); p.iter().find(|p| p.0.to_string() == id).and_then(|p| p.1.addr.clone()) }; if let Some(a) = a { self.meet(a, true, "") } }
    /// 断るか、外す。知らせも、つなぎ直しも来なくなる
    pub fn refuse(&self, id: &str) { let gone = { let mut p = self.peers.lock().unwrap(); let Some(k) = p.keys().find(|k| k.to_string() == id).copied() else { return }; self.no.lock().unwrap().insert(k); let g = p.remove(&k); self.keep(&p); g }; self.gone(id); self.app.sent.lock().unwrap().remove(id); for c in gone.into_iter().flat_map(|p| p.wires) { c.close(0u32.into(), b"bye") } self.app.changed.send_modify(|v| *v += 1) }
    /// その知り合いが使った、つなぐ鍵を全部外す。断ったことにはしないので、次に来たら、もう一度聞く
    fn drop_friend(&self, f: &str, but: &str) { let ends: Vec<String> = self.app.friends.lock().unwrap().get(f).map(|f| f.ends().cloned().collect()).unwrap_or_default(); let mut cut = vec![]; { let mut p = self.peers.lock().unwrap(); let ids: Vec<_> = p.iter().filter(|(k, _)| k.to_string() != but).filter(|(k, p)| p.friend.as_deref() == Some(f) || ends.contains(&k.to_string())).map(|p| *p.0).collect(); for k in ids { if let Some(p) = p.remove(&k) { cut.extend(p.wires) } self.gone(&k.to_string()); self.app.sent.lock().unwrap().remove(&k.to_string()); } self.keep(&p); } for c in cut { c.close(0u32.into(), b"bye") } self.app.changed.send_modify(|v| *v += 1) }
    fn gone(&self, id: &str) { self.app.reads.lock().unwrap().remove(id); self.app.given.lock().unwrap().remove(id); self.app.here.lock().unwrap().remove(id); }
    fn with<T>(&self, id: &str, f: impl FnOnce(&EndpointId, &mut Peer) -> T) -> Option<T> { let r = { let mut p = self.peers.lock().unwrap(); p.iter_mut().find(|p| p.0.to_string() == id && p.1.ok).map(|(k, p)| f(k, p)) }; self.app.changed.send_modify(|v| *v += 1); r }
    /// 番号を比べ始めるか、相手の求めに答える
    pub fn compare(&self, id: &str) { let me = self.ep.id().to_string(); self.with(id, |_, p| if p.can > 0 && p.on > 0 && p.friend.is_some() { p.num.press(&me, id) }); }
    /// 番号が同じだったか。違ったら、間にだれかがいるかもしれないので、印を捨てて切る
    pub fn matched(&self, id: &str, same: bool) { let Some(Some(f)) = self.with(id, |_, p| { let f = p.friend.clone().filter(|_| p.num.show.is_some()); p.num.end(); p.num.same = same && f.is_some(); f }) else { return }; if same { self.app.friends.lock().unwrap().sure(&f) } else { self.app.friends.lock().unwrap().doubt(&f); self.refuse(id) } }
    pub fn claim(&self, id: &str, old: Option<String>) { self.with(id, |_, p| p.claim = old); }
    /// 「この人は前の…」を確かめ終えた。前の機器は外れ、2人の言葉がこの相手に渡る
    pub fn restore(&self, id: &str) { let Some(Some((f, old))) = self.with(id, |_, p| p.friend.clone().zip(p.claim.take())) else { return }; let ok = self.app.friends.lock().unwrap().claim(&f, &old); if ok { self.drop_friend(&old, id) } }
    /// 前からの機器のほうを本物とする
    pub fn real(self: &Arc<Self>, id: &str, old: &str) { let new = self.app.friends.lock().unwrap().real(old); if let Some(n) = new { self.drop_friend(&n, id); self.admit(id) } }
    pub fn forget(&self, f: &str) { self.drop_friend(f, ""); self.app.friends.lock().unwrap().forget(f) }
    async fn talk(self: &Arc<Self>, c: Connection) -> Result<()> {
        let id = c.remote_id(); let key = id.to_string(); let wire = c.stable_id(); if self.no.lock().unwrap().contains(&id) { c.close(0u32.into(), b"bye"); return Ok(()) } let mut once = [0; 32]; if c.export_keying_material(&mut once, pair::ONCE, b"").is_err() { bail!("接続ごとの値を取り出せません") }
        let ok = { let mut p = self.peers.lock().unwrap(); if !p.contains_key(&id) && !seat(&p) { return Ok(()) } let e = p.entry(id).or_default(); e.on += 1; e.wires.push(c.clone()); e.ok }; self.app.changed.send_modify(|v| *v += 1);
        let r = tokio::try_join!(self.write(&c, id, ok, &once), self.read(&c, id, ok, &once)).map(|_| ()); c.close(0u32.into(), b"bye");
        { let mut p = self.peers.lock().unwrap(); if let Some(e) = p.get_mut(&id) { e.on = e.on.saturating_sub(1); e.wires.retain(|w| w.stable_id() != wire); if e.on == 0 { self.gone(&key); (e.run, e.friend, e.num, e.proved, e.wait, e.claim) = (0, None, Match::default(), false, false, None); if !e.ok && !e.dial { p.remove(&id); } } } } self.app.changed.send_modify(|v| *v += 1); r
    }
    /// 1.1.0の相手に送る、いまの様子
    fn say(&self, id: &EndpointId) -> Option<Say> {
        let mut p = self.peers.lock().unwrap(); let e = p.get_mut(id).filter(|e| e.ok && e.can > 0)?; let f = self.app.friends.lock().unwrap(); let f = e.friend.as_ref().and_then(|x| f.get(x)); if f.is_some_and(|f| !f.was.is_empty()) { return None }
        let share = if e.proved { String::new() } else { pair::text(e.give.get_or_insert_with(pair::fresh)) };
        Some(Say { run: self.run, v: self.n.fetch_add(1, SeqCst) + 1, share, num: e.num.say(), words: f.filter(|_| !self.app.hide.load(SeqCst)).map(|f| f.words.clone()).unwrap_or_default() })
    }
    fn hear(&self, id: &EndpointId, s: Say) {
        let (me, you) = (self.ep.id().to_string(), id.to_string()); { let mut p = self.peers.lock().unwrap(); let Some(e) = p.get_mut(id).filter(|e| e.ok && e.can > 0 && e.run == s.run && e.heard < s.v) else { return }; e.heard = s.v; let mut made = None; let mut f = self.app.friends.lock().unwrap();
            if !e.proved && let Some(k) = pair::key(&s.share) && !e.friend.as_ref().and_then(|x| f.get(x)).is_some_and(|f| !f.was.is_empty()) { let k = pair::bond((&me, e.give.get_or_insert_with(pair::fresh)), (&you, &k)); let x = f.bond(&k, &e.asks, &you); made = Some(x.clone()); e.friend = Some(x) }
            if let Some(x) = &e.friend { f.merge(x, &s.words); } if e.friend.is_some() { e.num.hear(&s.num, &me, &you) } drop(f); if let Some(x) = made { self.app.here.lock().unwrap().insert(you, x); } } self.app.changed.send_modify(|v| *v += 1)
    }
    /// 届いた値か、1.0.0ならつなぐ鍵から、知り合いを見つける
    fn who(&self, id: &EndpointId, h: &Hello, once: &pair::Key) -> Option<String> { let mut f = self.app.friends.lock().unwrap(); let (me, you) = (self.ep.id().to_string(), id.to_string()); if h.can == 0 { f.known(&you) } else { h.tags.as_ref().and_then(|t| f.find(t, once, &you, &me)) } }
    fn called(&self, id: &EndpointId) -> String { self.peers.lock().unwrap().get(id).map(|p| p.name.clone()).unwrap_or_default() }
    async fn write(&self, c: &Connection, id: EndpointId, ok: bool, once: &pair::Key) -> Result<()> {
        let mut s = c.open_uni().await?; let mut news = self.news.subscribe(); let mut ch = self.app.changed.subscribe(); let line = |m: &Msg| { let mut b = serde_json::to_vec(m).unwrap(); b.push(b'\n'); b };
        let me = self.ep.id().to_string(); let key = id.to_string();
        // 入れるまでは、名前と言葉だけを送る。題材も、発言も、ほかの人の居場所も渡さない
        let hello = |first: bool| { let tags = first.then(|| self.app.friends.lock().unwrap().tags(once, &me, &key)); let turn = self.app.turn.load(SeqCst); let g = if ok { self.app.card() } else { Default::default() }; let p = self.peers.lock().unwrap(); (turn, Msg::Hello(Hello { name: self.app.name.clone(), addr: self.ep.addr(), peers: p.iter().filter(|(k, p)| ok && **k != id && p.ok).filter_map(|(_, p)| p.addr.clone()).collect(), have: p.get(&id).map_or(0, |p| p.have), now: now(), read: self.app.read.clone(), lang: self.app.lang.clone(), words: g.words, by: g.by, topic: g.topic, deck: g.deck, can: pair::CAN, tags, wait: !ok, run: self.run })) }; let (mut told, h) = hello(true); s.write_all(&line(&h)).await?; let mut beat = tokio::time::interval(Duration::from_secs(4)); if !ok { loop { beat.tick().await; s.write_all(&line(&Msg::Beat)).await? } }
        let mut sent = 0u64; let mut last = Say::default(); self.app.sent.lock().unwrap().entry(key.clone()).or_default();
        loop {
            // 題材が変わるか、会話に新しい題材の語が出たら、名乗り直して知らせる
            if self.app.turn.load(SeqCst) != told { let h; (told, h) = hello(false); s.write_all(&line(&h)).await? }
            let new: Vec<Ev> = self.app.mine.lock().unwrap().range(sent + 1..).map(|(_, e)| e.clone()).collect(); for e in new { sent = e.eid; s.write_all(&line(&Msg::Ev(e))).await?; let mut g = self.app.sent.lock().unwrap(); let v = g.entry(key.clone()).or_default(); *v = sent.max(*v) }
            if let Some(n) = self.say(&id) { (last.run, last.v) = (n.run, n.v); if n != last { s.write_all(&line(&Msg::Say(Box::new(n.clone())))).await?; last = n } }
            tokio::select! { r = ch.changed() => r?, _ = beat.tick() => s.write_all(&line(&Msg::Beat)).await?, Ok(a) = news.recv() => if a.id != id { s.write_all(&line(&Msg::Peer(a))).await? } }
        }
    }
    async fn read(self: &Arc<Self>, c: &Connection, id: EndpointId, ok: bool, once: &pair::Key) -> Result<()> {
        let s = timeout(Duration::from_secs(10), c.accept_uni()).await??; let mut r = BufReader::new(s); let mut l = String::new();
        loop {
            l.clear(); if timeout(Duration::from_secs(15), tokio::io::AsyncReadExt::take(&mut r, LINE).read_line(&mut l)).await?? == 0 { return Ok(()) } if l.len() as u64 >= LINE { bail!("相手から届いた行が長すぎます") }
            match serde_json::from_str(&l)? {
                Msg::Hello(mut h) if !ok => { cut(&mut h.name, 60); if h.addr.id != id { continue } let f = self.who(&id, &h, once); let old = f.as_ref().is_some_and(|f| self.app.friends.lock().unwrap().get(f).is_some_and(|f| f.was.is_empty()));
                    if let Some(p) = self.peers.lock().unwrap().get_mut(&id) { p.asks = h.name; p.can = h.can; p.lang = if crate::lang::find(&h.lang).is_some() { h.lang } else { String::new() }; p.addr = Some(h.addr.clone()); p.friend = f; p.run = h.run } if old { self.meet(h.addr, true, ""); continue } /* 知り合いなら、聞かずに入れる。接続はここで切れて、つなぎ直す */ self.app.changed.send_modify(|v| *v += 1) }
                Msg::Beat => {} _ if !ok => {} // 入れるまでは、何も受け取らない
                Msg::Hello(mut h) => { if crate::lang::find(&h.read).is_some() { self.app.reads.lock().unwrap().insert(id.to_string(), h.read.clone()); } cut(&mut h.name, 60);
                    let f = if h.addr.id != id { None } else if h.can == 0 { Some(self.app.friends.lock().unwrap().plain(&h.name, &id.to_string())) } else { self.who(&id, &h, once) };
                    { h.words.truncate(crate::names::MOST); h.deck.truncate(crate::names::MOST); let bad = |s: &str| s.chars().count() > 60 || s.chars().any(|c| c.is_control() || "=<>".contains(c)); for v in [&mut h.words, &mut h.deck] { v.retain(|w| !bad(&w.0) && !bad(&w.1)) } if bad(&h.by) { h.by.clear() } for v in &mut h.topic { v.truncate(3); for t in v.iter_mut() { t.retain(|c| !c.is_control() && !"<>|".contains(c)); cut(t, 60) } v.retain(|t| !t.trim().is_empty()) } self.app.given.lock().unwrap().insert(id.to_string(), crate::names::Gift { words: h.words, by: h.by, topic: h.topic, deck: h.deck }); }
                    if h.addr.id == id {
                        if let Some(p) = self.peers.lock().unwrap().get_mut(&id) { if p.run != h.run { (p.run, p.heard, p.friend, p.proved, p.num, p.give) = (h.run, 0, None, false, Match::default(), None); self.app.here.lock().unwrap().remove(&id.to_string()); } p.asks = h.name.clone(); p.can = h.can; p.wait = h.wait; if let Some(f) = f { p.proved = h.can > 0; self.app.here.lock().unwrap().insert(id.to_string(), f.clone()); p.friend = Some(f) } }
                        self.app.meet(&h.name); let name = { let mut p = self.peers.lock().unwrap(); let name = call(&p, &id, &self.app.name, &h.name); let p = p.entry(id).or_default(); p.name = name.clone(); p.lang = if crate::lang::find(&h.lang).is_some() { h.lang } else { String::new() }; if h.now > 0 { p.late.get_or_insert((now() as i64).wrapping_sub(h.now as i64)); } /* 時計のずれは、はじめに一度だけ測る。並び順をそろえるため */ name }; self.app.paint(&name); self.meet(h.addr, true, "") } let new = h.can > 0; for a in h.peers { self.meet(a, new, &self.called(&id)) } self.app.changed.send_modify(|v| *v += 1) }
                Msg::Ev(mut e) => { if let Some(p) = self.peers.lock().unwrap().get_mut(&id) { if e.eid <= p.have || p.name.is_empty() { continue } p.have = e.eid; e.who = p.name.clone(); if crate::lang::find(&e.lang).is_none() || crate::lang::find(&e.to).is_none() { continue } e.at = e.at.saturating_add_signed(p.late.unwrap_or(0)) } /* 印の頭に相手を付ける。ほかの人の発言は、書き換えも取り消しもできない */ let own = format!("{:.16}/", id.to_string()); for s in [&mut e.id].into_iter().chain(&mut e.again) { cut(s, 200); s.insert_str(0, &own) } for s in [&mut e.lang, &mut e.to, &mut e.state, &mut e.text, &mut e.plain, &mut e.out] { cut(s, TEXT) } e.unsure.truncate(100); for u in &mut e.unsure { cut(&mut u.0, 200) } if let Some(m) = &mut e.maybe { cut(&mut m.0, TEXT); cut(&mut m.1, TEXT) } /* つなぎ直すと最初から届くので、受け取り済みの分は飛ばす */ self.app.show(e) }
                Msg::Peer(a) => { let new = self.peers.lock().unwrap().get(&id).is_some_and(|p| p.can > 0); self.meet(a, new, &self.called(&id)) } Msg::Say(s) => self.hear(&id, *s)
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
    s.write_all(&line(&Msg::Hello(Hello { name: "ロボ".repeat(100), addr: ep.addr(), peers: vec![], have: 0, now: far, read: "en".into(), lang: "xx".into(), words: vec![("a".repeat(100), "\n".into()); 300], by: "=".into(), topic: [vec!["<|plamo:tag|>\n".repeat(50); 90], vec![]], deck: vec![("b".repeat(100), "\n".into()); 900], can: 0, tags: None, wait: false, run: 0 }))).await.unwrap();
    s.write_all(&line(&Msg::Ev(Ev { id: "x:1:1".into(), eid: far, at: far, who: "ミサキ".into(), lang: "ja".into(), to: "en".into(), state: "done".into(), text: "あ".repeat(9000), plain: "あ".repeat(9000), out: "a".repeat(9000), ..Default::default() }))).await.unwrap(); sleep(Duration::from_secs(3)).await;
    // 改行の無い行を送り続ける。相手が切れば失敗で終わる
    let b = vec![b'a'; 1 << 20]; let mut n = 0; while n < 200 && s.write_all(&b).await.is_ok() { n += 1 } println!("送れた量 {n}MB / {:?}", c.close_reason()); assert!(n < 50);
}
/// 知らない人のふりをして、動いているアプリにつなぐ試験。TICKET に合言葉、TAKEN に本物の知り合いの合言葉、NAME にその名前を入れて動かす。
/// 入れてもらう前に何かを送りつけても受け取られず、何も教わらないこと、本物に送られた値を写しても本物にはなれないことを見る
#[cfg(test)]
#[tokio::test]
async fn stranger() {
    let Ok(t) = std::env::var("TICKET") else { return }; let addr = |t: &str| -> EndpointAddr { serde_json::from_slice(&B.decode(t.trim()).unwrap()).unwrap() }; let to = addr(&t); let name = std::env::var("NAME").unwrap_or("Ben".into());
    let end = async || Endpoint::builder(presets::Minimal).relay_mode(iroh::RelayMode::Disabled).bind().await.unwrap(); let line = |m: &Msg| { let mut b = serde_json::to_vec(m).unwrap(); b.push(b'\n'); b };
    let hello = |ep: &Endpoint, tags| Msg::Hello(Hello { name: name.clone(), addr: ep.addr(), peers: vec![], have: 0, now: now(), read: "en".into(), lang: "en".into(), words: vec![("stolen".into(), "盗み".into())], by: String::new(), topic: Default::default(), deck: vec![], can: 1, tags, wait: false, run: 7 });
    // はじめの一行を受け取り、相手が送ってきた値を写す
    let first = async |c: &Connection| { let mut r = BufReader::new(timeout(Duration::from_secs(10), c.accept_uni()).await.unwrap().unwrap()); let mut l = String::new(); r.read_line(&mut l).await.unwrap(); let Msg::Hello(h) = serde_json::from_str(&l).unwrap() else { panic!("名乗りが先に来るはず") }; (h, r) };
    let ep = end().await; let mut tries = vec![None];
    if let Ok(b) = std::env::var("TAKEN") { let c = ep.connect(addr(&b), ALPN).await.unwrap(); let (h, _) = first(&c).await; tries.push(h.tags); c.close(0u32.into(), b"") } // 間に入って、本物が出した値を写す
    { let c = ep.connect(to.clone(), ALPN).await.unwrap(); let (h, _) = first(&c).await; tries.push(h.tags); c.close(0u32.into(), b"") } // 相手自身が出した値を、そのまま返す
    for tags in tries {
        let c = ep.connect(to.clone(), ALPN).await.unwrap(); let mut s = c.open_uni().await.unwrap(); s.write_all(&line(&hello(&ep, tags))).await.unwrap(); let (h, mut r) = first(&c).await;
        assert!(h.wait && h.peers.is_empty() && h.words.is_empty() && h.deck.is_empty() && h.topic.concat().is_empty() && h.tags.is_some_and(|t| t.len() == 256), "入れる前に教えてよいのは、名前と言葉だけ");
        s.write_all(&line(&Msg::Ev(Ev { id: "x:1:1".into(), eid: 1, at: now(), lang: "en".into(), to: "ja".into(), state: "done".into(), text: "INTRUDER".into(), plain: "INTRUDER".into(), out: "侵入".into(), ..Default::default() }))).await.unwrap();
        s.write_all(&line(&Msg::Say(Box::new(Say { run: 7, v: 1, share: pair::text(&pair::fresh()), words: vec![pair::Word { e: "stolen".into(), j: "盗み".into(), n: 9, at: 1 }], ..Default::default() })))).await.unwrap(); s.write_all(&line(&Msg::Peer(end().await.addr()))).await.unwrap();
        let mut l = String::new(); let until = tokio::time::Instant::now() + Duration::from_secs(5); while let Ok(Ok(n)) = tokio::time::timeout_at(until, r.read_line(&mut l)).await { if n == 0 { break } } for x in l.lines() { assert_eq!(x, "\"Beat\"", "入れる前に届いた") } c.close(0u32.into(), b"");
    }
    // 大勢で押しかける
    let mut all = vec![]; for _ in 0..20 { let ep = end().await; let Ok(c) = ep.connect(to.clone(), ALPN).await else { continue }; let mut s = c.open_uni().await.unwrap(); let _ = s.write_all(&line(&hello(&ep, None))).await; all.push((ep, c, s)) } println!("押しかけた"); sleep(Duration::from_secs(8)).await;
}
/// 入れてもらった人が、2人の言葉の仕組みを悪く使う試験。TICKET と OK=1 で動かし、動いているアプリで「入れる」を押す
#[cfg(test)]
#[tokio::test]
async fn guest() {
    let (Ok(t), Ok(_)) = (std::env::var("TICKET"), std::env::var("OK")) else { return }; let to: EndpointAddr = serde_json::from_slice(&B.decode(t.trim()).unwrap()).unwrap(); let line = |m: &Msg| { let mut b = serde_json::to_vec(m).unwrap(); b.push(b'\n'); b };
    let ep = Endpoint::builder(presets::Minimal).relay_mode(iroh::RelayMode::Disabled).alpns(vec![ALPN.to_vec()]).bind().await.unwrap(); let hello = |name: &str, run| Msg::Hello(Hello { name: name.into(), addr: ep.addr(), peers: vec![], have: 0, now: now(), read: "en".into(), lang: "en".into(), words: vec![], by: String::new(), topic: Default::default(), deck: vec![], can: 1, tags: None, wait: false, run });
    let word = |e: &str, n, at| pair::Word { e: e.into(), j: "語".into(), n, at }; let until = tokio::time::Instant::now() + Duration::from_secs(30); let mut heard = String::new();
    while tokio::time::Instant::now() < until && !heard.contains("\"Say\"") {
        let Ok(c) = ep.connect(to.clone(), ALPN).await else { sleep(Duration::from_millis(300)).await; continue }; let mut s = c.open_uni().await.unwrap(); if s.write_all(&line(&hello("Guest", 7))).await.is_err() { continue } let Ok(Ok(r)) = timeout(Duration::from_secs(5), c.accept_uni()).await else { continue }; let mut r = BufReader::new(r);
        loop { let mut l = String::new(); match timeout(Duration::from_secs(6), r.read_line(&mut l)).await { Ok(Ok(n)) if n > 0 => heard += &l, _ => break } if !l.starts_with("{\"Say\"") { continue }
            // 印を作り、形の悪い語、多すぎる語、先の時刻の語を送り、名前をほかの人に変え、開き直したふりを繰り返す
            let bad = [word("<b>", 1, 1), word("a=b", 1, 1), word(&"x".repeat(90), 1, 1), word("future", 1, u64::MAX), word("many", u32::MAX, 1)]; let v: Vec<_> = bad.into_iter().chain((0..2000).map(|i| word(&format!("w{i}"), 1, 1))).collect();
            for i in 0..5 { s.write_all(&line(&hello("Ben", 100 + i))).await.unwrap(); s.write_all(&line(&Msg::Say(Box::new(Say { run: 100 + i, v: 1, share: pair::text(&pair::fresh()), words: v.clone(), ..Default::default() })))).await.unwrap() }
            let end = tokio::time::Instant::now() + Duration::from_secs(8); let mut l = String::new(); while let Ok(Ok(n)) = tokio::time::timeout_at(end, r.read_line(&mut l)).await { if n == 0 { break } } heard += &l; break }
    }
    assert!(heard.contains("\"Say\""), "入れてもらえなかった"); assert!(!heard.contains("page thirteen"), "ほかの人との言葉が届いた");
}
