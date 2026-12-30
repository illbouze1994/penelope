//! 使う人が後から入れる辞書。1つの辞書を1つの .db にして、辞書のフォルダに置く。
//! 外した辞書は .db.off に名前を変えて残すので、いつでも戻せる。どの辞書も特別扱いしない。
use crate::{jiten::{Jiten, Koumoku, Yaku, skey}, raw::{self, squash}};
use anyhow::{Context, Result, bail, ensure};
use arc_swap::ArcSwap;
use rusqlite::{Connection, params};
use serde::Serialize;
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::{SystemTime, UNIX_EPOCH}};

#[derive(Serialize, Clone, Debug)]
pub struct Info { pub id: String, pub name: String, pub note: String, pub entries: i64, pub pairs: i64, pub on: bool, #[serde(skip)] added: f64 }
/// 入れた結果。skipped は見出しが無くて飛ばした行の数。
#[derive(Serialize, Clone, Debug)]
pub struct Added { pub id: String, pub name: String, pub entries: usize, pub pairs: usize, pub skipped: usize }

pub struct Jisho { pub dir: PathBuf, v: ArcSwap<Vec<Arc<Jiten>>>, one: Mutex<()> }

pub(crate) const SCHEMA: &str = "
create table info(k text primary key,v text);
create table entries(id integer primary key,dict text,head text,reading text,reading_how text,kind text,orig text,years text,body text,page int,col text,page_end int,author text);
create table idx(dict text,kind text,term text,orig text,years text,page int,col text);
create table gloss(dict text,orig text,lang text,ja text,how text,page int,key text);
create index e1 on entries(head); create index e2 on entries(reading); create index g1 on gloss(key); create index g2 on gloss(ja); create index x1 on idx(term);";
const FILE_MAX: u64 = 300 << 20;
const ROWS_MAX: usize = 3_000_000;

fn info(c: &Connection, stem: &str, on: bool) -> Result<Info> {
    let get = |k: &str| c.query_row("select v from info where k=?", [k], |r| r.get::<_, String>(0)).unwrap_or_default();
    let n = |t: &str| c.query_row(&format!("select count(*) from {t}"), [], |r| r.get::<_, i64>(0));
    let name = get("name");
    Ok(Info { id: stem.into(), name: if name.is_empty() { stem.into() } else { name }, note: get("note"), entries: n("entries")?, pairs: n("gloss")?, on, added: get("added").parse().unwrap_or(0.) })
}

impl Jisho {
    /// 辞書のフォルダを開く。無くても、空でもよい。.db のファイルを指したときは、そのフォルダを使う。
    pub fn open(p: &Path) -> Self {
        let dir = if p.is_file() { p.parent().unwrap_or(Path::new(".")).to_path_buf() } else { p.to_path_buf() };
        let s = Self { dir, v: ArcSwap::from_pointee(vec![]), one: Mutex::new(()) };
        s.reload();
        s
    }
    fn files(&self) -> Vec<(String, PathBuf, bool)> {
        let mut v: Vec<_> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            let (s, on) = match n.strip_suffix(".db") { Some(s) => (s, true), None => (n.strip_suffix(".db.off")?, false) };
            Some((s.to_string(), e.path(), on))
        }).collect();
        v.sort();
        v
    }
    fn reload(&self) {
        let mut v = vec![];
        for (id, p, on) in self.files() {
            if !on { continue; }
            // 1つが壊れていても、ほかの辞書は使う
            match Jiten::open(&p).and_then(|mut j| { let i = info(j.0.get_mut().unwrap(), &id, true)?; j.1 = i.name.clone(); Ok((i.added, j)) }) {
                Ok(x) => v.push(x), Err(x) => eprintln!("辞書が読めないので飛ばします: {id}: {x}"),
            }
        }
        v.sort_by(|a, b| b.0.total_cmp(&a.0));           // 新しく入れたものを先に
        self.v.store(Arc::new(v.into_iter().map(|x| Arc::new(x.1)).collect()));
    }
    pub fn is_empty(&self) -> bool { self.v.load().is_empty() }
    pub fn list(&self) -> Vec<Info> {
        self.files().into_iter().filter_map(|(id, p, on)| info(&Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?, &id, on).ok()).collect()
    }
    /// 使っている辞書の組み合わせを表す数。変わったら用語表を作り直す。
    pub fn mark(&self) -> i64 {
        let mut h = 0xcbf29ce484222325u64;
        for (id, p, on) in self.files() { if on { for b in format!("{id}\n{}\n", p.metadata().map_or(0, |m| m.len())).bytes() { h = (h ^ b as u64).wrapping_mul(0x100000001b3); } } }
        h as i64
    }
    /// 外す（on=false）か、戻す。ファイルは消さない。
    pub fn set(&self, id: &str, on: bool) -> Result<()> {
        let _one = self.one.lock().unwrap_or_else(|x| x.into_inner());
        let (_, p, now) = self.files().into_iter().find(|x| x.0 == id).context(crate::l("その辞書は見つかりません。", "That dictionary was not found."))?;
        if now == on { return Ok(()); }
        self.close();
        let r = std::fs::rename(&p, self.dir.join(format!("{id}.db{}", if on { "" } else { ".off" })));
        self.reload();
        r.context(crate::l("辞書のファイルを動かせませんでした。", "Could not move the dictionary file."))
    }
    /// 開いたままのファイルは Windows では動かせないので、いったん手を離す。
    fn close(&self) { for j in self.v.swap(Arc::new(vec![])).iter() { if let Ok(m) = Connection::open_in_memory() { let _ = m.execute_batch(SCHEMA); *j.0.lock().unwrap_or_else(|x| x.into_inner()) = m; } } }

    /// 辞書のファイルを入れる。分かれているファイルは、まとめて渡すと1つの辞書になる。同じ名前の辞書があれば入れ替える。
    pub fn add(&self, ps: &[PathBuf], name: Option<&str>, note: Option<&str>) -> Result<Added> {
        ensure!(!ps.is_empty(), "{}", crate::l("ファイルを選んでください。", "Please choose a file."));
        let pdf = crate::jipdf::check(ps)?;
        for p in ps {
            let len = std::fs::metadata(p).context(crate::l("ファイルが開けません。", "Cannot open the file."))?.len();
            ensure!(len > 0, "{}", crate::l("ファイルが空です。", "The file is empty."));
            ensure!(len <= if pdf { 2 << 30 } else { FILE_MAX }, "{}", crate::l("辞書のファイルが大きすぎます（表は300MB、PDFは2GBまで）。", "The dictionary file is too large (300 MB for tables, 2 GB for PDFs)."));
        }
        // 壊れたファイルで落ちても、読み終わらなくても、アプリは止めない
        let (tx, rx) = std::sync::mpsc::channel();
        let own = ps.to_vec(); let stop = crate::docs::halt::flag(); let f = stop.clone();
        std::thread::spawn(move || { let ps = &own[..]; let _ = tx.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::docs::halt::pool(f)?.install(|| if pdf { crate::jipdf::read(ps) } else {
            let mut b = Book::default();
            for p in ps { crate::docs::halt::check(); let x = read(p).map_err(|e| if ps.len() > 1 { anyhow::anyhow!("「{}」: {e}", p.file_name().unwrap_or_default().to_string_lossy()) } else { e })?; b.items.extend(x.items); b.skipped += x.skipped; b.name = b.name.or(x.name); if b.note.is_empty() { b.note = x.note; } }
            Ok(b)
        }))).unwrap_or_else(|_| Err(anyhow::anyhow!(raw::broken())))); });
        let mut b = rx.recv_timeout(std::time::Duration::from_secs(300)).map_err(|_| { stop.store(true, std::sync::atomic::Ordering::SeqCst); anyhow::anyhow!(crate::l("読むのに時間がかかりすぎるので、止めました。ファイルを分けて入れてください。", "Reading took too long, so it was stopped. Please split the file and add the parts.")) })??;
        let stem = crate::jipdf::name(ps).unwrap_or("辞書".into());
        let name = name.map(str::trim).filter(|x| !x.is_empty()).map(String::from).or(b.name.take()).unwrap_or(stem);
        let note = note.map(str::trim).filter(|x| !x.is_empty()).map(String::from).unwrap_or(b.note);
        let id: String = name.chars().filter(|c| c.is_alphanumeric() || "-_ー・".contains(*c)).take(40).collect();
        ensure!(!id.is_empty(), "{}", crate::l("辞書の名前を入れてください。", "Please give the dictionary a name."));
        ensure!(!b.items.is_empty(), "{}", crate::l("項目が1つもありませんでした。見出しの列に語が入っているか、確かめてください。", "No entries were found. Check that the headword column contains words."));
        let _one = self.one.lock().unwrap_or_else(|x| x.into_inner());
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join("_tmp.part");
        let _ = std::fs::remove_file(&tmp);
        let (n, pairs) = (b.items.len(), write(&tmp, &name, &note, b.items, b.names)?);
        self.close();
        let r = (|| -> Result<()> {
            for x in [".db", ".db.off"] { let q = self.dir.join(format!("{id}{x}")); if q.exists() { std::fs::remove_file(q)?; } }
            Ok(std::fs::rename(&tmp, self.dir.join(format!("{id}.db")))?)
        })();
        self.reload();
        r.context(crate::l("辞書を書き込めませんでした。", "Could not write the dictionary."))?;
        Ok(Added { id, name, entries: n, pairs, skipped: b.skipped })
    }

    // ---------- 引く ----------
    pub fn tr(&self, orig: &str) -> Result<Vec<Yaku>> {
        let mut r = vec![];
        for j in self.v.load().iter() { r.extend(j.tr(orig)?); }
        r.sort_by_key(|x| x.how != "見出し");
        Ok(r)
    }
    pub fn gloss(&self) -> Result<HashMap<String, (String, String)>> { let mut m = HashMap::new(); for j in self.v.load().iter().rev() { m.extend(j.gloss()?); } Ok(m) }
    pub fn heads(&self) -> Result<HashMap<String, String>> {
        let mut m: HashMap<String, String> = HashMap::new();
        for j in self.v.load().iter().rev() { for (k, v) in j.heads()? { let x = m.entry(k).or_default(); if !v.is_empty() { *x = v; } } }
        Ok(m)
    }
    /// 項目を引く。どの辞書でも、ぴったりの見出し、原語からの訳、見出しの一部、の順に探す。
    pub fn hiku(&self, q: &str, k: usize) -> Result<Vec<Koumoku>> {
        let v = self.v.load();
        for step in 0..3 {
            let mut r = vec![];
            for j in v.iter() { r.extend(j.hiku(q, k, step)?); }
            if !r.is_empty() { r.truncate(k.max(v.len())); return Ok(r); }
        }
        Ok(vec![])
    }
    /// 会話の訳と聞き取りに使ってよい組。(英語, 日本語, 読み, 小さい辞書のものか)
    pub fn sure(&self) -> Result<Vec<(String, String, String, bool)>> {
        let mut m: HashMap<String, Vec<(String, String, String, bool)>> = HashMap::new();
        for j in self.v.load().iter() { for x in j.sure()? { m.entry(skey(&x.0)).or_default().push(x); } }
        // 辞書によって、または同じ辞書の中で訳が分かれる語は、決めつけない
        let mut r: Vec<_> = m.into_values().filter(|v| v.iter().all(|x| x.1 == v[0].1)).map(|mut v| v.swap_remove(0)).collect();
        r.sort();
        Ok(r)
    }
}

