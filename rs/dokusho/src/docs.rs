//! パワポ、Word、Excel、CSV、テキスト、Markdown、HTML、epub から、文字と場所を取り出す。
//! どの形式も「まとまり（スライド、見出し、シート）」の並びにして、本と同じ流れに渡す。
use crate::{raw::{self, broken, Zip, decode, squash}, text::{self, Book, Para, Sent}};
use regex::Regex;
use anyhow::{Context, Result, bail};
use quick_xml::{Reader, events::{BytesStart, Event}};
use scraper::{ElementRef, Html, Selector};
use std::{collections::{HashMap, HashSet}, io::Read, path::Path, sync::LazyLock, time::Duration};

macro_rules! re { ($n:ident, $r:expr) => { static $n: LazyLock<Regex> = LazyLock::new(|| Regex::new($r).unwrap()); } }

/// 1つのまとまり。lines は1行が1つの文か箇条書き。空の行は段落の切れ目。
#[derive(Default, Debug, Clone)]
pub struct Unit {
    pub label: Option<i64>, pub head: String, pub lines: Vec<String>,
    /// head は場所の名前だけで、本文としては数えない
    pub quiet: bool,
}
/// 読み取った資料。kind は場所の表し方（slide / section / sheet）。
#[derive(Default, Debug)]
pub struct Doc { pub kind: &'static str, pub title: Option<String>, pub units: Vec<Unit>, pub pairs: Vec<(String, String)> }

pub enum Source { Sheets(Vec<text::Sheet>), Doc(Doc) }

const FILE_MAX: u64 = 600 << 20;
const TEXT_MAX: usize = 20_000_000;
const UNIT_MAX: usize = 100_000;
fn none() -> &'static str { crate::l("文字が見つかりませんでした。画像だけの資料なら、先に文字起こしが必要です。", "No text was found. If it only has images, run OCR on it first.") }

/// 読むのを途中でやめる印。あきらめたあとも裏で計算が続くのを防ぐ。会話の邪魔をしないよう、読む側の順番も下げる
pub(crate) mod halt {
    use std::{cell::RefCell, sync::{Arc, atomic::{AtomicBool, Ordering::SeqCst}}};
    pub type Flag = Arc<AtomicBool>;
    thread_local!(static F: RefCell<Option<Flag>> = const { RefCell::new(None) });
    pub fn flag() -> Flag { Default::default() }
    fn set(f: &Flag) {
        #[cfg(windows)] { #[link(name = "kernel32")] unsafe extern "system" { fn GetCurrentThread() -> isize; fn SetThreadPriority(h: isize, p: i32) -> i32; } unsafe { SetThreadPriority(GetCurrentThread(), -1); } }
        F.with(|x| *x.borrow_mut() = Some(f.clone()));
    }
    /// 読むための計算の組。どの1本も、やめる印を見る
    pub fn pool(f: Flag) -> anyhow::Result<rayon::ThreadPool> { Ok(rayon::ThreadPoolBuilder::new().num_threads(std::thread::available_parallelism().map_or(4, |x| x.get()).min(8)).start_handler(move |_| set(&f)).stack_size(32 << 20).build()?) }
    pub fn check() { if F.with(|x| x.borrow().as_ref().is_some_and(|f| f.load(SeqCst))) { std::panic::resume_unwind(Box::new("やめました")) } }
}
/// ファイルを読む。別のスレッドで行い、中身が壊れていて途中で落ちても、時間がかかりすぎても、エラーとして返す。
pub fn read(p: &Path) -> Result<Source> {
    let len = std::fs::metadata(p).context(crate::l("ファイルが開けません", "Cannot open the file."))?.len();
    if len == 0 { bail!(crate::l("ファイルが空です。", "The file is empty.")); }
    if len > FILE_MAX { bail!(crate::l("ファイルが大きすぎます（600MBまで）。分けて入れてください。", "The file is too large (up to 600 MB). Please split it.")); }
    let p = p.to_path_buf();
    let (tx, rx) = std::sync::mpsc::channel(); let stop = halt::flag(); let f = stop.clone();
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let r = std::panic::catch_unwind(|| -> Result<Source> {
            halt::pool(f)?.install(|| open(&p))
        });
        let _ = tx.send(r.unwrap_or_else(|_| Err(anyhow::anyhow!(broken()))));
    })?;
    match rx.recv_timeout(Duration::from_secs(180)) { Ok(r) => r, Err(_) => { stop.store(true, std::sync::atomic::Ordering::SeqCst); bail!(crate::l("読むのに時間がかかりすぎるので、止めました。ファイルを分けて入れてください。", "Reading took too long, so it was stopped. Please split the file and add the parts.")) } }
}

