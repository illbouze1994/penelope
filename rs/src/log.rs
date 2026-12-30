//! 会話の記録。一定の区切りで XLIFF 1.2 に書き出し、メモリには直近の分だけ残す。
use crate::app::{App, Ev, now};
use std::{collections::{BTreeMap, HashMap, HashSet}, path::{Path, PathBuf}, sync::atomic::Ordering::SeqCst};

/// 区切ったあとも、画面と訳の文脈のために残す発言の数
const KEEP: usize = 60;
/// つながらなくなった相手のために残しておく発言の数の上限
const MOST: usize = 20_000;
/// 1つの区切りの間に、相手から受け取る発言の数の上限
pub const ROOM: usize = 3_000;
pub struct Log { dir: PathBuf, name: String, n: usize, from: u64, saved: u64, done: HashMap<String, u64>, pub every: u64 }
impl Log {
    pub fn new(data: &Path) -> Self { Self { dir: data.join("xliff"), name: String::new(), n: 1, from: now(), saved: 0, done: HashMap::new(), every: 1800 } }
    fn part(&self, n: usize) -> PathBuf { self.dir.join("区切り").join(format!("{}_{n:03}.xliff", self.name)) }
    fn fresh(&self, e: &Ev) -> bool { self.done.get(&e.id).is_none_or(|x| *x < e.eid) }
    /// いまの区切り。前の区切りに書いた発言は、あとで変わったものだけを入れる
    fn now(&self, s: &BTreeMap<(u64, String), Ev>) -> String { xliff(s.values().filter(|e| self.fresh(e)), self.n) }
    /// 前の区切りと、いまの区切りを1つにつなぐ
    fn whole(&self, last: &str) -> String {
        let body = |t: &str| t.find("<file ").zip(t.rfind("</xliff>")).map_or(String::new(), |(a, b)| t[a..b].to_string());
        let t = (1..self.n).filter_map(|n| std::fs::read_to_string(self.part(n)).ok()).map(|t| body(&t)).collect::<String>() + &body(last);
        // 区切ったあとで変わった発言は、あとの姿だけを残す
        let id = |l: &str| l.strip_prefix("<trans-unit id=\"").and_then(|l| l.split('"').next()).map(String::from); let mut had = HashSet::new();
        let mut v: Vec<&str> = t.lines().rev().filter(|l| id(l).is_none_or(|i| had.insert(i))).collect(); v.reverse(); HEAD.to_string() + &v.join("\n") + "\n</xliff>\n"
    }
}
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xliff version=\"1.2\" xmlns=\"urn:oasis:names:tc:xliff:document:1.2\">\n";
/// 原文、訳文、別候補。XMLに書けない制御文字は落とす
fn xliff<'a>(v: impl Iterator<Item = &'a Ev> + Clone, n: usize) -> String {
    let x = |t: &str| crate::web::esc(&t.chars().filter(|c| *c >= ' ' || "\t\n\r".contains(*c)).collect::<String>()); let mut o = HEAD.to_string();
    let two: std::collections::BTreeSet<(&str, &str)> = v.clone().filter(|e| !e.out.is_empty()).map(|e| (e.lang.as_str(), e.to.as_str())).collect();
    for (l, t) in two { let (a, b) = (crate::lang::tag(l), crate::lang::tag(t)); o += &format!("<file original=\"conversation-{a}-{b}-{n:03}\" source-language=\"{a}\" target-language=\"{b}\" datatype=\"plaintext\"><body>\n"); for e in v.clone().filter(|e| e.lang == l && e.to == t && !e.out.is_empty()) { o += &format!("<trans-unit id=\"{}\"{}><source>{}</source><target>{}</target>{}<note from=\"{}\">{}</note>{}</trans-unit>\n", x(&e.id), if e.again.is_some() { " extype=\"restated\"" } else { "" }, x(e.own()), x(&e.out), e.maybe.as_ref().map_or(String::new(), |m| format!("<alt-trans><source>{}</source><target>{}</target></alt-trans>", x(&m.0), x(&m.1))), x(&e.who), x(&e.text), (if e.unsure.is_empty() { String::new() } else { format!("<note from=\"Penelope\">聞き違いかもしれない語: {}</note>", x(&e.unsure.iter().map(|u| u.0.as_str()).collect::<Vec<_>>().join(", "))) }) + &e.again.as_ref().map_or(String::new(), |i| format!("<note from=\"Penelope\">言い直し前の発言。言い直したあと: {}</note>", x(i)))) } o += "</body></file>\n" }
    o + "</xliff>\n"
}
/// 書きかけを残さないよう、別の名前で書いてから入れ替える
pub fn write(p: &Path, t: &str) -> std::io::Result<()> { if let Some(d) = p.parent() { std::fs::create_dir_all(d)? } let q = p.with_extension("tmp"); std::fs::write(&q, t)?; std::fs::rename(q, p) }
/// このPCの時刻。ファイルの名前と、起動の記録に使う
pub fn clock() -> String {
    #[cfg(windows)] { unsafe extern "system" { fn GetLocalTime(t: *mut [u16; 8]); } let mut t = [0u16; 8]; unsafe { GetLocalTime(&mut t) } format!("{}-{:02}-{:02}_{:02}{:02}{:02}", t[0], t[1], t[3], t[4], t[5], t[6]) }
    #[cfg(unix)] { unsafe extern "C" { fn localtime_r(t: *const i64, o: *mut [i32; 16]) -> *mut [i32; 16]; } let (s, mut t) = ((now() / 1_000_000) as i64, [0i32; 16]); unsafe { localtime_r(&s, &mut t); } format!("{}-{:02}-{:02}_{:02}{:02}{:02}", t[5] + 1900, t[4] + 1, t[3], t[2], t[1], t[0]) }
}
impl App {
    /// 会話の記録の全部を1つの XLIFF にする
    pub fn xliff(&self) -> String { let g = self.log.lock().unwrap(); let t = g.now(&self.seen.lock().unwrap()); g.whole(&t) }
    /// まとめたファイルの場所
    pub fn record(&self) -> Option<PathBuf> { let g = self.log.lock().unwrap(); Some(g.dir.join(format!("{}.xliff", g.name))).filter(|p| !g.name.is_empty() && p.exists()) }
    /// 区切る時間を過ぎたか
    pub fn old(&self) -> bool { let g = self.log.lock().unwrap(); now().saturating_sub(g.from) > g.every * 1_000_000 && !self.seen.lock().unwrap().is_empty() }
    /// いまの分を書き出す。区切る時間を過ぎていて、だれも話していなければ、ここで区切る
    pub fn save(&self) {
        self.note();
        let mut g = self.log.lock().unwrap(); let (text, top, some) = { let s = self.seen.lock().unwrap(); (g.now(&s), s.values().map(|e| e.got).max().unwrap_or(0), s.values().any(|e| g.fresh(e) && !e.out.is_empty())) };
        if !some { return } // 文の続きが来ないとわかるまで待って区切る。ずっと話していて間が空かなければ、短い間でも区切る
        let (age, rest) = (now().saturating_sub(g.from) / 1_000_000, now().saturating_sub(top)); let cut = self.busy.load(SeqCst) == 0 && (age > g.every && rest > 7_000_000 || age > g.every * 2 && rest > 1_000_000); if top <= g.saved && !cut { return }
        if g.name.is_empty() { g.name = format!("会話_{}", clock()) }
        if let Err(e) = write(&g.part(g.n), &text).and_then(|_| write(&g.dir.join(format!("{}.xliff", g.name)), &g.whole(&text))) { eprintln!("会話の記録を書けません: {e}"); return } g.saved = top; if !cut { return }
        // 書けたあとでだけ、古い分をメモリから外す。書いている間に届いた分は残す
        let mut s = self.seen.lock().unwrap(); let old = s.len().saturating_sub(KEEP); let gone: Vec<_> = s.iter().take(old).filter(|(_, e)| e.got <= top).map(|(k, _)| k.clone()).collect(); for k in gone { s.remove(&k); }
        g.done = s.values().filter(|e| e.got <= top).map(|e| (e.id.clone(), e.eid)).collect(); let keep: HashSet<String> = s.values().map(|e| e.id.clone()).collect(); drop(s);
        // つながっていない相手がまだ受け取っていない自分の発言は、送り直すために残す
        let safe = self.sent.lock().unwrap().values().min().copied().unwrap_or(0).saturating_sub(120_000_000); let mut m = self.mine.lock().unwrap(); m.retain(|k, e| *k > safe || keep.contains(&e.id)); while m.len() > MOST { m.pop_first(); } drop(m);
        g.n += 1; g.from = now(); drop(g); self.cuts.send_modify(|v| *v += 1)
    }
}
