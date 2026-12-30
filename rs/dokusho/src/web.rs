//! htmx の画面の断片。本体の axum に `.nest("/hon", dokusho::web::router(shelf))` で入れる（場所は /hon に決めてある）。
use crate::{l, add::Add, club::{Hit, Pair, Place, Shelf}};
use axum::{Form, Router, extract::{DefaultBodyLimit, Multipart, Query, State}, http::StatusCode, response::{Html, IntoResponse, Response}, routing::{get, post}};
use serde::Deserialize;
use std::{fmt::Write, sync::Arc};

type S = Arc<Shelf>;
type R = Result<Response, Bad>;

pub struct Bad(anyhow::Error);
impl<E: Into<anyhow::Error>> From<E> for Bad { fn from(e: E) -> Self { Bad(e.into()) } }
impl IntoResponse for Bad {
    fn into_response(self) -> Response { (StatusCode::BAD_REQUEST, Html(format!("<p class=\"hon-err\">{}</p>", esc(&self.0.to_string())))).into_response() }
}
pub fn esc(t: &str) -> String { t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;") }

/// 重い処理は別のスレッドで行い、サーバーを止めない。
async fn off<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Result<T, Bad> { Ok(tokio::task::spawn_blocking(f).await??) }

#[derive(Deserialize)]
struct Q { #[serde(default)] q: String, k: Option<usize>, src: Option<String>, n: Option<i64>, page: Option<String>, #[serde(default)] part: String }
impl Q { fn only(&self) -> Option<Vec<String>> { self.src.as_ref().filter(|s| !s.is_empty()).map(|s| s.split(',').map(String::from).collect()) } }

pub fn router(s: S) -> Router {
    Router::new()
        .route("/search", get(|State(s): State<S>, Query(q): Query<Q>| async move {
            let r: R = Ok(Html(off(move || { let h = s.search(&q.q, q.k.unwrap_or(5), q.only().as_deref())?; Ok(hits(&h, s.ready())) }).await?).into_response()); r }))
        .route("/related", get(|State(s): State<S>, Query(q): Query<Q>| async move {
            let r: R = Ok(Html(off(move || {
                let v = s.related(q.src.as_deref().unwrap_or(""), q.n.unwrap_or(0))?;
                let mut o = String::new();
                for x in &v { let _ = write!(o, "<li>{}<p>{}</p>{}</li>", head(&x.title, &x.src, &x.at), esc(&x.text), pair(&x.pair)); }
                Ok(if o.is_empty() { format!("<p>{}</p>", l("つながる箇所は見つかりませんでした。", "No related passages were found.")) } else { format!("<ol class=\"hon-hits\">{o}</ol>") })
            }).await?).into_response()); r }))
        .route("/page", get(|State(s): State<S>, Query(q): Query<Q>| async move {
            let r: R = Ok(Html(off(move || {
                let p = s.page(q.src.as_deref().unwrap_or(""), q.page.as_deref().unwrap_or(""), &q.part)?;
                let mut o = format!("<article class=\"hon-page\"><h3>{} {}</h3>", esc(&p.title), esc(&p.place));
                for x in p.pair_pages.iter().take(3) { let _ = write!(o, "<p>{}: {}</p>", l("対応するページ", "Matching page"), head("", &x.src, &x.at)); }
                let mut last = -1;
                for t in &p.sents { if t.para != last { o.push_str(if last < 0 { "<p>" } else { "</p><p>" }); last = t.para; } let _ = write!(o, "<span data-n=\"{}\">{}</span> ", t.n, esc(&t.text)); }
                Ok(o + &if last < 0 { format!("<p>{}</p></article>", l("そのページは見つかりませんでした。", "That page was not found.")) } else { "</p></article>".into() })
            }).await?).into_response()); r }))
        .route("/jiten", get(|State(s): State<S>, Query(q): Query<Q>| async move {
            let r: R = Ok(Html(off(move || {
                let j = s.jiten(&q.q, q.k.unwrap_or(3))?;
                let mut ys: Vec<&str> = vec![];
                for y in &j.yaku { if !ys.contains(&y.ja.as_str()) { ys.push(&y.ja); } }
                let mut o = if ys.is_empty() { String::new() } else { format!("<p>{}: {}</p>", l("訳", "Translation"), esc(&ys.join("、"))) };
                for e in &j.koumoku {
                    let b: String = e.body.chars().take(4000).collect();
                    let or: Vec<(String, String)> = serde_json::from_str(&e.orig).unwrap_or_default();
                    let or: Vec<String> = or.iter().map(|x| if x.0.is_empty() { x.1.clone() } else { format!("[{}] {}", x.0, x.1) }).collect();
                    let _ = write!(o, "<details{}><summary>{}{} {} <small>{} {}</small></summary><p>{}</p><p style=\"white-space:pre-line\">{}{}</p></details>", if j.koumoku.len() == 1 { " open" } else { "" }, esc(&e.head), if e.reading.is_empty() { String::new() } else { format!("（{}）", esc(&e.reading)) }, esc(&e.years), esc(&e.dict), if e.page > 0 { num(&e.page.to_string()) } else { String::new() }, esc(&or.join("　")), esc(&b), if e.body.chars().count() > 4000 { "…" } else { "" });
                }
                Ok(if o.is_empty() { format!("<p>{}</p>", if s.jisho.is_empty() { l("辞書がまだ入っていません。", "No dictionary has been added yet.") } else { l("入れた辞書にはありませんでした。", "Not in your dictionaries.") }) } else { o })
            }).await?).into_response()); r }))
        .route("/sources", get(|State(s): State<S>| async move { let r: R = Ok(Html(off(move || sources(&s)).await?).into_response()); r }))
        .route("/add", post(add).layer(DefaultBodyLimit::max(600 << 20)))
        .route("/use", post(choose))
        .route("/add-form", get(|State(s): State<S>| async move { s.warm(); Html(form()) }))
        .route("/jisho", get(|State(s): State<S>| async move { let r: R = Ok(Html(off(move || Ok(jisho(&s, ""))).await?).into_response()); r }))
        .route("/jisho/add", post(add_jisho).layer(DefaultBodyLimit::max(3 << 30)))
        .route("/jisho/set", post(|State(s): State<S>, Form(f): Form<Set>| async move { let r: R = Ok(Html(off(move || { s.set_jisho(&f.id, f.on == 1)?; Ok(jisho(&s, "")) }).await?).into_response()); r }))
        .with_state(s)
}

#[derive(Deserialize)]
struct Set { id: String, on: u8 }
/// 辞書を入れる。
async fn add_jisho(State(s): State<S>, mut m: Multipart) -> R {
    let (mut file, mut name, mut note) = (vec![], None, None);
    let dir = s.dir.join("in").join(format!("j{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()));
    let tmp = crate::add::Tmp(Some(dir.clone()));                           // 途中で切れても、読みかけを残さない
    while let Some(mut f) = m.next_field().await? {
        match f.name().unwrap_or("") {
            "file" => {
                let n = f.file_name().unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("").to_string();
                if n.is_empty() || n == ".." { continue; }
                std::fs::create_dir_all(&dir)?;
                let p = dir.join(&n);
                let mut o = std::fs::File::create(&p)?;
                while let Some(b) = f.chunk().await? { std::io::Write::write_all(&mut o, &b)?; }
                file.push(p);
            }
            "name" => name = Some(f.text().await?),
            "note" => note = Some(f.text().await?),
            _ => {}
        }
    }
    let r: R = Ok(Html(off(move || {
        let r = s.add_jisho(&file, name.as_deref(), note.as_deref());
        drop(tmp);
        let r = r?;
        let mut t = if l("", "e").is_empty() { format!("「{}」を入れました。{}項目あります。", r.name, r.entries) } else { format!("Added “{}” with {} entries.", r.name, r.entries) };
        if r.pairs == 0 { t.push_str(l("日本語と英語の組が無いので、引いて読むことだけに使います。", " It has no Japanese-English pairs, so it is only used for looking things up.")); }
        if r.skipped > 0 { let _ = if l("", "e").is_empty() { write!(t, "見出しの無い{}行は飛ばしました。", r.skipped) } else { write!(t, " {} rows without a headword were skipped.", r.skipped) }; }
        Ok(jisho(&s, &t))
    }).await?).into_response());
    r
}
/// 辞書の一覧と、入れる所。ファイルを落とすか、押して選ぶだけで入る
fn jisho(s: &Shelf, said: &str) -> String {
    let v = s.jisho.list();
    let mut o = String::from("<section id=\"hon-jisho\">");
    let _ = write!(o, "<form hx-post=\"/hon/jisho/add\" hx-encoding=\"multipart/form-data\" hx-trigger=\"change\" hx-target=\"#hon-jisho\" hx-swap=\"outerHTML\" hx-indicator=\"#hon-jbusy\" hx-on::response-error=\"document.getElementById('hon-jerr').innerHTML=event.detail.xhr.responseText\" hx-on::before-request=\"document.getElementById('hon-jerr').innerHTML=''\"><label class=\"hon-drop\"><input type=\"file\" name=\"file\" accept=\".csv,.tsv,.txt,.xlsx,.zip,.pdf\" multiple><b>{}</b><small>{}</small><span id=\"hon-jbusy\" class=\"htmx-indicator\">{}</span></label></form><div id=\"hon-jerr\" role=\"alert\"></div>",
        l("ここに辞書のファイルを落とすか、押して選んでください", "Drop a dictionary file here, or click to choose one"), l("表（CSV、Excel）、Yomitanの辞書、文字の入った事典のPDFが入れられます。くわしくは「使い方」にあります。", "Tables (CSV, Excel), Yomitan dictionaries and dictionary PDFs with text can be added. See Help for details."), l("読んでいます…", "Reading…"));
    if !said.is_empty() { let _ = write!(o, "<p role=\"status\">{}</p>", esc(said)); }
    if v.is_empty() { let _ = write!(o, "<p>{}</p></section>", l("辞書はまだ入っていません。なくても字幕は動きます。", "No dictionaries yet. Subtitles work without one.")); return o; }
    o.push_str("<ul>");
    for x in &v {
        let _ = write!(o, "<li><form hx-post=\"/hon/jisho/set\" hx-target=\"#hon-jisho\" hx-swap=\"outerHTML\"><input type=\"hidden\" name=\"id\" value=\"{}\"><input type=\"hidden\" name=\"on\" value=\"{}\"><b>{}</b> <small>{}{}</small> <button>{}</button></form>{}</li>",
            esc(&x.id), !x.on as u8, esc(&x.name), if l("", "e").is_empty() { format!("{}項目", x.entries) } else { format!("{} entries", x.entries) }, if x.on { "" } else { l("（外してあります）", " (removed)") }, if x.on { l("外す", "Remove") } else { l("戻す", "Put back") }, if x.note.is_empty() { String::new() } else { format!("<small style=\"white-space:pre-line\">{}</small>", esc(&x.note)) });
    }
    o + "</ul></section>"
}

/// 画面から本や資料を足す。いくつでも一度に入れられる。文字を読み終えたら一覧を返し、残りは裏で進める。
async fn add(State(s): State<S>, mut m: Multipart) -> R {
    let dir = s.dir.join("in").join(format!("a{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos()));
    let tmp = crate::add::Tmp(Some(dir.clone()));
    let mut v: Vec<(String, Add)> = vec![];
    while let Some(mut f) = m.next_field().await? {
        if f.name() == Some("url") { let u = f.text().await?.trim().to_string(); if !u.is_empty() { v.push((u.clone(), Add { url: Some(u), ..Default::default() })) } continue }
        let name = f.file_name().unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("").to_string();
        if name.is_empty() || name == ".." { continue; }
        std::fs::create_dir_all(&dir)?;
        let p = dir.join(&name);
        let mut o = std::fs::File::create(&p)?;
        while let Some(b) = f.chunk().await? { std::io::Write::write_all(&mut o, &b)?; }
        v.push((name, Add { path: p, ..Default::default() }));
    }
    if v.is_empty() { return Err(anyhow::anyhow!("{}", l("ファイルを選ぶか、Webページのアドレスを入れてください。", "Choose a file or enter the address of a web page.")).into()); }
    Ok(Html(off(move || {
        let mut bad = String::new();
        for (n, mut a) in v {
            // 本は題材にする。本がまだ無ければ、最初に入れたものを題材にする
            let book = a.path.extension().is_some_and(|e| ["pdf", "epub"].iter().any(|x| e.eq_ignore_ascii_case(x))) || !s.sources()?.iter().any(|x| x.role == "book");
            a.role = Some(if book { "book" } else { "ref" }.into());
            if let Err(e) = s.add(a) { let _ = write!(bad, "<p class=\"hon-err\">{}: {}</p>", esc(&n), esc(&e.to_string())); }
        }
        drop(tmp);
        Ok(bad + &sources(&s)?)
    }).await?).into_response())
}
#[derive(Deserialize)] struct Use { src: String, on: Option<String>, of: Option<String> }
async fn choose(State(s): State<S>, Form(u): Form<Use>) -> R { Ok(Html(off(move || { if let Some(o) = &u.of { s.join(&u.src, o)? } else { s.toggle(&u.src, u.on.is_some())? } sources(&s) }).await?).into_response()) }
/// 本や資料を入れる所。ファイルを落とすか、押して選ぶだけで取り込みが始まる
fn form() -> String {
    format!("<form id=\"hon-add\" hx-post=\"/hon/add\" hx-encoding=\"multipart/form-data\" hx-trigger=\"change\" hx-target=\"#hon-list\" hx-indicator=\"#hon-busy\"><label class=\"hon-drop\"><input type=\"file\" name=\"file\" accept=\".pdf,.pptx,.docx,.xlsx,.csv,.tsv,.txt,.md,.html,.htm,.epub,.json,.ppt,.doc,.xls\" multiple><b>{}</b><small>{}</small><span id=\"hon-busy\" class=\"htmx-indicator\">{}</span></label></form><form hx-post=\"/hon/add\" hx-encoding=\"multipart/form-data\" hx-target=\"#hon-list\" hx-indicator=\"#hon-busy\" hx-on::after-request=\"if(event.detail.successful)this.reset()\"><input type=\"url\" name=\"url\" required placeholder=\"{}\"><button>{}</button></form>",
        l("ここに資料を落とすか、押して選んでください", "Drop files here, or click to choose"), l("PDF、パワポ、Word、Excel、テキストなど。いくつでも入れられます。", "PDF, PowerPoint, Word, Excel, text and more. Add as many as you like."), l("読んでいます…", "Reading…"), l("Webページのアドレス https://", "Web page address https://"), l("入れる", "Add"))
}

fn num(n: &str) -> String { if l("", "e").is_empty() { format!("{}ページ", esc(n)) } else { format!("p. {}", esc(n)) } }
fn place(p: &Place) -> String {
    if let Some(x) = &p.place { return esc(x); }
    let part = p.part.as_deref().filter(|x| !x.is_empty()).map(|x| format!("{} ", esc(x))).unwrap_or_default();
    match &p.page { Some(n) => format!("{part}{}", num(n)), None => format!("{part}{}", if l("", "e").is_empty() { format!("PDFの{}枚目", p.pdf) } else { format!("PDF sheet {}", p.pdf) }) }
}
fn head(title: &str, src: &str, p: &Place) -> String {
    let link = match &p.page {
        Some(n) => format!("<a href=\"/hon/page?src={0}&amp;page={1}&amp;part={2}\" hx-get=\"/hon/page?src={0}&amp;page={1}&amp;part={2}\" hx-target=\"#hon-page\">{3}</a>", esc(src), esc(n), esc(p.part.as_deref().unwrap_or("")), place(p)),
        None => place(p),
    };
    format!("<b>{}</b> {link}", esc(if title.is_empty() { src } else { title }))
}
fn pair(p: &Option<Pair>) -> String {
    p.as_ref().map(|p| format!("<blockquote>{} {}</blockquote>", head("", &p.src, &p.at), esc(&p.text))).unwrap_or_default()
}
fn hits(h: &[Hit], ready: Option<bool>) -> String {
    let mut o = String::new();
    if ready != Some(true) { let _ = write!(o, "<p class=\"hon-note\">{}</p>", l("いまは言葉の一致だけで探しています。", "Searching by matching words only for now.")); }
    if h.is_empty() { return o + &format!("<p>{}</p>", l("見つかりませんでした。", "Nothing was found.")); }
    o.push_str("<ol class=\"hon-hits\">");
    for x in h {
        let _ = write!(o, "<li>{} <small>{}</small><p>{}</p>{}<button hx-get=\"/hon/related?src={}&amp;n={}\" hx-target=\"#hon-related\">{}</button></li>",
            head(&x.title, &x.src, &x.at), esc(x.section_title.as_deref().unwrap_or("")), esc(&x.text), pair(&x.pair), esc(&x.src), x.n, l("つながる箇所", "Related passages"));
    }
    o + "</ol>"
}
/// 本の一覧と進み具合。取り込み中の本があるあいだだけ、1秒ごとに自分で取り直す。
fn sources(s: &Shelf) -> anyhow::Result<String> {
    let v = s.sources()?;
    let busy = v.iter().any(|x| x.stage.as_deref().is_some_and(|t| t != "完了" && !t.starts_with("止")));
    let mut o = format!("<ul id=\"hon-sources\"{}>", if busy { " hx-get=\"/hon/sources\" hx-trigger=\"every 1s\" hx-swap=\"outerHTML\"" } else { "" });
    if v.is_empty() { return Ok(format!("<p>{}</p>", l("まだ資料がありません。なくても字幕は動きます。", "No materials yet. Subtitles work without them."))); }
    for x in &v {
        let soon = l("言葉で探せます。意味を計算しています…", "Word search works. Preparing search by meaning…");
        let st = match x.stage.as_deref() { None | Some("完了") => "".into(), Some("文字" | "用語") => soon.into(), Some("意味") => l("意味でも探せます。対訳を付けています…", "Search by meaning works. Matching the translation…").into(), Some("対訳") => l("用語の訳を調べています…", "Finding translations of terms…").into(), Some(t) => t.replace("止まりました", l("止まりました", "Stopped")) };
        let of: String = v.iter().filter(|y| x.kind.is_none() && y.kind.is_none() && y.id != x.id && y.lang != x.lang && y.translation_of.is_none()).map(|y| format!("<option value=\"{}\"{}>{}</option>", esc(&y.id), if x.translation_of.as_ref() == Some(&y.id) { " selected" } else { "" }, esc(&y.title))).collect();
        let of = if of.is_empty() || v.iter().any(|y| y.translation_of.as_ref() == Some(&x.id)) { String::new() } else { format!("<form hx-post=\"/hon/use\" hx-trigger=\"change\" hx-target=\"#hon-list\"><input type=\"hidden\" name=\"src\" value=\"{}\"><label>{} <select name=\"of\"><option value=\"\">{}</option>{of}</select></label></form>", esc(&x.id), l("原書", "Translation of"), l("なし", "none")) };
        let _ = write!(o, "<li><form hx-post=\"/hon/use\" hx-trigger=\"change\" hx-target=\"#hon-list\"><input type=\"hidden\" name=\"src\" value=\"{}\"><label><input type=\"checkbox\" name=\"on\"{}><b>{}</b></label></form>{of}<small>{}</small></li>", esc(&x.id), if x.role == "book" { " checked" } else { "" }, esc(&x.title), esc(&st));
    }
    Ok(o + "</ul>")
}