fn open(p: &Path) -> Result<Source> {
    let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut head = [0u8; 8];
    let n = std::fs::File::open(p)?.read(&mut head)?;
    let head = &head[..n];
    // 拡張子が違っていても、中身で見分ける
    if head.starts_with(b"\xD0\xCF\x11\xE0") {
        bail!(match ext.as_str() {
            "ppt" | "pps" => crate::l("古い形式のパワポ（.ppt）は読めません。パワポで開き、「名前を付けて保存」で .pptx にしてから入れてください。", "Old PowerPoint files (.ppt) cannot be read. Open it in PowerPoint and save it as .pptx."),
            "doc" => crate::l("古い形式のWord（.doc）は読めません。Wordで開き、「名前を付けて保存」で .docx にしてから入れてください。", "Old Word files (.doc) cannot be read. Open it in Word and save it as .docx."),
            "xls" => crate::l("古い形式のExcel（.xls）は読めません。Excelで開き、「名前を付けて保存」で .xlsx にしてから入れてください。", "Old Excel files (.xls) cannot be read. Open it in Excel and save it as .xlsx."),
            _ => crate::l("パスワードの付いたファイルか、古い形式のファイルです。パスワードを外すか、新しい形式で保存し直してから入れてください。", "This file has a password or uses an old format. Remove the password or save it in a newer format."),
        });
    }
    if ext == "pdf" || head.starts_with(b"%PDF") { return Ok(Source::Sheets(text::read(p)?)); }
    if [&b"\x89PNG"[..], b"\xFF\xD8\xFF", b"GIF8", b"II*\0", b"MM\0*"].iter().any(|m| head.starts_with(m)) { bail!(crate::l("画像のファイルは、先に文字起こしが必要です。", "This is an image. Run OCR on it first.")); }
    if std::fs::metadata(p)?.len() > 200 << 20 && !head.starts_with(b"PK") { bail!(crate::l("ファイルが大きすぎます。分けて入れてください。", "The file is too large. Please split it.")); }
    let b = std::fs::read(p)?;
    let doc = if head.starts_with(b"PK\x03\x04") {
        let mut z = Zip::open(b.clone())?;
        if z.has("ppt/presentation.xml") { pptx(&mut z)? }
        else if z.has("word/document.xml") { docx(&mut z)? }
        else if z.has("xl/workbook.xml") { xlsx(b)? }
        else if z.has("META-INF/container.xml") { epub(&mut z)? }
        else { bail!(crate::l("この形式のファイルは読めません。", "This file format cannot be read.")) }
    } else {
        if b[..b.len().min(4000)].iter().filter(|c| **c == 0).count() > 0 && !b.starts_with(b"\xFF\xFE") && !b.starts_with(b"\xFE\xFF") { bail!(crate::l("この形式のファイルは読めません。", "This file format cannot be read.")); }
        let t = decode(&b, None);
        let start = t.trim_start().chars().take(300).collect::<String>().to_lowercase();
        match ext.as_str() {
            "json" => return Ok(Source::Sheets(text::read(p).context(crate::l("文字起こしの結果（.json）として読めませんでした。", "Could not read this .json as OCR output."))?)),
            "csv" | "tsv" => table_text(&t, if ext == "tsv" { b'\t' } else { b',' })?,
            "html" | "htm" | "xhtml" => html(&t, "section"),
            "md" | "markdown" => plain(&t, true),
            _ if start.starts_with("<!doctype html") || start.contains("<html") => html(&t, "section"),
            _ => {
                // 頁の区切りがある文字起こしは、本として読む
                if let Some(s) = text::paged(&t) { return Ok(Source::Sheets(s)); }
                plain(&t, false)
            }
        }
    };
    check(doc).map(Source::Doc)
}
fn check(mut d: Doc) -> Result<Doc> {
    // スライドや文書の中の表からも、語の組を取り出す
    for u in &d.units {
        for t in u.lines.split(|l| !l.contains(" | ")).filter(|t| t.len() > 2) {
            let v: Vec<Vec<String>> = t.iter().map(|l| l.split(" | ").map(String::from).collect()).collect();
            d.pairs.extend(both(Some(&v[0]), &v[1..]));
        }
    }
    d.units.retain(|u| !u.head.trim().is_empty() || u.lines.iter().any(|l| !l.trim().is_empty()));
    let n: usize = d.units.iter().map(|u| u.head.len() + u.lines.iter().map(String::len).sum::<usize>()).sum();
    if d.units.iter().flat_map(|u| u.lines.iter().chain([&u.head])).flat_map(|l| l.chars()).filter(|c| c.is_alphanumeric()).take(10).count() < 10 { bail!(none()); }
    // 見出しの少ない長い文書は、4000字ほどで分けて、場所が分かるようにする
    if d.kind == "section" {
        let size = |l: &[String]| l.iter().map(|x| x.chars().count()).sum::<usize>();
        d.units = std::mem::take(&mut d.units).into_iter().flat_map(|u| {
            if size(&u.lines) < 7000 { return vec![u]; }
            let (mut v, mut n): (Vec<Vec<String>>, usize) = (vec![vec![]], 0);
            if !u.head.is_empty() && !u.quiet { v[0].push(u.head.clone()); }
            for l in u.lines { if n > 4000 { v.push(vec![]); n = 0; } n += l.chars().count(); v.last_mut().unwrap().push(l); }
            let k = v.len();
            v.into_iter().enumerate().map(|(i, lines)| Unit { label: None, head: format!("{}（{}/{k}）", if u.head.is_empty() { "本文" } else { &u.head }, i + 1), lines, quiet: true }).collect()
        }).collect();
    }
    if n > TEXT_MAX || d.units.len() > UNIT_MAX { bail!(crate::l("文字が多すぎます。分けて入れてください。", "There is too much text. Please split it.")); }
    Ok(d)
}

