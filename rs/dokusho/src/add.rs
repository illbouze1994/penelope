//! 本を足す。文字を読んだらすぐ言葉で探せるようにし、意味、対訳、用語の順に裏で足していく。
use crate::{Shelf, align, db, docs::{self, Source}, terms, text::{self, Book, Toc}};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::{collections::BTreeMap, path::{Path, PathBuf}, sync::Arc, thread::JoinHandle, time::{Instant, SystemTime, UNIX_EPOCH}};

#[derive(Default, Clone, Debug)]
pub struct Add {
    /// 文字の入ったPDF、文字起こし済みのテキストや .json、パワポ、Word、Excel、CSV、Markdown、HTML、epub
    pub path: PathBuf,
    /// Webページのアドレス。これがあれば path は見ない。このときだけ外と通信する
    pub url: Option<String>,
    pub id: Option<String>,
    /// en か ja。無ければ中身から決める
    pub lang: Option<String>,
    /// book（題材の本）か ref（資料）。無ければ ref
    pub role: Option<String>,
    pub title: Option<String>,
    /// 翻訳なら、原書の id
    pub translation_of: Option<String>,
    /// 目次（部、節のキー、題、印刷ページをタブで区切ったもの）
    pub toc: Option<PathBuf>,
}

/// 置いておく文字のもとの種類。先にあるものを優先する
const EXT: &[&str] = &["json", "txt", "md", "pdf", "pptx", "docx", "xlsx", "csv", "tsv", "html", "htm", "xhtml", "epub", "markdown"];
/// ファイル名から題名を作る。頭の整理番号は外す
pub fn clean(stem: &str) -> String { let t = stem.trim_start_matches(|c: char| c.is_ascii_digit() || "_- .".contains(c)); let t = if t.is_empty() { stem } else { t }; t.replace('_', " ").trim().to_string() }
fn now() -> f64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|x| x.as_secs_f64()).unwrap_or(0.) }
/// 会のフォルダにある、その本の文字のもと。
pub fn file(dir: &Path, id: &str) -> Option<PathBuf> { EXT.iter().map(|x| dir.join("pdf").join(format!("{id}.{x}"))).find(|p| p.exists()) }

/// もとのファイルの名前。題が同じ別の本を見分けるのに使う
fn name(a: &Add) -> String { if a.url.is_some() { String::new() } else { a.path.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default() } }
fn store(c: &Connection, id: &str, a: &Add, title: &str, ja: bool, at: &Path, b: &Book, kind: Option<&str>) -> Result<()> {
    let t = c.unchecked_transaction()?;
    for x in ["pages", "sections", "paras", "sents"] { t.execute(&format!("delete from {x} where src=?"), [id])?; }
    t.execute("delete from align where src=?1 or tr=?1", [id])?;
    t.execute("delete from related where src=?1 or src2=?1", [id])?;
    {
        let mut q = t.prepare("insert into pages(src,pdf,part,label,head) values(?,?,?,?,?)")?;
        for (i, l) in b.labels.iter().enumerate() { q.execute(params![id, i as i64 + 1, b.parts[i], l.map(|x| x.to_string()), b.heads[i]])?; }
        let mut q = t.prepare("insert into sections values(?,?,?,?,?)")?;
        for (i, s) in b.sections.iter().enumerate() { q.execute(params![id, s.key, s.title, s.pdf, i as i64])?; }
        let mut q = t.prepare("insert into paras values(?,?,?,?,?,?)")?;
        for (i, p) in b.paras.iter().enumerate() { q.execute(params![id, i as i64, p.sec, p.pdf, p.pdf_end, p.text])?; }
        let mut q = t.prepare("insert into sents values(?,?,?,?,?,?)")?;
        for (i, s) in b.sents.iter().enumerate() { q.execute(params![id, i as i64, s.para, s.pdf, s.pdf_end, s.text])?; }
    }
    t.execute("insert or replace into sources(id,title,lang,role,translation_of,pdf,added,stage,kind,url,file) values(?,?,?,?,?,?,?,'文字',?,?,?)",
        params![id, title, if ja { "ja" } else { "en" }, a.role.as_deref().unwrap_or("ref"), a.translation_of, at.to_string_lossy(), now(), kind, a.url, name(a)])?;
    db::bump(&t)?;
    t.commit()?;
    Ok(())
}

