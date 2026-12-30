//! 翻訳。PLaMo翻訳 0.8B を1本のスレッドで持ち、頼まれた順に訳す。前回と同じ出だしは計算し直さない。
use anyhow::{Context, Result, anyhow, bail};
use llama_cpp_sys_2 as L;
use std::{ffi::{CString, c_char, c_void}, path::{Path, PathBuf}, sync::{Arc, Mutex, mpsc}};
const T: &str = "<|plamo:tag|>"; const G: &str = "<|plamo:msg|>"; const K: &str = "<|plamo:key|>"; const V: &str = "<|plamo:val|>"; const CTX: u32 = 1536; const MAX: usize = 320;
/// 訳の途中経過を受け取る関数。偽を返すと、もう要らない訳としてそこでやめる
pub type Seen = Box<dyn FnMut(&str) -> bool + Send>;
enum Job { Warm(String), Weigh(String, String, mpsc::Sender<Result<Vec<f32>>>), Ask(String, String, Option<Seen>, mpsc::Sender<Result<String>>) }
/// 会話の形で頼むモデルなら、その印も持つ
#[derive(Clone)] pub struct Mt(mpsc::Sender<Job>, Option<Arc<[String; 2]>>);
/// 頼み方。出だしの、題材と前の発言までの分と、残り。間に人の言葉が入っても、印と間違えられないようにする
fn plamo(plain: &str, terms: &[(String, String)], lang: &str, o: &str, prev: &[String], topic: &(String, String)) -> [String; 2] {
    let ja = lang == "ja"; let clean = |s: &str| { let mut s = s.to_string(); while s.contains("<|") { s = s.replace("<|", "") } s }; // 消した跡がまた印にならないよう、無くなるまで消す
    let prev: String = prev.iter().map(|p| format!("\n{}", clean(p))).collect(); let gl: String = terms.iter().map(|(a, b)| format!("<|plamo:index|>{}<|plamo:item|>{}", clean(a), clean(b))).collect();
    [format!("{T}dataset{G}translation{T}context{G}{}{prev}{}", if ja { &topic.0 } else { &topic.1 }, if gl.is_empty() { gl } else { format!("{T}glossary{gl}") }), format!("{T}input{K}lang{V}{lang}{G}{}{T}output{K}lang{V}{o}{}{G}", clean(plain), if o == "ja" { format!("{K}form{V}polite") } else { String::new() })]
}
/// 翻訳専用でない、会話の形で頼むモデルへの頼み方。wrap は、そのモデルの会話の印
fn chat(wrap: &[String; 2], plain: &str, terms: &[(String, String)], o: &str, prev: &[String]) -> [String; 2] {
    fn n(c: &str) -> &str { crate::lang::find(c).map_or(c, |l| l.en) } let clean = |s: &str| s.replace('<', "‹").replace('>', "›").replace("[INST]", "").replace("[/INST]", ""); let prev: String = prev.iter().map(|p| format!("\n{}", clean(p))).collect(); let gl: String = terms.iter().map(|(a, b)| format!("\n{} = {}", clean(a), clean(b))).collect();
    [if prev.is_empty() { wrap[0].clone() } else { format!("{}Earlier lines, for reference only:{prev}\n\n", wrap[0]) }, format!("{}Translate the following segment into {}, without additional explanation.\n\n{}{}", if gl.is_empty() { gl } else { format!("Terms:{gl}\n\n") }, n(o), clean(plain), wrap[1])]
}
impl Mt {
    fn two(&self, plain: &str, terms: &[(String, String)], lang: &str, o: &str, prev: &[String], topic: &(String, String)) -> [String; 2] { match &self.1 { None => plamo(plain, terms, lang, o, prev, topic), Some(w) => chat(w, plain, terms, o, prev) } }
    pub fn prompt(&self, plain: &str, terms: &[(String, String)], lang: &str, o: &str, prev: &[String], topic: &(String, String)) -> String { self.two(plain, terms, lang, o, prev, topic).concat() }
    pub fn load(path: PathBuf, threads: i32, gate: Arc<Mutex<()>>, kind: &str) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Job>(); let (up, ready) = mpsc::channel(); let talk = kind == "chat";
        std::thread::Builder::new().name("mt".into()).spawn(move || if let Err(e) = run(path, threads, rx, &up, gate, talk) { let _ = up.send(Err(e)); })?;
        let w = ready.recv().context(dokusho::l("翻訳が起動しませんでした", "Translation did not start"))??; let m = Self(tx, w.map(Arc::new)); let topic = Default::default(); m.ask(m.prompt("テスト。", &[], "ja", "en", &[], &topic), "", None)?; Ok(m)
    }
    /// 話している間に、文脈の部分だけ先に読ませておく
    pub fn warm(&self, lang: &str, to: &str, prev: &[String], topic: &(String, String)) { let [p, _] = self.two("", &[], lang, to, prev, topic); let _ = self.0.send(Job::Warm(p)); }
    /// guess は前に出した訳。続きが同じになりそうな所をまとめて確かめるので速くなる。結果は変わらない
    pub fn ask(&self, p: String, guess: &str, seen: Option<Seen>) -> Result<String> { let (a, b) = mpsc::channel(); self.0.send(Job::Ask(p, guess.into(), seen, a)).map_err(|_| anyhow!("翻訳が止まっています"))?; b.recv()? }
}
/// 前提が増える前と後の、2つの頼み方。was は前に出した訳
pub struct Again<'a> { pub old: String, pub new: String, pub was: &'a str }
impl Mt {
    /// この頼み方で、この訳が出てくる見込み。1語ごとの対数
    fn weigh(&self, p: &str, out: &str) -> Result<Vec<f32>> { let (a, b) = mpsc::channel(); self.0.send(Job::Weigh(p.into(), out.into(), a)).map_err(|_| anyhow!("翻訳が止まっています"))?; b.recv()? }
    /// 前提が増えたあとの頼み方で訳し直す。訳が変わったら、新しい訳と、見込みを4つ返す。前提ありでの新しい訳と前の訳、前提なしでの新しい訳と前の訳。ok が偽になったら、すぐやめる
    pub fn again(&self, x: &Again, ok: impl Fn() -> bool + Clone + Send + 'static) -> Result<Option<(String, [Vec<f32>; 4])>> {
        let k = ok.clone(); let y = self.ask(x.new.clone(), x.was, Some(Box::new(move |_| k())))?; if !ok() || y.is_empty() || y == x.was { return Ok(None) }
        let mut v: [Vec<f32>; 4] = Default::default(); for (i, (p, o)) in [(&x.new, y.as_str()), (&x.new, x.was), (&x.old, &y), (&x.old, x.was)].into_iter().enumerate() { if !ok() { return Ok(None) } v[i] = self.weigh(p, o)? } Ok(Some((y, v)))
    }
}
/// 訳の意味が前提で変わったなら、その強さを返す。言い回しが変わっただけなら None。
/// 意味が変わると、前の訳の1つの語が急に出にくくなり、新しい訳の1つの語が急に出やすくなる。言い回しの違いは、文の全体に薄く広がる
pub fn turned(v: &[Vec<f32>; 4]) -> Option<f32> {
    let gain = v[0].iter().sum::<f32>() - v[1].iter().sum::<f32>(); let most = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a - b).fold(f32::MIN, f32::max);
    (gain >= 3. && gain / v[1].len().max(1) as f32 >= 0.5 && most(&v[3], &v[1]) + most(&v[0], &v[2]) >= 10.).then_some(gain)
}
#[test] fn sense_or_wording() {
    // 前の訳の1語が落ち、新しい訳の1語が上がった
    assert!(turned(&[vec![-0.2, -1., -0.1], vec![-0.2, -9., -0.1], vec![-0.2, -7., -0.1], vec![-0.2, -0.5, -0.1]]).is_some());
    // 全体に少しずつ違う
    assert!(turned(&[vec![-0.5; 8], vec![-1.2; 8], vec![-1.; 8], vec![-0.4; 8]]).is_none());
}
/// llama.cpp を直に使う。モデルと文脈はこのスレッドだけが持つ
struct Lm { m: *mut L::llama_model, c: *mut L::llama_context, v: *const L::llama_vocab, b: L::llama_batch }
impl Drop for Lm { fn drop(&mut self) { unsafe { L::llama_batch_free(self.b); if !self.c.is_null() { L::llama_free(self.c) } L::llama_model_free(self.m) } } }
unsafe extern "C" fn quiet(_: L::ggml_log_level, _: *const c_char, _: *mut c_void) {}
/// 読み込みに使ったモデルのファイルのページを、いったん手放す。llama.cpp は重みの多くを速い並びに写して使うので、元の分は要らない。
/// 写さずに使う分は、次に触れたとき OS の控えからすぐ戻る
fn slim() {
    #[cfg(windows)] unsafe {
        #[repr(C)] struct Info { base: usize, all: usize, a: u32, b: u32, size: usize, state: u32, prot: u32, kind: u32, pad: u32 }
        unsafe extern "system" { fn VirtualQuery(p: usize, i: *mut Info, n: usize) -> usize; fn VirtualUnlock(p: usize, n: usize) -> i32; }
        let (mut p, mut i) = (0usize, std::mem::zeroed::<Info>());
        while VirtualQuery(p, &mut i, size_of::<Info>()) != 0 { if i.kind == 0x40000 && i.size > 100 << 20 { VirtualUnlock(i.base, i.size); } p = i.base + i.size }
    }
    #[cfg(target_os = "linux")] for l in std::fs::read_to_string("/proc/self/maps").unwrap_or_default().lines().filter(|l| l.ends_with(".gguf")) {
        unsafe extern "C" { fn madvise(p: usize, n: usize, k: i32) -> i32; } let mut v = l[..l.find(' ').unwrap_or(0)].split('-').map(|x| usize::from_str_radix(x, 16).unwrap_or(0));
        if let (Some(a), Some(b)) = (v.next(), v.next()) { unsafe { madvise(a, b - a, 4); } }
    }
}
impl Lm {
    fn open(path: &Path, threads: i32) -> Result<Self> { unsafe {
        if std::env::var_os("LLAMA_LOG").is_none() { L::llama_log_set(Some(quiet), std::ptr::null_mut()) } L::llama_backend_init();
        let mut p = L::llama_model_default_params(); p.n_gpu_layers = 0; let f = CString::new(path.to_string_lossy().as_bytes())?; let m = L::llama_model_load_from_file(f.as_ptr(), p); if m.is_null() { bail!("{}: {}", dokusho::l("翻訳の部品を読めません", "Cannot load the translation model"), path.display()) }
        slim(); // 速い並びに写し終えた分の、元のページを手放す
        let mut q = L::llama_context_default_params(); q.n_ctx = CTX; q.n_batch = CTX; q.n_threads = threads; q.n_threads_batch = threads; q.swa_full = true; let s = Self { m, c: L::llama_init_from_model(m, q), v: L::llama_model_get_vocab(m), b: L::llama_batch_init(CTX as i32, 0, 1) }; if s.c.is_null() { bail!("{}", dokusho::l("翻訳の準備に失敗しました", "Could not prepare translation")) } Ok(s) } }
    fn toks(&self, s: &str, bos: bool) -> Vec<i32> { let mut v = vec![0i32; s.len() + 8]; let n = unsafe { L::llama_tokenize(self.v, s.as_ptr().cast(), s.len() as i32, v.as_mut_ptr(), v.len() as i32, bos, true) }; v.truncate(n.max(0) as usize); v }
    /// このモデルの、会話の前と後ろに付ける印
    fn wrap(&self) -> Result<[String; 2]> { unsafe {
        let t = L::llama_model_chat_template(self.m, std::ptr::null()); let mut b = vec![0u8; 8192]; let m = L::llama_chat_message { role: c"user".as_ptr(), content: c"@@@".as_ptr() }; let n = if t.is_null() { -1 } else { L::llama_chat_apply_template(t, &m, 1, true, b.as_mut_ptr().cast(), b.len() as i32) };
        let mut s = String::from_utf8_lossy(&b[..n.clamp(0, 8192) as usize]).into_owned(); if !t.is_null() && std::ffi::CStr::from_ptr(t).to_string_lossy().contains("enable_thinking") { s += "<think>\n\n</think>\n\n" } /* 考えずに、すぐ訳させる */ s.split_once("@@@").map(|(a, b)| [a.into(), b.into()]).with_context(|| dokusho::l("このモデルの会話の形が分からないので、動かせません", "Penelope does not know this model's chat format, so it cannot run it"))
    } }
    fn piece(&self, t: i32, o: &mut Vec<u8>) { let mut b = [0u8; 256]; let n = unsafe { L::llama_token_to_piece(self.v, t, b.as_mut_ptr().cast(), 256, 0, false) }; o.extend(&b[..n.clamp(0, 256) as usize]) }
    /// 最初の n 個だけ残す。残せなければ全部捨てる
    fn keep(&mut self, n: usize) -> usize { unsafe { let m = L::llama_get_memory(self.c); if L::llama_memory_seq_rm(m, 0, n as i32, -1) { n } else { L::llama_memory_clear(m, true); 0 } } }
    /// t を from 番目から読ませる。最後の last 個それぞれについて、次に来る語を返す
    fn feed(&mut self, t: &[i32], from: usize, last: usize) -> Result<Vec<i32>> { unsafe {
        for (i, x) in t.iter().enumerate() { *self.b.token.add(i) = *x; *self.b.pos.add(i) = (from + i) as i32; *self.b.n_seq_id.add(i) = 1; **self.b.seq_id.add(i) = 0; *self.b.logits.add(i) = (i + last >= t.len()) as i8 } self.b.n_tokens = t.len() as i32;
        let r = L::llama_decode(self.c, self.b); if r != 0 { bail!("翻訳の計算に失敗しました ({r})") }
        Ok((t.len() - last..t.len()).map(|i| { let l = self.odds(i); (0..l.len()).max_by(|a, b| l[*a].total_cmp(&l[*b]).then(b.cmp(a))).unwrap() as i32 }).collect()) } }
    /// いま読ませた i 番目の次に来る語の、それぞれの出やすさ
    fn odds(&self, i: usize) -> &[f32] { unsafe { std::slice::from_raw_parts(L::llama_get_logits_ith(self.c, i as i32), L::llama_vocab_n_tokens(self.v) as usize) } }
    /// p に続いて o が出る見込み
    fn weigh(&mut self, held: &mut Vec<i32>, p: &str, o: &str, end: i32) -> Result<Vec<f32>> {
        let mut t = self.toks(p, true); let at = t.len(); t.extend(self.toks(o, false)); if at == 0 || t.len() + 1 >= CTX as usize { bail!("発言が長すぎます") }
        let same = self.keep(held.iter().zip(&t).take_while(|(a, b)| a == b).count().min(at - 1)); let n = t.len() - at + 1; self.feed(&t[same..], same, n)?; let mut s = vec![];
        for k in 0..n { let l = self.odds(t.len() - same - n + k); let w = *t.get(at + k).unwrap_or(&end) as usize; let top = l.iter().fold(f32::MIN, |a, b| a.max(*b)); s.push(l[w] - top - l.iter().map(|x| (x - top).exp()).sum::<f32>().ln()) }
        *held = t; Ok(s)
    }
}
/// ここまでに書かれた訳。考えた跡を書くモデルなら、そこは出さない。まだ見せるものが無ければ None
fn said(o: &[u8]) -> Option<&str> { let s = std::str::from_utf8(o).ok()?.trim(); match s.rsplit_once("</think>") { Some((_, t)) => Some(t.trim()), None if s.starts_with("<think") || (!s.is_empty() && "<think".starts_with(s)) => None, None => Some(s) } }
#[test] fn thoughts() { for (a, b) in [("訳", Some("訳")), ("<", None), ("<think>\nまず", None), ("<think>\n\n</think>\n\n訳", Some("訳")), ("<b>", Some("<b>"))] { assert_eq!(said(a.as_bytes()), b) } }
fn run(path: PathBuf, threads: i32, rx: mpsc::Receiver<Job>, up: &mpsc::Sender<Result<Option<[String; 2]>>>, gate: Arc<Mutex<()>>, talk: bool) -> Result<()> {
    let mut lm = Lm::open(&path, threads)?; let stop: Vec<i32> = [T, "<|plamo:bos|>"].iter().map(|s| lm.toks(s, false)).filter(|v| v.len() == 1).map(|v| v[0]).collect(); if !talk && stop.len() != 2 { bail!("{}", dokusho::l("翻訳のモデルの形が違います", "This is not the expected translation model")) } up.send(Ok(if talk { Some(lm.wrap()?) } else { None }))?;
    let mut held: Vec<i32> = vec![];
    while let Ok(job) = rx.recv() {
        if let Job::Weigh(p, o, b) = job { let _g = gate.lock(); let r = lm.weigh(&mut held, &p, &o, stop.first().copied().unwrap_or(unsafe { L::llama_vocab_eot(lm.v) })); if r.is_err() { held.clear(); lm.keep(0); } let _ = b.send(r); continue }
        let (p, guess, mut seen, back) = match job { Job::Weigh(..) => continue, Job::Ask(p, g, s, b) => (p, g, s, Some(b)), Job::Warm(p) => (p, String::new(), None, None) }; let warm = back.is_none(); let _g = gate.lock();
        let mut go = || -> Result<String> {
            let toks = lm.toks(&p, true); if toks.is_empty() || toks.len() + MAX >= CTX as usize { bail!("発言が長すぎます") }
            let same = lm.keep(held.iter().zip(&toks).take_while(|(a, b)| a == b).count().min(toks.len() - 1)); let t0 = std::time::Instant::now(); let new = toks.len() - same; let mut t = lm.feed(&toks[same..], same, 1)?[0]; let t1 = t0.elapsed(); let start = toks.len(); held = toks; if warm { return Ok(String::new()) } let mut o = vec![];
            let old = if guess.is_empty() { vec![] } else { lm.toks(&guess, false) }; let mut wide = 3; let end = |lm: &Lm, t: i32| stop.contains(&t) || unsafe { L::llama_vocab_is_eog(lm.v, t) };
            'all: while held.len() < start + MAX {
                if end(&lm, t) { break } lm.piece(t, &mut o); let n = held.len(); held.push(t); if let Some(f) = &mut seen && let Some(s) = said(&o) && !f(s) { lm.keep(n); held.truncate(n); break }
                // いま出た語と同じ並びが前の訳にあれば、その続きを下書きにする
                let k = held.len() - start; let d: Vec<i32> = (0..old.len()).filter(|i| old[*i] == t && (k < 2 || *i == 0 || old[*i - 1] == held[held.len() - 2])).min_by_key(|i| i.abs_diff(k - 1)).map_or(vec![], |i| old[i + 1..].iter().take(wide).copied().collect());
                let mut q = vec![t]; q.extend(&d); let r = lm.feed(&q, n, q.len())?; let mut ok = 0;
                while ok < d.len() && r[ok] == d[ok] { ok += 1; if end(&lm, d[ok - 1]) { break } lm.piece(d[ok - 1], &mut o); held.push(d[ok - 1]); }
                if !d.is_empty() { wide = if ok == d.len() { (wide * 2).min(12) } else if ok == 0 { 1 } else { 3 } }
                t = r[ok]; if held.len() < n + q.len() { lm.keep(held.len()); }
                if ok > 0 && let Some(f) = &mut seen && let Some(s) = said(&o) && !f(s) { break 'all }
            }
            if std::env::var_os("MT_LOG").is_some() { eprintln!("文脈 {new}語 {}ms 訳 {}語 {}ms", t1.as_millis(), held.len() - start, (t0.elapsed() - t1).as_millis()) }
            let t = String::from_utf8_lossy(&o); Ok(said(t.as_bytes()).unwrap_or("").to_string())
        };
        let r = go(); if r.is_err() { held.clear(); lm.keep(0); } if let Some(b) = back { let _ = b.send(r); }
    }
    Ok(())
}