// ---------- zip と XML ----------
/// 部品どうしのつながり。id→(種類, 場所)
fn rels(z: &mut Zip, part: &str) -> HashMap<String, (String, String)> {
    let (d, f) = part.rsplit_once('/').unwrap_or(("", part));
    let Some(x) = z.get(&format!("{d}/_rels/{f}.rels")) else { return HashMap::new() };
    let mut m = HashMap::new();
    let _ = walk(&x, |e| if let Ev::Open("Relationship", a) = e { if at(a, "TargetMode").as_deref() != Some("External") { if let (Some(i), Some(t), Some(k)) = (at(a, "Id"), at(a, "Target"), at(a, "Type")) { m.insert(i, (k.rsplit('/').next().unwrap_or("").into(), join(d, &t))); } } });
    m
}
/// 相対の場所を、zip の中の名前に直す。
fn join(dir: &str, t: &str) -> String {
    let mut v: Vec<&str> = if t.starts_with('/') { vec![] } else { dir.split('/').filter(|x| !x.is_empty()).collect() };
    for x in t.split('/') { match x { "" | "." => {} ".." => { v.pop(); } x => v.push(x) } }
    v.join("/")
}
enum Ev<'a> { Open(&'a str, &'a BytesStart<'a>), Close(&'a str), Text(&'a str) }
fn at(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes().with_checks(false).flatten().find(|a| a.key.local_name().as_ref() == name).map(|a| a.unescape_value().map(|x| x.into_owned()).unwrap_or_else(|_| a.value.into_owned()))
}
fn walk(x: &str, mut f: impl FnMut(Ev)) -> Result<()> {
    let mut r = Reader::from_str(x);
    r.config_mut().check_end_names = false;
    let mut skip = 0usize;                // 同じ中身の古い書き方（Fallback）は飛ばす
    loop {
        match r.read_event()? {
            Event::Start(e) => { let n = e.local_name(); let n = n.as_ref(); if skip > 0 || n == "Fallback" { skip += 1; } else { f(Ev::Open(n, &e)); } }
            Event::Empty(e) => if skip == 0 { let n = e.local_name(); let n = n.as_ref(); f(Ev::Open(n, &e)); f(Ev::Close(n)); },
            Event::End(e) => if skip > 0 { skip -= 1; } else { f(Ev::Close(e.local_name().as_ref())); },
            Event::Text(t) => if skip == 0 { f(Ev::Text(&t.xml10_content())); },
            Event::CData(t) => if skip == 0 { f(Ev::Text(&t.xml10_content())); },
            Event::GeneralRef(g) => if skip == 0 {
                let s = g.resolve_char_ref().ok().flatten().map(String::from).or_else(|| quick_xml::escape::resolve_predefined_entity(&g.xml10_content()).map(String::from));
                if let Some(s) = s { f(Ev::Text(&s)); }
            },
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

// ---------- パワポ ----------
#[derive(Default)]
struct Shape { kind: String, lines: Vec<String> }
/// 図形ごとの文字。表は1行を1つにまとめる。
fn shapes(x: &str) -> Result<Vec<Shape>> {
    let (mut out, mut p, mut row, mut on, mut cell): (Vec<Shape>, String, Vec<String>, bool, bool) = (vec![], String::new(), vec![], false, false);
    walk(x, |e| match e {
        Ev::Open("sp" | "graphicFrame" | "cxnSp" | "pt", _) => out.push(Shape::default()),
        Ev::Open("ph", a) => if let Some(s) = out.last_mut() { s.kind = at(a, "type").unwrap_or("body".into()); },
        Ev::Open("t", _) => on = true,
        Ev::Close("t") => on = false,
        Ev::Open("br" | "tab", _) => p.push(' '),
        Ev::Open("tc", _) => cell = true,
        Ev::Text(t) if on => p.push_str(t),
        Ev::Close("p") => { let t = squash(&p); p.clear(); if !t.is_empty() { if cell { row.push(t); } else { if out.is_empty() { out.push(Shape::default()); } out.last_mut().unwrap().lines.push(t); } } }
        Ev::Close("tc") => cell = false,
        Ev::Close("tr") => { if !row.is_empty() { if out.is_empty() { out.push(Shape::default()); } out.last_mut().unwrap().lines.push(row.join(" | ")); row.clear(); } }
        _ => {}
    })?;
    Ok(out)
}
fn pptx(z: &mut Zip) -> Result<Doc> {
    let mut ids = vec![];
    walk(&z.get("ppt/presentation.xml").context(none())?, |e| if let Ev::Open("sldId", a) = e { if let Some(x) = a.attributes().with_checks(false).flatten().find(|x| x.key.as_ref().ends_with(":id")) { ids.push(x.value.to_string()); } })?;
    let rel = rels(z, "ppt/presentation.xml");
    let mut d = Doc { kind: "slide", ..Default::default() };
    for (i, id) in ids.iter().enumerate() {
        let mut u = Unit { label: Some(i as i64 + 1), ..Default::default() };
        if let Some((_, part)) = rel.get(id) {
            // 1枚が壊れていても、ほかのスライドは読む
            for s in z.get(part).and_then(|x| shapes(&x).ok()).unwrap_or_default() {
                if ["sldNum", "dt", "ftr", "hdr"].contains(&s.kind.as_str()) { continue; }
                if (s.kind == "title" || s.kind == "ctrTitle") && u.head.is_empty() { u.head = s.lines.join(" "); } else { u.lines.extend(s.lines); u.lines.push(String::new()); }
            }
            let mut r: Vec<(String, String)> = rels(z, part).into_values().collect();
            r.sort();
            for (k, t) in r {
                if k != "notesSlide" && k != "diagramData" { continue; }
                for s in z.get(&t).and_then(|x| shapes(&x).ok()).unwrap_or_default() { if k == "diagramData" || s.kind == "body" { u.lines.extend(s.lines); if k == "notesSlide" { u.lines.push(String::new()); } } }
                u.lines.push(String::new());
            }
        }
        d.units.push(u);
    }
    d.title = d.units.first().map(|u| u.head.clone()).filter(|x| !x.is_empty());
    Ok(d)
}

// ---------- Word ----------
fn docx(z: &mut Zip) -> Result<Doc> {
    // 見出しの書式は、言語や作った人によって名前が違うので、元の名前で調べる
    let mut heads: HashSet<String> = HashSet::new();
    if let Some(x) = z.get("word/styles.xml") {
        let mut id = String::new();
        let _ = walk(&x, |e| match e {
            Ev::Open("style", a) => id = at(a, "styleId").unwrap_or_default(),
            Ev::Open("name", a) => { let n = at(a, "val").unwrap_or_default().to_lowercase(); if n == "title" || n.strip_prefix("heading ").and_then(|x| x.parse::<u8>().ok()).is_some_and(|x| x <= 3) { heads.insert(id.clone()); } }
            Ev::Open("outlineLvl", a) => if at(a, "val").and_then(|x| x.parse::<u8>().ok()).is_some_and(|x| x < 3) { heads.insert(id.clone()); },
            _ => {}
        });
    }
    let mut d = Doc { kind: "section", units: vec![Unit::default()], ..Default::default() };
    for (part, name) in [("word/document.xml", ""), ("word/footnotes.xml", "脚注"), ("word/endnotes.xml", "文末の注")] {
        let Some(x) = z.get(part) else { continue };
        if !name.is_empty() { d.units.push(Unit { head: name.into(), ..Default::default() }); }
        let (mut st, mut on, mut row, mut depth): (Vec<(String, bool)>, bool, Vec<String>, usize) = (vec![], false, vec![], 0);
        let us = &mut d.units;
        walk(&x, |e| match e {
            Ev::Open("p", _) => st.push((String::new(), false)),
            Ev::Open("pStyle", a) => if let Some(s) = st.last_mut() { s.1 = at(a, "val").is_some_and(|v| heads.contains(&v)); },
            Ev::Open("outlineLvl", a) => if let Some(s) = st.last_mut() { s.1 |= at(a, "val").and_then(|x| x.parse::<u8>().ok()).is_some_and(|x| x < 3); },
            Ev::Open("t", _) => on = true,
            Ev::Close("t") => on = false,
            Ev::Open("tab" | "br", _) => if let Some(s) = st.last_mut() { s.0.push(' '); },
            Ev::Open("tbl", _) => depth += 1,
            Ev::Close("tbl") => depth = depth.saturating_sub(1),
            Ev::Text(t) if on => if let Some(s) = st.last_mut() { s.0.push_str(t); },
            Ev::Close("p") => if let Some((t, h)) = st.pop() {
                let t = squash(&t);
                if t.is_empty() { return; }
                if depth > 0 { row.push(t); } else if h && t.chars().count() < 120 { us.push(Unit { head: t, ..Default::default() }); } else { let u = us.last_mut().unwrap(); u.lines.push(t); u.lines.push(String::new()); }
            },
            Ev::Close("tr") => if !row.is_empty() { us.last_mut().unwrap().lines.push(row.join(" | ")); row.clear(); },
            _ => {}
        }).context(broken())?;
    }
    d.title = d.units.iter().map(|u| u.head.clone()).find(|x| !x.is_empty());
    Ok(d)
}

// ---------- 表 ----------
/// 表の1行を「見出し: 値 / 見出し: 値」の文にする。英語と日本語が並ぶ列は、用語の組としても取り出す。
fn table(name: &str, rows: Vec<Vec<String>>, d: &mut Doc) {
    let full = |r: &Vec<String>| r.iter().filter(|c| !c.is_empty()).count();
    let Some(h) = rows.iter().position(|r| full(r) > 1).or(if rows.is_empty() { None } else { Some(0) }) else { return };
    let data = |c: &str| c.chars().next().is_some_and(|c| c.is_ascii_digit());
    let named = rows.len() > h + 1 && full(&rows[h]) > 1 && !rows[h].iter().any(|c| data(c)) && rows[h].iter().all(|c| c.chars().count() < 40);
    let mut u = Unit { head: name.into(), ..Default::default() };
    for (i, r) in rows.iter().enumerate() {
        if named && i == h { continue; }
        let t: Vec<String> = r.iter().enumerate().filter(|(_, c)| !c.is_empty()).map(|(j, c)| match rows[h].get(j) { Some(x) if named && i > h && !x.is_empty() => format!("{x}: {c}"), _ => c.clone() }).collect();
        if !t.is_empty() { u.lines.push(t.join(" / ")); }
    }
    d.units.push(u);
    d.pairs.extend(both(if named { Some(&rows[h]) } else { None }, &rows[if named { h + 1 } else { 0 }..]));
}
/// 表の英語の列と日本語の列から、語の組を取り出す。どの列とどの列の組かが決まらない表は使わない。
fn both(head: Option<&Vec<String>>, body: &[Vec<String>]) -> Vec<(String, String)> {
    use crate::terms::{en_term, ja_term};
    let w = body.iter().map(Vec::len).max().unwrap_or(0).min(30);
    let col = |j: usize, f: fn(&str) -> bool| { let v: Vec<&String> = body.iter().filter_map(|r| r.get(j)).filter(|c| !c.is_empty()).collect(); v.len() > 1 && v.iter().filter(|c| f(c)).count() * 10 >= v.len() * 8 };
    let pick = |f: fn(&str) -> bool, names: &[&str]| -> Option<usize> {
        let v: Vec<usize> = (0..w).filter(|&j| col(j, f)).collect();
        let n: Vec<usize> = v.iter().copied().filter(|&j| head.and_then(|h| h.get(j)).is_some_and(|x| { let x = x.to_lowercase(); names.iter().any(|n| x.contains(n)) })).collect();
        match (&n[..], &v[..]) { ([a], _) => Some(*a), ([], [a]) if body.len() > 2 => Some(*a), _ => None }
    };
    let (Some(a), Some(b)) = (pick(en_term, &["英", "english", "原語"]), pick(ja_term, &["日本語", "和", "訳", "japanese", "見出し", "用語"])) else { return vec![] };
    body.iter().filter_map(|r| Some((r.get(a)?.clone(), r.get(b)?.clone()))).filter(|x| en_term(&x.0) && ja_term(&x.1)).collect()
}
fn table_text(t: &str, sep: u8) -> Result<Doc> {
    let first = t.lines().next().unwrap_or("");
    let sep = if sep == b',' && !first.contains(',') { if first.contains('\t') { b'\t' } else if first.contains(';') { b';' } else { b',' } } else { sep };
    let mut rows = vec![];
    for r in csv::ReaderBuilder::new().has_headers(false).flexible(true).delimiter(sep).from_reader(t.as_bytes()).records() { rows.push(r.context(crate::l("表として読めませんでした。", "Could not read this as a table."))?.iter().map(squash).collect::<Vec<_>>()); }
    let mut d = Doc { kind: "sheet", ..Default::default() };
    table("", rows, &mut d);
    Ok(d)
}
fn xlsx(b: Vec<u8>) -> Result<Doc> {
    let mut d = Doc { kind: "sheet", ..Default::default() };
    for (n, r) in raw::sheets(b, TEXT_MAX)? { if !r.is_empty() { table(&n, r, &mut d); } }
    Ok(d)
}

// ---------- テキスト ----------
fn plain(t: &str, md: bool) -> Doc {
    let head = |l: &str| -> Option<String> {
        let l = l.trim();
        if md { let h = l.trim_start_matches('#'); let n = l.len() - h.len(); return (1..=3).contains(&n).then(|| h.strip_prefix(' ')).flatten().map(|x| x.trim_matches([' ', '#', '*']).to_string()); }
re!(CH, r"^(?:第\s*[0-9０-９一二三四五六七八九十百]+\s*[章部節回講].{0,40}|(?:CHAPTER|Chapter|PART|Part|SECTION|Section|BOOK|Book)\s+(?:[0-9]+|[IVXLC]+)\b(?:[.:—-].{0,60})?|■.{1,40})$");
        (CH.is_match(l) && !l.ends_with(['。', '.', '、'])).then(|| l.trim_start_matches('■').trim().to_string())
    };
    re!(LINK, r"!?\[([^\]]*)\]\([^)]*\)"); re!(MARK, r"^(?:[-*+・]|\d+[.)])\s+|^>\s*"); re!(EMPH, r"\*\*|__|`"); re!(RULE, r"^\|?[\s:|-]+\|?$");
    let mut d = Doc { kind: "section", units: vec![Unit::default()], ..Default::default() };
    let (mut code, mut open) = (false, false);
    let mut blank = true; let (mut first, mut top) = (false, true); // すぐ前の行が、文書の1行目か
    for l in t.lines() {
        let gap = std::mem::replace(&mut blank, l.trim().is_empty());
        if md && l.trim_start().starts_with("```") { code = !code; open = false; continue; }
        if !code && (md || gap) { if let Some(h) = head(l) { d.units.push(Unit { head: h, ..Default::default() }); open = false; continue; } }
        let u = d.units.last_mut().unwrap();
        let s = squash(l);
        if s.is_empty() || md && RULE.is_match(&s) { u.lines.push(String::new()); open = false; continue; }
        let item = MARK.is_match(&s);
        let s = if md { EMPH.replace_all(&LINK.replace_all(&MARK.replace(&s, ""), "$1"), "").trim_matches(['|', ' ']).to_string() } else { MARK.replace(&s, "").into_owned() };
        // 途中で折り返した行は、つないで1つの文にする
        let last = u.lines.last().filter(|_| open && !item && !code && !l.starts_with(['　', '\t'])).cloned();
        match last {
            // 1行目がひときわ短ければ、折り返しではなく題名とみなす
            Some(p) if !(first && p.chars().count() <= 40 && s.chars().count() * 2 > p.chars().count() * 3) && !p.ends_with(['。', '！', '？', '.', '!', '?', ':', '：', '」']) => {
                let sep = if p.chars().last().is_some_and(|c| !c.is_ascii()) && s.chars().next().is_some_and(|c| !c.is_ascii()) { "" } else { " " };
                *u.lines.last_mut().unwrap() = format!("{p}{sep}{s}");
            }
            _ => u.lines.push(s),
        }
        first = std::mem::replace(&mut top, false); open = true;
    }
    if md { d.title = d.units.iter().map(|u| u.head.clone()).find(|x| !x.is_empty()); }
    d
}

// ---------- HTML と電子書籍 ----------
fn html(t: &str, kind: &'static str) -> Doc {
    let h = Html::parse_document(t);
    let one = |s: &str| h.select(&Selector::parse(s).unwrap()).next();
    let size = |e: &ElementRef| e.text().map(str::len).sum::<usize>();
    let title = one("h1").or(one("title")).map(|e| squash(&e.text().collect::<String>())).filter(|x| !x.is_empty());
    let mut d = Doc { kind, title, units: vec![Unit::default()], ..Default::default() };
    // 記事の本体があればそこだけを読み、案内や広告の欄を避ける
    let body = one("body");
    let all = body.as_ref().map_or(0, size);
    let root = ["#mw-content-text", "article", "main, [role=main]"].iter().find_map(|x| h.select(&Selector::parse(x).unwrap()).max_by_key(size).filter(|e| size(e) * 10 > all * 2)).or(body).unwrap_or(h.root_element());
    const SKIP: &[&str] = &["script", "style", "noscript", "template", "nav", "footer", "aside", "form", "button", "select", "svg", "iframe", "rt", "rp", "head", "math"];
    const BLOCK: &[&str] = &["p", "div", "li", "ul", "ol", "dl", "dt", "dd", "section", "article", "blockquote", "pre", "table", "tr", "figcaption", "figure", "h1", "h2", "h3", "h4", "h5", "h6", "main", "header", "hr", "body"];
    const NOISE: &[&str] = &["mw-editsection", "navbox", "reference", "reflist", "toc", "noprint", "mw-jump-link", "ambox", "printfooter", "catlinks", "hatnote", "asbox"];
    let skip = |n: &str, e: &scraper::node::Element| SKIP.contains(&n) || n == "header" && e.attr("role") == Some("banner") || e.attr("hidden").is_some() || e.attr("aria-hidden") == Some("true") || e.classes().any(|c| NOISE.contains(&c));
    static LINKS: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a").unwrap());
    let (mut buf, mut off, mut table) = (String::new(), 0usize, 0usize);
    fn flush(b: &mut String, u: &mut Vec<Unit>) { let t = squash(b); b.clear(); if !t.is_empty() { let u = u.last_mut().unwrap(); u.lines.push(t); } }
    for e in root.traverse() {
        match e {
            ego_tree::iter::Edge::Open(n) => {
                if let Some(t) = n.value().as_text() { if off == 0 { buf.push_str(t); } }
                let Some(x) = n.value().as_element() else { continue };
                let k = x.name();
                // ほとんどがリンクの並び（案内、目次、関連ページ）は、本文ではない
                let menu = || matches!(k, "ul" | "ol" | "dl") && ElementRef::wrap(n).is_some_and(|e| { let v: Vec<ElementRef> = e.select(&LINKS).collect(); v.len() > 3 && v.iter().map(size).sum::<usize>() * 10 > e.text().map(|t| t.trim().len()).sum::<usize>() * 8 });
                if off > 0 || skip(k, x) || menu() { off += 1; continue; }
                if k == "br" { if table > 0 { buf.push(' '); } else { flush(&mut buf, &mut d.units); } }
                if k == "table" { flush(&mut buf, &mut d.units); table += 1; }
                if (k == "td" || k == "th") && !buf.trim().is_empty() { buf.push_str(" | "); }
                if BLOCK.contains(&k) && (table == 0 || k == "tr") { flush(&mut buf, &mut d.units); }
            }
            ego_tree::iter::Edge::Close(n) => {
                let Some(x) = n.value().as_element() else { continue };
                if off > 0 { off -= 1; continue; }
                let k = x.name();
                if matches!(k, "h1" | "h2" | "h3") && table == 0 { let t = squash(&buf); buf.clear(); if !t.is_empty() { d.units.push(Unit { head: t, ..Default::default() }); } continue; }
                if BLOCK.contains(&k) && (table == 0 || k == "tr" || k == "table") { flush(&mut buf, &mut d.units); if matches!(k, "p" | "blockquote" | "table" | "ul" | "ol" | "dl") { d.units.last_mut().unwrap().lines.push(String::new()); } }
                if k == "table" { table = table.saturating_sub(1); }
            }
        }
    }
    flush(&mut buf, &mut d.units);
    d
}
fn percent(t: &str) -> String {
    let b = t.as_bytes(); let (mut o, mut i) = (vec![], 0);
    while i < b.len() { match (b[i], b.get(i + 1..i + 3).and_then(|x| std::str::from_utf8(x).ok()).and_then(|x| u8::from_str_radix(x, 16).ok())) { (b'%', Some(v)) => { o.push(v); i += 3; } (c, _) => { o.push(c); i += 1; } } }
    String::from_utf8_lossy(&o).into_owned()
}
fn epub(z: &mut Zip) -> Result<Doc> {
    let mut opf = String::new();
    walk(&z.get("META-INF/container.xml").context(none())?, |e| if let Ev::Open("rootfile", a) = e { if opf.is_empty() { opf = at(a, "full-path").unwrap_or_default(); } })?;
    if z.get("META-INF/encryption.xml").is_some_and(|x| { let x = x.to_lowercase(); x.contains(".xhtml") || x.contains(".html") }) { bail!(crate::l("コピーが制限された電子書籍なので、読めません。", "This e-book is copy-protected and cannot be read.")); }
    let dir = opf.rsplit_once('/').map_or("", |x| x.0).to_string();
    let (mut man, mut spine, mut title, mut on): (HashMap<String, String>, Vec<String>, String, bool) = (HashMap::new(), vec![], String::new(), false);
    walk(&z.get(&opf).context(crate::l("電子書籍の目次が見つかりません。", "The e-book has no table of contents."))?, |e| match e {
        Ev::Open("item", a) => if !at(a, "properties").is_some_and(|p| p.split(' ').any(|x| x == "nav")) { if let (Some(i), Some(h)) = (at(a, "id"), at(a, "href")) { man.insert(i, join(&dir, &percent(&h))); } },
        Ev::Open("itemref", a) => spine.extend(at(a, "idref")),
        Ev::Open("title", _) => on = title.is_empty(),
        Ev::Close("title") => on = false,
        Ev::Text(t) if on => title.push_str(t),
        _ => {}
    })?;
    let mut d = Doc { kind: "section", ..Default::default() };
    let docs: Vec<String> = spine.iter().filter_map(|i| man.get(i)).filter_map(|p| z.get(p)).collect();
    use rayon::prelude::*;
    let v: Vec<Doc> = docs.par_iter().map(|x| { halt::check(); html(x, "section") }).collect();
    let mut last = String::new();
    for x in v { for mut u in x.units {
        if u.head.is_empty() { if u.lines.iter().all(|l| l.is_empty()) { continue; } u.head = last.clone(); } else { last = u.head.clone(); }
        // 見出しが同じまま続くファイルは、1つにまとめる
        match d.units.last_mut() { Some(p) if p.head == u.head && !u.head.is_empty() => { p.lines.push(String::new()); p.lines.extend(u.lines); } _ => d.units.push(u) }
    } }
    d.title = Some(squash(&title)).filter(|x| !x.is_empty());
    Ok(d)
}

// ---------- 段落と文 ----------
fn is_ja(t: &str) -> bool { let (mut n, mut k) = (0, 0); for c in t.chars() { if c.is_alphabetic() { n += 1; k += ('ぁ'..='ヶ').contains(&c) as usize * 3 + ('一'..='龥').contains(&c) as usize; } } k * 4 > n }
impl Doc {
    pub fn ja(&self) -> bool {
        let (mut n, mut k) = (1usize, 0usize);
        for c in self.units.iter().flat_map(|u| u.lines.iter()).flat_map(|l| l.chars()).take(200_000) { if c.is_alphabetic() { n += 1; k += ('ぁ'..='ヶ').contains(&c) as usize * 2 + ('一'..='龥').contains(&c) as usize; } }
        k * 3 > n
    }
    pub fn book(&self) -> Book {
        let mut b = Book::default();
        for (i, u) in self.units.iter().enumerate() {
            let at = i as i64 + 1;
            b.labels.push(Some(u.label.unwrap_or(at))); b.parts.push(String::new()); b.heads.push(u.head.chars().take(120).collect());
            let (mut cur, mut len): (Vec<&str>, usize) = (vec![], 0);
            let mut put = |cur: &mut Vec<&str>| {
                if cur.is_empty() { return; }
                let n = b.paras.len() as i64;
                b.paras.push(Para { sec: String::new(), pdf: at, pdf_end: at, text: cur.join("\n") });
                for l in cur.drain(..) {
                    let c: Vec<char> = l.chars().collect();
                    for (x, y) in text::split(&c, is_ja(l)) { let mut x = x; while x < y { let e = (x + 1200).min(y); let t: String = c[x..e].iter().collect(); if !t.trim().is_empty() { b.sents.push(Sent { para: n, pdf: at, pdf_end: at, text: t.trim().into() }); } x = e; } }
                }
            };
            if !u.head.is_empty() && !u.quiet { cur.push(&u.head); }
            // 短い段落は、同じまとまりの中で200字ほどまで合わせる
            for l in &u.lines {
                if l.is_empty() { if len > 200 { put(&mut cur); len = 0; } continue; }
                if len > 800 { put(&mut cur); len = 0; }
                cur.push(l); len += l.chars().count();
            }
            put(&mut cur);
        }
        b
    }
}

// ---------- Webページ ----------
/// インターネットの上のアドレスか。PCの中、家や社内のネットワーク、特別な用途のアドレスは false。
fn public(ip: std::net::IpAddr) -> bool {
    use std::net::{IpAddr, Ipv4Addr};
    match ip {
        IpAddr::V4(v) => { let o = v.octets(); !(v.is_private() || v.is_loopback() || v.is_link_local() || v.is_broadcast() || v.is_documentation() || v.is_unspecified() || v.is_multicast() || o[0] == 0 || o[0] >= 240 || o[0] == 100 && (64..128).contains(&o[1]) || o[0] == 192 && o[1] == 0 && o[2] == 0 || o[0] == 198 && (o[1] & 0xfe) == 18) }
        IpAddr::V6(v) => {
            let s = v.segments();
            if let Some(x) = v.to_ipv4_mapped() { return public(IpAddr::V4(x)); }
            if s[0] == 0x64 && s[1] == 0xff9b { return public(IpAddr::V4(Ipv4Addr::from(((s[6] as u32) << 16) | s[7] as u32))); }
            (s[0] & 0xe000) == 0x2000 && s[0] != 0x2002 && !(s[0] == 0x2001 && (s[1] < 0x200 || s[1] == 0xdb8))
        }
    }
}
/// 名前を引いた結果を調べてからつなぐ。転送された先も同じように調べる。
#[derive(Debug, Default)]
struct Guard(ureq::unversioned::resolver::DefaultResolver);
impl ureq::unversioned::resolver::Resolver for Guard {
    fn resolve(&self, uri: &ureq::http::Uri, c: &ureq::config::Config, t: ureq::unversioned::transport::NextTimeout) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let no = |m: &str| ureq::Error::Other(m.to_string().into());
        if !matches!(uri.port_u16(), None | Some(80) | Some(443)) { return Err(no(crate::l("このアドレスは読めません。", "This address cannot be read."))); }
        let a = self.0.resolve(uri, c, t)?;
        if a.iter().any(|x| !public(x.ip())) { return Err(no(crate::l("PCの中や社内のアドレスは読みに行きません。", "Addresses inside this PC or your local network are not opened."))); }
        Ok(a)
    }
}
/// Webページを取ってきて dir に置く。返すのは、置いたファイル。
pub fn fetch(url: &str, dir: &Path) -> Result<std::path::PathBuf> { via(url, dir, Guard::default()) }
fn via(url: &str, dir: &Path, g: impl ureq::unversioned::resolver::Resolver) -> Result<std::path::PathBuf> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) { bail!(crate::l("http:// か https:// で始まるアドレスを入れてください。", "Enter an address that starts with http:// or https://.")); }
    let c = ureq::Agent::config_builder().proxy(None).max_redirects(5).timeout_global(Some(Duration::from_secs(30))).user_agent("Mozilla/5.0 (compatible; reading-club)")
        .tls_config(ureq::tls::TlsConfig::builder().unversioned_rustls_crypto_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider())).build()).build();
    let a = ureq::Agent::with_parts(c, ureq::unversioned::transport::DefaultConnector::default(), g);
    let mut r = a.get(url).header("accept-language", "ja,en;q=0.8").call().map_err(|e| match e {
        ureq::Error::StatusCode(n) => if crate::l("", "e").is_empty() { anyhow::anyhow!("ページが開けませんでした（{n}）。ログインが要るページや、機械からの読み取りを断っているページは入れられません。") } else { anyhow::anyhow!("Could not open the page ({n}). Pages that need a login or refuse automated reading cannot be added.") },
        ureq::Error::Other(e) => anyhow::anyhow!("{e}"),
        e => if crate::l("", "e").is_empty() { anyhow::anyhow!("ページが開けませんでした: {e}") } else { anyhow::anyhow!("Could not open the page: {e}") },
    })?;
    let mime = r.body().mime_type().unwrap_or("text/html").to_lowercase();
    let set = r.body().charset().map(String::from);
    let last = percent(url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or(""));
    let ext = match mime.as_str() {
        "text/html" | "application/xhtml+xml" => "html", "application/pdf" => "pdf", "text/plain" => if last.ends_with(".md") { "md" } else if last.ends_with(".csv") { "csv" } else { "txt" }, "text/markdown" => "md", "text/csv" => "csv", "application/epub+zip" => "epub",
        m if m.contains("presentationml") => "pptx", m if m.contains("wordprocessingml") => "docx", m if m.contains("spreadsheetml") => "xlsx",
        _ => last.rsplit_once('.').map(|x| x.1).filter(|x| ["pdf", "pptx", "docx", "xlsx", "epub"].contains(x)).context(crate::l("このアドレスの中身は、読める形式ではありません。", "The content at this address is not in a readable format."))?,
    };
    let b = r.body_mut().with_config().limit(60 << 20).read_to_vec().map_err(|e| match e { ureq::Error::BodyExceedsLimit(_) => anyhow::anyhow!(crate::l("ページが大きすぎます（60MBまで）。", "The page is too large (up to 60 MB).")), e => if crate::l("", "e").is_empty() { anyhow::anyhow!("ページを最後まで読めませんでした: {e}") } else { anyhow::anyhow!("Could not read the whole page: {e}") } })?;
    // 文字の種類の指定は通信の中にしかないことがあるので、ここで直しておく
    let b = if matches!(ext, "html" | "txt" | "md" | "csv") {
        let meta = regex::bytes::Regex::new(r#"(?i)<meta[^>]+charset\s*=\s*["']?([\w-]+)"#)?.captures(&b[..b.len().min(4096)]).map(|m| String::from_utf8_lossy(&m[1]).into_owned());
        decode(&b, set.filter(|x| !x.eq_ignore_ascii_case("utf-8")).or(meta).as_deref()).into_bytes()
    } else { b };
    std::fs::create_dir_all(dir)?;
    let name: String = last.trim_end_matches(&format!(".{ext}")).chars().filter(|c| c.is_alphanumeric() || "-_".contains(*c)).take(60).collect();
    let p = dir.join(format!("{}.{ext}", if name.is_empty() { "web" } else { &name }));
    std::fs::write(&p, b)?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    /// start.test だけを試験用のサーバーへつなぎ、転送された先は本物と同じように調べる
    #[derive(Debug)] struct Way(super::Guard, std::net::SocketAddr);
    impl ureq::unversioned::resolver::Resolver for Way {
        fn resolve(&self, u: &ureq::http::Uri, c: &ureq::config::Config, t: ureq::unversioned::transport::NextTimeout) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
            if u.host() == Some("start.test") { let mut a = self.empty(); a.push(self.1); return Ok(a) } self.0.resolve(u, c, t)
        }
    }
    #[test]
    fn redirects_to_inside_are_refused() {
        use {std::io::{Read, Write}, ureq::unversioned::resolver::Resolver as _}; let _ = &super::Guard::default().empty();
        for to in ["http://127.0.0.1:PORT/secret", "http://127.0.0.1/secret", "http://localhost/secret", "http://10.0.0.1/", "http://169.254.169.254/latest", "http://[::1]/", "file:///etc/passwd", ""] {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let at = l.local_addr().unwrap(); let to = to.replace("PORT", &at.port().to_string()); let hit = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)); let (h, t2) = (hit.clone(), to.clone());
            std::thread::spawn(move || for s in l.incoming() { let mut s = s.unwrap(); let mut b = [0; 4096]; let n = s.read(&mut b).unwrap(); h.fetch_add(1, std::sync::atomic::Ordering::SeqCst); let first = b[..n].starts_with(b"GET / "); let body = "<p>秘密の文がここにあります。とても長い文です。</p>"; let _ = if first && !t2.is_empty() { write!(s, "HTTP/1.1 302 Found\r\nlocation: {t2}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n") } else { write!(s, "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()) }; });
            let r = super::via("http://start.test/", &std::env::temp_dir().join("penelope-way"), Way(super::Guard::default(), at)); eprintln!("{to:?} {r:?}");
            assert_eq!(r.is_ok(), to.is_empty(), "{to}"); assert_eq!(hit.load(std::sync::atomic::Ordering::SeqCst), 1, "{to}");
        }
    }
    #[test]
    fn inside_addresses_are_refused() {
        for x in ["127.0.0.1", "10.1.2.3", "192.168.0.1", "172.20.0.1", "169.254.169.254", "100.100.1.1", "0.0.0.0", "::1", "fe80::1", "fd00::1", "::ffff:127.0.0.1", "64:ff9b::7f00:1", "2002:7f00:1::"] { assert!(!super::public(x.parse().unwrap()), "{x}"); }
        for x in ["8.8.8.8", "93.184.216.34", "2606:4700::1111", "2001:4860:4860::8888"] { assert!(super::public(x.parse().unwrap()), "{x}"); }
        for x in ["http://localhost/", "http://127.0.0.1:8080/", "http://[::1]/", "http://2130706433/", "file:///C:/a.txt", "http://example.com:22/"] { assert!(super::fetch(x, std::path::Path::new("/tmp/f")).is_err(), "{x}"); }
    }

    fn plain(t: &str, md: bool) -> super::Doc { super::check(super::plain(t, md)).unwrap() }
    #[test]
    fn text_is_cut_at_headings_and_broken_lines_are_joined() {
        let d = plain("第1章 はじめ\n思考の風が吹くと、固まった概念が溶け\nていく。\n\n第2章 つづき\n雨の日に歩く話をする。\n", false);
        assert_eq!(d.units.iter().map(|u| u.head.as_str()).collect::<Vec<_>>(), ["第1章 はじめ", "第2章 つづき"]);
        assert_eq!(d.units[0].lines[0], "思考の風が吹くと、固まった概念が溶けていく。");
        assert!(d.ja());
        let b = d.book(); assert_eq!(b.labels, [Some(1), Some(2)]); assert_eq!(b.sents[1].pdf, 1);
        assert_eq!(plain("現象学の入門\nエトムント・フッサール（Edmund Husserl）は、現象学を始めた人だ。\n", false).units[0].lines, ["現象学の入門", "エトムント・フッサール（Edmund Husserl）は、現象学を始めた人だ。"]);
        let d = plain("# Notes\n\n- **natality** is about [beginnings](http://e.com).\n\n## Terms\nMore text here.\n", true);
        assert_eq!((d.title.as_deref(), d.units[0].lines[1].as_str(), d.units.len()), (Some("Notes"), "natality is about beginnings.", 2));
        let d = plain(&"長い文章が続いていく。\n\n".repeat(2000), false);
        assert!(d.units.len() > 3 && d.units[1].head.starts_with("本文（2/"));
        assert!(!d.book().sents.iter().any(|x| x.text.contains("（2/")));
    }
    #[test]
    fn menus_and_scripts_are_left_out_of_pages() {
        let m = "<ul>".to_string() + &"<li><a href=x>ほかの記事</a></li>".repeat(6) + "</ul>";
        let d = super::check(super::html(&format!("<html><head><title>題</title><script>x()</script></head><body><nav>案内</nav><article><h1>考える</h1><p>自分と話す<ruby>事<rt>こと</rt></ruby>だ。</p>{m}<h2>二人</h2><p>もう一人の自分がいる。</p></article></body></html>"), "section")).unwrap();
        assert_eq!(d.units.iter().map(|u| (u.head.as_str(), u.lines[0].as_str())).collect::<Vec<_>>(), [("考える", "自分と話す事だ。"), ("二人", "もう一人の自分がいる。")]);
    }
    #[test]
    fn pairs_come_only_from_clear_tables() {
        let v = |t: &[&[&str]]| -> Vec<Vec<String>> { t.iter().map(|r| r.iter().map(|x| x.to_string()).collect()).collect() };
        let h = v(&[&["日本語", "English", "備考"]]);
        assert_eq!(super::both(Some(&h[0]), &v(&[&["出生性", "natality", "行為の条件"], &["複数性", "plurality", "政治の条件"]])), [("natality".to_string(), "出生性".to_string()), ("plurality".into(), "複数性".into())]);
        assert!(super::both(None, &v(&[&["出生性", "natality", "条件"], &["複数性", "plurality", "政治"], &["労働", "labor", "生命"]])).is_empty());
    }
    #[test]
    fn unreadable_files_say_why() {
        let d = std::env::temp_dir().join(format!("dokusho_docs_{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        for (n, b, w) in [("a.ppt", &b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1xx"[..], "古い形式"), ("b.pptx", b"PK\x03\x04broken", "壊れて"), ("c.txt", b"", "空です"), ("d.png", b"\x89PNG\r\n", "文字起こし"), ("e.bin", b"\0\0\0\0", "読めません"), ("f.pdf", b"%PDF-1.7 broken", "")] {
            let p = d.join(n); std::fs::write(&p, b).unwrap();
            let e = super::read(&p).err().unwrap().to_string(); assert!(e.contains(w), "{n}: {e}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
