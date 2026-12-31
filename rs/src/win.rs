//! アプリの窓と、字幕だけの窓。画面は penelope: という、この窓の中だけで通じる呼び方で受け渡し、通信の口は開かない。
//! アプリの窓を閉じたら、アプリも終わる。
use anyhow::{Context, Result, anyhow};
use crate::start::Door;
use std::{path::Path, sync::{Arc, OnceLock, mpsc::Receiver}};
use dokusho::l;
use tao::{dpi::LogicalSize, event::{Event, WindowEvent}, event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget}, window::{Window, WindowBuilder}};
pub enum Cmd { Over, Fail(String), Front, Quit, /** 窓の中身を描く部品が落ちた。true は字幕の窓 */ Dead(bool) }
/// 画面の呼び方。Windows では、窓の部品の決まりでこの形になる。どちらも窓の中で受け取り、外へは出ない
const BASE: &str = if cfg!(windows) { "http://penelope.localhost/" } else { "penelope://localhost/" };
static TO: OnceLock<EventLoopProxy<Cmd>> = OnceLock::new();
static END: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
/// 窓を閉じるときに、最後にすること
pub fn end(f: impl Fn() + Send + Sync + 'static) { let _ = END.set(Box::new(f)); }
pub fn send(c: Cmd) { if let Some(p) = TO.get() { let _ = p.send_event(c); } }
#[cfg(windows)] mod os {
    #[link(name = "kernel32")] unsafe extern "system" {
        fn CreateJobObjectW(a: *const u8, n: *const u16) -> isize; fn SetInformationJobObject(j: isize, c: i32, p: *const Lim, n: u32) -> i32; fn AssignProcessToJobObject(j: isize, p: *mut std::ffi::c_void) -> i32; fn GetCurrentProcess() -> *mut std::ffi::c_void;
    }
    #[link(name = "user32")] unsafe extern "system" { fn FindWindowW(c: *const u16, t: *const u16) -> isize; fn ShowWindow(h: isize, c: i32) -> i32; fn IsIconic(h: isize) -> i32; fn SetForegroundWindow(h: isize) -> i32; fn MessageBoxW(h: isize, t: *const u16, c: *const u16, f: u32) -> i32; }
    #[repr(C)] #[derive(Default)] struct Lim { a: i64, b: i64, flags: u32, d: usize, e: usize, f: u32, g: usize, h: u32, i: u32, io: [u64; 6], m: [usize; 4] }
    /// アプリが終わったら、聞き取りの部品も一緒に終わらせる。開き直すときの新しい自分だけは外せる
    pub fn job() { unsafe { let j = CreateJobObjectW(std::ptr::null(), std::ptr::null()); if j != 0 { let x = Lim { flags: 0x2800, ..Default::default() }; SetInformationJobObject(j, 9, &x, std::mem::size_of::<Lim>() as u32); AssignProcessToJobObject(j, GetCurrentProcess()); } } }
    fn w(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
    pub const MAIN: &str = "Penelope.Main";
    /// もう開いている窓を前に出す
    pub fn front() { unsafe { let h = FindWindowW(w(MAIN).as_ptr(), std::ptr::null()); if h != 0 { if IsIconic(h) != 0 { ShowWindow(h, 9); } SetForegroundWindow(h); } } }
    /// 窓そのものを出せないときの知らせ
    pub fn alert(t: &str) { unsafe { MessageBoxW(0, w(t).as_ptr(), w("Penelope").as_ptr(), 0x10); } }
}
#[cfg(target_os = "macos")] mod os {
    /// 部品は、アプリが終わると入力が切れて自分で終わる
    pub fn job() {}
    /// 同じアプリをもう一度開いたときは、macOS が開いている窓を前に出す
    pub fn front() {}
    pub fn alert(t: &str) { let _ = std::process::Command::new("/usr/bin/osascript").args(["-e", "on run a", "-e", "display alert \"Penelope\" message (item 1 of a)", "-e", "end run", t]).status(); }
    /// ⌘C や ⌘V は、メニューに項目がないと効かない
    pub fn menu() -> muda::Menu {
        use muda::{Menu, PredefinedMenuItem as P, Submenu}; use dokusho::l; let m = Menu::new();
        let a = Submenu::new("Penelope", true); let _ = a.append_items(&[&P::hide(Some(l("Penelopeを隠す", "Hide Penelope"))), &P::separator(), &P::quit(Some(l("Penelopeを終了", "Quit Penelope")))]);
        let e = Submenu::new(l("編集", "Edit"), true); let _ = e.append_items(&[&P::undo(Some(l("取り消す", "Undo"))), &P::separator(), &P::cut(Some(l("カット", "Cut"))), &P::copy(Some(l("コピー", "Copy"))), &P::paste(Some(l("ペースト", "Paste"))), &P::select_all(Some(l("すべてを選択", "Select All")))]);
        let _ = m.append_items(&[&a, &e]); m.init_for_nsapp(); m
    }
}
#[cfg(target_os = "linux")] mod os {
    use std::{os::unix::net::{UnixListener, UnixStream}, path::{Path, PathBuf}};
    /// 部品は、アプリが終わると入力が切れて自分で終わる。ここでは、窓を作る前に決めておくことだけをする
    pub fn job() {
        gtk::glib::set_prgname(Some("penelope")); gtk::glib::set_application_name("Penelope"); // 窓とメニューの項目（penelope.desktop）を結び付ける名前
        // NVIDIA の公式ドライバーでは、窓が真っ白になったり開かなかったりするので、効く設定を足す。自分で決めてあれば触らない
        // https://bugs.webkit.org/show_bug.cgi?id=280210
        if Path::new("/sys/module/nvidia").exists() { let k = if std::env::var_os("WAYLAND_DISPLAY").is_some() { "__NV_DISABLE_EXPLICIT_SYNC" } else { "WEBKIT_DISABLE_DMABUF_RENDERER" }; if std::env::var_os(k).is_none() { unsafe { std::env::set_var(k, "1") } } }
    }
    fn at() -> PathBuf { crate::home().join("data/front") }
    /// 2つ目に開いたアプリからの知らせを待つ。開いているのは自分だけと確かめたあとなので、残っている口は消してよい
    pub fn wait() { gtk::Window::set_default_icon_name("penelope"); let p = at(); let _ = std::fs::remove_file(&p); match UnixListener::bind(&p) { Ok(l) => { std::thread::spawn(move || for c in l.incoming() { if c.is_ok() { super::send(super::Cmd::Front) } }); } Err(e) => eprintln!("前に出す知らせを受けられません: {e}") } }
    /// もう開いている窓を前に出す
    pub fn front() { let _ = UnixStream::connect(at()); }
    /// すぐに終わる。ふつうに終わると、WebKitGTK などの後片付けが動いているスレッドとぶつかり、異常終了になることがある。保存はもう済んでいる
    pub fn over() -> ! { unsafe extern "C" { fn _exit(c: i32) -> !; } unsafe { _exit(0) } }
    /// 窓そのものを出せないときの知らせ
    pub fn alert(t: &str) { use gtk::prelude::*; if gtk::is_initialized_main_thread() { let d = gtk::MessageDialog::new(None::<&gtk::Window>, gtk::DialogFlags::empty(), gtk::MessageType::Error, gtk::ButtonsType::Close, t); d.set_title("Penelope"); d.run(); d.close() } }
}
pub use os::{alert, front, job};
/// はじめの大きさ。設定、資料、つなぐ、字幕の窓の画面が、スクロールなしで収まる
const WIDE: f64 = 1280.; const HIGH: f64 = 760.;
/// Windowsの「テキストのサイズ」。窓の中の文字は、画面の拡大率とは別に、この倍率でも大きくなる
fn text() -> f64 {
    #[cfg(windows)] { #[link(name = "advapi32")] unsafe extern "system" { fn RegGetValueW(k: isize, sub: *const u16, name: *const u16, flags: u32, kind: *mut u32, out: *mut u32, len: *mut u32) -> i32; }
        let w = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>(); let (mut v, mut n) = (0u32, 4u32); let ok = unsafe { RegGetValueW(0x80000001u32 as i32 as isize, w("Software\\Microsoft\\Accessibility").as_ptr(), w("TextScaleFactor").as_ptr(), 0x10, std::ptr::null_mut(), &mut v, &mut n) }; if ok == 0 { return (v as f64 / 100.).clamp(1., 2.25) } }
    1.
}
/// 窓の大きさと、画面の中央に置く場所。文字の倍率に合わせて広げ、タスクバーやメニューと枠の分を除いた画面の中にとどめる。もとの大きさも入らなければ、None を返して最大化する
fn place(px: (u32, u32), scale: f64, text: f64) -> Option<((f64, f64), (i32, i32))> {
    let (x, y) = (px.0 as f64 / scale - 16., px.1 as f64 / scale - 32. - 56.); if x < WIDE || y < HIGH { return None } let (w, h) = ((WIDE * text).min(x), (HIGH * text).min(y)); Some(((w, h), (((x - w) / 2. * scale) as i32, ((y - h) / 2. * scale) as i32)))
}
#[test] fn places() {
    for (w, h, s, t, fit) in [(1920, 1080, 1., 1., Some((1280., 760.))), (1920, 1080, 1.25, 1., Some((1280., 760.))), (1920, 1080, 1.5, 1., None), (3840, 2160, 1.5, 1.63, Some((2086., 1239.))), (3840, 2160, 2., 1.63, Some((1904., 992.))), (3840, 2160, 2.5, 1., Some((1280., 760.))), (1366, 768, 1., 1., None), (2880, 1800, 2., 1., Some((1280., 760.)))] {
        let p = place((w, h), s, t); assert_eq!(p.map(|p| (p.0.0.round(), p.0.1.round())), fit, "{w}x{h} {s} {t}"); if let Some((z, (x, y))) = p { assert!(x >= 0 && y >= 0 && x as f64 + z.0 * s <= w as f64 && y as f64 + (z.1 + 32.) * s <= h as f64) }
    }
}
/// 窓を1つ作る。字幕の窓は、名前と種類を決めておき、OBSのウィンドウキャプチャが選びやすく、正しい方法で映せるようにする
fn open(ev: &EventLoopWindowTarget<Cmd>, cx: &mut wry::WebContext, page: &Result<Arc<Door>>, over: bool) -> Result<(wry::WebView, Window)> {
    let (n, x, y, a, b) = if over { ("Penelope Subtitles", 1280., 360., 320., 120.) } else { ("Penelope", WIDE, HIGH, 560., 420.) };
    let w = WindowBuilder::new().with_title(n).with_inner_size(LogicalSize::new(x, y)).with_min_inner_size(LogicalSize::new(a, b));
    let w = match ev.primary_monitor().filter(|_| !over) { Some(m) => match place((m.size().width, m.size().height), m.scale_factor(), text()) { Some(((a, b), (x, y))) => w.with_inner_size(LogicalSize::new(a, b)).with_position(tao::dpi::PhysicalPosition::new(m.position().x + x, m.position().y + y)), None => w.with_maximized(true) }, None => w };
    #[cfg(windows)] let w = { use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows}; let k = ev.primary_monitor().map_or(1., |m| m.scale_factor()); let i = |n: f64| tao::window::Icon::from_resource(1, Some(tao::dpi::PhysicalSize::new((n * k) as u32, (n * k) as u32))).ok(); w.with_window_icon(i(16.)).with_taskbar_icon(i(32.)).with_window_classname(if over { "Penelope.Chrome" } else { os::MAIN }) }; let w = w.build(ev)?;
    // Windows では、前の自分が使っていた窓の部品が終わりきる前だと、作れないことがある。少し待って作り直す
    let mut n = 0; let v = loop {
    let v = wry::WebViewBuilder::new_with_web_context(cx).with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny).with_navigation_handler(|u| [BASE, "about:", "data:text/html"].iter().any(|b| u.starts_with(b)));
    // ほかの窓に隠れても、字幕を描き続ける
    #[cfg(windows)] let v = { use wry::WebViewBuilderExtWindows; v.with_additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion") }; #[cfg(target_os = "macos")] let v = { use wry::WebViewBuilderExtDarwin; let v = v.with_on_web_content_process_terminate_handler(move || send(Cmd::Dead(over))); if over { v.with_background_throttling(wry::BackgroundThrottlingPolicy::Disabled) } else { v } };
    let v = match page { Err(e) => v.with_html(fail(&format!("{e:#}"))), Ok(d) => { let d = d.clone(); v.with_asynchronous_custom_protocol("penelope".into(), move |_, q, back| { let e = d.clone(); d.run.spawn(async move {
        let (h, b) = e.ask(q.map(axum::body::Body::from)).await.into_parts(); let to = h.headers.get("location").and_then(|t| t.to_str().ok()).map(|t| format!("<script>location.replace({t:?})</script>")); // この受け渡しでは転送が効かない
        let b = match to { Some(t) => return back.respond(wry::http::Response::builder().header("content-type", "text/html").body(t.into_bytes()).unwrap()), None => axum::body::to_bytes(b, usize::MAX).await.unwrap_or_default() }; back.respond(wry::http::Response::from_parts(h, b.to_vec()))
    }); }).with_url(format!("{BASE}{}", if over { "over" } else { "" })) } };
    #[cfg(target_os = "linux")] let v = { use {tao::platform::unix::WindowExtUnix, wry::WebViewBuilderExtUnix}; v.build_gtk(w.default_vbox().unwrap()) }; #[cfg(not(target_os = "linux"))] let v = v.build(&w);
    match v { Err(e) if cfg!(windows) && n < 20 && wry::webview_version().is_ok() => { n += 1; eprintln!("窓の中身を作り直します（{n}回目）: {e}"); std::thread::sleep(std::time::Duration::from_millis(500)) } v => break v } };
    // 部品が無いだけなら、英語の元の知らせは記録にだけ残し、入れ方を言う
    if let Err(e) = &v { if cfg!(windows) && wry::webview_version().is_err() { eprintln!("WebView2: {e}"); return Err(anyhow!("{}", l("画面を出すのに要る Microsoft Edge WebView2 が、このPCに入っていません。\n\n次のページの「Evergreen Bootstrapper（ブートストラップ）」を入れてから、もう一度開いてください。無料です。\nhttps://developer.microsoft.com/microsoft-edge/webview2/", "Penelope needs Microsoft Edge WebView2 to show its window, and it is not installed on this PC.\n\nInstall the \"Evergreen Bootstrapper\" from the page below, then open Penelope again. It is free.\nhttps://developer.microsoft.com/microsoft-edge/webview2/"))) } }
    #[cfg(target_os = "linux")] if let Ok(v) = &v { use {gtk::prelude::*, wry::WebViewExtUnix}; v.webview().connect_local("web-process-terminated", false, move |_| { send(Cmd::Dead(over)); None }); }
    Ok((v.map_err(|e| anyhow!("{e}")).context(l("窓の中身を出せません", "Cannot show the window contents"))?, w))
}
/// 画面の用意ができるのを待って窓を開く。できないまま終われば何も出さない
pub fn run(page: Receiver<Result<Arc<Door>>>, dir: &Path) -> Result<()> {
    let p = match page.recv() { Ok(p) => p, Err(_) => return Ok(()) }; let ev = EventLoopBuilder::<Cmd>::with_user_event().build(); let _ = TO.set(ev.create_proxy());
    #[cfg(target_os = "linux")] os::wait();
    #[cfg(target_os = "macos")] let _menu = os::menu();
    // 開き直したときは、前の窓の部品が置き場を手放すまで待つ。この印は、部品が終わると消える
    #[cfg(windows)] { let f = dir.join("webview/EBWebView/lockfile"); let t = std::time::Instant::now(); while f.exists() && t.elapsed().as_secs() < 5 { std::thread::sleep(std::time::Duration::from_millis(100)) } if t.elapsed().as_millis() > 50 { eprintln!("前の窓の部品を待ちました: {}ms", t.elapsed().as_millis()) } }
    let new = || wry::WebContext::new(Some(dir.join("webview"))); let mut cx = [new(), new()]; let (v, w) = open(&ev, &mut cx[0], &p, false)?; let mut sub: Option<(wry::WebView, Window)> = None;
    let t0 = std::time::Instant::now(); let at = dir.to_path_buf(); let mut dead: Vec<std::time::Instant> = vec![]; // 準備中に閉じただけなら、足したモデルのせいにしない
    ev.run(move |e, ev, c| { *c = ControlFlow::Wait; let _ = &cx; match e {
        Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. } if window_id != w.id() => sub = None,
        Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => { eprintln!("窓が閉じられました"); *c = ControlFlow::Exit }
        Event::UserEvent(Cmd::Front) => { w.set_minimized(false); w.set_focus() }
        // 描く部品が落ちると、窓は白いまま残る。読み込み直す。1分に5回落ちたら、読み込んでもまた落ちるので、やめる
        Event::UserEvent(Cmd::Dead(over)) => { dead.retain(|t| t.elapsed().as_secs() < 60); dead.push(std::time::Instant::now()); eprintln!("窓の中身を描く部品が落ちました（{}、1分に{}回目）", if over { "字幕の窓" } else { "窓" }, dead.len()); if dead.len() < 5 && let Some(v) = if over { sub.as_ref().map(|s| &s.0) } else { Some(&v) } && let Err(e) = v.reload() { eprintln!("読み込み直せません: {e}") } }
        Event::UserEvent(Cmd::Quit) => *c = ControlFlow::Exit,
        Event::LoopDestroyed => { crate::start::trying(&at, None); if let Some(f) = END.get() { f() } eprintln!("{} 終わり（窓を出してから{}秒）", crate::log::clock(), t0.elapsed().as_secs()); #[cfg(target_os = "linux")] os::over() } // ⌘Q で終わるときも、ここは必ず通る
        Event::UserEvent(Cmd::Over) => match &sub { Some((_, w)) => { w.set_minimized(false); w.set_focus() } None => match open(ev, &mut cx[1], &p, true) { Ok(o) => sub = Some(o), Err(e) => eprintln!("{e:#}") } },
        Event::UserEvent(Cmd::Fail(t)) => { let _ = v.load_html(&fail(&t)); } _ => {} } })
}
fn fail(t: &str) -> String { format!("<!doctype html><meta charset=utf-8><style>{}</style><main><h1>{}</h1><p>{}</p></main>", include_str!("web/style.css"), l("始められませんでした", "Could not start"), crate::web::esc(t)) }
