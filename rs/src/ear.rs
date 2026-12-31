//! 聞き取り。日本語は Haas（別の実行ファイルを起動したまま使い回す）、英語と欧州の言葉は Parakeet、中国語と韓国語は SenseVoice。日本語と英語の二つ目の耳も SenseVoice。
use anyhow::{Context, Result, anyhow, bail};
use dokusho::l;
use sherpa_onnx::*;
use std::{io::{BufRead, BufReader, Read, Write}, path::{Path, PathBuf}, process::{Child, ChildStdin, Command, Stdio}, sync::mpsc::{Receiver, channel}, time::{Duration, SystemTime}};
fn s(p: PathBuf) -> Option<String> { Some(p.to_string_lossy().into_owned()) }
fn base(tokens: PathBuf, threads: i32) -> OfflineRecognizerConfig { let mut c = OfflineRecognizerConfig::default(); c.model_config.tokens = s(tokens); c.model_config.num_threads = threads; c }
pub struct Onnx(OfflineRecognizer, /** 聞き違いの印を付ける境目 */ Option<f32>); unsafe impl Send for Onnx {}
impl Onnx {
    pub fn open(d: &Path, m: &crate::model::Model, lang: &str, th: i32) -> Result<Self> {
        let p = |x: &str| s(m.part(d, x)); let tag = Some(lang.split('-').next().unwrap_or(lang).to_string()); let mut c = base(m.part(d, "tokens.txt"), th); let k = &mut c.model_config; let one = s(m.main(d));
        match m.kind.as_str() {
            "nemo" | "transducer" => { k.transducer = OfflineTransducerModelConfig { encoder: p("encoder"), decoder: p("decoder"), joiner: p("joiner") }; if m.kind == "nemo" { k.model_type = Some("nemo_transducer".into()) } }
            "whisper" => k.whisper = OfflineWhisperModelConfig { encoder: p("encoder"), decoder: p("decoder"), language: tag, task: Some("transcribe".into()), tail_paddings: -1, ..Default::default() }, "sense" => k.sense_voice = OfflineSenseVoiceModelConfig { model: one, language: tag, use_itn: true },
            "paraformer" => k.paraformer = OfflineParaformerModelConfig { model: one }, "nemo_ctc" => k.nemo_ctc = OfflineNemoEncDecCtcModelConfig { model: one }, "zipformer_ctc" => k.zipformer_ctc = OfflineZipformerCtcModelConfig { model: one }, x => bail!("{x}"),
        } OfflineRecognizer::create(&c).map(|r| Self(r, bar(&m.id))).context(l("聞き取りの部品を読めません", "Cannot load the speech model"))
    }
    fn run(&self, x: &[f32]) -> Option<OfflineRecognizerResult> { let st = self.0.create_stream(); st.accept_waveform(16000, x); self.0.decode(&st); st.get_result() }
    /// 聞こえた文と、聞き違いかもしれない語
    pub fn hear(&self, x: &[f32]) -> (String, Vec<Doubt>) { self.run(x).map(|r| { let t = r.text.trim().to_string(); let d = self.1.map_or(vec![], |b| doubts(&r.tokens, &r.ys_log_probs, &t, b)); (t, d) }).unwrap_or_default() }
    /// 聞こえた文と、声の言葉の印（SenseVoice だけが返す。例: ja）
    pub fn told(&self, x: &[f32]) -> (String, String) { self.run(x).map(|r| (r.text.trim().to_string(), r.lang.trim_matches(|c| "<|>".contains(c)).to_string())).unwrap_or_default() }
}
/// 聞き違いの印を付ける境目。聞き取りの確かさがこれより低い語に付ける。確かさが当てになると測って確かめたモデルだけに付ける。
/// parakeet は、日本語話者と米国人の英語の会話で測って決めた（印の約7割が本当に聞き違い）。haas は、日本語の朗読859本で測って決めた（約5割）。parakeet3 は、欧州15言語の朗読1200本で測って決めた（約7割）。SenseVoice は、いまの sherpa-onnx が確かさを返さない
fn bar(id: &str) -> Option<f32> { match id { "parakeet" => Some(0.5), "haas" | "parakeet3" => Some(0.6), _ => None } }
/// 語の間を空けない言葉か。印は、語の代わりに文字の並びで付ける
pub fn solid(l: &str) -> bool { matches!(l, "ja" | "zh-hans" | "zh-hant") }
/// 文の中で w が始まる場所
pub fn spots<'a>(t: &'a str, w: &'a str) -> impl Iterator<Item = usize> + 'a { t.char_indices().map(|x| x.0).filter(move |i| !w.is_empty() && t[*i..].starts_with(w)) }
/// 文字ごとの確かさ（対数）から、聞き違いかもしれない所を選ぶ。漢字、片仮名、英数字は、続いている所をまとめて1つにする
fn faint(t: &str, lp: &[f32], bar: f32) -> Vec<Doubt> {
    let c: Vec<(usize, char)> = t.char_indices().collect(); if c.len() != lp.len() { return vec![] }
    let kind = |c: char| match c { 'ぁ'..='ゖ' => 1, 'ァ'..='ヺ' | 'ー' => 2, '一'..='龥' | '々' | '〆' => 3, c if c.is_alphanumeric() => 4, _ => 0 }; let k: Vec<u8> = c.iter().map(|x| kind(x.1)).collect();
    let mut on: Vec<bool> = lp.iter().zip(&k).map(|(p, k)| *k > 0 && *p < bar.ln()).collect();
    for i in 1..on.len() { if k[i] > 1 && k[i] == k[i - 1] && on[i - 1] { on[i] = true } } for i in (1..on.len()).rev() { if k[i] > 1 && k[i] == k[i - 1] && on[i] { on[i - 1] = true } }
    let mut o = vec![]; let mut i = 0; while i < on.len() { let a = i; while i < on.len() && on[i] { i += 1 } if i == a { i += 1; continue } let (from, to) = (c[a].0, c.get(i).map_or(t.len(), |x| x.0)); let w = &t[from..to]; if !kisoku::fixup::nod(w) { o.push((w.to_string(), spots(t, w).take_while(|x| *x < from).count())) } } o
}
/// 空白を取るなどして字が減った文に、残った字の確かさを移す
fn carry(from: &str, lp: &[f32], to: &str) -> Vec<f32> { let mut f = from.chars().zip(lp); to.chars().filter_map(|c| f.find(|x| x.0 == c).map(|x| *x.1)).collect() }
/// 聞き違いかもしれない語と、同じ語のうち文の何番目か
pub type Doubt = (String, usize);
/// 語の形。大文字と小文字、前後の句読点の違いを除く
pub fn bare(w: &str) -> String { w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase() }
/// 聞き取りの確かさが低い語を選ぶ。語の確かさは、いちばん自信のない部分で見る。句読点の迷いは語の迷いではないので除く
fn doubts(tok: &[String], lp: &[f32], text: &str, bar: f32) -> Vec<Doubt> {
    if tok.len() != lp.len() { return vec![] } let mut v: Vec<(String, f32)> = vec![];
    for (t, p) in tok.iter().zip(lp) { let new = t.starts_with([' ', '▁']); let s = t.trim_start_matches([' ', '▁']); if new || v.is_empty() { v.push((String::new(), 0.)) } let w = v.last_mut().unwrap(); w.0 += s; if s.chars().any(char::is_alphanumeric) { w.1 = w.1.min(*p) } }
    let v: Vec<_> = v.into_iter().map(|(w, p)| (bare(&w), p)).filter(|x| !x.0.is_empty()).collect(); if !v.iter().map(|x| x.0.clone()).eq(text.split_whitespace().map(bare).filter(|w| !w.is_empty())) { return vec![] } // 語の切れ目が文と合わなければ、印を付ける場所が決まらない
    // 相づちは、聞き違えても話の意味が変わらない
    let nod = |w: &str| ["uh", "um", "hmm", "mm", "mhm", "huh", "oh", "ah", "yeah", "yep", "okay", "ok", "wow"].contains(&w);
    v.iter().enumerate().filter(|(_, x)| x.1 < bar.ln() && !nod(&x.0)).map(|(i, x)| (x.0.clone(), v[..i].iter().filter(|y| y.0 == x.0).count())).collect()
}
#[test] fn unsure_words() {
    let t = |v: &[(&str, f32)], s: &str| doubts(&v.iter().map(|x| x.0.to_string()).collect::<Vec<_>>(), &v.iter().map(|x| x.1).collect::<Vec<_>>(), s, 0.5);
    assert_eq!(t(&[(" I", -0.1), (" sc", -0.2), ("an", -1.), (".", -0.1), (" I", -2.), (" go", -0.1), (",", -3.), (" yeah", -2.)], "I scan. I go, yeah"), [("scan".to_string(), 0), ("i".to_string(), 1)]);
    assert!(t(&[(" a", -2.)], "a b").is_empty()); assert!(doubts(&["a".into()], &[], "a", 0.5).is_empty());
}
#[test] fn unsure_spots() {
    let f = |t: &str, low: &[usize]| faint(t, &(0..t.chars().count()).map(|i| if low.contains(&i) { -1. } else { -0.01 }).collect::<Vec<_>>(), 0.6); let w = |s: &str, n: usize| (s.to_string(), n);
    assert_eq!(f("海岸の岸、デオパーク。", &[1, 4, 6]), [w("海岸", 0), w("デオパーク", 0)]); assert_eq!(f("岸と岸", &[2]), [w("岸", 1)]); assert_eq!(f("それもこれも", &[5]), [w("も", 1)]); assert!(faint("あ", &[], 0.6).is_empty());
    assert_eq!(runs("2:-12 1:-870"), [-0.012, -0.012, -0.87]); assert_eq!(carry("図 書館 で", &[-1., 0., -2., -3., 0., -4.], "図書館で"), [-1., -2., -3., -4.]);
}
/// haas-gguf が返す確かさ。「字数:対数の千分の一」の並び
fn runs(t: &str) -> Vec<f32> { t.split(' ').filter_map(|x| x.split_once(':')).filter_map(|(n, p)| Some((n.parse::<usize>().ok()?.min(9999), p.parse::<f32>().ok()? / 1000.))).flat_map(|(n, p)| std::iter::repeat_n(p, n)).collect() }
struct Proc { p: Child, i: ChildStdin, o: Receiver<String>, base: String, n: usize, ready: bool }
impl Drop for Proc { fn drop(&mut self) { let _ = self.p.kill(); let _ = self.p.wait(); } }
impl Proc {
    fn line(&self, sec: u64) -> Result<String> { self.o.recv_timeout(Duration::from_secs(sec)).map_err(|_| anyhow!("{}", l("日本語の聞き取りが止まりました", "Japanese speech recognition stopped"))) }
    fn wait(&mut self) -> Result<()> { if !self.ready { let l = self.line(60)?; if l != "READY" { bail!("Haas: {l}") } self.ready = true } Ok(()) }
}
pub struct Haas { exe: PathBuf, model: PathBuf, words: PathBuf, extra: Vec<String>, pub people: std::sync::Arc<std::sync::Mutex<Vec<String>>>, known: usize, bar: Option<f32>, threads: i32, cur: Option<Proc>, spare: Option<Proc>, stamp: Option<SystemTime> }
impl Haas {
    pub fn new(exe: PathBuf, model: PathBuf, words: PathBuf, extra: Vec<String>, id: &str, threads: i32) -> Result<Self> { let mut h = Self { exe, model, words, extra, people: Default::default(), known: 0, bar: bar(id), threads, cur: None, spare: None, stamp: None }; h.start()?; Ok(h) }
    /// 本が増えたら、その本の名前も覚えたものを裏で用意し、次の発言から替える
    pub fn learn(&mut self, x: Vec<String>) { if x != self.extra { self.extra = x; self.spare = self.open().ok() } }
    fn t(&self) -> Option<SystemTime> { std::fs::metadata(&self.words).and_then(|m| m.modified()).ok() }
    fn open(&self) -> Result<Proc> {
        let mut c = Command::new(&self.exe); c.arg("-m").arg(&self.model).args(["--threads", &self.threads.to_string(), "--backend", "cpu"]);
        for w in std::fs::read_to_string(&self.words).unwrap_or_default().lines().filter(|l| l.contains('=') && !l.starts_with('#')) { c.args(["--word", w.trim()]); }
        for w in &self.extra { c.args(["--word", w]); }
        for w in self.people.lock().unwrap().iter() { c.args(["--word", w]); }
        c.args(["--live-stdin", "--method", "draft", "--pause", "1.0"]); if self.bar.is_some() { c.arg("--confidence"); } c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x08008000); }
        let mut p = c.spawn().with_context(|| format!("{}: {}", l("日本語の聞き取りを起動できません", "Cannot start Japanese speech recognition"), self.exe.display()))?; #[cfg(windows)] { use std::os::windows::io::AsRawHandle; crate::fast(p.as_raw_handle()) } let i = p.stdin.take().unwrap(); let r = BufReader::new(p.stdout.take().unwrap()); let (tx, o) = channel();
        std::thread::spawn(move || for l in r.lines().map_while(Result::ok) { if tx.send(l.trim_end_matches('\r').to_string()).is_err() { break } });
        Ok(Proc { p, i, o, base: String::new(), n: 0, ready: false })
    }
    fn start(&mut self) -> Result<()> { self.stamp = self.t(); self.cur = None; self.spare = None; let mut p = self.open()?; p.wait()?; self.cur = Some(p); Ok(()) }
    /// 予備の用意ができていれば入れ替え、古いほうはすぐ終わらせる
    fn swap(&mut self, now: bool) { if self.spare.as_mut().is_some_and(|p| now || p.ready || p.o.try_recv().is_ok_and(|l| { p.ready = l == "READY"; p.ready })) { self.cur = self.spare.take() } }
    fn one(&mut self, x: &[f32]) -> Result<(String, Vec<f32>)> {
        if self.cur.is_none() || self.stamp != self.t() { self.start()? }
        let n = self.cur.as_ref().unwrap().n; // 文がたまり続けないよう、ときどき新しいものに替える
        let k = self.people.lock().unwrap().len(); if k != self.known { self.known = k; self.spare = Some(self.open()?) } // 参加者が増えたら、名前を覚えたものを裏で用意する
        if n >= 30 && self.spare.is_none() { self.spare = Some(self.open()?) }
        self.swap(n >= 33);
        let c = self.cur.as_mut().unwrap(); c.wait()?; let mut b = Vec::with_capacity(4 + (x.len() + 19200) * 4); b.extend((x.len() as u32 + 19200).to_le_bytes()); for v in x { b.extend(v.to_le_bytes()) } b.resize(b.len() + 19200 * 4, 0);
        c.i.write_all(&b)?; c.i.flush()?; let l = c.line(20)?; let mut f = l.split('\t'); let (a, d, p) = (f.next().unwrap_or(""), f.next().unwrap_or(""), runs(f.next().unwrap_or(""))); let t = format!("{}{d}", a.strip_prefix(c.base.as_str()).unwrap_or(a)); if !a.is_empty() { c.base = a.into() } c.n += 1; Ok((t, p))
    }
    /// 聞こえた文と、聞き違いかもしれない所
    pub fn hear(&mut self, x: &[f32]) -> Result<(String, Vec<Doubt>)> { let (t, p) = self.one(x).or_else(|_| { self.cur = None; self.one(x) })?; let s = tidy(&t); let d = match self.bar { Some(b) if p.len() == t.chars().count() => faint(&s, &carry(&t, &p, &s), b), _ => vec![] }; Ok((s, d)) }
}
pub enum Ear { One(Onnx), Ja(Box<Haas>) }
impl Ear {
    /// 話していない間に呼ぶ。聞き取りの予備が二重に載っている時間を短くする
    pub fn tick(&mut self) { if let Ear::Ja(h) = self { h.swap(false) } }
    pub fn hear(&mut self, x: &[f32]) -> Result<(String, Vec<Doubt>)> { match self { Ear::One(o) => Ok(o.hear(x)), Ear::Ja(h) => h.hear(x) } } }