// ---------- 読む ----------
#[derive(Default)]
pub(crate) struct Item { pub head: String, pub reading: String, pub orig: Vec<(String, String)>, pub ja: Vec<String>, pub body: String, pub years: String, pub person: bool, pub page: i64, pub page_end: i64, pub right: bool, pub author: String }
#[derive(Default)]
pub(crate) struct Book { pub name: Option<String>, pub note: String, pub items: Vec<Item>, pub skipped: usize, /// 索引の語。(語, 原語, 頁)
 pub names: Vec<(String, String, i64)> }

fn kana(t: &str) -> bool { t.chars().any(|c| ('ぁ'..='ヶ').contains(&c) || ('一'..='龥').contains(&c)) }
fn read(p: &Path) -> Result<Book> {
    let b = std::fs::read(p)?;
    if b.starts_with(b"\xD0\xCF\x11\xE0") { bail!(crate::l("古い形式のExcel（.xls）か、パスワードの付いたファイルです。.xlsx か .csv で保存し直してください。", "This is an old Excel file (.xls) or has a password. Please save it as .xlsx or .csv.")); }
    if b.starts_with(b"PK\x03\x04") {
        let mut z = raw::Zip::open(b.clone())?;
        if z.has("xl/workbook.xml") {
            let mut bad = None;
            for (_, r) in raw::sheets(b, FILE_MAX as usize)? { if !r.is_empty() { match table(r) { Ok(x) => return Ok(x), Err(x) => { bad.get_or_insert(x); } } } }
            return Err(bad.unwrap_or_else(|| anyhow::anyhow!(crate::l("表が空です。", "The table is empty."))));
        }
        if z.has("index.json") { return yomitan(&mut z); }
        bail!(crate::l("この形式の辞書は読めません。CSV、TSV、Excel（.xlsx）、英辞郎の形のテキスト、Yomitan の辞書（.zip）が入れられます。", "This format cannot be read. You can add CSV, TSV, Excel (.xlsx), Eijiro-style text or a Yomitan dictionary (.zip)."));
    }
    let wide = b.starts_with(b"\xFF\xFE") || b.starts_with(b"\xFE\xFF");
    if !wide && b[..b.len().min(4000)].contains(&0) { bail!(crate::l("この形式の辞書は読めません。CSV、TSV、Excel（.xlsx）、英辞郎の形のテキスト、Yomitan の辞書（.zip）が入れられます。", "This format cannot be read. You can add CSV, TSV, Excel (.xlsx), Eijiro-style text or a Yomitan dictionary (.zip).")); }
    let t = raw::decode(&b, None);
    drop(b);
    garbled(&t)?;
    // 先頭の「# 名前: …」「# 出典: …」は、辞書の説明として読む
    let (mut name, mut note, mut at) = (None, vec![], 0);
    for l in t.split_inclusive('\n') {
        let s = l.trim().trim_matches(['"', ',', '\t']).trim();
        if !s.is_empty() && !s.starts_with('#') { break; }
        at += l.len();
        let s = s.trim_start_matches('#').trim();
        match s.split_once([':', '：']) { Some(("名前" | "name", v)) => name = Some(v.trim().to_string()), _ if !s.is_empty() => note.push(s.to_string()), _ => {} }
    }
    let t = &t[at..];
    let first = t.lines().next().unwrap_or("");
    let mut k = if first.starts_with('■') || !first.contains(['\t', ',']) && first.contains(" /// ") || !first.contains(['\t', ',']) && t.lines().nth(1).is_some_and(|x| x.contains(" /// ")) { lines(t) } else {
        let sep = [b'\t', b',', b';'].into_iter().max_by_key(|s| first.bytes().filter(|b| b == s).count()).unwrap();
        if !first.contains(sep as char) { if crate::l("", "e").is_empty() { bail!("表の形になっていません。1行目に「見出し,読み,英語,解説」のような列の名前を書き、カンマかタブで区切ってください。1行目: {}", short(first)) } else { bail!("This is not a table. Put column names such as 見出し,読み,英語,解説 in the first row, separated by commas or tabs. First row: {}", short(first)) }; }
        let mut rows = vec![];
        for r in csv::ReaderBuilder::new().has_headers(false).flexible(true).delimiter(sep).from_reader(t.as_bytes()).records() {
            let r = r.context(crate::l("表として読めませんでした。", "Could not read this as a table."))?;
            if let Some(x) = r.iter().find(|x| x.len() > 100_000) { if crate::l("", "e").is_empty() { bail!("引用符（\"）が閉じていない所があります。{}行目の「{}」のあたりを確かめてください。", r.position().map_or(0, |p| p.line()), short(x)) } else { bail!("A quotation mark (\") is not closed. Check near line {}: “{}”", r.position().map_or(0, |p| p.line()), short(x)) }; }
            rows.push(r.iter().map(|x| x.trim().to_string()).collect());
            ensure!(rows.len() <= ROWS_MAX, "{}", crate::l("項目が多すぎます。", "There are too many entries."));
        }
        table(rows)?
    };
    k.name = name; k.note = note.join("\n");
    Ok(k)
}
fn short(t: &str) -> String { let s: String = t.chars().take(40).collect(); if t.chars().count() > 40 { s + "…" } else { s } }
/// 別の文字の種類で開いて保存し直したファイルに出る字が多ければ、文字化けとみなす。
pub(crate) fn garbled(t: &str) -> Result<()> {
    let (mut n, mut k) = (0usize, 0usize);
    for c in t.chars().take(300_000) { if !c.is_ascii() { n += 1; k += "\u{fffd}縺繧繝繹譁蜿荳鬮ÃÂâã€æçéåè¤¥¢".contains(c) as usize; } }
    // é などはふつうの欧文にも出るので、日本語が無いときは割合を高めに見る
    if n > 20 && k as f64 > n as f64 * if kana(t) { 0.12 } else { 0.6 } || t.contains('\u{fffd}') && t.matches('\u{fffd}').count() * 50 > n { if crate::l("", "e").is_empty() { bail!("文字化けしているようです。元のファイルを開き、「UTF-8」の文字で保存し直してから入れてください。例: {}", short(t.lines().find(|l| l.chars().any(|c| !c.is_ascii())).unwrap_or(""))) } else { bail!("The text looks garbled. Open the original file, save it as UTF-8 and add it again. Example: {}", short(t.lines().find(|l| l.chars().any(|c| !c.is_ascii())).unwrap_or(""))) }; }
    Ok(())
}

