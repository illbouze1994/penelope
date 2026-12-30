//! 1つの辞書を引く。辞書の束は jisho.rs。
use anyhow::Result;
use regex::Regex;
use rusqlite::{Connection, OpenFlags, params_from_iter};
use serde::Serialize;
use std::{collections::HashMap, path::Path, sync::{LazyLock, Mutex}};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// つなぎと、画面に出す名前
pub struct Jiten(pub(crate) Mutex<Connection>, pub(crate) String);

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Yaku { pub ja: String, pub lang: String, pub how: String, pub page: i64 }

#[derive(Serialize, Clone, Debug)]
pub struct Koumoku {
    pub id: i64, pub dict: String, pub head: String, pub reading: String, pub reading_how: String, pub kind: String,
    pub orig: String, pub years: String, pub body: String, pub page: i64, pub col: String, pub page_end: i64, pub author: String,
}

static PAREN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(.*?\)").unwrap());
static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-ZÀ-Ž][\w'’-]+(, [A-Z].*)?$").unwrap());
static NOTNAME: LazyLock<Regex> = LazyLock::new(|| Regex::new("[『主義派]").unwrap());

/// 原語を引くための形。小文字にし、アクセント記号と記号を落とす。
pub fn skey(t: &str) -> String {
    let t: String = t.to_lowercase().nfkd().filter(|c| !is_combining_mark(*c)).map(|c| if c == '-' { ' ' } else { c }).collect();
    t.chars().filter(|c| matches!(c, 'a'..='z' | 'α'..='ω' | '0'..='9' | ' ')).collect::<String>().trim().to_string()
}

impl Jiten {
    pub fn open(p: &Path) -> Result<Self> {
        Ok(Self(Mutex::new(Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY)?), String::new()))
    }
    /// 原語から日本語の候補（見出しを先に）。人名は姓だけでも引く。
    pub fn tr(&self, orig: &str) -> Result<Vec<Yaku>> {
        let c = self.0.lock().unwrap();
        let k = skey(&PAREN.replace_all(orig, ""));
        let row = |r: &rusqlite::Row| Ok(Yaku { ja: r.get(0)?, lang: r.get(1)?, how: r.get(2)?, page: r.get(3)? });
        let mut r: Vec<Yaku> = c.prepare_cached("select ja,lang,how,page from gloss where key=? order by how='見出し' desc")?.query_map([&k], row)?.collect::<Result<_, _>>()?;
        if r.is_empty() && NAME.is_match(orig) {
            let a: Vec<String> = orig.split(',').take(2).map(skey).collect();
            let g = a.get(1).and_then(|x| x.split_whitespace().next()).unwrap_or("").to_string();
            let (p1, p2) = (format!("% {}", a[0]), if g.is_empty() { format!("% {}", a[0]) } else { format!("% {} %", a[0]) });
            let want = format!(" {}", g.chars().take(4).collect::<String>());
            let mut q = c.prepare_cached("select ja,lang,how,page,key from gloss where (key like ? or key like ?) and how in ('見出し','人名索引') and lang in ('人名','')")?;
            for x in q.query_map([p1, p2], |r| Ok((row(r)?, r.get::<_, String>(4)?)))? {
                let (y, key) = x?;
                if (g.is_empty() || format!(" {key}").contains(&want)) && !NOTNAME.is_match(&y.ja) { r.push(y); }
            }
            r.sort_by_key(|x| x.how != "見出し");
        }
        Ok(r)
    }
    /// 本文から拾うための語の一覧。原語の形→(原語, 訳)
    pub fn gloss(&self) -> Result<HashMap<String, (String, String)>> {
        let c = self.0.lock().unwrap();
        let mut m = HashMap::new();
        for r in c.prepare("select key,orig,ja from gloss where lang!='人名' and not (how!='見出し' and orig like '% %' and length(ja)<3) order by how='見出し'")?.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get::<_, String>(2)?))))? { let (k, v) = r?; m.insert(k, v); }
        Ok(m)
    }
    /// 日本語の見出しと索引の語→英語。索引の語は「人間 = One-Dimensional Man」のように書名や別の言語が混じるので、
    /// 見出しに添えられた英語と、片仮名の人名だけを採る。無ければ空にする。
    pub fn heads(&self) -> Result<HashMap<String, String>> {
        let c = self.0.lock().unwrap();
        let mut m = HashMap::new();
        for r in c.prepare("select head from entries where head glob '*[ぁ-ヶ一-龥]*' and ((select count(*) from entries)<50000 or head in (select ja from gloss)) union select term from idx where kind!='欧文'")?.query_map([], |r| r.get::<_, String>(0))? { m.insert(r?.trim_matches(['『', '』']).to_string(), String::new()); }
        for r in c.prepare("select ja,orig from gloss where orig not glob '*[0-9./(]*' and (how='見出し' and lang='英' or ja not glob '*[^ァ-ヶー・]*' and lang in ('','人名') and (how='見出し' and length(ja)>2 or how='人名索引' and length(ja)>3)) order by lang='英', how='見出し'")?.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))? { let (k, v) = r?; if let Some(x) = m.get_mut(&k) { *x = v; } }
        Ok(m)
    }
    /// 見出しに添えられた英語のうち、会話の訳に使ってよいもの。(英語, 日本語, 読み, 小さい辞書か)
    pub fn sure(&self) -> Result<Vec<(String, String, String, bool)>> {
        let c = self.0.lock().unwrap();
        let small = c.query_row("select count(*)<=3000 from entries", [], |r| r.get(0))?;
        Ok(c.prepare("select distinct g.orig,g.ja,coalesce((select reading from entries where head=g.ja limit 1),'') from gloss g where g.how='見出し' and g.lang='英' and g.key!='' and length(g.ja)>1 and g.orig not glob '*[0-9./(]*' limit 200000")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, small)))?.collect::<Result<_, _>>()?)
    }
    /// 項目を引く。日本語の見出し、読み、原語のどれでもよい。step は探し方（0 ぴったり、1 原語から、2 見出しの一部）。
    pub fn hiku(&self, q: &str, k: usize, step: usize) -> Result<Vec<Koumoku>> {
        let get = |sql: &str, p: Vec<String>| -> Result<Vec<Koumoku>> {
            let c = self.0.lock().unwrap();
            let mut s = c.prepare_cached(sql)?;
            let t = |r: &rusqlite::Row, i: usize| -> rusqlite::Result<String> { Ok(r.get::<_, Option<String>>(i)?.unwrap_or_default()) };
            Ok(s.query_map(params_from_iter(p), |r| Ok(Koumoku {
                id: r.get(0)?, dict: self.1.clone(), head: t(r, 2)?, reading: t(r, 3)?, reading_how: t(r, 4)?, kind: t(r, 5)?, orig: t(r, 6)?, years: t(r, 7)?, body: t(r, 8)?,
                page: r.get::<_, Option<i64>>(9)?.unwrap_or(0), col: t(r, 10)?, page_end: r.get::<_, Option<i64>>(11)?.unwrap_or(0), author: t(r, 12)?,
            }))?.collect::<Result<_, _>>()?)
        };
        match step {
            0 => get(&format!("select * from entries where head in (?1,?2) or reading=?1 limit {k}"), vec![q.into(), q.to_lowercase()]),
            1 => {
                let mut js: Vec<String> = vec![];
                if q.starts_with(|c: char| c.is_alphabetic()) { for x in self.tr(q)? { if !js.contains(&x.ja) && js.len() < k { js.push(x.ja); } } }
                if js.is_empty() { return Ok(vec![]); }
                get(&format!("select * from entries where head in ({}) limit {k}", vec!["?"; js.len()].join(",")), js)
            }
            _ => get(&format!("select * from entries where instr(head,?)>0 order by length(head) limit {k}"), vec![q.into()]),
        }
    }
}