/// 日本語の字の間に入る空白を取る
pub fn tidy(t: &str) -> String { kisoku::re::sub(r"(?<=[^\x00-\x7f]|\d) +(?=[^\x00-\x7f]|\d)", "", t).trim().into() }
pub fn vad(m: &Path, pause: f32) -> Result<VoiceActivityDetector> {
    let mut c = VadModelConfig::default(); c.silero_vad = SileroVadModelConfig { model: s(m.join("vad.onnx")), threshold: 0.5, min_silence_duration: pause, min_speech_duration: 0.15, window_size: 512, max_speech_duration: 28. }; c.sample_rate = 16000; c.num_threads = 1; VoiceActivityDetector::create(&c, 60.).context(l("声の区切りの部品を読めません", "Cannot load the voice detector"))
}
/// WAV（16bit か float、1ch）を 16kHz で読む
pub fn wav(b: &[u8]) -> Result<Vec<f32>> {
    let mut r = b; let mut h = [0u8; 12]; r.read_exact(&mut h)?; if &h[..4] != b"RIFF" { bail!("WAVではありません") } let (mut rate, mut bits, mut ch, mut fl) = (0u32, 0u16, 1u16, false);
    while r.len() >= 8 { let n = u32::from_le_bytes(r[4..8].try_into()?) as usize; let id = &r[..4]; let d = &r[8..(8 + n).min(r.len())];
        if id == b"fmt " && d.len() >= 16 { fl = d[0] == 3; ch = u16::from_le_bytes([d[2], d[3]]); rate = u32::from_le_bytes(d[4..8].try_into()?); bits = u16::from_le_bytes([d[14], d[15]]) }
        if id == b"data" { let x: Vec<f32> = match (bits, fl) { (16, false) => d.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.).collect(), (32, true) => d.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect(), _ => bail!("この形式のWAVは読めません") }; return Ok(to16k(&level(&x, ch as usize, rate), rate)) }
        r = &r[(8 + n + n % 2).min(r.len())..] }
    bail!("WAVに音がありません")
}
pub fn to16k(x: &[f32], rate: u32) -> Vec<f32> { if rate == 16000 || rate == 0 { return x.to_vec() } let r = LinearResampler::create(rate as i32, 16000); match r { Some(r) => r.resample(x, true), None => x.to_vec() } }
/// m4a、mp3、wav などの録音を 16kHz で読む
pub fn file(p: &Path) -> Result<Vec<f32>> {
    use symphonia::core::{errors::Error, formats::{TrackType, probe::Hint}, io::MediaSourceStream};
    let mut hint = Hint::new(); if let Some(e) = p.extension().and_then(|e| e.to_str()) { hint.with_extension(e); } let src = std::fs::File::open(p).with_context(|| format!("{} を開けません", p.display()))?;
    let mut f = symphonia::default::get_probe().probe(&hint, MediaSourceStream::new(Box::new(src), Default::default()), Default::default(), Default::default()).context("この形式の録音は読めません")?;
    let t = f.default_track(TrackType::Audio).context("音が入っていません")?; let id = t.id; let mut d = symphonia::default::get_codecs().make_audio_decoder(t.codec_params.as_ref().and_then(|c| c.audio()).context("音の形式が分かりません")?, &Default::default()).context("この音の形式は読めません")?;
    let (mut o, mut rate, mut b, mut lv) = (vec![], 0u32, Vec::<f32>::new(), None::<Level>);
    while let Some(k) = match f.next_packet() { Ok(k) => k, Err(Error::ResetRequired) | Err(Error::IoError(_)) => None, Err(e) => return Err(e.into()) } { if k.track_id != id { continue } match d.decode(&k) { Ok(a) => { rate = a.spec().rate(); let ch = a.spec().channels().count(); a.copy_to_vec_interleaved(&mut b); if lv.is_none() { lv = Some(Level::new(ch, rate)) } o.extend(lv.as_mut().unwrap().feed(&b)) } Err(Error::DecodeError(_)) | Err(Error::IoError(_)) => {} Err(e) => return Err(e.into()) } }
    if o.is_empty() { bail!("音が入っていません") } Ok(to16k(&o, rate))
}
/// 録音の全部を、マイクから届くときと同じように少しずつそろえる
fn level(x: &[f32], ch: usize, rate: u32) -> Vec<f32> { let mut l = Level::new(ch, rate); x.chunks((rate as usize / 100).max(1) * ch.max(1)).flat_map(|c| l.feed(c)).collect() }
/// 声の大きさのそろえ先（0.1秒ごとの平均の大きさ）と、上げる幅の上限
const LOUD: f32 = 0.05; const MOST: f32 = 60.;
/// 左右を1つにし、小さい声を聞き取れる大きさに上げる。ふつうの大きさの声は、そのまま通す
pub struct Level { ch: usize, block: usize, pow: Vec<f32>, cor: Vec<f32>, n: usize, sum: f32, floor: f32, hist: [u32; 80], gain: f32 }
impl Level {
    pub fn new(ch: usize, rate: u32) -> Self { let ch = ch.max(1); Self { ch, block: (rate as usize / 10).max(1), pow: vec![0.; ch], cor: vec![0.; ch], n: 0, sum: 0., floor: 0., hist: [0; 80], gain: 1. } }
    /// 左右を足して1つにする。逆向きの波は打ち消し合わないよう裏返し、音の無い側は数に入れない
    fn mix(&mut self, x: &[f32]) -> Vec<f32> {
        if self.ch == 1 { return x.to_vec() } let k = (x.len() / self.ch) as f32 / (self.block * 3) as f32; let k = k.min(1.);
        let top = (0..self.ch).max_by(|a, b| self.pow[*a].total_cmp(&self.pow[*b])).unwrap_or(0); let n = (x.len() / self.ch).max(1) as f32; let first = self.pow.iter().all(|p| *p == 0.);
        for c in 0..self.ch { let (mut p, mut r) = (0., 0.); for f in x.chunks_exact(self.ch) { p += f[c] * f[c]; r += f[c] * f[top] } let k = if first { 1. } else { k }; self.pow[c] += (p / n - self.pow[c]) * k; self.cor[c] += (r / n - self.cor[c]) * k }
        let best = self.pow.iter().copied().fold(0., f32::max); let w: Vec<f32> = (0..self.ch).map(|c| if self.pow[c] < best * 0.01 { 0. } else if self.cor[c] < -0.5 * (self.pow[c] * self.pow[top]).sqrt() { -1. } else { 1. }).collect(); let s = w.iter().map(|w| w.abs()).sum::<f32>().max(1.);
        x.chunks_exact(self.ch).map(|f| f.iter().zip(&w).map(|(a, b)| a * b).sum::<f32>() / s).collect()
    }
    /// いままでの声の大きさ。合わせて5秒ほど続いた大きさを採るので、咳や机の音、遠くの声には引きずられない
    fn voice(&self) -> Option<f32> { let all: u32 = self.hist.iter().sum(); if all < 3 { return None } let need = (all / 5).clamp(1, 50); let mut n = 0; for (i, c) in self.hist.iter().enumerate().rev() { n += c; if n >= need { return Some(10f32.powf((i as f32 - 79.5) / 20.)) } } None }
    pub fn feed(&mut self, x: &[f32]) -> Vec<f32> {
        let mut y = self.mix(x); let old = self.gain;
        for v in &y { self.sum += v * v; self.n += 1; if self.n == self.block {
            let r = (self.sum / self.n as f32).sqrt(); (self.n, self.sum) = (0, 0.); if r <= 1e-6 { continue } // 音が全く無いときは数えない
            self.floor = if self.floor == 0. { r } else { r.min(self.floor * 1.02) }; if r > 1e-4 && r > self.floor * 2.5 { self.hist[((20. * r.log10() + 80.).max(0.) as usize).min(79)] += 1 }
            if let Some(v) = self.voice() { self.gain = (LOUD / v).clamp(1., MOST) } } }
        let peak = y.iter().fold(0f32, |a, v| a.max(v.abs())); if self.gain * peak > 0.95 { self.gain = (0.95 / peak).max(1.) } // 急に大きくなった声は割らない
        let (d, n) = (self.gain - old, y.len().max(1) as f32); if old != 1. || d != 0. { for (i, v) in y.iter_mut().enumerate() { *v = (*v * (old + d * ((i + 1) as f32 / n))).clamp(-1., 1.) } } y
    }
}
#[test] fn levels() {
    let tone = |a: f32, n: usize| (0..n).map(|i| a * (i as f32 * 0.2).sin() * if i / 4000 % 4 == 3 { 0.002 } else { 1. }).collect::<Vec<f32>>(); let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let x = tone(0.4, 96000); assert_eq!(level(&x, 1, 16000), x, "ふつうの声は変えない"); let two: Vec<f32> = x.iter().flat_map(|v| [*v, *v]).collect(); assert_eq!(level(&two, 2, 16000), x);
    let late = |y: Vec<f32>| rms(&y[48000..]); for a in [0.04, 0.004] { let r = late(level(&tone(a, 96000), 1, 16000)); assert!(r > 0.03 && r < 0.09, "{a}: {r}") }
    for (l, r) in [(1., 0.), (0., 1.), (1., -1.)] { let y: Vec<f32> = tone(0.1, 96000).iter().flat_map(|v| [v * l, v * r]).collect(); let r = late(level(&y, 2, 16000)); assert!(r > 0.04, "{l} {r}") }
    assert!(level(&vec![0.; 32000], 2, 16000).iter().all(|v| *v == 0.)); let hiss: Vec<f32> = (0..96000u32).map(|i| (i.wrapping_mul(2654435761) >> 16) as f32 / 65536. * 1e-3 - 5e-4).collect(); assert!(rms(&level(&hiss, 1, 16000)) < 0.002);
    let mut m = tone(0.4, 160000); m.extend(tone(0.004, 160000)); assert!(rms(&level(&m, 1, 16000)[200000..]) < 0.005, "本人の声が分かったあとは、遠くの声を上げない")
}
/// つながっているマイクの名前
/// 音の部品は、開いたスレッドの外から触ると止まることがあるので、専用のスレッドで調べ、返事がなければ待たない
pub fn mics() -> Vec<String> { #[cfg(mic)] { let (tx, rx) = channel(); std::thread::spawn(move || { #[cfg(windows)] com(); use cpal::traits::*; let _ = tx.send(cpal::default_host().input_devices().map(|d| d.map(|d| d.to_string()).collect::<Vec<_>>()).unwrap_or_default()); std::thread::park() }); return rx.recv_timeout(std::time::Duration::from_secs(4)).unwrap_or_default() } #[cfg(not(mic))] vec![] }
#[cfg(windows)] pub fn com() { #[link(name = "ole32")] unsafe extern "system" { fn CoInitializeEx(p: *mut std::ffi::c_void, f: u32) -> i32; } unsafe { CoInitializeEx(std::ptr::null_mut(), 0); } }
/// マイクを使い続ける。外れたり、まだ無かったりしたら、画面で知らせながら、使えるようになるまで開き直す
#[cfg(mic)]
pub fn hold(want: Option<String>, a: std::sync::Arc<crate::app::App>) {
    use std::{sync::mpsc::RecvTimeoutError::*, time::Duration}; #[cfg(windows)] com(); let mut said = String::new();
    loop {
        let (bad, rx) = channel(); let tx = a.feed.lock().unwrap().clone();
        let e = match mic(want.as_deref(), tx, bad) {
            // 声の届き方が止まったときも、外れたとみなす。はじめの1回は、使ってよいかを聞かれている間かもしれないので待つ
            Ok((_m, n)) => { *a.mic.lock().unwrap() = Ok(n); said.clear(); let mut live = false; loop { match rx.recv_timeout(Duration::from_secs(5)) { Ok(false) => live = true, Err(Timeout) if !live => {} Ok(true) | Err(Disconnected) | Err(Timeout) => break } } l("マイクが外れました。つなぎ直すと、また使えます", "The microphone was disconnected. It will work again once you reconnect it").to_string() }
            Err(e) => format!("{e:#}") };
        if e != said { eprintln!("マイク: {e}"); said = e.clone() } *a.mic.lock().unwrap() = Err(e); std::thread::sleep(Duration::from_secs(2));
    }
}
/// マイクを開き、声を送り続ける
#[cfg(mic)]
fn mic(want: Option<&str>, tx: std::sync::mpsc::Sender<Vec<f32>>, bad: std::sync::mpsc::Sender<bool>) -> Result<(cpal::Stream, String)> {
    use cpal::{SampleFormat::*, traits::*}; let h = cpal::default_host();
    let d = match want { Some(w) => { let v: Vec<_> = h.input_devices()?.collect(); v.iter().find(|d| d.to_string() == w).or_else(|| v.iter().find(|d| d.to_string().contains(w))).cloned() /* Linux では「Monitor of 〜」が元の名前を含むので、同じ名前を先に見る */ }.with_context(|| format!("{}: {w}", l("選んだマイクが見つかりません", "The chosen microphone was not found")))?, None => h.default_input_device().context(l("マイクが見つかりません", "No microphone was found"))? };
    let c = d.default_input_config()?; let (ch, rate) = (c.channels() as usize, c.sample_rate()); let k: cpal::StreamConfig = c.into(); #[cfg(target_os = "linux")] let k = { let mut k = k; if h.id().to_string() == "pulseaudio" { k.buffer_size = cpal::BufferSize::Fixed(rate / 50) } k }; /* 決めておかないと、2秒分までためてから届くことがある */ println!("マイク: {d}"); use cpal::ErrorKind as K; let ok = bad.clone(); let err = move |e: cpal::Error| { eprintln!("マイク: {e}"); if !matches!(e.kind(), K::DeviceChanged | K::RealtimeDenied | K::Xrun) { let _ = bad.send(true); } }; let (raw, rx) = channel::<Vec<f32>>();
    std::thread::spawn(move || { let r = LinearResampler::create(rate as i32, 16000); let mut lv = Level::new(ch, rate); while let Ok(x) = rx.recv() { let _ = ok.send(false); let x = lv.feed(&x); let y = match &r { Some(r) if rate != 16000 => r.resample(&x, false), _ => x }; if tx.send(y).is_err() { break } } });
    let s = match c.sample_format() { F32 => d.build_input_stream(k, move |x: &[f32], _: &_| { let _ = raw.send(x.to_vec()); }, err, None)?, I16 => d.build_input_stream(k, move |x: &[i16], _: &_| { let _ = raw.send(x.iter().map(|v| *v as f32 / 32768.).collect()); }, err, None)?, I32 => d.build_input_stream(k, move |x: &[i32], _: &_| { let _ = raw.send(x.iter().map(|v| *v as f32 / 2147483648.).collect()); }, err, None)?, I24 => d.build_input_stream(k, move |x: &[cpal::I24], _: &_| { let _ = raw.send(x.iter().map(|v| (v.inner() << 8) as f32 / 2147483648.).collect()); /* PulseAudio の24ビットは、上の8ビットに符号が入っていない */ }, err, None)?, f => bail!("{}: {f}", l("このマイクの形式には対応していません", "This microphone format is not supported")) };
    s.play()?; Ok((s, d.to_string()))
}
pub fn save(p: &Path, x: &[f32]) -> Result<()> { let n = (x.len() * 2) as u32; let mut b = Vec::with_capacity(44 + n as usize); b.extend(b"RIFF"); b.extend((36 + n).to_le_bytes()); b.extend(b"WAVEfmt "); b.extend(16u32.to_le_bytes()); b.extend([1, 0, 1, 0]); b.extend(16000u32.to_le_bytes()); b.extend(32000u32.to_le_bytes()); b.extend([2, 0, 16, 0]); b.extend(b"data"); b.extend(n.to_le_bytes()); for v in x { b.extend(((v.clamp(-1., 1.) * 32767.) as i16).to_le_bytes()) } Ok(std::fs::write(p, b)?) }