const HEAD: &[&str] = &["見出し", "見出し語", "項目", "項目名", "用語", "語", "単語", "言葉", "headword", "head", "term", "word", "entry"];
const READ: &[&str] = &["読み", "よみ", "読み方", "読みがな", "ふりがな", "かな", "カナ", "reading", "yomi", "kana"];
const ORIG: &[&str] = &["原語", "原綴", "欧文", "original"];
const EN: &[&str] = &["英語", "英訳", "英", "english", "en"];
const JA: &[&str] = &["日本語", "訳", "訳語", "和訳", "日本語訳", "japanese", "ja", "translation"];
const BODY: &[&str] = &["解説", "説明", "定義", "意味", "語義", "本文", "内容", "description", "definition", "meaning", "body", "explanation"];
const LANG: &[(&str, &str)] = &[("英", "英"), ("独", "独"), ("仏", "仏"), ("ギ", "ギ"), ("希", "ギ"), ("ラ", "ラ"), ("羅", "ラ"), ("伊", "伊"), ("露", "露"), ("中", "中"), ("サ", "サ"), ("梵", "サ"), ("en", "英"), ("de", "独"), ("fr", "仏"), ("gr", "ギ"), ("la", "ラ"), ("it", "伊"), ("ru", "露")];

fn table(rows: Vec<Vec<String>>) -> Result<Book> {
    let mut it = rows.into_iter();
    let h = it.next().context(crate::l("表が空です。", "The table is empty."))?;
    let nm: Vec<String> = h.iter().map(|x| squash(x).to_lowercase().trim_matches(['"', '【', '】', '\u{feff}']).to_string()).collect();
    let col = |k: &[&str]| k.iter().find_map(|w| nm.iter().position(|n| n == w));
    let (mut head, read, orig, en, mut ja, body) = (col(HEAD), col(READ), col(ORIG), col(EN), col(JA), col(BODY));
    if head.is_none() { if let Some(j) = ja.filter(|_| en.is_some() || orig.is_some() || body.is_some()) { head = Some(j); ja = None; } }      // 「日本語,英語」だけの表
    let seen = format!("1行目にあった列: {}", short(&h.iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join("、")));
    let Some(head) = head else { if crate::l("", "e").is_empty() { bail!("「見出し」の列がありません。1行目に列の名前（見出し、読み、英語、解説）を書いてください。{seen}") } else { bail!("There is no headword column. Write column names in the first row (見出し/headword, 読み/reading, 英語/english, 解説/description). {seen}") } };
    if orig.is_none() && en.is_none() && ja.is_none() && body.is_none() { if crate::l("", "e").is_empty() { bail!("見出しのほかに、「英語」（または「原語」）か「解説」の列が要ります。{seen}") } else { bail!("Besides the headword, an English (or original word) column or a description column is needed. {seen}") }; }
    let mut b = Book::default();
    for r in it {
        let g = |i: Option<usize>| i.and_then(|i| r.get(i)).map(|x| x.trim()).unwrap_or("");
        let hd = squash(g(Some(head)));
        if hd.is_empty() { if r.iter().any(|x| !x.is_empty()) { b.skipped += 1; } continue; }
        let mut o: Vec<(String, String)> = split(g(en)).into_iter().map(|x| ("英".to_string(), x.1)).collect();
        o.extend(split(g(orig)));
        b.items.push(Item { head: hd, reading: squash(g(read)), orig: o, ja: split(g(ja)).into_iter().map(|x| x.1).collect(), body: g(body).to_string(), ..Default::default() });
    }
    Ok(b)
}
/// 「[独] Dasein; [仏] être」を (言葉の名前, 語) に分ける。印が無いものは、英字だけなら英語とみなす。
fn split(t: &str) -> Vec<(String, String)> {
    let mut lang = String::new();
    let mut o = vec![];
    for x in t.split([';', '；', '、', '\n', '|']) {
        let mut x = squash(x);
        if let Some(r) = x.strip_prefix(['[', '［', '〔', '(', '（']) { if let Some((l, w)) = r.split_once([']', '］', '〕', ')', '）']) { let l = l.trim().trim_end_matches('語').trim_end_matches('.').to_lowercase(); if let Some(k) = LANG.iter().find(|k| k.0 == l) { lang = k.1.into(); x = w.trim().to_string(); } } }
        if x.is_empty() { continue; }
        let l = if !lang.is_empty() { lang.clone() } else if x.chars().all(|c| c.is_ascii() || "’‘–—".contains(c)) { "英".into() } else { String::new() };
        o.push((l, x));
    }
    o
}
/// 英辞郎（■語 : 意味）と PDIC の1行形式（語 /// 意味）。訳を1つに決められないので、引いて読むのに使う。
fn lines(t: &str) -> Book {
    let mut b = Book::default();
    let mut at: HashMap<String, usize> = HashMap::new();
    for l in t.lines().filter(|l| !l.trim().is_empty()).take(ROWS_MAX) {
        let Some((h, m)) = (match l.strip_prefix('■') { Some(x) => x.split_once(" : ").map(|(h, m)| (h.split("  {").next().unwrap_or(h).split(" {").next().unwrap_or(h), m)), None => l.split_once(" /// ") }) else { b.skipped += 1; continue };
        let h = squash(h);
        if h.is_empty() { b.skipped += 1; continue; }
        match at.get(&h) { Some(i) => { let x = &mut b.items[*i].body; x.push('\n'); x.push_str(m.trim()); } None => { at.insert(h.clone(), b.items.len()); b.items.push(Item { head: h, body: m.trim().into(), ..Default::default() }); } }
    }
    b
}
/// Yomitan（Yomichan）の辞書。
fn yomitan(z: &mut raw::Zip) -> Result<Book> {
    use serde_json::Value;
    fn text(v: &Value, o: &mut String) {
        match v {
            Value::String(s) => o.push_str(s),
            Value::Array(a) => for x in a { text(x, o); },
            Value::Object(m) => {
                if m.get("type").is_some_and(|t| t == "text") { if let Some(x) = m.get("text") { text(x, o); } return; }
                if let Some(x) = m.get("content") { text(x, o); if m.get("tag").and_then(Value::as_str).is_some_and(|t| matches!(t, "li" | "div" | "tr" | "p" | "br")) { o.push('\n'); } }
            }
            _ => {}
        }
    }
    let ix: Value = serde_json::from_str(&z.get("index.json").context(raw::broken())?).context(raw::broken())?;
    let s = |k: &str| ix[k].as_str().unwrap_or("").trim().to_string();
    let mut b = Book { name: Some(s("title")).filter(|x| !x.is_empty()), note: [s("author"), s("attribution"), s("description")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n"), ..Default::default() };
    let mut names: Vec<String> = z.names().into_iter().filter(|n| n.starts_with("term_bank_") && n.ends_with(".json")).collect();
    names.sort();
    ensure!(!names.is_empty(), "{}", crate::l("この Yomitan の辞書には、語の項目が入っていません。", "This Yomitan dictionary has no word entries."));
    for n in names {
        let v: Vec<Value> = serde_json::from_str(&z.get(&n).context(raw::broken())?).context(raw::broken())?;
        for x in v {
            let h = squash(x[0].as_str().unwrap_or(""));
            if h.is_empty() { b.skipped += 1; continue; }
            let mut o = String::new();
            for g in x[5].as_array().into_iter().flatten() { if g.is_array() { continue; } text(g, &mut o); o.push('\n'); }
            b.items.push(Item { head: h, reading: squash(x[1].as_str().unwrap_or("")), body: o.trim().into(), ..Default::default() });
            ensure!(b.items.len() <= ROWS_MAX, "{}", crate::l("項目が多すぎます。", "There are too many entries."));
        }
    }
    Ok(b)
}

/// 辞書の .db を書く。返すのは語の組の数。
fn write(p: &Path, name: &str, note: &str, items: Vec<Item>, names: Vec<(String, String, i64)>) -> Result<usize> {
    let mut c = Connection::open(p)?;
    c.execute_batch("pragma journal_mode=off; pragma synchronous=off;")?;
    c.execute_batch(SCHEMA)?;
    let (t, mut n) = (c.transaction()?, 0);
    {
        for (k, v) in [("name", name.to_string()), ("note", note.to_string()), ("added", SystemTime::now().duration_since(UNIX_EPOCH).map_or(0., |x| x.as_secs_f64()).to_string())] { t.execute("insert into info values(?,?)", params![k, v])?; }
        let mut e = t.prepare("insert into entries(dict,head,reading,reading_how,kind,orig,years,body,page,col,page_end,author) values('',?,?,'',?,?,?,?,?,?,?,?)")?;
        let mut g = t.prepare("insert into gloss values('',?,?,?,?,?,?)")?;
        for x in items {
            let o = if x.orig.is_empty() { String::new() } else { serde_json::to_string(&x.orig)? };
            e.execute(params![x.head, x.reading, if x.person { "人名" } else { "" }, o, x.years, x.body, x.page, if x.page == 0 { "" } else if x.right { "r" } else { "l" }, x.page_end, x.author])?;
            let mut put = |lang: &str, w: &str, ja: &str| -> Result<()> { let k = skey(w); if !k.is_empty() || lang != "英" { g.execute(params![w, lang, ja, "見出し", x.page, k])?; n += 1; } Ok(()) };
            if kana(&x.head) { for (l, w) in &x.orig { if x.person || x.page == 0 { put(l, w, &x.head)?; } else { for w in w.split([',', ';']).map(str::trim).filter(|w| w.len() > 1) { put(l, w, &x.head)?; } } } }
            else { for j in x.ja.iter().chain(x.orig.iter().map(|o| &o.1)).filter(|j| kana(j)) { put("英", &x.head, j)?; } }
        }
    }
    {
        let mut i = t.prepare("insert into idx values('',?,?,?,'',?,'')")?;
        let mut g = t.prepare("insert into gloss values('',?,'人名',?,'人名索引',?,?)")?;
        for (w, o, p) in names { i.execute(params![if o.is_empty() { "事項" } else { "人名" }, w, o, p])?; let k = skey(&o); if k.len() > 2 { g.execute(params![o, w, p, k])?; n += 1; } }
    }
    t.commit()?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(t: &[u8], ext: &str) -> Result<(Jisho, Added)> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("jisho-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&d)?;
        let p = d.join(format!("a.{ext}")); std::fs::write(&p, t)?;
        let j = Jisho::open(&d.join("jisho")); let a = j.add(&[p], None, None)?; Ok((j, a))
    }
    #[test]
    fn csv_is_read_looked_up_and_removed() {
        let (j, a) = put("# 名前: 試し\n# 出典: 自作\n見出し,読み,原語,解説\n出生性,しゅっせいせい,natality,\"始める力。\n二行目\"\n現存在,げんそんざい,[独] Dasein; [英] being-there,人間のあり方\n,,x,y\n".as_bytes(), "csv").unwrap();
        assert_eq!((a.name.as_str(), a.entries, a.pairs, a.skipped), ("試し", 2, 3, 1));
        assert_eq!(j.hiku("Natality", 3).unwrap()[0].head, "出生性");
        assert_eq!(j.hiku("げんそんざい", 3).unwrap()[0].dict, "試し");
        assert_eq!(j.sure().unwrap().len(), 2);
        assert_eq!(j.list()[0].note, "出典: 自作");
        j.set("試し", false).unwrap();
        assert!(j.is_empty() && j.hiku("出生性", 3).unwrap().is_empty() && !j.list()[0].on);
        j.set("試し", true).unwrap();
        assert_eq!(j.hiku("出生", 3).unwrap().len(), 1);
    }
    #[test]
    fn shift_jis_and_other_forms_are_read() {
        let (s, ..) = encoding_rs::SHIFT_JIS.encode("用語\t英語\n人間の条件\thuman condition\n活動的生活\tactive life\n");
        assert_eq!(put(&s, "tsv").unwrap().0.tr("human condition").unwrap()[0].ja, "人間の条件");
        let u: Vec<u8> = [0xFF, 0xFE].into_iter().chain("見出し\t意味\n愛\tあい\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(put(&u, "txt").unwrap().1.entries, 1);
        assert_eq!(put("■exist  {自動} : 存在する\n■exist  {自動-2} : 生きる\n".as_bytes(), "txt").unwrap().0.hiku("exist", 1).unwrap()[0].body, "存在する\n生きる");
        assert_eq!(put("term,訳\nplurality,複数性\n".as_bytes(), "csv").unwrap().0.hiku("plurality", 1).unwrap()[0].head, "plurality");
    }
    #[test]
    fn reasons_are_given() {
        for (t, w) in [("読み,解説\nあ,い\n", "見出し"), ("見出し,読み\nあ,い\n", "解説"), ("見出し\n愛\n", "表の形"), ("見出し,解説\n", "1つも"), ("隕句�縺,隱ｭ縺ｿ,闍ｱ隱,隗｣隱ｬ\n諢帙＠縺ｿ,縺ゅ＞,love,縺薙→縺ｰ\n縺薙→,縺ｰ,x,縺ｧ縺吶\n", "文字化け"), ("", "空")] {
            let e = put(t.as_bytes(), "csv").err().expect(t).to_string(); assert!(e.contains(w), "{t} → {e}");
        }
        assert!(put(b"PK\x03\x04broken", "zip").is_err());
    }
}
