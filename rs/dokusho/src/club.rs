//! 会の本と資料を引く。
use crate::{db, emb::{Conf, Emb, dot, read_npy}, jisho::Jisho, jiten::{Koumoku, Yaku}};
use anyhow::{Context, Result};
use arc_swap::ArcSwap;
use rayon::prelude::*;
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::{collections::{BTreeSet, HashMap, HashSet}, path::{Path, PathBuf}, sync::{Arc, LazyLock, Mutex, atomic::{AtomicBool, Ordering::SeqCst}}, time::{Duration, Instant}};
use unicode_normalization::UnicodeNormalization;

#[derive(Serialize, Clone, Debug)]
pub struct Source {
    pub id: String, pub title: String, pub lang: String, pub role: String, pub translation_of: Option<String>, pub pdf: Option<String>,
    pub added: f64, pub seconds: Option<String>, pub stage: Option<String>,
    /// 場所の表し方。スライド slide、見出し section、シート sheet。本は無し
    pub kind: Option<String>, pub url: Option<String>,
}
#[derive(Serialize, Clone, Debug, Default)]
pub struct Place {
    pub part: Option<String>, pub page: Option<String>, pub pdf: i64,
    /// 本のページで表せない資料での場所（スライド3、「見出し」など）。人に見せるときは page より優先する
    #[serde(skip_serializing_if = "Option::is_none")] pub place: Option<String>,
}
#[derive(Serialize, Clone, Debug)]
pub struct Pair { pub src: String, #[serde(flatten)] pub at: Place, pub text: String, pub score: f64 }
#[derive(Serialize, Clone, Debug)]
pub struct Hit {
    pub src: String, pub title: String, pub role: String, pub n: i64, #[serde(flatten)] pub at: Place,
    pub section: Option<String>, pub section_title: Option<String>, pub text: String, pub score: f64, pub pair: Option<Pair>,
}
#[derive(Serialize, Clone, Debug)]
pub struct Sent { pub n: i64, pub para: i64, pub text: String, pub pdf: i64, pub part: Option<String> }
#[derive(Serialize, Clone, Debug)]
pub struct PairPage { pub src: String, #[serde(flatten)] pub at: Place, pub n: usize }
#[derive(Serialize, Clone, Debug)]
pub struct Page {
    pub src: String, pub title: String, pub page: String,
    /// 人に見せる場所（87ページ、スライド3など）
    pub place: String,
    pub sents: Vec<Sent>, pub pair_pages: Vec<PairPage>,
}
#[derive(Serialize, Clone, Debug)]
pub struct Related { pub src: String, pub title: String, #[serde(flatten)] pub at: Place, pub section: Option<String>, pub n: i64, pub text: String, pub score: f64, pub pair: Option<Pair> }
#[derive(Serialize, Clone, Debug)]
pub struct Term { pub src: String, pub term: String, pub sub: String, pub part: String, pub pages: String, pub tr: String, pub tr_src: String, pub weight: f64, pub how: String }
#[derive(Serialize, Clone, Debug)]
pub struct JitenHit { pub yaku: Vec<Yaku>, pub koumoku: Vec<Koumoku> }

/// ある時点の会の中身。検索に使う形で持つ。
struct Index {
    rev: i64,
    src: Vec<Source>,
    ids: Vec<(u32, i64)>,
    norm: Vec<String>,
    loose: Vec<String>,
    m: Vec<f32>,
    dim: usize,
    novec: Vec<bool>,
    /// 短い文、注や解説の減点と、題材の本の加点
    fix: Vec<f64>,
    short: Vec<bool>,
}

/// 会の本棚。開いたら、どのスレッドからも同時に引ける。本が足されると裏で読み直して入れ替わる。
pub struct Shelf {
    pub dir: PathBuf,
    ix: Arc<ArcSwap<Index>>,
    pool: Mutex<Vec<Connection>>,
    /// 使う人が入れた辞書
    pub jisho: Jisho,
    emb: Arc<Lazy>,
    pub conf: Conf,
    /// 意味の計算や対訳は、1冊ずつ行う
    pub(crate) heavy: Mutex<()>,
}

fn kana(c: char) -> char {
    let c = if ('ァ'..='ヶ').contains(&c) { char::from_u32(c as u32 - 0x60).unwrap() } else { c };
    match c { 'ぁ' => 'あ', 'ぃ' => 'い', 'ぅ' => 'う', 'ぇ' => 'え', 'ぉ' => 'お', 'っ' => 'つ', 'ゃ' => 'や', 'ゅ' => 'ゆ', 'ょ' => 'よ', _ => c }
}
/// かなの違い（シビレエイ/しびれェイ）を無視して語を照らすための形。
pub fn knorm(t: &str) -> String { t.nfkc().collect::<String>().to_lowercase().chars().map(kana).collect() }

/// 人名などの片仮名の表記の違いも無視して照らすための形。
/// ペネロペ/ペネローペ、ハイデッガー/ハイデガー、ヴィトゲンシュタイン/ウィトゲンシュタイン、メルロ・ポンティ/メルロポンティ
fn loose(t: &str) -> String {
    let c: Vec<char> = t.nfkc().collect();
    let mut o = String::with_capacity(t.len());
    let mut i = 0;
    while i < c.len() {
        let two = match (c[i], c.get(i + 1).copied().unwrap_or(' ')) { ('ヴ', 'ァ') => 'バ', ('ヴ' | 'ウ', 'ィ') => 'ビ', ('ヴ' | 'ウ', 'ェ') => 'ベ', ('ヴ' | 'ウ', 'ォ') => 'ボ', ('テ', 'ィ') => 'チ', ('デ', 'ィ') => 'ジ', _ => ' ' };
        if two != ' ' { o.push(two); i += 2; continue; }
        match c[i] { 'ー' | '・' | '=' | '゠' | 'ッ' | 'ュ' => {} 'ヴ' => o.push('ブ'), x => o.push(x) }
        i += 1;
    }
    knorm(&o)
}

static WJA: LazyLock<Regex> = LazyLock::new(|| Regex::new("[一-龥々]{2,}|[ァ-ヶー]{3,}").unwrap());
static WEN: LazyLock<Regex> = LazyLock::new(|| Regex::new("[a-zà-ÿ]{4,}").unwrap());
static WEAK1: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"front|index|\.notes|atogaki").unwrap());
static WEAK2: LazyLock<Regex> = LazyLock::new(|| Regex::new("kaisetsu|trnotes").unwrap());
static STOP: LazyLock<HashSet<&str>> = LazyLock::new(|| "that this with from they them what when where which there then than have been were would could should about like just part some into your you the and for are was his her she him not but".split(' ').collect());

/// 照らす語と、表記の違いも無視するか。短くなりすぎる片仮名は、ひらがなの文に当たるので無視しない。
fn words(q: &str) -> BTreeSet<(String, bool)> {
    let l = q.to_lowercase();
    let ja = |t: &str| { let k = if t.starts_with(|c| ('ァ'..='ヶ').contains(&c)) { loose(t) } else { String::new() }; if k.chars().count() >= 4 { (k, true) } else { (knorm(t), false) } };
    WJA.find_iter(q).map(|m| ja(m.as_str())).chain(WEN.find_iter(&l).map(|m| m.as_str()).filter(|w| !STOP.contains(w)).map(|w| (w.into(), false))).collect()
}
/// 本ではない資料での場所の言い方。
pub(crate) fn spot(kind: &str, n: &str, head: &str) -> String {
    let ja = crate::l("", "e").is_empty();
    match (kind, head) {
        ("slide", _) => if ja { format!("スライド{n}") } else { format!("slide {n}") }, ("sheet", "") => crate::l("表", "table").into(), ("sheet", h) => if ja { format!("シート「{h}」") } else { format!("sheet “{h}”") },
        (_, "") => crate::l("はじめの部分", "opening").into(), (_, h) => if ja { format!("「{h}」") } else { format!("“{h}”") },
    }
}
fn r3(x: f64) -> f64 { (x * 1000.).round() / 1000. }

fn sources(c: &Connection) -> Result<Vec<Source>> {
    Ok(c.prepare_cached("select id,title,lang,role,translation_of,pdf,added,seconds,stage,kind,url from sources")?.query_map([], |r| Ok(Source {
        id: r.get(0)?, title: r.get(1)?, lang: r.get(2)?, role: r.get(3)?, translation_of: r.get(4)?, pdf: r.get(5)?, added: r.get(6)?, seconds: r.get(7)?, stage: r.get(8)?, kind: r.get(9)?, url: r.get(10)?,
    }))?.collect::<Result<_, _>>()?)
}

/// 前後の文の意味を少し混ぜる。
fn near(v: Vec<f32>, dim: usize, w: f32) -> Vec<f32> {
    if w == 0. { return v; }
    let n = v.len() / dim;
    let mut o = v.clone();
    o.par_chunks_mut(dim).enumerate().for_each(|(i, d)| {
        for j in [i.wrapping_sub(1), i + 1] { if j < n { for (a, b) in d.iter_mut().zip(&v[j * dim..]) { *a += w * b; } } }
        let l = d.iter().map(|x| x * x).sum::<f32>().sqrt() + 1e-9;
        d.iter_mut().for_each(|x| *x /= l);
    });
    o
}

impl Index {
    fn load(c: &Connection, dir: &Path, conf: &Conf) -> Result<Self> {
        let dim = conf.dim;
        c.execute_batch("begin")?;                 // 取り込みの途中で中身がずれないよう、同じ時点を読む
        let r = (|| -> Result<Self> {
            let mut x = Index { rev: db::rev(c), src: sources(c)?, ids: vec![], norm: vec![], loose: vec![], m: vec![], dim, novec: vec![], fix: vec![], short: vec![] };
            for (k, s) in x.src.iter().enumerate() {
                let mut n = 0;
                let (lim, plus) = (if s.lang == "ja" { 15 } else { 30 }, if s.role == "book" { 0.02 } else { 0. });
                let mut q = c.prepare("select s.text,p.sec from sents s join paras p on p.src=s.src and p.n=s.para where s.src=? order by s.n")?;
                let mut rows = q.query([&s.id])?;
                while let Some(r) = rows.next()? {
                    let t: String = r.get(0)?;
                    let sec: String = r.get::<_, Option<String>>(1)?.unwrap_or_default();
                    let short = t.chars().count() < lim;
                    let weak = if WEAK1.is_match(&sec) { 1. } else if WEAK2.is_match(&sec) { 2.6 } else { 0. };
                    x.ids.push((k as u32, n));
                    x.norm.push(t);
                    x.short.push(short);
                    x.fix.push(plus - if short { 0.15 } else { 0. } - 0.08 * weak);
                    n += 1;
                }
                let v = read_npy(&dir.join(&conf.vec).join(format!("{}.npy", s.id))).unwrap_or_default();
                let ok = n > 0 && v.len() == n as usize * dim;       // 意味の計算が済むまでは語だけで引く
                if ok { x.m.extend_from_slice(&near(v, dim, conf.near)); } else { x.m.resize(x.m.len() + n as usize * dim, 0.); }
                x.novec.resize(x.novec.len() + n as usize, !ok);
            }
            Ok(x)
        })();
        c.execute_batch("commit")?;
        let mut x = r?;
        x.loose = x.norm.par_iter().map(|t| loose(t)).collect();
        x.norm.par_iter_mut().for_each(|t| *t = knorm(t));
        Ok(x)
    }
    fn source(&self, id: &str) -> Option<&Source> { self.src.iter().find(|s| s.id == id) }
}

/// 意味のモデル。大きいので、使うときに読み、しばらく使わなければ手放す。字幕には使わない。
struct Lazy { at: Option<PathBuf>, threads: usize, gpu: bool, v: Mutex<(Option<Arc<Emb>>, Instant)>, bad: AtomicBool }
impl Lazy {
    fn get(&self) -> Option<Arc<Emb>> {
        let mut v = self.v.lock().unwrap_or_else(|x| x.into_inner());
        if v.0.is_none() && !self.bad.load(SeqCst) {
            let m = self.at.as_ref()?;
            v.0 = match std::panic::catch_unwind(|| Emb::open(m, self.threads, self.gpu)) {      // ONNX Runtime が無いと panic する
                Ok(Ok(x)) => { let _ = x.query("準備"); Some(Arc::new(x)) }
                Ok(Err(x)) => { eprintln!("意味のモデルが読めないので、語だけで引きます: {x}"); None }
                Err(_) => { eprintln!("ONNX Runtime が読めないので、語だけで引きます"); None }
            };
            self.bad.store(v.0.is_none(), SeqCst);
        }
        v.1 = Instant::now();
        v.0.clone()
    }
    fn rest(&self) {
        let Ok(mut v) = self.v.try_lock() else { return };
        if v.1.elapsed() < Duration::from_secs(300) || v.0.as_ref().is_none_or(|x| Arc::strong_count(x) > 1) { return; }
        v.0 = None;
        #[cfg(target_os = "linux")] { unsafe extern "C" { fn malloc_trim(n: usize) -> i32; } unsafe { malloc_trim(0); } }
    }
}

impl Shelf {
    /// 会のフォルダ、辞書のフォルダ（空でも、無くてもよい）、モデルのフォルダを開く。モデルは使うときに読む。
    /// モデルが無いときは、語の一致だけで引く。threads は意味の計算に使うスレッド数。
    pub fn open(dir: impl AsRef<Path>, jisho: impl AsRef<Path>, model: Option<&Path>, threads: usize, gpu: bool) -> Result<Arc<Self>> {
        let dir = dir.as_ref().to_path_buf();
        let conf = match model { Some(m) => Conf::read(m)?, None => Conf::default() };
        let c = db::open(&dir)?;
        let ix = Arc::new(ArcSwap::from_pointee(Index::load(&c, &dir, &conf)?));
        let emb = Arc::new(Lazy { at: model.map(Path::to_path_buf), threads, gpu, v: Mutex::new((None, Instant::now())), bad: AtomicBool::new(model.is_none()) });
        let s = Arc::new(Self { dir: dir.clone(), ix: ix.clone(), pool: Mutex::new(vec![c]), jisho: Jisho::open(jisho.as_ref()), emb, conf: conf.clone(), heavy: Mutex::new(()) });
        // 前に開いたときと辞書が違えば、用語表を作り直す
        if s.with(|c| Ok(c.query_row("select v from meta where k='jisho'", [], |r| r.get::<_, i64>(0)).optional()?))? != Some(s.jisho.mark()) { s.refresh(); }
        // 意味の数がまだ無い本があれば、裏で計算して補う
        let f = Arc::downgrade(&s);
        let _ = std::fs::remove_dir_all(dir.join("in"));                    // 前に途中で閉じたときの、読みかけのファイル
        let half: Vec<Source> = s.sources()?.into_iter().filter(|x| x.stage.as_deref().is_some_and(|t| t != "完了" && !t.starts_with('止'))).collect();
        if model.is_some() || !half.is_empty() { std::thread::spawn(move || { if let Some(s) = f.upgrade() { if let Err(x) = s.fill(half) { eprintln!("意味の計算に失敗: {x}"); } } }); }
        let w = Arc::downgrade(&s);
        std::thread::spawn(move || {
            let Ok(c) = db::open(&dir) else { return };
            while w.strong_count() > 0 {
                std::thread::sleep(Duration::from_millis(300));
                if let Some(s) = w.upgrade() { s.emb.rest(); }
                if db::rev(&c) != ix.load().rev {
                    match Index::load(&c, &dir, &conf) { Ok(n) => ix.store(Arc::new(n)), Err(x) => eprintln!("読み直しに失敗。次で再試行: {x}") }
                }
            }
        });
        Ok(s)
    }
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let c = self.pool.lock().unwrap().pop();
        let c = match c { Some(c) => c, None => db::open(&self.dir)? };
        let r = f(&c);
        self.pool.lock().unwrap().push(c);
        r
    }
    /// 意味のモデルが使えるか。
    pub fn ready(&self) -> Option<bool> { Some(!self.emb.bad.load(SeqCst)) }
    /// モデルを読み、使えるかを返す。
    pub fn wait(&self) -> bool { self.emb().is_some() }
    /// もうすぐ使うので、裏で読み始める。本の画面を開いたときに呼ぶ。
    pub fn warm(&self) { let e = self.emb.clone(); std::thread::spawn(move || { e.get(); }); }
    pub fn emb(&self) -> Option<Arc<Emb>> { self.emb.get() }