/// 取ってきたページの置き場所。使い終わるか、途中でやめたら消す。
pub(crate) struct Tmp(pub Option<PathBuf>);
impl Drop for Tmp { fn drop(&mut self) { if let Some(d) = &self.0 { let _ = std::fs::remove_dir_all(d); } } }
struct Lap { t: Instant, m: BTreeMap<&'static str, f64> }
impl Lap {
    fn mark(&mut self, c: &Connection, id: &str, k: &'static str, stage: &str) -> Result<()> {
        self.m.insert(k, (self.t.elapsed().as_secs_f64() * 10.).round() / 10.);
        self.t = Instant::now();
        c.execute("update sources set seconds=?,stage=? where id=?", params![serde_json::to_string(&self.m)?, stage, id])?;
        db::bump(c)
    }
}

impl Shelf {
    /// 本を足す。返ってきた時点で、もう言葉とページで探せる。残りは裏で進み、進み具合は sources の stage に出る。
    pub fn add(self: &Arc<Self>, mut a: Add) -> Result<(String, JoinHandle<Result<()>>)> {
        let mut lap = Lap { t: Instant::now(), m: BTreeMap::new() };
        // Webページは、取ってきたものを一度置いてから、ファイルと同じように読む
        let mut tmp = Tmp(None);
        if let Some(u) = a.url.clone() {
            let d = self.dir.join("in").join(format!("u{}", SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()));
            tmp.0 = Some(d.clone());
            a.path = docs::fetch(&u, &d)?;
            a.url = Some(u.trim().split('#').next().unwrap_or("").into());
        }
        let got = docs::read(&a.path)?;
        let ja = match (a.lang.as_deref(), &got) { (Some(l), _) => l == "ja", (None, Source::Sheets(s)) => text::guess_ja(s), (None, Source::Doc(d)) => d.ja() };
        let c = db::open(&self.dir)?;
        if let Some(o) = &a.translation_of { c.query_row("select 1 from sources where id=?", [o], |_| Ok(())).optional()?.with_context(|| format!("原書がまだありません: {o}"))?; }
        let stem = a.path.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        let own = match &got { Source::Doc(d) if a.url.is_some() || d.kind != "sheet" => d.title.as_ref().map(|t| t.chars().take(80).collect()), _ => None };
        let title: String = a.title.clone().or(own).unwrap_or_else(|| clean(&stem));
        // 題も出どころも同じなら入れ替える。題だけが同じ別の本なら、もとの名前を添えて並べる
        let from = a.url.clone().unwrap_or(stem.clone()); let long = format!("{title}（{from}）");
        let same: Option<(String, String)> = c.query_row("select id,title from sources where title in (?1,?2) and coalesce(url,'')=?3 and coalesce(file,?4)=?4 order by title=?1 limit 1", params![title, long, a.url.as_deref().unwrap_or(""), name(&a)], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let title = match &same { Some(s) => s.1.clone(), None if a.id.is_none() && c.prepare("select 1 from sources where title=?")?.exists([&title])? => long, None => title };
        let id = match &a.id {
            Some(x) => x.chars().filter(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).collect(),
            None if same.is_some() => same.unwrap().0,
            None => {
                let s: String = stem.chars().filter(char::is_ascii_alphanumeric).take(20).collect::<String>().to_lowercase();
                let s = if s.len() < 3 { format!("b{}", now() as i64 % 10_000_000) } else { s };
                let used = |x: &str| -> Result<bool> { Ok(c.prepare("select 1 from sources where id=?")?.exists([x])?) };
                let (mut x, mut n) = (s.clone(), 2);
                while used(&x)? { x = format!("{s}{n}"); n += 1; }
                x
            }
        };
        anyhow::ensure!(!id.is_empty(), "id が空です");
        let vec = self.dir.join(&self.conf.vec);
        for d in [self.dir.join("pdf"), self.dir.join("toc"), vec.clone()] { std::fs::create_dir_all(d)?; }
        let ext = a.path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or("txt".into());
        let at = self.dir.join("pdf").join(format!("{id}.{ext}"));
        if at.canonicalize().ok() != a.path.canonicalize().ok() || !at.exists() {
            for x in EXT { let _ = std::fs::remove_file(self.dir.join("pdf").join(format!("{id}.{x}"))); }
            std::fs::copy(&a.path, &at)?;
        }
        let tp = self.dir.join("toc").join(format!("{id}.tsv"));
        if let Some(t) = &a.toc { if t.canonicalize().ok() != tp.canonicalize().ok() { std::fs::copy(t, &tp)?; } }
        let toc: Toc = if tp.exists() { std::fs::read_to_string(&tp)?.lines().filter_map(|l| l.split('\t').map(String::from).collect::<Vec<_>>().try_into().ok()).collect() } else { vec![] };
        let (b, kind, pairs) = match got { Source::Sheets(s) => (text::book(&s, ja, &toc, ext != "json"), None, vec![]), Source::Doc(mut d) => (d.book(), Some(d.kind), std::mem::take(&mut d.pairs)) };
        drop(tmp);
        let _ = std::fs::remove_file(vec.join(format!("{id}.npy")));
        store(&c, &id, &a, &title, ja, &at, &b, kind)?;
        if a.translation_of.is_none() && (kind.is_some() || a.role.as_deref() != Some("book")) { terms::beside(&c, &id, ja, &pairs)?; } else { c.execute("delete from terms where src=? and how=?", params![id, terms::BESIDE])?; }
        lap.mark(&c, &id, "文字とページ", "文字")?;
        let (s, i) = (self.clone(), id.clone());
        let h = std::thread::spawn(move || {
            let r = s.rest(&c, &i, ja, a.translation_of.as_deref(), lap);
            if let Err(x) = &r { let _ = c.execute("update sources set stage=? where id=?", params![format!("止まりました: {x}"), i]); let _ = db::bump(&c); }
            r
        });
        Ok((id, h))
    }
    /// 会話の題材にするかどうかを変える
    pub fn toggle(&self, id: &str, on: bool) -> Result<()> { let c = db::open(&self.dir)?; c.execute("update sources set role=? where id=?", params![if on { "book" } else { "ref" }, id])?; db::bump(&c) }
    /// 翻訳と原書を結び、対訳を裏で付ける
    pub fn join(self: &Arc<Self>, id: &str, of: &str) -> Result<()> {
        let c = db::open(&self.dir)?; let ja: bool = c.query_row("select lang='ja' from sources where id=?", [id], |r| r.get(0))?; let of = (!of.is_empty() && of != id).then(|| of.to_string());
        if let Some(o) = &of { c.query_row("select 1 from sources where id=? and translation_of is null", [o], |_| Ok(()))?; }
        c.execute("update sources set translation_of=? where id=?", params![of, id])?; c.execute("delete from align where tr=?", [id])?; db::bump(&c)?; if of.is_none() { return Ok(()) }
        c.execute("update sources set stage='意味' where id=?", [id])?; db::bump(&c)?; let (s, i) = (self.clone(), id.to_string());
        std::thread::spawn(move || { if let Err(x) = s.rest(&c, &i, ja, of.as_deref(), Lap { t: Instant::now(), m: BTreeMap::new() }) { let _ = c.execute("update sources set stage=? where id=?", params![format!("止まりました: {x}"), i]); let _ = db::bump(&c); } }); Ok(())
    }
    fn rest(&self, c: &Connection, id: &str, ja: bool, of: Option<&str>, mut lap: Lap) -> Result<()> {
        let mark = self.jisho.mark(); terms::quick(self, c, id, ja)?;
        lap.mark(c, id, "事典の用語", "用語")?;
        if !self.wait() { if self.jisho.mark() != mark { terms::quick(self, c, id, ja)?; } return lap.mark(c, id, "意味", "完了"); }          // モデルが無ければ言葉だけで使う
        let _one = self.heavy.lock().unwrap_or_else(|x| x.into_inner());
        self.vectors(c, id)?;
        lap.mark(c, id, "意味", "意味")?;
        let vec = self.dir.join(&self.conf.vec);
        let mut p: Vec<(String, String)> = match of { Some(o) => vec![(o.into(), id.into())], None => c.prepare("select id from sources where translation_of=?")?.query_map([id], |r| Ok((id.to_string(), r.get(0)?)))?.collect::<Result<_, _>>()? };
        p.retain(|(x, y)| [x, y].iter().all(|x| vec.join(format!("{x}.npy")).exists()));
        for (x, y) in &p { align::align(c, &vec, self.conf.dim, x, y)?; }
        align::related(c, &vec, self.conf.dim, 5)?;
        lap.mark(c, id, "対訳とつながり", "対訳")?;
        if self.jisho.mark() != mark { terms::quick(self, c, id, ja)?; }      // 取り込んでいる間に辞書が変わっていたら、語を拾い直す
        let en = p.first().map(|x| x.0.as_str()).unwrap_or(id);
        if c.query_row("select lang='en' from sources where id=?", [en], |r| r.get(0))? { terms::run(self, c, en)?; }
        lap.mark(c, id, "用語の訳", "完了")
    }
    /// 1冊ぶんの文の意味を計算して書く。
    fn vectors(&self, c: &Connection, id: &str) -> Result<()> {
        let e = self.emb().context("意味のモデルがない")?;
        let t: Vec<String> = c.prepare("select text from sents where src=? order by n")?.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let d = self.dir.join(&self.conf.vec);
        std::fs::create_dir_all(&d)?;
        crate::emb::write_npy(&d.join(format!("{id}.npy")), &e.passages(&t, |_| {})?, self.conf.dim)
    }
    /// 意味の数がまだ無い本を補う（モデルを変えたときなど）。
    /// 途中で閉じられて、取り込みが終わっていない本は、続きから進める
    pub(crate) fn fill(&self, half: Vec<crate::club::Source>) -> Result<()> {
        let c = db::open(&self.dir)?;
        for s in half { if let Err(x) = self.rest(&c, &s.id, s.lang == "ja", s.translation_of.as_deref(), Lap { t: Instant::now(), m: BTreeMap::new() }) { c.execute("update sources set stage=? where id=?", params![format!("止まりました: {x}"), s.id])?; db::bump(&c)?; } }
        for s in self.sources()? {
            if s.stage.as_deref().is_some_and(|x| x != "完了") || self.dir.join(&self.conf.vec).join(format!("{}.npy", s.id)).exists() { continue; }
            if !self.wait() { return Ok(()); }
            let _one = self.heavy.lock().unwrap_or_else(|x| x.into_inner());
            self.vectors(&c, &s.id)?;
            db::bump(&c)?;
        }
        Ok(())
    }
}
