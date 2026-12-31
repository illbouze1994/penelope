//! ふつうに開いたときの、はじめの設定と、準備中の画面。
use anyhow::Result;
use axum::{Form, Router, body::Body, extract::{Query, State}, response::{Html, IntoResponse, Redirect, Response}, routing::get};
use dokusho::l;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::{Path, PathBuf}, sync::{Arc, Mutex, OnceLock, atomic::Ordering::SeqCst, mpsc::Sender}};
use tower::ServiceExt;
use crate::{lang, web::{esc, shell}};
#[derive(Serialize, Deserialize, Clone, Default)] #[serde(default)]
pub struct Set { pub name: String, pub lang: String, /** 読む言葉。空なら話す言葉と同じ */ pub read: String, pub mic: String, pub ui: String, /** 話す言葉ごとの、選んだ聞き取りのモデル。無ければおすすめ */ pub ears: BTreeMap<String, String>, /** 翻訳のモデル。空ならおすすめ */ pub mt: String, /** 言葉の聞き方の版。0 は、話す言葉と読む言葉を別々に聞いていた 1.0.0 */ pub v: u8, /** 資料の題名や用語を、つないだ相手に渡さない */ pub hide: bool, /** 言い直しをさかのぼる発言の数と秒数。無ければ初めの値 */ pub back: Option<(usize, u64)>, /** あとの話で、前の発言を訳し直さない */ pub stay: bool, /** 聞き違いかもしれない語に印を付けない */ pub trust: bool }
/// 用紙から届くもの
#[derive(Deserialize, Default)] #[serde(default)] pub struct Sheet { name: String, lang: String, read: String, mic: String, ear: String, mt: String }
impl Set {
    /// 用紙の内容を、いまの設定に重ねる
    pub fn with(mut self, f: Sheet) -> Self { if f.ear.is_empty() { self.ears.remove(&f.lang); } else { self.ears.insert(f.lang.clone(), f.ear); } Self { name: f.name, lang: f.lang, read: f.read, mic: f.mic, mt: f.mt, v: 1, ..self } }
    /// 話す言葉を選び直したとき。聞き取りは、その言葉で前に選んだものにする
    pub fn turn(self, mut f: Sheet) -> Self { f.ear = self.ears.get(&f.lang).cloned().unwrap_or_default(); self.with(f) }
    /// 前の版では、読む言葉の意味が伝わりにくかった。話せる言葉どうしで分かれていたら、自分の言葉に一度だけそろえる
    pub fn load(dir: &Path) -> Self { let mut s: Self = std::fs::read(dir.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(); if s.v == 0 && lang::speak().any(|x| x.code == s.read) { s.read.clear() } s.v = 1; s }
    pub fn save(&self, dir: &Path) -> Result<()> { std::fs::create_dir_all(dir)?; Ok(std::fs::write(dir.join("settings.json"), serde_json::to_vec_pretty(self)?)?) }
    pub fn ready(&self) -> bool { !self.name.trim().is_empty() && lang::speak().any(|x| x.code == self.lang) && (self.read.is_empty() || lang::find(&self.read).is_some()) }
}
/// 画面の言葉。選んでいなければ、パソコンの表示言語に合わせる
pub fn tongue(dir: &Path) { let s = Set::load(dir); dokusho::EN.store(match s.ui.as_str() { "en" => true, "ja" => false, _ => os() != "ja" }, SeqCst) }
/// パソコンの表示言語。一覧に無いときは空
fn os() -> &'static str {
    #[cfg(windows)] let t = { #[link(name = "kernel32")] unsafe extern "system" { fn GetUserDefaultUILanguage() -> u16; fn LCIDToLocaleName(l: u32, o: *mut u16, n: i32, f: u32) -> i32; } let mut b = [0u16; 85]; let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, b.as_mut_ptr(), 85, 0) }; String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]) };
    #[cfg(target_os = "macos")] let t = std::process::Command::new("/usr/bin/defaults").args(["read", "-g", "AppleLanguages"]).output().ok().and_then(|o| String::from_utf8_lossy(&o.stdout).split(|c: char| !c.is_ascii_alphanumeric() && c != '-').find(|x| !x.is_empty()).map(String::from)).unwrap_or_default();
    #[cfg(not(any(windows, target_os = "macos")))] let t = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty()).unwrap_or_default().split('.').next().unwrap_or("").replace('_', "-");
    code(&t)
}
/// OSの言葉の印（ja-JP、zh-Hant-TW など）を、この一覧の印にする
fn code(t: &str) -> &'static str { let t = t.to_lowercase(); let v: Vec<&str> = t.split('-').collect(); let c = match v[0] { "zh" => if v.iter().any(|x| ["hant", "tw", "hk", "mo"].contains(x)) { "zh-hant" } else { "zh-hans" }, "fil" => "tl", "iw" => "he", "in" => "id", c => c }; lang::find(c).map_or("", |l| l.code) }
#[test] fn codes() { for (a, b) in [("ja-JP", "ja"), ("en-US", "en"), ("zh-CN", "zh-hans"), ("zh-Hant-TW", "zh-hant"), ("zh-HK", "zh-hant"), ("de", "de"), ("xx", ""), ("", "")] { assert_eq!(code(a), b, "{a}") } }
#[derive(Deserialize)] pub struct Ui { l: String, #[serde(default)] p: String }
/// 画面の言葉を切り替えて、元の画面に戻る
pub fn switch(dir: &Path, u: &Ui) -> Redirect { let mut s = Set::load(dir); s.ui = if u.l == "en" { "en" } else { "ja" }.into(); let _ = s.save(dir); dokusho::EN.store(u.l == "en", SeqCst); Redirect::to(if u.p.starts_with('/') && !u.p.starts_with("//") { &u.p } else { "/" }) }
/// 画面に出す言葉を選ぶ所
pub fn tongues(at: &str) -> String { let en = dokusho::EN.load(SeqCst); format!("<label class=ui>{} <select onchange=\"location='/ui?p={at}&l='+this.value\"><option value=ja{}>日本語</option><option value=en{}>English</option></select></label>", l("画面の言葉", "Display language"), if en { "" } else { " selected" }, if en { " selected" } else { "" }) }
/// 名前や言葉を決める用紙。はじめの画面と、あとからの変更で同じものを使う
pub fn form(s: &Set, models: &Path, to: &str, button: &str, mics: &[String], more: &str) -> String {
    let list = |v: &mut dyn Iterator<Item = &'static lang::Lang>, now: &str| v.map(|x| format!("<option value={}{}>{}</option>", x.code, if x.code == now { " selected" } else { "" }, x.name())).collect::<String>();
    // はじめは、話す言葉と読む言葉をパソコンの表示言語に合わせておく
    let (say, see) = if s.lang.is_empty() { let o = os(); if lang::speak().any(|x| x.code == o) { (o, s.read.as_str()) } else { ("", o) } } else { (s.lang.as_str(), s.read.as_str()) }; let sel = |a: &str, b: &str| if a == b { " selected" } else { "" };
    format!("<div class='two pair'><form id=sf class=set hx-post='{to}' hx-target=body><label>{}<input name=name required maxlength=30 value='{}'></label>
<label>{}<select name=lang required hx-get=/pick hx-target='#pick' hx-swap=outerHTML hx-trigger='change, models from:body' hx-include='closest form'><option value=''>{}</option>{}</select></label>
<label>{}<select name=mic><option value=''>{}</option>{}</select></label><div class=go><button>{button}</button><small>{}</small></div>{}</form><div class=set><details name=one{}><summary>{}</summary><label>{}<select name=read form=sf><option value=''>{}</option>{}</select></label></details><details name=one><summary>{}</summary>{}</details>{more}</div></div>",
        l("名前（字幕に出ます。ほかの人と違う名前にしてください）", "Name (shown in the subtitles; use one nobody else is using)"), esc(&s.name),
        l("自分の言葉（この言葉で話し、字幕もこの言葉で読みます）", "Your language (you speak it, and subtitles appear in it)"), l("選んでください", "Please choose"), list(&mut lang::speak(), say),
        l("マイク", "Microphone"), l("パソコンでふだん使うマイク", "This computer's default microphone"), mics.iter().map(|m| format!("<option{}>{}</option>", sel(m, &s.mic), esc(m))).collect::<String>() + &if s.mic.is_empty() || mics.contains(&s.mic) { String::new() } else { format!("<option value='{0}' selected>{0}{1}</option>", esc(&s.mic), l("（いまは見つかりません）", " (not found now)")) }, // 外してあるマイクも残す。無いと、保存したときに既定のマイクへ変わる
        if to == "/" { "" } else { l("アプリの窓がいったん閉じて、10秒ほどで開き直します。", "The window closes and reopens in about 10 seconds.") }, if to == "/" { format!("<small>{}</small>", relay()) } else { String::new() },
        if see.is_empty() || see == say { "" } else { " open" }, l("字幕だけ、ほかの言葉で読む", "Read subtitles in another language"), l("字幕の言葉", "Subtitle language"), l("自分の言葉と同じ", "Same as your language"), list(&mut lang::ALL.iter(), see), l("モデルを選ぶ", "Choose the models"), crate::model::select(models, &Set { lang: say.into(), ..s.clone() }))
}
/// 相手とつなぐときに、何を外へ送るか
pub fn relay() -> &'static str {
        l("相手を見つけるために外の中継を使います。送るのは字幕の文字と、題材の題名、資料から取った用語や人名、会話に出た用語と訳、相手を見分けるための値だけで、途中では読めないように暗号化されます。声と資料の本文は送りません。", "An outside relay is used to find the others. Only subtitle text, the titles of your topic materials, terms and names taken from them, terms that come up with their translations, and values used to recognise each other are sent, encrypted so nobody in between can read them. Your voice and the text of the materials are never sent.")
}
/// 開いてから終わるまで、同じ受け口で画面を出し続ける。準備ができるまでは設定か準備中の画面、できたら字幕の画面。
/// 窓とは同じアプリの中で直接やりとりし、通信の口は開かない
pub struct Door { dir: PathBuf, models: PathBuf, mics: Vec<String>, first: OnceLock<Router>, main: OnceLock<Router>, begun: Mutex<Option<Sender<()>>>, err: Mutex<String>, pub run: tokio::runtime::Runtime }
type S = State<Arc<Door>>;
async fn page(State(d): S) -> Html<String> {
    let s = Set::load(&d.dir); let bad = d.err.lock().unwrap().clone(); let ready = s.ready() && bad.is_empty(); let (n, g) = (crate::fetch::ALL.load(SeqCst), crate::fetch::GOT.load(SeqCst));
    if ready && n > 0 { return Html(shell("", &format!("<meta http-equiv=refresh content=2><main><h1>{}</h1><p><progress max={n} value={g} style='width:100%'></progress></p><p>{} / {} MB</p><p>{}</p></main>", l("部品をダウンロードしています", "Downloading speech and translation parts"), g / 1_000_000, n / 1_000_000, l("はじめの1回だけです。閉じても、次に開いたときに続きから始めます。", "This happens only once. If you close the app, it continues next time.")))) }
    let v: Vec<u64> = lang::speak().map(|x| crate::fetch::short(&d.models, &Set { lang: x.code.into(), ..Default::default() })).collect(); let (need, most) = (v.iter().min().copied().unwrap_or(0), v.iter().max().copied().unwrap_or(0)); let note = if most == 0 { String::new() } else { format!("<p>{}</p>", if dokusho::EN.load(SeqCst) { format!("After you click Start, the speech and translation models ({:.1} to {:.1} GB) are downloaded once from Hugging Face. Security scan results and checksums are verified before they are used. Nothing about you is sent.", need as f32 / 1000., most as f32 / 1000.) } else { format!("「始める」を押すと、はじめの1回だけ、聞き取りと翻訳のモデル（{:.1}〜{:.1}GB）を、公開元の Hugging Face からダウンロードします。安全検査の結果と中身の照合値を確かめてから使います。名前や声は送りません。", need as f32 / 1000., most as f32 / 1000.) }) };
    let bad = if bad.is_empty() { bad } else { format!("<p class=bad>{}</p>", esc(&bad)) }; Html(if ready { shell("", &format!("<meta http-equiv=refresh content=1><main><h1>{}</h1><p>{}</p></main>", l("準備しています", "Getting ready"), l("ふつうは10秒ほどで字幕の画面に変わります。", "The subtitles usually appear in about 10 seconds."))) } else { shell("", &format!("<main><h1>{}</h1>{bad}{note}{}</main>", l("はじめの設定", "First-time setup"), form(&s, &d.models, "/", l("始める", "Start"), &d.mics, &tongues("/")))) })
}
async fn done(State(d): S, Form(f): Form<Sheet>) -> impl IntoResponse { let s = Set::load(&d.dir).with(f); if s.ready() && s.save(&d.dir).is_ok() && let Some(t) = d.begun.lock().unwrap().take() { d.err.lock().unwrap().clear(); let _ = t.send(()); } [("hx-redirect", "/")] }
impl Door {
    pub fn open(dir: &Path, models: PathBuf) -> Result<Arc<Self>> {
        let run = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?; let d = Arc::new(Self { dir: dir.into(), models, mics: crate::ear::mics(), first: OnceLock::new(), main: OnceLock::new(), begun: Default::default(), err: Default::default(), run });
        let _ = d.first.set(Router::new().route("/", get(page).post(done)).route("/ui", get(|State(d): S, Query(u): Query<Ui>| async move { switch(&d.dir, &u) })).route("/pick", get(|State(d): S, Query(f): Query<Sheet>| async move { Html(crate::model::select(&d.models, &Set::load(&d.dir).turn(f))) })).fallback(|| async { Redirect::to("/") }).with_state(d.clone()).merge(crate::web::parts())); Ok(d)
    }
    /// 窓からの1回の頼みに答える
    pub async fn ask(&self, q: axum::http::Request<Body>) -> Response { let r = self.main.get().or(self.first.get()).unwrap().clone(); let mut r = r.oneshot(q).await.into_response(); r.headers_mut().insert("cache-control", axum::http::HeaderValue::from_static("no-store")); r } // 窓の部品に、前の返事を使い回させない
    /// 設定が済むまで待つ
    pub fn wait(&self) -> Result<Set> { let (tx, rx) = std::sync::mpsc::channel(); *self.begun.lock().unwrap() = Some(tx); if !Set::load(&self.dir).ready() { rx.recv()? } Ok(Set::load(&self.dir)) }
    /// 部品を取れなかったとき。わけを見せて、設定し直すのを待つ
    pub fn retry(&self, e: &str) -> Result<Set> { let (tx, rx) = std::sync::mpsc::channel(); *self.begun.lock().unwrap() = Some(tx); *self.err.lock().unwrap() = e.into(); crate::fetch::ALL.store(0, SeqCst); rx.recv()?; Ok(Set::load(&self.dir)) }
    pub fn show(&self, r: Router) { let _ = self.main.set(r); }
}
/// 足したモデルを読み込む間だけ置く印。1行目は翻訳か聞き取りか、2行目は名前
pub fn trying(dir: &Path, m: Option<(&str, &str)>) { let f = dir.join("trying"); let _ = match m { Some((k, n)) => std::fs::write(f, format!("{k}\n{n}")), None => std::fs::remove_file(f) }; }
/// 足したモデルを読み込む途中で落ちていたら、そのモデルだけをおすすめに戻す
pub fn undo(dir: &Path) { let f = dir.join("trying"); let Ok(t) = std::fs::read_to_string(&f) else { return }; let _ = std::fs::remove_file(&f); let (k, n) = t.split_once('\n').unwrap_or(("", &t)); let mut s = Set::load(dir); if k == "mt" { s.mt.clear() } else { s.ears.remove(&s.lang); } if s.save(dir).is_ok() { *BACK.lock().unwrap() = format!("{} ({n})", l("足したモデルを読み込めなかったので、おすすめのモデルに戻しました。", "The model you added could not be loaded, so Penelope went back to the recommended one.")) } }
/// 戻したときの知らせ
pub static BACK: Mutex<String> = Mutex::new(String::new());
/// もう開いていないか。このフォルダの印を取れたら、終わるまで持っておく。開き直したときは、前の自分が終わるまで少し待つ
pub fn alone(dir: &Path) -> Result<Option<std::fs::File>> { let f = std::fs::File::create(dir.join("lock"))?; for i in 0..if std::env::var_os("DOKUSHOKAI_AGAIN").is_some() { 40 } else { 1 } { if i > 0 { std::thread::sleep(std::time::Duration::from_millis(250)) } if f.try_lock().is_ok() { return Ok(Some(f)) } } Ok(None) }
/// 1.0.0 がアプリのフォルダに置いていた設定、記録、資料を、新しい場所へ移す。新しい場所にもうあるものには触らない。
/// 移せないまま始めると、空の記録ができて、次からは引き継げなくなる。なので、だめなら始めない
#[cfg(any(windows, test))] pub fn inherit(old: &Path, new: &Path) -> Result<()> { use anyhow::Context;
    let left: Vec<&str> = ["kai", "data"].into_iter().filter(|d| old != new && old.join(d).is_dir() && !new.join(d).exists()).collect(); if left.is_empty() { return Ok(()) }
    let cant = || dokusho::l("前の設定と記録を引き継げませんでした。前の記録は消えていません。ほかのソフトが使っているかもしれないので、少し待って開き直してください", "Could not bring over your earlier settings and records. They have not been deleted. Another program may be using them, so wait a moment and open the app again");
    if left.contains(&"data") { match alone(&old.join("data")).with_context(cant)? { Some(f) => drop(f), None => anyhow::bail!("{}", dokusho::l("前の版の Penelope が開いています。閉じてから、開き直してください", "The earlier version of Penelope is still open. Close it, then open the app again")) } }
    std::fs::create_dir_all(new).with_context(cant)?; for d in left {
        let (a, b, t) = (old.join(d), new.join(d), new.join(format!("{d}.part"))); if std::fs::rename(&a, &b).is_ok() { continue }
        // 別のドライブにあるか、だれかが使っている。写し終えてから名前を付け、前のものは残す
        if t.exists() { std::fs::remove_dir_all(&t).with_context(cant)? } copy(&a, &t).with_context(cant)?; std::fs::rename(&t, &b).with_context(cant)?; eprintln!("{d} は写しました。前のものは残っています: {}", a.display())
    } Ok(())
}
/// フォルダの中身を写す。画面の部品の控えと、起動の印は要らない
#[cfg(any(windows, test))] fn copy(a: &Path, b: &Path) -> std::io::Result<()> { std::fs::create_dir_all(b)?; for e in std::fs::read_dir(a)? { let e = e?; let n = e.file_name(); if n == "webview" || n == "lock" { continue } if e.file_type()?.is_dir() { copy(&e.path(), &b.join(&n))? } else { std::fs::copy(e.path(), b.join(&n))?; } } Ok(()) }
#[test] fn inherits() {
    let d = std::env::temp_dir().join(format!("pi{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let (old, new) = (d.join("app"), d.join("home")); let put = |p: std::path::PathBuf, t: &str| { std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap() }; let read = |p: &str| std::fs::read_to_string(new.join(p)).unwrap_or_default();
    inherit(&old, &new).unwrap(); assert!(!new.exists(), "はじめての人には何もしない"); put(old.join("data/key"), "K"); put(old.join("data/xliff/a"), "A"); put(old.join("kai/pdf/b"), "B");
    let f = alone(&old.join("data")).unwrap().unwrap(); assert!(inherit(&old, &new).is_err(), "前の版が開いている"); assert!(!new.join("data").exists() && !new.join("kai").exists()); drop(f);
    inherit(&old, &new).unwrap(); assert_eq!((read("data/key"), read("data/xliff/a"), read("kai/pdf/b")), ("K".into(), "A".into(), "B".into())); assert!(!old.join("data").exists() && !old.join("kai").exists());
    put(old.join("data/key"), "OLD"); inherit(&old, &new).unwrap(); assert_eq!(read("data/key"), "K", "いまの記録には触らない");
    put(d.join("x/webview/c"), ""); put(d.join("x/xliff/a"), "A"); copy(&d.join("x"), &d.join("y")).unwrap(); assert!(d.join("y/xliff/a").exists() && !d.join("y/webview").exists()); let _ = std::fs::remove_dir_all(&d);
}
/// 開き直せなかった。画面で知らせる
pub static STUCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 頼んだ open が、開けずに終わっていないか。open は開くとすぐ終わるので、終わらなければ開けたとみなす
fn opened(mut c: std::process::Child, wait: std::time::Duration) -> std::io::Result<()> { let t = std::time::Instant::now(); while t.elapsed() < wait { if let Some(s) = c.try_wait()? { return if s.success() { Ok(()) } else { Err(std::io::Error::other(format!("open: {s}"))) } } std::thread::sleep(std::time::Duration::from_millis(50)) } Ok(()) }
#[cfg(unix)] #[test] fn reopens() { let r = |c: &str| opened(std::process::Command::new("/bin/sh").args(["-c", c]).spawn().unwrap(), std::time::Duration::from_millis(400)); assert!(r("exit 0").is_ok()); assert!(r("exit 1").is_err()); assert!(r("sleep 1").is_ok()); }
/// 新しい設定で開き直す。開けなかったら、いまの窓を残して知らせる
pub fn again() { STUCK.store(false, SeqCst); std::thread::spawn(|| { std::thread::sleep(std::time::Duration::from_millis(700)); if let Ok(e) = std::env::current_exe() { #[cfg(target_os = "linux")] let e = e.to_str().and_then(|p| p.strip_suffix(" (deleted)")).map(PathBuf::from).unwrap_or(e); /* 開いている間に新しい版に入れ替わったとき */ let app = crate::bundle(&e); let mac = app.is_some(); let mut c = match app { Some(b) => { let mut c = std::process::Command::new("/usr/bin/open"); c.args(["-n", "--env", "DOKUSHOKAI_AGAIN=1"]).arg(b); c } None => std::process::Command::new(e) }; c.env("DOKUSHOKAI_AGAIN", "1"); #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x01000000); } if c.spawn().and_then(|c| if mac { opened(c, std::time::Duration::from_secs(5)) } else { Ok(()) }).inspect_err(|e| { eprintln!("開き直せません: {e}"); STUCK.store(true, SeqCst) }).is_ok() { eprintln!("新しい設定で開き直します"); #[cfg(app)] crate::win::send(crate::win::Cmd::Quit); std::thread::sleep(std::time::Duration::from_millis(1500)); std::process::exit(0) } } }); }