    pub(crate) fn dict(&self) -> Option<&Jisho> { (!self.jisho.is_empty()).then_some(&self.jisho) }
    /// 辞書のファイルを入れる。返った時点で引ける。用語表は裏で作り直す。
    pub fn add_jisho(self: &Arc<Self>, p: &[PathBuf], name: Option<&str>, note: Option<&str>) -> Result<crate::jisho::Added> { let r = self.jisho.add(p, name, note)?; self.refresh(); Ok(r) }
    /// 辞書を外す（on=false）か、戻す。
    pub fn set_jisho(self: &Arc<Self>, id: &str, on: bool) -> Result<()> { self.jisho.set(id, on)?; self.refresh(); Ok(()) }
    /// 辞書が変わったあとに、辞書から来た語と訳を作り直す。
    pub fn refresh(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        let s = self.clone();
        std::thread::spawn(move || {
            let r = (|| -> Result<()> {
                let c = db::open(&s.dir)?;
                let mark = s.jisho.mark();
                c.execute("update terms set tr='',how='' where how='事典の訳'", [])?;
                let v: Vec<Source> = s.sources()?.into_iter().filter(|x| x.stage.as_deref().is_none_or(|t| t == "完了")).collect();
                for x in &v { crate::terms::quick(&s, &c, &x.id, x.lang == "ja")?; }
                db::bump(&c)?;
                // 訳書の対応文から選び直すのは、意味のモデルがあるときだけ
                if s.wait() {
                    let _one = s.heavy.lock().unwrap_or_else(|x| x.into_inner());
                    for x in v.iter().filter(|x| x.lang == "en" && x.translation_of.is_none()) { crate::terms::run(&s, &c, &x.id)?; }
                }
                if s.jisho.mark() == mark { c.execute("insert into meta values('jisho',?1) on conflict(k) do update set v=?1", [mark])?; }
                db::bump(&c)
            })();
            if let Err(x) = r { eprintln!("用語表の作り直しに失敗: {x}"); }
        })
    }
    pub fn sources(&self) -> Result<Vec<Source>> { self.with(sources) }
    /// いま題材にしている本の題名。日本語の本と英語の本に分ける。取り込む前のファイル名に著者が入っていれば、それも使う
    pub fn topic(&self) -> Result<[Vec<String>; 2]> {
        let mut o = [vec![], vec![]];
        for s in self.sources()?.iter().filter(|s| s.role == "book") {
            let f = s.pdf.as_deref().unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("").rsplit_once('.').map_or("", |x| x.0); let t = if f.is_empty() || f == s.id { s.title.clone() } else { crate::add::clean(f) };
            let t = if s.lang == "ja" { t.trim_end_matches(|c: char| c.is_ascii_digit() || " 上中下巻（）()".contains(c)).to_string() } else { t }; let k = (s.lang != "ja") as usize; if !t.is_empty() && !o[k].contains(&t) && o[k].len() < 3 { o[k].push(t) }
        }
        Ok(o)
    }
    /// 題材の日本語の本によく出る、ふだんは使わない片仮名の語。人名や用語を聞き取りに教える
    pub fn names(&self, n: usize) -> Result<Vec<String>> {
        static K: LazyLock<Regex> = LazyLock::new(|| Regex::new("[ァ-ヶー]{4,}(?:・[ァ-ヶー]{2,})*").unwrap());
        let mut m: HashMap<String, usize> = HashMap::new();
        for t in self.with(|c| Ok(c.prepare("select s.text from sents s join sources o on o.id=s.src where o.role='book' and o.lang='ja'")?.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?))? { for w in K.find_iter(&t) { *m.entry(w.as_str().into()).or_default() += 1; } }
        let mut v: Vec<_> = m.into_iter().filter(|(w, c)| *c >= 4 && crate::terms::FJA.get(w.as_str()).is_none_or(|f| *f < 3.3)).collect(); v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        Ok(v.into_iter().take(n).map(|x| x.0).collect())
    }
    /// 題材の英語の本に出る人や物の名前と、題材の書き手の名字。英語の聞き違いを直すのに使う
    pub fn people(&self) -> Result<(Vec<String>, String)> {
        static N: LazyLock<Regex> = LazyLock::new(|| Regex::new("[a-z,;(] (?P<a>[A-Z][a-zà-ÿ]{2,})(?: (?P<b>[A-Z][a-zà-ÿ]{3,}))?").unwrap());
        let (mut one, mut two): (HashMap<String, usize>, HashMap<String, usize>) = Default::default();
        for t in self.with(|c| Ok(c.prepare("select s.text from sents s join sources o on o.id=s.src where o.role='book' and o.lang='en'")?.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?))? {
            for m in N.captures_iter(&t) { *one.entry(m["a"].into()).or_default() += 1; if let Some(b) = m.name("b") { *one.entry(b.as_str().into()).or_default() += 1; *two.entry(format!("{} {}", &m["a"], b.as_str())).or_default() += 1; } }
        }
        let ok = |w: &str| w.len() > 3 && crate::terms::often(w) < 3.9; one.retain(|w, c| *c >= 4 && ok(w)); two.retain(|w, c| *c >= 2 && w.split_once(' ').is_some_and(|(a, b)| one.contains_key(b) && a != "The"));
        // 書き手は、本のはじめの数ページにいちばん多く出る人
        let head = self.with(|c| Ok(c.prepare("select p.text from paras p join sources o on o.id=p.src where o.role='book' and o.lang='en' and p.pdf<=8")?.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?))?.join(" ").to_lowercase();
        let by = two.iter().map(|(w, n)| (head.matches(&w.to_lowercase()).count(), *n, w)).filter(|x| x.0 >= 2).max().and_then(|x| x.2.split_once(' ')).map_or(String::new(), |x| x.1.into());
        let mut v: Vec<(String, usize)> = two.into_iter().chain(one).collect(); v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0))); Ok((v.into_iter().take(400).map(|x| x.0).collect(), by))
    }
    /// 題材の本や資料から取った、主な用語の組（英語、日本語）と、人名。会話をつないだ相手に、先に渡すためのもの。
    /// 辞書の訳は、辞書の著作物なので入れない。ふつうの会話によく出る語も入れない
    pub fn deck(&self, n: usize) -> Result<Vec<(String, String)>> {
        let on: HashSet<String> = self.sources()?.into_iter().filter(|s| s.role == "book").map(|s| s.id).collect(); let mut seen = HashSet::new(); let mut o: Vec<(String, String)> = vec![];
        for t in self.terms()? {
            let (en, ja) = if t.tr_src == "en" { (t.tr, t.term) } else { (t.term, t.tr) };
            // 索引の「姓, 名」は、声では姓だけで出るので姓にする。ほかの、読点で説明を添えた見出しは、声に出ない形なので使わない
            let en = match en.split_once(',') { Some((a, _)) if a.starts_with(char::is_uppercase) => a.trim().to_string(), Some(_) => continue, None => en };
            if o.len() >= n { break } if !on.contains(&t.src) || !t.sub.is_empty() || t.how.is_empty() || t.how.starts_with("事典") || en.is_empty() || ja.chars().count() < 2 || en.chars().count().max(ja.chars().count()) > 60 { continue }
            if crate::terms::common(&en) || !en.contains(' ') && crate::terms::often(&en) >= 4. || !seen.insert(en.to_lowercase()) { continue } o.push((en, ja))
        }
        let (who, _) = self.people()?; o.extend(who.into_iter().filter(|w| !seen.contains(&w.to_lowercase())).take(n / 3).map(|w| (w, String::new()))); let have: HashSet<String> = o.iter().map(|x| x.1.clone()).collect(); o.extend(self.names(n / 3)?.into_iter().filter(|w| !have.contains(w)).map(|w| (String::new(), w))); Ok(o)
    }
    pub fn terms(&self) -> Result<Vec<Term>> {
        self.with(|c| Ok(c.prepare_cached("select src,term,sub,part,pages,tr,tr_src,weight,how from terms order by weight desc")?.query_map([], |r| {
            let t = |i: usize| -> rusqlite::Result<String> { Ok(r.get::<_, Option<String>>(i)?.unwrap_or_default()) };
            Ok(Term { src: t(0)?, term: t(1)?, sub: t(2)?, part: t(3)?, pages: t(4)?, tr: t(5)?, tr_src: t(6)?, weight: r.get(7)?, how: t(8)? })
        })?.collect::<Result<_, _>>()?))
    }
    pub fn jiten(&self, q: &str, k: usize) -> Result<JitenHit> {
        Ok(JitenHit { yaku: self.jisho.tr(q)?, koumoku: self.jisho.hiku(q.trim(), k)? })
    }

    fn place(c: &Connection, src: &str, pdf: i64) -> Result<Place> {
        Ok(c.prepare_cached("select p.part,p.label,s.kind,p.head from pages p join sources s on s.id=p.src where p.src=? and p.pdf=?")?.query_row(params![src, pdf], |r| {
            let (page, head): (Option<String>, String) = (r.get(1)?, r.get::<_, Option<String>>(3)?.unwrap_or_default());
            let place = r.get::<_, Option<String>>(2)?.map(|k| spot(&k, page.as_deref().unwrap_or(""), &head));
            Ok(Place { part: r.get(0)?, page, pdf, place })
        }).optional()?.unwrap_or(Place { pdf, ..Default::default() }))
    }
    fn pair(ix: &Index, c: &Connection, src: &str, n: i64) -> Result<Option<Pair>> {
        for q in ["select tr,t0,t1,score from align where src=?1 and s0<=?2 and s1>=?2", "select src,s0,s1,score from align where tr=?1 and t0<=?2 and t1>=?2"] {
            let r: Option<(String, i64, i64, f64)> = c.prepare_cached(q)?.query_row(params![src, n], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
            if let Some((o, x, y, score)) = r {
                let rows: Vec<(i64, String)> = c.prepare_cached("select pdf,text from sents where src=? and n between ? and ? order by n")?.query_map(params![o, x, y], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
                let Some(first) = rows.first() else { continue };
                let sep = if ix.source(&o).is_some_and(|s| s.lang == "ja") { "" } else { " " };
                return Ok(Some(Pair { at: Self::place(c, &o, first.0)?, text: rows.iter().map(|x| x.1.as_str()).collect::<Vec<_>>().join(sep), score: r3(score), src: o }));
            }
        }
        Ok(None)
    }

    /// 意味の近い文を、資料をまたいで返す。題材の本を少し優先し、同じ段落とその訳は1件にまとめる。
    pub fn search(&self, q: &str, k: usize, only: Option<&[String]>) -> Result<Vec<Hit>> {
        let ix = self.ix.load_full();
        let total = ix.ids.len();
        if total == 0 || q.trim().is_empty() { return Ok(vec![]); }
        let v = match self.emb() { Some(e) => Some(e.query(q)?), None => None };
        let mut lex = vec![0f64; total];
        // 人名などの片仮名だけで探したときは、その語がある所を優先する
        let name = q.trim().chars().all(|c| ('ァ'..='ヶ').contains(&c) || "ー・=＝".contains(c));
        let mut bonus = vec![0f64; total];
        let mut tot = 0f64;
        for (w, wide) in words(q) {                         // 珍しい語ほど強く効かせる
            let text = if wide { &ix.loose } else { &ix.norm };
            let f = memchr::memmem::Finder::new(&w);
            let h: Vec<bool> = text.iter().map(|t| f.find(t.as_bytes()).is_some()).collect();
            let n = h.iter().filter(|x| **x).count();
            if n > 0 {
                let idf = (total as f64 / n as f64).ln();
                tot += idf;
                for ((l, b), h) in lex.iter_mut().zip(&mut bonus).zip(&h) { if *h { *l += idf; if name && wide { *b = 0.12; } } }
            }
        }
        let den = tot.max(6.);
        let mut sim: Vec<f64> = match &v { Some(v) => ix.m.chunks_exact(ix.dim).map(|x| dot(x, v) as f64).collect(), None => vec![0.; total] };
        if self.conf.even {
            let (mut n, mut a, mut b) = (0f64, 0f64, 0f64);
            for (x, no) in sim.iter().zip(&ix.novec) { if !no { n += 1.; a += x; b += x * x; } }
            let (m, sd) = (a / n.max(1.), (b / n.max(1.) - (a / n.max(1.)).powi(2)).max(1e-9).sqrt());
            sim.iter_mut().for_each(|x| *x = 0.4 + 0.08 * (*x - m) / sd);
        }
        let sc: Vec<f64> = (0..total).map(|i| match &v {
            Some(_) if !ix.novec[i] => sim[i] + ix.fix[i] + self.conf.lex * lex[i] / den + bonus[i],
            Some(_) => if lex[i] > 0. { 0.42 + 0.35 * lex[i] / den - if ix.short[i] { 0.15 } else { 0. } } else { -1. },
            // モデルが無いときは語の一致だけで並べる。注や解説の減点もここで効かせる
            None => if lex[i] > 0. { 0.42 + 0.35 * lex[i] / den + ix.fix[i] } else { -1. },
        }).collect();
        let mut od: Vec<u32> = (0..total as u32).filter(|&i| sc[i as usize] > -1.).filter(|&i| only.is_none_or(|o| o.contains(&ix.src[ix.ids[i as usize].0 as usize].id))).collect();
        let by = |a: &u32, b: &u32| sc[*b as usize].total_cmp(&sc[*a as usize]).then(a.cmp(b));
        if od.len() > 400 { od.select_nth_unstable_by(400, by); od.truncate(400); }
        od.sort_unstable_by(by);
        self.with(|c| {
            let (mut out, mut seen) = (vec![], HashSet::<(String, i64)>::new());
            for i in od {
                let i = i as usize;
                let (s, n) = (&ix.src[ix.ids[i].0 as usize], ix.ids[i].1);
                let r: Option<(i64, i64, String, Option<String>)> = c.prepare_cached("select s.para,s.pdf,s.text,p.sec from sents s join paras p on p.src=s.src and p.n=s.para where s.src=? and s.n=?")?
                    .query_row(params![s.id, n], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
                let Some((para, pdf, text, sec)) = r else { continue };
                if !seen.insert((s.id.clone(), para)) { continue; }
                let pair = Self::pair(&ix, c, &s.id, n)?;
                if let Some(p) = &pair {
                    for w in c.prepare_cached("select distinct para from sents where src=? and pdf=? and instr(?,text)>0")?.query_map(params![p.src, p.at.pdf, p.text], |r| r.get(0))? { seen.insert((p.src.clone(), w?)); }
                }
                let mut t: Option<Option<String>> = c.prepare_cached("select title from sections where src=? and key=?")?.query_row(params![s.id, sec], |r| r.get(0)).optional()?;
                if t.is_none() { t = c.prepare_cached("select head from pages where src=? and pdf=?")?.query_row(params![s.id, pdf], |r| r.get(0)).optional()?; }
                out.push(Hit { src: s.id.clone(), title: s.title.clone(), role: s.role.clone(), n, at: Self::place(c, &s.id, pdf)?, section: sec, section_title: t.flatten(), text, score: r3(sc[i]), pair });
                if out.len() >= k { break; }
            }
            Ok(out)
        })
    }

    /// 印刷ページの本文と、訳または原書での対応ページを返す。
    pub fn page(&self, src: &str, page: &str, part: &str) -> Result<Page> {
        let ix = self.ix.load_full();
        let s = ix.source(src).with_context(|| format!("資料がない: {src}"))?;
        self.with(|c| {
            let sents: Vec<Sent> = c.prepare_cached("select s.n,s.para,s.text,s.pdf,p.part from sents s join pages p on p.src=s.src and (s.pdf=p.pdf or s.pdf_end=p.pdf) where s.src=?1 and p.label=?2 and (?3='' or p.part=?3) order by s.n")?
                .query_map(params![src, page, part], |r| Ok(Sent { n: r.get(0)?, para: r.get(1)?, text: r.get(2)?, pdf: r.get(3)?, part: r.get(4)? }))?.collect::<Result<_, _>>()?;
            let mut pp: Vec<PairPage> = vec![];
            for x in &sents {
                if let Some(q) = Self::pair(&ix, c, src, x.n)? {
                    match pp.iter_mut().find(|p| p.src == q.src && p.at.pdf == q.at.pdf) { Some(p) => p.n += 1, None => pp.push(PairPage { src: q.src, at: q.at, n: 1 }) }
                }
            }
            pp.sort_by_key(|p| std::cmp::Reverse(p.n));
            Ok(Page { src: src.into(), title: s.title.clone(), page: page.into(), place: match (&s.kind, sents.first()) { (Some(_), Some(x)) => Self::place(c, src, x.pdf)?.place.unwrap_or_default(), _ => if crate::l("", "e").is_empty() { format!("{page}ページ") } else { format!("p. {page}") } }, sents, pair_pages: pp })
        })
    }

    /// ある文の段落と、意味のつながる別の段落。翻訳の文なら原書の段落に移して引く。
    pub fn related(&self, src: &str, n: i64) -> Result<Vec<Related>> {
        let ix = self.ix.load_full();
        let s = ix.source(src).with_context(|| format!("資料がない: {src}"))?;
        self.with(|c| {
            let (mut src, mut n) = (src.to_string(), n);
            if let Some(tr) = &s.translation_of {
                let r: Option<i64> = c.prepare_cached("select s0 from align where tr=?1 and t0<=?2 and t1>=?2")?.query_row(params![src, n], |r| r.get(0)).optional()?;
                let Some(m) = r else { return Ok(vec![]) };
                (src, n) = (tr.clone(), m);
            }
            let rows: Vec<(String, i64, f64, String, Option<String>, i64)> = c.prepare_cached("select r.src2,r.para2,r.score,p.text,p.sec,p.pdf from related r join paras p on p.src=r.src2 and p.n=r.para2 where r.src=?1 and r.para=(select para from sents where src=?1 and n=?2) order by score desc")?
                .query_map(params![src, n], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<Result<_, _>>()?;
            let mut out = vec![];
            for (s2, p2, score, text, sec, pdf) in rows {
                let m: i64 = c.prepare_cached("select n from sents where src=? and para=? order by n")?.query_row(params![s2, p2], |r| r.get(0))?;
                out.push(Related { title: ix.source(&s2).map(|x| x.title.clone()).unwrap_or_default(), at: Self::place(c, &s2, pdf)?, section: sec, n: m, text: text.chars().take(600).collect(), score: r3(score), pair: Self::pair(&ix, c, &s2, m)?, src: s2 });
            }
            Ok(out)
        })
    }

    /// 本体が会話中に使う用語表。会のフォルダに手で整えた app.json があればそれを土台にし、無い語だけ足す。
    pub fn terms_json(&self) -> Result<serde_json::Value> {
        use serde_json::{Value, json};
        let p = self.dir.join("app.json");
        let mut b: Value = if p.exists() { serde_json::from_slice(&std::fs::read(p)?)? } else { json!({}) };
        let src = self.sources()?;
        let o = b.as_object_mut().context("app.json の形が違う")?;
        let title = |l: &str| src.iter().find(|s| s.role == "book" && s.lang == l).map(|s| s.title.clone());
        o.entry("book_id").or_insert(json!(self.dir.file_name().map(|x| x.to_string_lossy().to_string())));
        o.entry("title").or_insert(json!({"en": title("en"), "ja": title("ja")}));
        for (k, v) in [("guards", json!({})), ("ambiguous", json!({})), ("heard_as", json!({"ja": [], "en": []})), ("vocabulary", json!({"en": [], "ja": []}))] { o.entry(k).or_insert(v); }
        let mp: HashMap<String, i64> = self.with(|c| {
            let mut m = HashMap::new();
            for r in c.prepare("select src,part,max(cast(label as int)) from pages where label is not null and src in (select id from sources where kind is null) group by src,part")?.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get::<_, i64>(2)?)))? {
                let (s, p, n) = r?;
                m.insert(if p.is_empty() || !src.iter().any(|x| x.id == s && x.translation_of.is_none()) { s } else { format!("{s}-{p}") }, n);
            }
            Ok(m)
        })?;
        o.entry("max_page").or_insert(json!(mp));
        let list = o.entry("terms").or_insert(json!([])).as_array_mut().context("terms の形が違う")?;
        let mut have: HashSet<String> = list.iter().filter_map(|t| t["en"].as_str().map(str::to_lowercase)).collect();
        // 辞書の見出しに添えられた英語で、訳が1つに決まるもの。ふつうの会話によく出る語（reason など）は、訳を固定すると害になるので除く
        let sure: Vec<(String, String, String, bool)> = self.jisho.sure()?.into_iter().filter(|x| !crate::terms::common(&x.0)).collect();
        let sk: HashSet<(String, &str)> = sure.iter().map(|x| (x.0.to_lowercase(), x.1.as_str())).collect();
        // 本から取った訳、資料の中の併記、辞書の順に採る
        let doc: HashSet<&str> = src.iter().filter(|x| x.kind.is_some()).map(|x| x.id.as_str()).collect();
        let mut all = self.terms()?;
        all.sort_by_key(|t| if t.how.starts_with("事典") { 2 } else { (t.how == crate::terms::BESIDE) as u8 });
        for t in all {
            let pages = if doc.contains(t.src.as_str()) { "" } else { t.pages.as_str() };
            let (en, ja) = if t.tr_src == "en" { (&t.tr, &t.term) } else { (&t.term, &t.tr) };
            if !t.sub.is_empty() || en.is_empty() || ja.is_empty() || !have.insert(en.to_lowercase()) { continue; }
            list.push(json!({"id": format!("d{:04}", list.len() + 1), "en": en, "ja": ja, "en_forms": [en], "ja_forms": [ja], "weight": t.weight, "part": t.part, "pages": pages, "status": t.how, "confidence": if t.how == "確認済み" { 1.0 } else if t.how.starts_with("事典") && !sk.contains(&(en.to_lowercase(), ja.as_str())) { 0.3 } else { 0.7 }, "note": null, "preferred": false, "alts": [], "senses": [], "subtopics": []}));
        }
        // 小さい辞書（3000項目まで）は用語集とみなし、本に出てこない語も使えるようにする
        let stems: HashSet<String> = have.iter().map(|x| crate::terms::stems(x)).collect();
        for (en, ja, yomi, small) in &sure {
            if !small || stems.contains(&crate::terms::stems(en)) || !have.insert(en.to_lowercase()) { continue; }
            list.push(json!({"id": format!("d{:04}", list.len() + 1), "en": en, "ja": ja, "en_forms": [en], "ja_forms": [ja], "reading": yomi, "weight": 1.0, "part": "", "pages": "", "status": "辞書", "confidence": 0.7, "note": null, "preferred": false, "alts": [], "senses": [], "subtopics": []}));
        }
        Ok(b)
    }
}
