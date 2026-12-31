//! 画面。htmx に、できあがったHTMLの断片を渡す。窓とは直接やりとりし、ふつうに開いたときは通信の口を開かない。
use crate::{app::{App, Ev}, link::Link};
use std::sync::atomic::Ordering::SeqCst;
use axum::{Form, Router, body::Bytes, extract::{DefaultBodyLimit, Query, State}, http::{StatusCode, header}, response::{Html, IntoResponse, Response}, routing::{get, post}};
use dokusho::l;
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc, time::Duration};
type S = State<(Arc<App>, Arc<Link>)>;
pub fn esc(s: &str) -> String { s.chars().fold(String::new(), |mut o, c| { match c { '<' => o += "&lt;", '>' => o += "&gt;", '&' => o += "&amp;", '"' => o += "&quot;", '\'' => o += "&#39;", c if c < ' ' => o.push(' '), c => o.push(c) } o }) }
/// 画面の1行。識別子、中身の印、HTML
type Row = (String, String, String);
fn hash(t: impl std::hash::Hash) -> String { use std::hash::Hasher; let mut h = std::hash::DefaultHasher::new(); t.hash(&mut h); format!("{:x}", h.finish()) }
fn put(id: String, rest: String) -> Row { let h = hash(&rest); let t = format!("<div id='{id}' data-h='{h}'{rest}</div>"); (id, h, t) }
/// 画面にいまある行との違いだけを渡す。順番が変わったときは、全部を送り直す
fn diff(old: &[(&str, &str)], new: &[Row]) -> Option<String> {
    let gone = new.first().and_then(|n| old.iter().position(|o| o.0 == n.0)); let left = gone.map_or(0, |g| old.len() - g);
    let Some(g) = gone.filter(|g| left <= new.len() && old[*g..].iter().zip(new).all(|(a, b)| a.0 == b.0)) else { return (!old.is_empty() || !new.is_empty()).then(|| format!("<div id=rows hx-swap-oob=innerHTML>{}</div>", new.iter().map(|x| x.2.as_str()).collect::<String>())) };
    let mut o: String = old[..g].iter().map(|x| format!("<div id='{}' hx-swap-oob=delete></div>", esc(x.0))).collect(); for (a, b) in old[g..].iter().zip(new) { if a.1 != b.1 { o += &b.2.replacen("<div ", "<div hx-swap-oob=true ", 1) } }
    if left < new.len() { o += "<div hx-swap-oob='beforeend:#rows'>"; for x in &new[left..] { o += &x.2 } o += "</div>" } (!o.is_empty()).then_some(o)
}
fn row(a: &App, e: &Ev) -> Row {
    // 自分の発言は、どう聞き取られ、どう訳されたかを並べる。違っていたら、そのまま言い直せる
    let me = e.who == a.name; let see = if me { &a.lang } else { &a.read }; let out = if me { format!("<span class='o out' dir=auto>{}</span>", if e.out.is_empty() { "…".into() } else { esc(&e.out) }) } else { String::new() };
    let out = if !me && e.lang == *see && e.to == a.lang && a.lang != a.read && !e.out.is_empty() { format!("<span class='o out' dir=auto>{}</span>", esc(&e.out)) } else { out };
    let raw = if e.lang != *see || (!e.plain.is_empty() && e.plain != e.text) { format!("<i class=src dir=auto>{}</i>", if e.lang != *see { spoken(a, e, &e.text) } else { esc(&e.text) }) } else { String::new() }; let again = e.again.is_some(); let late = if me && e.lang != e.to && e.maybe.as_ref().is_some_and(|m| m.0 == e.own()) { maybe(e, &e.to) } else { String::new() }; // 自分の発言にも、相手に出た候補を見せる
    put(format!("u{}", hash(&e.id)), format!(" class='u {}{}'>{}{}</b><span class={} dir=auto>{}</span>{out}{}{raw}{late}", if me { "me" } else { "" }, if again { " old" } else { "" }, a.look.read().unwrap().name(&e.who), if again { l("（言い直す前）", " (said again below)") } else { "" }, if me || e.lang == *see { "src" } else { "out" }, if e.lang == *see { spoken(a, e, &e.line(see)) } else { esc(&e.line(see)) }, maybe(e, see)))
}
/// 別の候補。訳だけの候補なら、話した言葉の側には、元の文と同じなので出さない
fn maybe(e: &Ev, l: &str) -> String { e.maybe(l).filter(|m| *m != e.own()).map_or(String::new(), |m| format!("<small>{}{}</small>", if l == "ja" { "もしかすると: " } else { "Maybe: " }, esc(m))) }
/// 字幕だけの窓の中身。見た目も一緒に渡すので、選び直すとすぐ変わる
fn over(a: &App, sample: bool) -> Row {
    let v = a.look.read().unwrap().clone(); let t = crate::app::now(); let l = if sample { v.cast().into_iter().filter(|n| v.all || *n == a.name).map(|who| Ev { who, lang: "ja".into(), to: "en".into(), text: "考えることは、何の役に立つんでしょうか。".into(), out: "What is thinking good for?".into(), ..Default::default() }).take(v.lines).collect() } else { a.recent(v.lines, |e| (v.all || e.who == a.name) && (v.hold == 0 || t.saturating_sub(e.got) < v.hold * 1_000_000)) };
    put("s".into(), ">".to_string() + &v.css() + &l.iter().map(|e| { let o = if sample || e.lang == a.read { &e.to } else { &a.read }; let mut s = v.name(&e.who) + "</b>"; if v.show != "out" { s += &format!("<p class=src dir=auto>{}</p>", esc(&e.line(&e.lang))) } if v.show != "src" { s += &format!("<p class=out dir=auto>{}{}</p>", esc(&e.line(o)), maybe(e, o)) } format!("<div class='u{}'>{s}</div>", if e.again.is_some() { " old" } else { "" }) }).collect::<String>())
}
#[derive(Deserialize)] struct Next { #[serde(default)] over: bool, #[serde(default)] sample: bool, /** 画面を読み込んだときの、記録の区切りの数 */ g: u64, /** 画面にいまある行と、その中身の印 */ #[serde(default)] h: String }
/// 画面にある分から変わるまで待って、違いを渡す。変わらなければ、何も渡さずにいったん返す
async fn next(State((a, _)): S, Query(v): Query<Next>) -> Response {
    let old: Vec<_> = v.h.split(',').filter_map(|x| x.split_once('.')).collect(); let (mut ch, mut cuts) = (a.changed.subscribe(), a.cuts.subscribe());
    for _ in 0..15 {
        // 会話の記録を区切ったら、画面を読み込み直させる。長く開いたままだと、画面の部品がメモリをためるため
        if *cuts.borrow_and_update() != v.g { return [("hx-refresh", "true")].into_response() } ch.borrow_and_update();
        let new = if v.over { vec![over(&a, v.sample)] } else { a.recent(60, |_| true).iter().map(|e| row(&a, e)).collect() }; if let Some(t) = diff(&old, &new) { return Html(t).into_response() }
        tokio::select! { _ = ch.changed() => {}, _ = cuts.changed() => {}, _ = tokio::time::sleep(Duration::from_secs(1)) => {} }
    }
    StatusCode::NO_CONTENT.into_response()
}
const HEAD: &str = "<!doctype html><html><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Penelope</title><link rel=icon type=image/svg+xml href=/favicon.svg><script src=/htmx.js></script><script src=/app.js></script>";
/// どの画面にも付く上の帯。画面の切り替えと、言葉の切り替え
pub fn shell(at: &str, body: &str) -> String {
    let en = l("", "e") == "e"; let mut n = String::new();
    if !at.is_empty() { for (p, t) in [("/", l("字幕", "Subtitles")), ("/books", l("資料と辞書", "Materials & dictionaries")), ("/connect", l("つなぐ", "Connect")), ("/window", l("字幕の窓", "Subtitle window")), ("/setup", l("設定", "Settings")), ("/help", l("使い方", "Help"))] { n += &format!("<a href='{p}'{}>{t}</a>", if p == at { " class=now" } else { "" }) } }
    format!("{HEAD}<link rel=stylesheet href=/style.css><header><nav>{n}</nav></header>{}{body}", if at.is_empty() { "" } else { "<div id=bar><div id=mic hx-get=/mic hx-trigger='load, every 200ms'></div><div id=peers hx-get=/peers hx-trigger='load, every 1s'></div></div>" }).replacen("<html>", if en { "<html lang=en>" } else { "<html lang=ja>" }, 1)
}
fn copy(v: &str) -> String { format!("<input class=copy readonly value='{}' onclick=\"this.select();document.execCommand('copy');this.nextElementSibling.textContent='{}'\"><em></em>", esc(v), l("コピーしました", "Copied")) }
async fn home(State((a, _)): S) -> Html<String> { let look = a.look.read().unwrap().tint(); Html(shell("/", &format!("<style>{look}</style>{}<main class=talk><div id=rows></div></main><script>follow('g={}')</script><footer><button hx-post=/record hx-target='next span'>{}</button> <span></span></footer>", { let b = crate::start::BACK.lock().unwrap(); if b.is_empty() { String::new() } else { format!("<p class=bad style='margin:6px 16px;font-size:16px'>{}</p>", esc(&b)) } }, *a.cuts.borrow(), l("会話の記録を開く（XLIFF）", "Open the conversation record (XLIFF)")))) }
async fn code(State((_, k)): S) -> Html<String> { Html(copy(&k.ticket().await)) }
/// 相手と分け合っている題材と用語。変わったときだけ、画面が取り直す
fn shared(a: &App, k: &Link) -> String {
    let hide = a.hide.load(SeqCst); let mut b = format!("<p>{}</p><label class=ui><input type=checkbox name=on hx-post=/share hx-trigger=change{}> {}</label>", l("題材の題名と、資料から取った用語や人名を分け合い、全員の聞き取りと訳に使います。同じ語が自分の資料にもあれば、自分の資料の訳を使います。資料の本文は送りません。", "The titles of your topic materials, and terms and names taken from them, are shared and used for everyone's speech recognition and translation. If your own materials have the same term, yours is used. The text of the materials is never sent."), if hide { "" } else { " checked" }, l("自分の資料の題名と用語を、つないだ相手に渡す", "Share titles and terms from my materials with the people I connect to"));
    let card = |who: &str, g: &crate::names::Gift| { let t: Vec<String> = crate::names::mix(&[&g.topic[0], &g.topic[1]], 6).iter().map(|t| esc(t)).collect(); let w: String = g.words.iter().chain(g.deck.iter().filter(|p| !g.words.contains(p))).map(|p| format!("<span>{}</span>", esc(&[p.0.as_str(), p.1.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" = ")))).collect();
        format!("<h3>{}</h3><p>{}: {}</p>{}", esc(who), l("題材", "Topic"), if t.is_empty() { l("なし", "none").into() } else { t.join(" / ") }, if w.is_empty() { String::new() } else { format!("<div class='chips shared'>{w}</div>") }) };
    b += &card(&if hide { format!("{}{}", a.name, l("（渡していません）", " (not shared)")) } else { a.name.clone() }, &a.card()); let p = k.peers.lock().unwrap(); for (i, g) in a.given.lock().unwrap().iter() { if let Some(p) = p.iter().find(|p| p.0.to_string() == *i) { b += &card(&p.1.name, g) } }
    let h = { use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); b.hash(&mut h); h.finish() }; format!("<div id=shared hx-get='/shared?h={h:x}' hx-trigger='every 2s' hx-target=this hx-swap=outerHTML>{b}</div>")
}
async fn context(State((a, k)): S, Query(v): Query<HashMap<String, String>>) -> Response { let t = shared(&a, &k); if v.get("h").is_some_and(|h| t.contains(&format!("h={h}'"))) { StatusCode::NO_CONTENT.into_response() } else { Html(t).into_response() } }
/// 相手に渡すかどうかを切り替える。やめたら、相手の側からも消える
async fn share(State((a, k)): S, Form(f): Form<HashMap<String, String>>) -> Html<String> { let hide = !f.contains_key("on"); a.hide.store(hide, SeqCst); let mut s = crate::start::Set::load(&a.dir); s.hide = hide; let _ = s.save(&a.dir); a.tell(); Html(shared(&a, &k)) }
/// あとの話で前の発言を訳し直すか。選ぶとすぐ効く
fn later(a: &App) -> String { format!("<p>{}</p><label class=ui><input type=checkbox name=on hx-post=/later hx-trigger=change hx-swap=none{}> {}</label>", l("あとの話を聞いて初めて意味がわかる発言があります。自分の発言を、そのあとの話も見て訳し直し、訳が変わったときは「もしかすると」と添えて出します。元の訳は残ります。見直すのは6つ前、40秒前までの自分の発言です。だれも話していない間に行うので、いまの字幕は遅れません。", "Some lines only make sense once you hear what comes next. Penelope translates your earlier lines again with what was said later, and when the translation changes, it adds the new one after \"Maybe\". The first translation stays. It looks back up to 6 lines and 40 seconds, only at your own lines. It works while nobody is waiting for a translation, so current subtitles are not delayed."), if a.stay.load(SeqCst) { "" } else { " checked" }, l("あとの話で、前の訳を見直す", "Review earlier translations")) }
async fn review(State((a, _)): S, Form(f): Form<HashMap<String, String>>) -> StatusCode { let stay = !f.contains_key("on"); a.stay.store(stay, SeqCst); let mut s = crate::start::Set::load(&a.dir); s.stay = stay; if s.save(&a.dir).is_ok() { StatusCode::NO_CONTENT } else { StatusCode::INTERNAL_SERVER_ERROR } }
/// 聞き違いかもしれない語に印を付けるか。選ぶとすぐ効く
fn doubts(a: &App) -> String { format!("<p>{}</p><label class=ui><input type=checkbox name=on hx-post=/doubts hx-trigger=change hx-swap=none{}> {}</label>", l("聞き取りに自信がない語に、点線の下線を付けます。自分の発言に付いていて、違っていたら、そのまま言い直してください。付くのは、日本語、英語、ヨーロッパの15の言葉を、おすすめのモデルで聞き取ったときです。印の付いた語が正しいことも、印のない語が間違っていることもあります。", "Words that Penelope is not sure it heard correctly get a dotted underline. If one of your own words is wrong, just say it again. This works for Japanese, English and 15 European languages with the recommended speech models. An underlined word can still be right, and a word with no underline can still be wrong."), if a.trust.load(SeqCst) { "" } else { " checked" }, l("聞き違いかもしれない語に印を付ける", "Mark words that may be misheard")) }
async fn doubt(State((a, _)): S, Form(f): Form<HashMap<String, String>>) -> StatusCode { let trust = !f.contains_key("on"); a.trust.store(trust, SeqCst); a.changed.send_modify(|v| *v += 1); let mut s = crate::start::Set::load(&a.dir); s.trust = trust; if s.save(&a.dir).is_ok() { StatusCode::NO_CONTENT } else { StatusCode::INTERNAL_SERVER_ERROR } }
/// 話したままの文。聞き違いかもしれない語に下線を付ける
fn spoken(a: &App, e: &Ev, t: &str) -> String {
    if e.unsure.is_empty() || a.trust.load(SeqCst) { return esc(t) } let mark = |w: &str| format!("<u title='{}'>{}</u>", l("聞き違いかもしれません", "May be misheard"), esc(w));
    if crate::ear::solid(&e.lang) {
        // 整えた文では、同じ字の並びの数が変わっていると、どれのことか決まらない
        let mut v: Vec<(usize, usize)> = e.unsure.iter().filter(|u| t == e.text || crate::ear::spots(t, &u.0).count() == crate::ear::spots(&e.text, &u.0).count()).filter_map(|u| crate::ear::spots(t, &u.0).nth(u.1).map(|i| (i, i + u.0.len()))).collect(); v.sort();
        let (mut o, mut i) = (String::new(), 0); for (a, b) in v { if a >= i { o += &esc(&t[i..a]); o += &mark(&t[a..b]); i = b } } return o + &esc(&t[i..])
    }
    let mut n: HashMap<String, usize> = HashMap::new();
    t.split(' ').map(|w| { let b = crate::ear::bare(w); let k = n.entry(b.clone()).or_insert(0); let hit = !b.is_empty() && e.unsure.iter().any(|u| u.0 == b && u.1 == *k); *k += 1; if hit { mark(w) } else { esc(w) } }).collect::<Vec<_>>().join(" ")
}
/// 言い直しをさかのぼる深さ。選ぶとすぐ効く
const DEEP: ([usize; 5], [u64; 5]) = ([0, 1, 3, 5, 10], [10, 25, 60, 120, 300]);
fn depth(a: &App) -> String {
    let (n, s) = crate::start::Set::load(&a.dir).back.unwrap_or((kisoku::talk::BACK.0, kisoku::talk::BACK.1 / 1000)); let en = l("", "e") == "e"; let opt = |v: String, t: String, on: bool| format!("<option value={v}{}>{t}</option>", if on { " selected" } else { "" });
    format!("<form hx-post=/depth hx-trigger=change hx-swap=none><p>{}</p><label>{}<select name=n>{}</select></label><label>{}<select name=s>{}</select></label></form>", l("自分が言い直したとき、前の発言のどこまでさかのぼって訂正するかを決めます。両方の範囲に入る発言だけを訂正します。訂正した発言は、つないだ相手の画面でも薄くなります。選ぶとすぐ反映されます。", "When you correct yourself, this decides how far back an earlier line can be corrected. A line must be within both limits. A corrected line is dimmed on everyone's screen. Changes take effect at once."),
        l("さかのぼる発言の数（自分の発言だけを数えます）", "How many of your own lines to look back"), DEEP.0.iter().map(|x| opt(x.to_string(), match x { 0 => l("訂正しない", "Do not correct").into(), 1 if en => "1 line".into(), x if en => format!("{x} lines"), x => format!("{x}つ前まで") }, *x == n)).collect::<String>(),
        l("さかのぼる時間", "How far back in time"), DEEP.1.iter().map(|x| opt(x.to_string(), if en { format!("{x} seconds") } else { format!("{x}秒前まで") }, *x == s)).collect::<String>())
}
#[derive(Deserialize)] struct Deep { n: usize, s: u64 }
async fn deep(State((a, _)): S, Form(f): Form<Deep>) -> StatusCode { if !DEEP.0.contains(&f.n) || !DEEP.1.contains(&f.s) { return StatusCode::BAD_REQUEST } let mut s = crate::start::Set::load(&a.dir); s.back = Some((f.n, f.s)); let ok = s.save(&a.dir).is_ok(); a.reach(f.n, f.s); if ok { StatusCode::NO_CONTENT } else { StatusCode::INTERNAL_SERVER_ERROR } }
async fn connect(State((a, k)): S) -> Html<String> {
    Html(shell("/connect", &(format!("<main><h1>{}</h1><p>{}</p>{}<p>{}</p><form hx-post=/join hx-target='#joined'><input name=ticket placeholder='{}' autocomplete=off><button>{}</button> <span id=joined></span></form><p>{}</p>", l("相手とつなぐ", "Connect to the others"),
        l("1. 下の合言葉を押すとコピーできます。LINEやDiscordなどで相手に送ってください。", "1. Click the invitation code below to copy it, and send it to the others by chat or email."), format!("<div hx-get=/code hx-trigger=load>{}</div>", l("用意しています…", "Getting it ready…")),
        l("2. 相手から合言葉をもらったときは、ここに貼って「参加する」を押します。どちらか片方がすればつながります。", "2. If someone sent you a code, paste it here and press \"Join\". Only one side needs to do this."), l("もらった合言葉", "Code you received"), l("参加する", "Join"),
        l("はじめての人が来ると、上に「入れる」と「断る」が出ます。前に会った人は、そのまま入ります。3人目からは、だれか1人とつなげば全員とつながります。", "When someone new arrives, you can let them in or refuse at the top. People you have met before come straight in. A third person only needs to connect to one of you.")) + &format!("<p><small>{}</small></p>", crate::start::relay()) + &format!("<details><summary>{}</summary><p>{}</p><button hx-post=/fresh hx-target=body>{}</button></details>", l("別の集まりで使うとき", "Starting a different group"),
        l("一度つないだ相手とは、次からは自動でつながります。別の人たちと使うときは、下のボタンで合言葉を新しくしてください。いままでの相手とは、自動ではつながらなくなります。ただし、新しい集まりに前の相手とつながっている人がいると、その人を通じてまたつながり、発言が届きます。それを防ぐには、つなぐ前に、新しい集まりの全員が合言葉を新しくしてください。知り合いと2人の言葉は残ります。アプリは10秒ほどで開き直します。", "People you have connected to before reconnect automatically. To use Penelope with a different group, click the button below to get a new invitation code. Earlier contacts will no longer connect automatically. But if someone in the new group is still connected to them, you will be connected again through that person, and they will see what you say. To prevent this, everyone in the new group should get a new code before connecting. People you have met and the terms you share are kept. The app reopens in about 10 seconds."), l("合言葉を新しくする", "Get a new invitation code")) + &format!("<h2>{}</h2>{}<h2>{}</h2>{}", l("相手", "People here"), crate::who::page(&k), l("知り合い", "People you have met"), crate::who::friends(&a)) + &format!("<h2>{}</h2>", l("共有しているコンテクスト", "Shared context")) + &shared(&a, &k) + "</main>")))
}
/// いまの分まで書き出して、記録のファイルがあるフォルダを開く
async fn record(State((a, _)): S) -> Html<String> {
    let p = { let a = a.clone(); tokio::task::spawn_blocking(move || { a.save(); a.record() }).await.ok().flatten() }; let Some(p) = p else { return Html(l("まだ会話がありません", "There is no conversation yet").into()) };
    #[cfg(windows)] if !a.test { use std::os::windows::process::CommandExt; let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn(); } #[cfg(target_os = "macos")] if !a.test { let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(&p).spawn(); } #[cfg(all(target_os = "linux", app))] if !a.test && let Some(d) = p.parent() { let d = d.to_path_buf(); std::thread::spawn(move || { let _ = std::process::Command::new("xdg-open").arg(d).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).status(); }); } Html(esc(&p.display().to_string()))
}
/// 開き直すまでの画面。開き直せなかったら、そこで知らせる
fn reopening() -> String { format!("<main hx-get=/again hx-trigger='every 1s'><h1>{}</h1></main>", l("開き直しています", "Restarting")) }
async fn again() -> Response {
    if !crate::start::STUCK.load(SeqCst) { return StatusCode::NO_CONTENT.into_response() }
    ([("hx-retarget", "main"), ("hx-reswap", "outerHTML")], format!("<main><h1>{}</h1><p>{}</p><p><a href=/>{}</a></p></main>", l("開き直せませんでした", "Could not restart"), l("設定は保存しました。Penelopeを終了して、もう一度開くと、新しい設定になります。いまの会話は、このまま続けられます。", "Your settings are saved. Quit Penelope and open it again to use them. You can also carry on with the current conversation."), l("字幕に戻る", "Back to subtitles"))).into_response()
}
async fn fresh(State((_, k)): S) -> Html<String> { Html(match k.fresh() { Ok(()) => { crate::start::again(); shell("/setup", &reopening()) } Err(e) => esc(&e.to_string()) }) }
async fn window(State((a, _)): S) -> Html<String> {
    let mac = cfg!(target_os = "macos");
    Html(shell("/window", &format!("<main class=two><section><h1>{}</h1><p>{}</p><button hx-post=/window/open hx-swap=none>{}</button><p>{}</p><p>{}</p><iframe src='/over?sample=true'></iframe></section><section><h1>{}</h1><p>{}</p><div id=look>{}</div></section></main>", l("字幕の窓", "Subtitle window"),
        l("字幕だけを出す、別の窓を開きます。配信や録画に重ねるときに使います。", "Opens a separate window with only the subtitles, to lay over a stream or a recording."), l("字幕の窓を開く", "Open the subtitle window"),
        if mac { l("OBSでは「ソース」の＋から「macOS スクリーンキャプチャ」を選び、方法を「ウィンドウキャプチャ」、ウィンドウを「Penelope Subtitles」にします。", "In OBS, press + under Sources and choose macOS Screen Capture. Set the method to Window Capture and the window to \"Penelope Subtitles\".") } else if cfg!(target_os = "linux") { l("OBSでは「ソース」の＋から「画面キャプチャ (PipeWire)」か「ウィンドウキャプチャ (PipeWire)」を選び、「Penelope Subtitles」の窓を選びます。X11では「ウィンドウキャプチャ (Xcomposite)」です。", "In OBS, press + under Sources, choose Screen Capture (PipeWire) or Window Capture (PipeWire), and pick the \"Penelope Subtitles\" window. On X11, use Window Capture (Xcomposite).") } else { l("OBSでは「ソース」の＋から「ウィンドウキャプチャ」を選び、ウィンドウを「Penelope Subtitles」にします。真っ黒に映るときは、キャプチャ方法を「Windows 10」にします。", "In OBS, press + under Sources, choose Window Capture, and pick \"Penelope Subtitles\". If it looks black, set the capture method to \"Windows 10\".") },
        l("背景を消すには、そのソースに「クロマキー」フィルタを付けます。窓は最小化せず、開いたままにしてください。", "To remove the background, add a Chroma Key filter to that source. Keep the window open and do not minimise it."),
        l("見た目", "Appearance"), l("選ぶとすぐ反映されます。名前の色は、話す人ごとに自動で決まります。", "Changes take effect at once. Each speaker's name colour is chosen automatically."), a.look.read().unwrap().form())))
}
/// 字幕だけの窓を開く
async fn open() -> StatusCode { #[cfg(app)] crate::win::send(crate::win::Cmd::Over); StatusCode::NO_CONTENT }
async fn setup(State((a, _)): S) -> Html<String> {
    let m = tokio::task::spawn_blocking(crate::ear::mics).await.unwrap_or_default(); let add = if crate::model::ADD { format!("<details name=one><summary>{}</summary>{}</details>", l("モデルを足す", "Add a model"), crate::model::page(&a.models)) } else { String::new() }; let more = format!("{add}<details name=one><summary>{}</summary>{}</details><details name=one><summary>{}</summary>{}</details><details name=one><summary>{}</summary>{}</details><details name=one><summary>{}</summary>{}</details>{}", l("言い直しの訂正", "Correcting yourself"), depth(&a), l("訳の見直し", "Reviewing translations"), later(&a), l("聞き違いの印", "Misheard words"), doubts(&a), l("話し方の記録", "Your way of speaking"), manner(&a), crate::start::tongues("/setup"));
    Html(shell("/setup", &format!("<main><h1>{}</h1>{}</main>", l("設定", "Settings"), crate::start::form(&crate::start::Set::load(&a.dir), &a.models, "/set", l("保存して開き直す", "Save and restart"), &m, &more))))
}
/// 話し方の記録を見せる。一つずつでも、まとめてでも消せる
fn manner(a: &App) -> String {
    let v = a.style.lock().unwrap().list(); let mut o = format!("<div id=manner hx-target=this hx-swap=outerHTML><p>{}</p>", l("よく使う語や、聞き違えられた語と、その回数だけを、このPCの中に覚えます。文は残さず、ほかの人にも送りません。次からの聞き取りと訳に使います。", "Only words you use often, words that were misheard, and how many times are kept, on this computer. Sentences are not kept and nothing is sent to others. It is used for speech recognition and translation from then on."));
    if v.is_empty() { return o + &format!("<p>{}</p></div>", l("まだ何も覚えていません。", "Nothing has been kept yet.")) }
    for (k, t) in [("heard", l("聞き違いと、正しい語", "Misheard and corrected")), ("names", l("名前", "Names")), ("words", l("よく使う語", "Words")), ("phrases", l("よく使う言い回し", "Phrases")), ("senses", l("多義語の、いつもの意味", "Usual meanings"))] {
        let b: String = v.iter().filter(|x| x.0 == k).map(|x| format!("<form hx-post=/manner><input type=hidden name=kind value={k}><input type=hidden name=lang value='{}'><input type=hidden name=word value='{}'>{} <small>{:.0}</small><button aria-label='{}'>×</button></form>", esc(&x.1), esc(&x.2), esc(&x.2), x.3.max(1.), l("消す", "Remove"))).collect(); if !b.is_empty() { o += &format!("<h3>{t}</h3><div class=chips>{b}</div>") }
    }
    o + &format!("<details><summary>{}</summary><form hx-post=/manner><input type=hidden name=kind value=all><button>{}</button></form></details></div>", l("全部消す", "Delete everything"), l("記録を全部消す", "Delete the whole record"))
}
#[derive(Deserialize)] struct Gone { kind: String, #[serde(default)] lang: String, #[serde(default)] word: String }
async fn forget(State((a, _)): S, Form(g): Form<Gone>) -> Html<String> { let b = a.clone(); let _ = tokio::task::spawn_blocking(move || { { let mut s = b.style.lock().unwrap(); if g.kind == "all" { s.clear() } else { s.forget(&g.kind, &g.lang, &g.word); } } b.note(); b.teach() }).await; Html(manner(&a)) }
async fn set(State((a, _)): S, Form(f): Form<crate::start::Sheet>) -> Html<String> { let s = crate::start::Set::load(&a.dir).with(f); let e = if !s.ready() { l("名前と言葉を選んでください", "Please choose a name and a language").to_string() } else { match s.save(&a.dir) { Ok(()) => { crate::start::again(); String::new() } Err(e) => format!("{}: {e}", l("保存できませんでした", "Could not save")) } }; Html(shell("/setup", &if e.is_empty() { reopening() } else { format!("<main><h1>{}</h1></main>", esc(&e)) })) }
/// 行の区切りを残したまま、画面に出せる形にする
fn lines(s: &str) -> String { s.lines().map(esc).collect::<Vec<_>>().join("\n") }
/// 用語と言い回しの出典。規則に付いてくる NOTICE.txt の、はじめの節をそのまま出す
fn terms_credit() -> &'static str { let t = include_str!("../kisoku/NOTICE.txt"); t.split("\n== ").next().unwrap_or("").split_once('\n').map_or("", |x| x.1).trim() }
async fn help() -> Html<String> { Html(shell("/help", &format!("<main class=help>{}</main>", (lines(if cfg!(target_os = "macos") { l(include_str!("web/help_ja_mac.txt"), include_str!("web/help_en_mac.txt")) } else if cfg!(target_os = "linux") { l(include_str!("web/help_ja_linux.txt"), include_str!("web/help_en_linux.txt")) } else { l(include_str!("web/help_ja.txt"), include_str!("web/help_en.txt")) }) + "\n\n" + l("■ 出典\n翻訳: Built with PLaMo\n", "■ Credits\nTranslation: Built with PLaMo\n") + &lines(terms_credit()) + concat!("\n\nPenelope ", env!("CARGO_PKG_VERSION"), "  ILBZ-0001"))))) }
async fn books(State((_, _)): S) -> Html<String> {
    let find = |to: &str, t: &str, b: &str| format!("<form hx-get='/hon/{to}' hx-target='#hon-{to}'><input name=q required placeholder='{t}'><button>{b}</button></form><div id='hon-{to}'></div>");
    Html(shell("/books", &format!("<main class=books><div id=hon-said role=alert></div><div class=two><section><h1>{}</h1><p>{}</p><div hx-get=/hon/add-form hx-trigger=load></div><p>{}</p><div id=hon-list hx-get=/hon/sources hx-trigger=load></div><h2>{}</h2>{}<div id=hon-related></div><div id=hon-page></div></section><section><h1>{}</h1><p>{}</p><div hx-get=/hon/jisho hx-trigger=load></div><h2>{}</h2>{}</section></div></main><script>for(const n of ['htmx:beforeRequest','htmx:responseError','htmx:sendError'])document.addEventListener(n,e=>{{const s=document.getElementById('hon-said');if(e.target.id=='hon-sources'||['peers','mic'].includes(e.target.id)||(n!='htmx:sendError'&&e.target.closest('#hon-jisho')))return;s.innerHTML=n=='htmx:responseError'?e.detail.xhr.responseText:n=='htmx:sendError'?'{}':'';if(s.innerHTML)s.scrollIntoView({{block:'center'}})}});for(const n of ['dragover','drop'])document.addEventListener(n,e=>{{e.preventDefault();const f=document.querySelector((e.target.closest&&e.target.closest('#hon-jisho')?'#hon-jisho':'#hon-add')+' input[type=file]');if(n=='drop'&&f&&e.dataTransfer.files.length){{f.files=e.dataTransfer.files;f.dispatchEvent(new Event('change',{{bubbles:true}}))}}}})</script>",
        l("資料（会話の背景）", "Materials (background for the conversation)"), l("会話に関係する本や資料を入れます。何の話をしているかを知るために使い、人名や用語の聞き取りと訳に生かします。中を探すこともできます。", "Add books or documents related to the conversation. Penelope uses them to know what the conversation is about, so names and terms are heard and translated correctly. You can also search inside them."), l("印を付けたものが、いまの会話の題材になります。", "Ticked items are the topic of the current conversation."), l("資料の中をさがす", "Search inside the materials"), find("search", l("言葉や、内容の言い回し", "Words or an idea"), l("さがす", "Search")), l("辞書（単語の訳）", "Dictionaries (translations of words)"), l("単語をどう訳すかを決めるために使います。日本語と英語の組があれば、その訳を字幕に当てます。下で引いて、説明を読むこともできます。", "Used to decide how a word is translated. If a dictionary pairs Japanese with English, that translation is used in the subtitles. You can also look words up below and read the explanations."), l("辞書を引く", "Look up a word"), find("jiten", l("哲学の用語や人名", "A philosophical term or name"), l("引く", "Look up")), l("ファイルを読めませんでした。大きすぎるときは、何回かに分けて入れてください。", "The files could not be read. If they are very large, please add them in several smaller batches."))))
}
async fn relook(State((a, _)): S, Form(f): Form<Vec<(String, String)>>) -> Html<String> { let w = { let mut l = a.look.write().unwrap(); l.set(&f); l.save(&a.dir); l.warned() }; a.changed.send_modify(|v| *v += 1); Html(w) }
async fn plain(State((a, _)): S) -> Html<String> { let w = { let mut l = a.look.write().unwrap(); l.plain(); l.save(&a.dir); l.form() }; a.changed.send_modify(|v| *v += 1); Html(w) }
async fn overlay(State((a, _)): S, Query(v): Query<HashMap<String, String>>) -> Html<String> {
    Html(format!("{HEAD}<style>html,body{{margin:0;height:100%}}body{{overflow:hidden;font:600 34px/1.35 'Yu Gothic UI',Meiryo,'Noto Sans CJK JP',sans-serif;color:#fff;-webkit-text-stroke:.2em #111;paint-order:stroke fill}}#s{{display:flex;flex-direction:column;height:100%}}.u{{margin:.25em auto;max-width:92%;text-align:center}}b{{font-size:.7em}}p{{margin:0}}.old{{opacity:.45}}.src{{color:var(--src)}}.out{{color:var(--out)}}small{{display:block;font-size:.65em}}</style>{}<div id=s data-h=0></div><script>follow('over=true&g={}{}')</script>", a.look.read().unwrap().css(), *a.cuts.borrow(), if v.contains_key("sample") { "&sample=true" } else { "" }).replacen("<title>Penelope", "<title>Penelope Subtitles", 1))
}
async fn peers(State((a, k)): S) -> Html<String> { use crate::lang; let ask = crate::who::asking(&k); let en = dokusho::EN.load(SeqCst); let p = k.peers.lock().unwrap(); let mut v: Vec<String> = p.values().filter(|p| p.ok).map(|p| format!("<span class={}>{}</span>", if p.on > 0 { "on" } else { "off" }, if p.name.is_empty() { l("接続中…", "Connecting…").into() } else if p.wait && p.on > 0 { format!("{}{}", esc(&p.name), l("（入れてもらうのを待っています）", " (waiting to be let in)")) } else { let t = lang::find(&p.lang).map_or(String::new(), |x| if en { format!(" (speaks {})", x.name()) } else { format!("（{}で話す）", x.name()) }); esc(&p.name) + &t })).collect(); v.sort();
    // だれがどの言葉で話す設定かを、いつも見えるようにする
    let name = |c: &str| lang::find(c).map_or(String::new(), |x| x.name()); let mine = if a.lang == a.read { format!("<span class=off>{}: {}</span>", esc(&a.name), name(&a.lang)) } else if en { format!("<span class=off>{}: speaking {}, reading {}</span>", esc(&a.name), name(&a.lang), name(&a.read)) } else { format!("<span class=off>{}: {}で話し、{}で読む</span>", esc(&a.name), name(&a.lang), name(&a.read)) };
    let o = a.other.lock().unwrap().clone(); let warn = if o.1 < 3 { String::new() } else { let (x, y) = (name(&o.0), name(&a.lang)); format!("<span class=bad>{} <button hx-post='/tongue?to={}' hx-target=body>{}</button></span>", if en { format!("You seem to be speaking {x}, but the setting is {y}.") } else { format!("{x}で話しているようです。いまの設定は{y}です。") }, o.0, if en { format!("Switch to {x}") } else { format!("{x}に切り替える") }) };
    Html(ask + &mine + &warn + &if v.is_empty() { l("まだ誰ともつながっていません", "Not connected to anyone yet").into() } else { v.concat() }) }
/// マイクの名前と、いま届いている音の大きさ。画面が短い間隔で取りに来る
async fn sound(State((a, _)): S) -> Html<String> { let peak = std::mem::take(&mut *a.peak.lock().unwrap()); let mic = match &*a.mic.lock().unwrap() { Err(e) => format!("<span class=bad>{}: {}</span>", l("マイクが使えません", "The microphone cannot be used"), esc(e)), Ok(m) if m.is_empty() => String::new(), Ok(m) => format!("<span class={}>{}: {}{}</span><i class=meter><i id=lv style='width:{:.0}%'></i></i>", if ago(&a.voice) < 1_500_000 { "on" } else { "off" }, l("マイク", "Microphone"), esc(m), if ago(&a.flow) > 5_000_000 { l("（音が来ていません。別のマイクを選ぶか、つなぎ直してください）", " (no sound is arriving; choose another microphone or reconnect it)") } else if ago(&a.sound) > 3_000_000 { l("（無音です。ミキサーやマイクのスイッチと音量を確かめてください）", " (silent; check the switch and volume on the microphone or mixer)") } else if a.voice.load(SeqCst) == 0 { l("（音は来ています。話すと緑になります）", " (sound is arriving; this turns green when you speak)") } else { "" }, ((20. * peak.max(1e-4).log10() + 60.) / 0.6).clamp(0., 100.)) }; Html(mic) }
fn ago(t: &std::sync::atomic::AtomicU64) -> u64 { crate::app::now().saturating_sub(t.load(SeqCst)) }
#[derive(Deserialize)] struct Tongue { to: String }
/// 話す言葉だけを替えて開き直す
async fn tongue(State((a, _)): S, Query(t): Query<Tongue>) -> Html<String> { let mut s = crate::start::Set::load(&a.dir); if s.read.is_empty() { s.read = a.read.clone() } s.lang = t.to; let ok = s.ready() && s.save(&a.dir).is_ok(); if ok { crate::start::again() } Html(shell("/", &if ok { reopening() } else { format!("<main><h1>{}</h1></main>", l("保存できませんでした", "Could not save")) })) }
#[derive(Deserialize)] struct Join { ticket: String }
async fn join(State((_, k)): S, Form(j): Form<Join>) -> Html<String> { Html(match k.join(&j.ticket) { Ok(()) => l("つないでいます", "Connecting").into(), Err(e) => esc(&e.to_string()) }) }
/// 試験用。WAVを、マイクで話したときと同じ速さで聞かせる。字幕が確定するまで待って返す
async fn speak(State((a, _)): S, b: Bytes) -> impl IntoResponse {
    if !a.test { return (StatusCode::FORBIDDEN, "試験のときだけ使えます".to_string()) } let x = match crate::ear::wav(&b) { Ok(x) => x, Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()) };
    let _ = tokio::task::spawn_blocking(move || a.play(&x)).await; (StatusCode::OK, "ok".into())
}
/// 録音を調べる画面。違う所だけ直すと、その場で残る
async fn check(State((a, _)): S) -> Html<String> {
    let r: String = a.recent(5000, |e| e.who == a.name).iter().map(|e| format!("<form class=u hx-post=/correct hx-trigger='change' hx-target='find .s'><input type=hidden name=id value='{}'><audio controls preload=none src='/wav/{}'></audio><textarea name=text rows=2>{}</textarea><span class=s></span><i>{}</i></form>", esc(&e.id), e.at, esc(&e.text), esc(&e.out))).collect();
    Html(format!("{HEAD}<link rel=stylesheet href=/style.css><header><h1>聞き取りの確認</h1>違う所だけ直してください。直すとすぐに保存します。 <a href=/check>読み直す</a></header><main>{}</main>", if r.is_empty() { "まだ聞き取っています。".into() } else { r }))
}
#[derive(Deserialize, serde::Serialize)] struct Fix { id: String, text: String }
async fn correct(State((a, _)): S, Form(f): Form<Fix>) -> &'static str { a.put("corrected.jsonl", &f); "保存しました" }
async fn wav(State((a, _)): S, axum::extract::Path(n): axum::extract::Path<u64>) -> impl IntoResponse { match std::fs::read(a.dir.join(format!("{n}.wav"))) { Ok(b) => ([(header::CONTENT_TYPE, "audio/wav")], b).into_response(), Err(_) => StatusCode::NOT_FOUND.into_response() } }
async fn text(State((a, _)): S) -> String { a.recent(200, |_| true).iter().map(|e| format!("{}: {}{}\n", e.who, e.line(&a.read), e.maybe(&a.read).map_or(String::new(), |m| format!("（もしかすると: {m}）")))).collect() }
#[derive(Deserialize)] struct Add { #[serde(default)] url: String, #[serde(default)] id: String, #[serde(default)] repo: String, #[serde(default)] rev: String, #[serde(default)] path: String, #[serde(default)] sure: String }
/// モデルを足す仕事は裏で進め、進み具合を画面に出す
async fn work(a: Arc<App>, f: impl FnOnce(&std::path::Path) + Send + 'static) -> Response { let d = a.models.clone(); let t = tokio::task::spawn_blocking(move || f(&d)); let _ = tokio::time::timeout(Duration::from_millis(300), t).await; shelf(&a) }
/// モデルを足す所。増えたか減ったときは、選ぶ欄にも知らせる
fn shelf(a: &App) -> Response { let h = if crate::model::NEW.swap(false, std::sync::atomic::Ordering::SeqCst) { "models" } else { "none" }; ([("hx-trigger", h)], Html(crate::model::page(&a.models))).into_response() }
async fn part(State((a, _)): S, Query(q): Query<HashMap<String, String>>, b: Bytes) -> Response { let at = q.get("at").and_then(|x| x.parse().ok()).unwrap_or(0); match tokio::task::spawn_blocking(move || crate::model::part(&a.models, q.get("name").map_or("", |x| x), at, &b)).await { Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(), Ok(Err(e)) => (StatusCode::BAD_REQUEST, format!("{e:#}")).into_response(), Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response() } }
fn models() -> Router<(Arc<App>, Arc<Link>)> {
    let pick = Router::new().route("/pick", get(|State((a, _)): S, Query(f): Query<crate::start::Sheet>| async move { Html(crate::model::select(&a.models, &crate::start::Set::load(&a.dir).turn(f))) })); if !crate::model::ADD { return pick }
    pick.route("/models", get(|State((a, _)): S| async move { shelf(&a) })).route("/models/look", post(|State((a, _)): S, Form(f): Form<Add>| work(a, move |_| crate::model::look(&f.url)))).route("/models/add", post(|State((a, _)): S, Form(f): Form<Add>| work(a, move |d| crate::model::add(d, &f.repo, &f.rev, &f.path, !f.sure.is_empty()))))
        .route("/models/drop", post(|State((a, _)): S, Form(f): Form<Add>| work(a, move |d| { let _ = crate::model::drop_own(d, &f.id); }))).route("/models/part", post(part).layer(DefaultBodyLimit::max(16 << 20))).route("/models/local", post(|State((a, _)): S, Form(f): Form<Vec<(String, String)>>| work(a, move |d| crate::model::local(d, &f.into_iter().map(|x| x.1).collect::<Vec<_>>()))))
}
/// 試験のときだけ使う口。このPCの中からだけ開け、ほかのサイトの画面から呼ばれた場合も断る
pub fn tests(r: Router, a: Arc<App>, k: Arc<Link>) -> Router {
    r.merge(Router::new().route("/app", get(|| async { "dokushokai" })).route("/state", get(crate::who::state)).route("/speak", post(speak)).route("/text", get(text)).route("/check", get(check)).route("/correct", post(correct)).route("/wav/{n}", get(wav)).route("/ticket", get(|State((_, k)): S| async move { k.ticket().await })).route("/log.xliff", get(|State((a, _)): S| async move { a.xliff() })).layer(DefaultBodyLimit::max(64 << 20)).with_state((a, k))).layer(axum::middleware::from_fn(here))
}
pub async fn here(r: axum::extract::Request, n: axum::middleware::Next) -> Response {
    let own = |s: &str| { let s = s.trim_start_matches("http://"); let h = s.rsplit_once(':').map_or(s, |x| x.0); h == "127.0.0.1" || h == "localhost" }; let g = r.headers().clone(); let ok = |k| g.get(k).is_none_or(|v| v.to_str().is_ok_and(own));
    if ok(header::HOST) && ok(header::ORIGIN) && g.get("sec-fetch-site").is_none_or(|x| x == "same-origin" || x == "none") { n.run(r).await } else { StatusCode::FORBIDDEN.into_response() }
}
/// どの段階でも使う部品
pub fn parts() -> Router {
    let js = |s: &'static str| get(move || async move { ([(header::CONTENT_TYPE, "text/javascript")], s) });
    Router::new().route("/htmx.js", js(include_str!("web/htmx.min.js"))).route("/app.js", js(include_str!("web/app.js"))).route("/favicon.svg", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], include_str!("web/favicon.svg")) })).route("/style.css", get(|| async { ([(header::CONTENT_TYPE, "text/css")], include_str!("web/style.css")) }))
}
pub fn router(a: Arc<App>, k: Arc<Link>, shelf: Option<Arc<dokusho::Shelf>>) -> Router {
    let r = Router::new().route("/", get(home)).route("/connect", get(connect)).route("/code", get(code)).route("/window", get(window)).route("/window/open", post(open)).route("/over", get(overlay)).route("/next", get(next)).route("/setup", get(setup)).route("/help", get(help)).route("/books", get(books)).route("/ui", get(|State((a, _)): S, Query(u): Query<crate::start::Ui>| async move { crate::start::switch(&a.dir, &u) }))
        .route("/later", post(review)).route("/doubts", post(doubt)).route("/peers", get(peers)).route("/mic", get(sound)).route("/look", post(relook)).route("/look/plain", post(plain)).route("/set", post(set)).route("/tongue", post(tongue)).route("/join", post(join)).route("/record", post(record)).route("/fresh", post(fresh)).route("/who", get(crate::who::get).post(crate::who::act)).route("/friends", get(crate::who::known).post(crate::who::edit)).route("/again", get(again)).route("/shared", get(context)).route("/share", post(share)).route("/depth", post(deep)).route("/manner", post(forget))
        .merge(models()).with_state((a, k)).merge(parts()); match shelf { Some(s) => r.nest("/hon", dokusho::web::router(s)), None => r }
}
