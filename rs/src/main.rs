//! 会話を互いの言葉に訳す字幕アプリ。1人1台で動かす。声も文字も外の翻訳サービスには送らない。
#![cfg_attr(windows, windows_subsystem = "windows")]
mod app; mod ear; mod fetch; mod lang; mod link; mod log; mod look; mod model; mod mt; mod names; mod pair; mod start; mod web; mod who; #[cfg(app)] mod win;
use anyhow::{Context, Result};
use dokusho::l;
use std::{collections::HashMap, path::PathBuf, time::Instant};
/// 画面を出さずに動くと Windows が速さを落とすので、落とさないよう頼む
#[cfg(windows)]
pub fn fast(h: *mut std::ffi::c_void) {
    #[link(name = "kernel32")] unsafe extern "system" { fn SetProcessInformation(h: *mut std::ffi::c_void, c: i32, p: *const [u32; 3], n: u32) -> i32; }
    let p = [1u32, 1, 0]; unsafe { SetProcessInformation(h, 4, &p, 12); }
}
/// Mac の .app の中から動いているときの、その .app の場所
pub fn bundle(e: &std::path::Path) -> Option<PathBuf> { let b = e.parent()?.parent()?.parent()?; (cfg!(target_os = "macos") && b.extension().is_some_and(|x| x == "app")).then(|| b.into()) }
/// 設定、記録、取り込んだ資料を置く場所。Windows では利用者ごとの場所にする。アプリのフォルダに置くと、人に渡したり、同期のソフトに見られたりする。Mac の .app の中や、Linux でパッケージから入れた場所には書き込めないので、決まった場所に置く
#[cfg(all(target_os = "linux", app))]
pub fn home() -> PathBuf { let full = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute()); full("XDG_DATA_HOME").or_else(|| full("HOME").map(|h| h.join(".local/share"))).unwrap_or_else(|| std::env::current_exe().unwrap().parent().unwrap().into()).join("penelope") }
#[cfg(windows)]
pub fn home() -> PathBuf { std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute()).map_or_else(own, |p| p.join("Penelope")) }
#[cfg(not(any(windows, all(target_os = "linux", app))))]
pub fn home() -> PathBuf { let e = std::env::current_exe().unwrap(); match (bundle(&e), std::env::var_os("HOME")) { (Some(_), Some(h)) => PathBuf::from(h).join("Library/Application Support/Penelope"), _ => e.parent().unwrap().into() } }
/// 部品と、動きの記録（log.txt）を置く場所。Windows ではアプリのフォルダのまま。大きな部品を取り直さずに済む
pub fn own() -> PathBuf { if cfg!(windows) { std::env::current_exe().unwrap().parent().unwrap().into() } else { home() } }
/// 声の処理に使う芯の数。Mac では速い芯だけを数える
fn quick(n: i32) -> i32 { #[cfg(target_os = "macos")] { unsafe extern "C" { fn sysctlbyname(k: *const std::ffi::c_char, o: *mut i32, n: *mut usize, p: *const u8, m: usize) -> i32; } let (mut v, mut z) = (0i32, 4usize); if unsafe { sysctlbyname(c"hw.perflevel0.physicalcpu".as_ptr(), &mut v, &mut z, std::ptr::null(), 0) } == 0 && v > 0 { return v.clamp(4.min(n), 8) } } (n / 2).clamp(4.min(n), 8) }
/// うまく動かないときに見る記録。起動の様子と時間と失敗だけを書き、話した内容は書かない
#[cfg(app)]
fn log() {
    let d = own(); let _ = std::fs::create_dir_all(&d); let f = d.join("log.txt"); if std::fs::metadata(&f).is_ok_and(|m| m.len() > 300_000) { let _ = std::fs::rename(&f, d.join("log_old.txt")); } // 前の回の続きに書き足し、長くなったら1つ前へ送る
    let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&f) else { return };
    #[cfg(windows)] {
        use std::os::windows::{io::IntoRawHandle, process::CommandExt}; #[link(name = "kernel32")] unsafe extern "system" { fn SetStdHandle(n: u32, h: *mut std::ffi::c_void) -> i32; } unsafe { SetStdHandle(-12i32 as u32, f.into_raw_handle()); }
        let v = std::process::Command::new("cmd").args(["/c", "ver"]).creation_flags(0x08000000).output().map(|o| o.stdout.into_iter().filter(|b| b.is_ascii_graphic() || *b == b' ').map(char::from).collect::<String>()).unwrap_or_default();
        eprintln!("\n{} Penelope {} / {} / WebView2 {} / {}コア / {}", log::clock(), env!("CARGO_PKG_VERSION"), v.trim(), wry::webview_version().unwrap_or_else(|e| e.to_string()), std::thread::available_parallelism().map_or(0, |n| n.get()), if std::env::var_os("DOKUSHOKAI_AGAIN").is_some() { "開き直し" } else { "起動" });
    }
    #[cfg(target_os = "linux")] {
        use std::os::fd::IntoRawFd; unsafe extern "C" { fn dup2(a: i32, b: i32) -> i32; } let n = f.into_raw_fd(); unsafe { dup2(n, 2); }
        let pick = |f: &str, k: &str| std::fs::read_to_string(f).unwrap_or_default().lines().find_map(|l| l.strip_prefix(k).map(|v| v.trim_matches(|c: char| "=:\" \t".contains(c)).to_string())).unwrap_or_default(); let env = |k: &str| std::env::var(k).unwrap_or_default();
        eprintln!("\n{} Penelope {} / {} / Linux {} / {} {} / WebKitGTK {} / {} / {}コア / メモリ {} / {}", log::clock(), env!("CARGO_PKG_VERSION"), pick("/etc/os-release", "PRETTY_NAME"), std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim(), env("XDG_CURRENT_DESKTOP"), env("XDG_SESSION_TYPE"), wry::webview_version().unwrap_or_else(|e| e.to_string()), pick("/proc/cpuinfo", "model name"), std::thread::available_parallelism().map_or(0, |n| n.get()), pick("/proc/meminfo", "MemTotal"), if std::env::var_os("DOKUSHOKAI_AGAIN").is_some() { "開き直し" } else { "起動" });
    }
    #[cfg(target_os = "macos")] {
    use std::os::fd::IntoRawFd; unsafe extern "C" { fn dup2(a: i32, b: i32) -> i32; } let n = f.into_raw_fd(); unsafe { dup2(n, 2); }
    let run = |c: &str, a: &[&str]| std::process::Command::new(c).args(a).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().replace('\n', " ")).unwrap_or_default();
    eprintln!("\n{} Penelope {} / macOS {} / {} / {}コア / メモリ {}MB", log::clock(), env!("CARGO_PKG_VERSION"), run("/usr/bin/sw_vers", &["-productVersion"]), run("/usr/sbin/sysctl", &["-n", "machdep.cpu.brand_string"]), std::thread::available_parallelism().map_or(0, |n| n.get()), run("/usr/sbin/sysctl", &["-n", "hw.memsize"]).parse::<u64>().unwrap_or(0) >> 20);
    }
}
/// ふつうに開いたら自分の窓を出す。--port などを付けたときは、窓を出さずに動く
fn main() {
    let easy = std::env::args().len() == 1;
    #[cfg(app)] if easy { log(); #[cfg(windows)] if let Err(e) = start::inherit(&own(), &home()) { eprintln!("{e:#}"); win::alert(&format!("{e:#}")); std::process::exit(1) } }
    #[cfg(app)] {
        win::job(); if easy {
            let dir = home().join("data"); start::tongue(&dir); let (tx, rx) = std::sync::mpsc::channel(); let (t2, d2) = (tx.clone(), dir.clone());
            std::thread::spawn(move || match go(move |d| { let _ = tx.send(Ok(d)); }) { Ok(()) => { eprintln!("準備の側が先に終わりました"); drop(t2); win::send(win::Cmd::Quit) } Err(e) => { eprintln!("{e:#}"); start::undo(&d2); let b = start::BACK.lock().unwrap().clone(); win::send(win::Cmd::Fail(format!("{e:#}{}{b}", if b.is_empty() { "" } else { "\n\n" }))); let _ = t2.send(Err(e)); } });
            if let Err(e) = win::run(rx, &dir) { eprintln!("{e:#}"); win::alert(&format!("{e:#}")) } std::process::exit(0)
        }
    }
    if easy { start::tongue(&home().join("data")) }
    // 窓の無い Linux は開発用。窓の代わりに、このPCの中だけで開ける口から画面を出す
    let up = |d: std::sync::Arc<start::Door>| { let e = d.clone(); d.run.spawn(async move { let l = tokio::net::TcpListener::bind(("127.0.0.1", 8080)).await.unwrap(); println!("http://127.0.0.1:8080/"); axum::serve(l, axum::Router::new().fallback(move |q: axum::extract::Request| { let e = e.clone(); async move { e.ask(q).await } }).layer(axum::middleware::from_fn(web::here))).await }); };
    if let Err(e) = go(up) { eprintln!("{e:#}"); std::process::exit(1) }
}
/// いま題材にしている本を、訳すときに見せる一言にする。more は、相手の題材
fn about(s: &dokusho::Shelf, more: &[Vec<String>; 2]) -> (String, String) {
    let own = s.topic().unwrap_or_default(); let [j, e] = [0, 1].map(|i| names::mix(&[&own[i], &more[i]], 4)); let (j, e) = (if j.is_empty() { &e } else { &j }, if e.is_empty() { &j } else { &e }); if j.is_empty() { return general() }
    (format!("{}についての会話です。", j.iter().map(|x| format!("『{x}』")).collect::<String>()), format!("A conversation about {}.", e.join(" and ")))
}
/// 聞き取りに教える名前。用語表の名前を先に、足りない分は本に出てくる片仮名の語から
/// 題材の語と、この会で使う言葉の用語から、規則を組み立てる
/// 題材の書名の、英語と日本語。ファイル名に付いた書き手の名前などは落とす
fn titled(s: &dokusho::Shelf) -> Option<names::Pair> {
    let v = s.sources().ok()?; let (a, b) = v.iter().filter(|x| x.role == "book").find_map(|x| v.iter().find(|y| y.role == "book" && Some(&y.id) == x.translation_of.as_ref()).map(|y| (x, y)))?; let (e, j) = match (a.lang.as_str(), b.lang.as_str()) { ("en", "ja") => (a, b), ("ja", "en") => (b, a), _ => return None };
    let e = e.title.trim_start_matches(|c: char| !c.is_ascii_alphabetic()).trim().to_string(); let j = j.title.trim_end_matches(|c: char| c.is_ascii_digit() || " 上中下巻（）()".contains(c)); let j = j.rsplit([' ', '_', '　']).next().unwrap_or(j).to_string(); (e.contains(' ') && !j.is_empty()).then_some((e, j))
}
/// more は、相手からのコンテクスト。自分の資料にある語は、自分の資料の訳を使う
fn rules(s: &dokusho::Shelf, on: &std::collections::BTreeSet<String>, more: &names::Gift) -> Result<kisoku::prep::Kisoku> {
    let mut j = s.terms_json()?; let title = titled(s);
    if let Some(v) = j["terms"].as_array_mut() { let have: std::collections::HashSet<String> = v.iter().flat_map(|t| [&t["en"], &t["ja"]]).filter_map(|x| x.as_str()).map(str::to_lowercase).collect();
        for ((e, j), w) in title.iter().chain(&more.words).map(|p| (p, 12.)).chain(more.deck.iter().map(|p| (p, 6.))).filter(|(p, _)| !p.0.is_empty() && !p.1.is_empty() && !have.contains(&p.0.to_lowercase()) && !have.contains(&p.1.to_lowercase())) { v.push(serde_json::json!({"en": e, "ja": j, "en_forms": [e], "ja_forms": [j], "weight": w, "confidence": 1.0, "preferred": false})) } }
    kisoku::prep::Kisoku::with(&j.to_string(), &on.iter().map(String::as_str).collect::<Vec<_>>())
}
/// 英語の聞き違いを直すための名前
fn called(s: &dokusho::Shelf, more: &names::Gift) -> names::Names { let (v, by) = s.people().unwrap_or_default(); let mut n = names::Names::new(v.into_iter().chain(more.words.iter().chain(&more.deck).map(|p| p.0.clone())), if by.is_empty() { more.by.clone() } else { by }); n.title = titled(s); n }
fn words(k: &kisoku::prep::Kisoku, s: Option<&dokusho::Shelf>, n: usize) -> Vec<String> { let mut v = k.book.names(n); for w in s.and_then(|s| s.names(n).ok()).into_iter().flatten() { let w = format!("{w}={w}"); if v.len() < n && !v.contains(&w) { v.push(w) } } v }
/// 題材が決まっていないときの一言。場面を決めつけると、その場面の言葉に訳が寄るので、話し言葉だとだけ伝える
fn general() -> (String, String) { ("声に出した会話です。".into(), "A spoken conversation.".into()) }
fn go(up: impl FnOnce(std::sync::Arc<start::Door>)) -> Result<()> {
    #[cfg(windows)] {
        #[link(name = "kernel32")] unsafe extern "system" { fn GetCurrentProcess() -> *mut std::ffi::c_void; fn SetPriorityClass(h: *mut std::ffi::c_void, c: u32) -> i32; }
        unsafe { let h = GetCurrentProcess(); SetPriorityClass(h, 0x8000); fast(h) }
    }
    let mut o: HashMap<String, String> = HashMap::new(); let mut it = std::env::args().skip(1).peekable();
    while let Some(k) = it.next() { let k = k.strip_prefix("--").with_context(|| format!("分からない指定です: {k}"))?.to_string(); if let Some((a, b)) = k.split_once('=') { o.insert(a.into(), b.into()); } else { let v = it.next_if(|v| !v.starts_with("--")).unwrap_or_else(|| "1".into()); o.insert(k, v); } }
    let exe = std::env::current_exe()?.parent().unwrap().to_path_buf(); let here = bundle(&std::env::current_exe()?).map_or(exe.clone(), |b| b.join("Contents/Resources")); let home = home(); let t0 = Instant::now();
    // 何も指定せずに開いたら、窓の中で設定を聞き、その内容で始める
    let mut door = None; let easy = o.is_empty();
    if easy {
        let dir = home.join("data"); let cant = || l("このフォルダに書き込めません。デスクトップなどに移してください", "Cannot write to this folder. Please move it to the desktop, for example"); std::fs::create_dir_all(&dir).with_context(cant)?;
        match start::alone(&dir).with_context(cant)? { Some(f) => std::mem::forget(f), None => { eprintln!("もう開いているので、その窓を前に出して終わります"); #[cfg(app)] win::front(); return Ok(()) } } start::undo(&dir); let m = fetch::place(&here, &own()); model::tidy_up(&m); let d = start::Door::open(&dir, m.clone())?; up(d.clone()); let mut s = d.wait()?;
        while let Err(e) = fetch::get(&here.join("models"), &m, &s) { eprintln!("{e:#}"); s = d.retry(&format!("{e:#}"))? } // 取れなかったときは、設定の画面に戻って、言葉を戻すか、やり直せるようにする
        door = Some(d); let mut p = |k: &str, v: String| { o.insert(k.into(), v); };
        if std::env::var_os("PENELOPE_NO_MIC").is_some() { p("test", "1".into()) } // 窓を、マイクを開かずに確かめるとき
        p("mt", s.mt.clone()); if let Some(e) = s.ears.get(&s.lang) { p("ear", e.clone()) } p("name", s.name.trim().into()); p("lang", s.lang.clone()); if !s.read.is_empty() { p("read", s.read.clone()) } if !s.mic.is_empty() { p("mic", s.mic.clone()) }
        p("club", home.join("kai").to_string_lossy().into()); p("models", m.to_string_lossy().into()); if m.join("e5/model.onnx").exists() { p("model", m.join("e5").to_string_lossy().into()) }
    }
    let get = |k: &str, d: &str| o.get(k).cloned().unwrap_or_else(|| d.into()); let path = |k: &str, d: PathBuf| o.get(k).map(PathBuf::from).unwrap_or(d);
    let models = path("models", here.join("models")); let lang = get("lang", "ja"); let read = get("read", &lang); let way = lang::find(&lang).map_or("", |x| x.ear); anyhow::ensure!(!way.is_empty() && lang::find(&read).is_some(), "{}: {lang} {read}", l("対応していない言葉です", "Unsupported language")); let name = get("name", if lang == "ja" { "わたし" } else { "Me" }); let cores = std::thread::available_parallelism().map_or(4, |n| n.get()) as i32; let th: i32 = get("threads", "0").parse()?; let th = if th > 0 { th } else { quick(cores) };
    if let Some(t) = o.get("probe") { return model::probed(std::path::Path::new(t), &models) } // 足したモデルを、別のプロセスで試すとき
    let book = path("book", here.join("book.json")); 
    // 会の本。あれば用語表もそこから取り、本が足されたら読み直す。意味の検索は、聞き取りと同じ計算部品を使う
    let ort = if cfg!(target_os = "macos") { exe.join("../Frameworks/libonnxruntime.dylib") } else { exe.join(if cfg!(windows) { "onnxruntime.dll" } else { "libonnxruntime.so" }) }; if std::env::var_os("ORT_DYLIB_PATH").is_none() && ort.exists() { unsafe { std::env::set_var("ORT_DYLIB_PATH", &ort) } }
    let shelf = match o.get("club") { Some(c) => { let m = o.get("model").map(PathBuf::from); Some(dokusho::Shelf::open(c, path("jisho", PathBuf::from(c).join("jisho")), m.as_deref(), 2, false)?) } None => None };
    let kisoku = match &shelf { Some(s) => rules(s, &lang::extra([lang.as_str(), &read]), &Default::default())?, None => kisoku::prep::Kisoku::load(&book)? }; let t = shelf.as_ref().map_or_else(general, |s| about(s, &Default::default())); let topic = (get("topic-ja", &t.0), get("topic-en", &t.1)); let names: usize = get("names", "120").parse()?;
    // コアの少ないPCでは、聞き取りと翻訳を同時に走らせると奪い合いで遅くなるので、順番に使う
    let one = std::sync::Arc::new(std::sync::Mutex::new(())); let two = if cores < 10 { one.clone() } else { Default::default() }; let em = model::pick(&models, &get("ear", ""), &lang); let tm = model::pick(&models, &get("mt", ""), "");
    // 足したモデルを読み込む間は、印を置く。落ちて印が残っていたら、次はおすすめに戻して開く
    let dir = home.join("data"); let mark = |k: &str, m: &model::Model| if easy { start::trying(&dir, m.own().then_some((k, m.name.as_str()))) }; mark("mt", &tm);
    let mt = mt::Mt::load(tm.main(&models), th, two, &tm.kind)?; mark("ear", &em);
    if let Some(f) = o.get("translate") { // 照合用: {lang,plain,terms,ctx} の行を訳す
        for l in std::fs::read_to_string(f)?.lines() { let d: serde_json::Value = serde_json::from_str(l)?; let from = d["lang"].as_str().unwrap(); let to = d["to"].as_str().unwrap_or(if from == "ja" { "en" } else { "ja" }); let terms: Vec<(String, String)> = serde_json::from_value(d["terms"].clone())?; let c = d["ctx"].as_str().unwrap().to_string(); let t = Instant::now(); if let Some(old) = d["old"].as_str() { let (c0, c1) = ((old.to_string(), old.to_string()), (c.clone(), c)); let p = |c| mt.prompt(d["plain"].as_str().unwrap(), &terms, from, to, &[], c); let was = match d["was"].as_str() { Some(w) => w.to_string(), None => mt.ask(p(&c0), "", None)? }; let t = Instant::now(); let r = mt.again(&mt::Again { old: p(&c0), new: p(&c1), was: &was }, || true)?; println!("{}", serde_json::json!({"id": d["id"], "was": was, "new": r, "ms": t.elapsed().as_millis() as u64})); continue }
            let r = match d["fixed"].as_str() { Some(f) => f.to_string(), None => mt.ask(mt.prompt(d["plain"].as_str().unwrap(), &terms, from, to, &[], &(c.clone(), c)), d["guess"].as_str().unwrap_or(""), None)? }; println!("{}", serde_json::json!({"id": d["id"], "out": r, "ms": t.elapsed().as_millis() as u64})) }
        return Ok(())
    }
    let data = path("data", home.join("data")); let list = words(&kisoku, shelf.as_deref(), names); let ear = if em.kind == "haas" { ear::Ear::Ja(Box::new(ear::Haas::new(path("haas", exe.join(if cfg!(windows) { "haas-gguf.exe" } else { "haas-gguf" })), em.main(&models), path("words", o.get("club").map_or(here.join("ja_words.txt"), |c| PathBuf::from(c).join("ja_words.txt"))), app::first(&data, &kisoku, &list), &em.id, th.min(4))?)) } else { ear::Ear::One(ear::Onnx::open(&models, &em, &lang, 4.min(cores))?) };
    let ear2 = match model::second(&lang).filter(|x| em.id != *x) { Some(x) => Some(ear::Onnx::open(&models, &model::pick(&models, x, &lang), &lang, 2).inspect_err(|_| if easy { start::trying(&dir, None) })?), None => None };
    let file = o.get("file").cloned(); let limit: usize = get("limit", "100000").parse()?;
    let (app, rx) = app::App::new(name.clone(), lang, read, data, models, o.contains_key("test"), file.is_some(), kisoku, ear, ear2, mt, topic, get("pause", "0.12").parse()?, get("end", "0.7").parse()?, get("early", "1.2").parse()?, one).inspect_err(|_| if easy { start::trying(&dir, None) })?; app.base(list); if easy { start::trying(&dir, None) }
    let a = app.clone(); std::thread::spawn(move || if let Err(e) = a.listen(rx) { eprintln!("声の区切りが止まりました: {e:#}") });
    eprintln!("部品の準備 {}ms", t0.elapsed().as_millis()); #[cfg(mic)] if file.is_none() && !o.contains_key("test") { let (a, m) = (app.clone(), o.get("mic").cloned()); std::thread::spawn(move || ear::hold(m, a)); }
    if let Some(f) = file { let a = app.clone(); std::thread::spawn(move || { for p in f.split(';') { match ear::file(std::path::Path::new(p)).map(|mut x| { x.truncate(limit * 16000); x }) { Ok(x) => { println!("聞いています: {p}（{}秒）", x.len() / 16000); a.play(&x) } Err(e) => eprintln!("{p}: {e:#}") } } println!("聞き取りが終わりました。/check で確かめられます。") }); }
    app.log.lock().unwrap().every = get("cut", "1800").parse()?; #[cfg(app)] { let a = app.clone(); win::end(move || { a.friends.lock().unwrap_or_else(|e| e.into_inner()).again(); a.save() }) }
    { let a = app.clone(); std::thread::spawn(move || { let mut n = 0u32; loop { std::thread::sleep(std::time::Duration::from_millis(200)); a.tick(); n += 1; if n % 5 == 0 { a.friends.lock().unwrap().again() } if n % 5 == 0 && (n % 50 == 0 || a.old()) { a.save() } } }); }
    if let Some(s) = shelf.clone() { let a = app.clone(); std::thread::spawn(move || { let Ok(c) = dokusho::db::open(&s.dir) else { return }; let (mut r, mut on, mut had, mut last) = (dokusho::db::rev(&c), a.tongues(), names::Gift::default(), Instant::now()); a.call(called(&s, &had)); let hold = || a.hold(s.topic().unwrap_or_default(), s.deck(90).unwrap_or_default()); hold(); loop { std::thread::sleep(std::time::Duration::from_secs(1)); let n = dokusho::db::rev(&c); let mut t = on.clone(); t.extend(a.tongues()); 
            // 相手から届いた題材や、会話に出た語は、少しためてからまとめて入れる
            let g = a.gifts(); if n != r || t != on || g != had && last.elapsed().as_secs() >= 10 { if n != r { hold() } match rules(&s, &t, &g) { Ok(k) => { a.call(called(&s, &g)); let kana = |v: &[names::Pair]| v.iter().map(|p| p.1.as_str()).filter(|w| kisoku::re::has("^[ァ-ヶー・]{4,}$", w)).map(|w| format!("{w}={w}")).collect::<Vec<_>>(); let mut w = kana(&g.words); for x in names::mix(&[&words(&k, Some(&s), names), &kana(&g.deck)], names) { if !w.contains(&x) { w.push(x) } } w.truncate(names.max(1)); a.learn(k, about(&s, &g.topic), w); r = n; on = t; had = g; last = Instant::now() } Err(e) => eprintln!("用語表を読み直せません: {e:#}") } } } }); }
    let port = get("port", "8080"); let lp: u16 = get("link-port", "0").parse()?; let join = o.get("join").cloned();
    tokio::runtime::Runtime::new()?.block_on(async move {
        let link = link::Link::open(app.clone(), lp).await?; if let Some(j) = join { for t in j.split(',') { link.join(t)? } }
        let r = web::router(app.clone(), link.clone(), shelf); if let Some(d) = door { d.show(r); return std::future::pending().await } // 終わるときは、窓がアプリごと終わらせる
        println!("{name}: http://127.0.0.1:{port}/"); axum::serve(tokio::net::TcpListener::bind(format!("127.0.0.1:{port}")).await?, web::tests(r, app, link)).await?; Ok(())
    })
}
