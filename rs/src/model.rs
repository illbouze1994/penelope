//! 聞き取りと翻訳のモデル。おすすめの一覧、選び方、使う人が足したもの、足すときの形の確かめ。
//! 確かめるのは、マルウェアや改ざんの疑いと、このアプリで動く種類かどうかだけ。中身の性格は見ない。
use crate::{fetch, web::esc};
use anyhow::{Context, Result, bail};
use dokusho::l;
use serde::{Deserialize, Serialize};
use std::{io::{Read, Seek, SeekFrom}, path::{Path, PathBuf}, sync::Mutex, time::Duration};
/// 置く名前、公開元の場所（版を固定）、大きさ、中身の照合値。照合値は SHA-256 か、小さい文字のファイルなら git: と git の印
#[derive(Serialize, Deserialize, Clone, Debug, Default)] pub struct File { pub name: String, #[serde(default)] pub repo: String, #[serde(default)] pub rev: String, #[serde(default)] pub path: String, pub size: u64, pub sum: String }
/// kind は動かし方。plamo と chat は翻訳、ほかは聞き取り。langs が空なら、どの言葉にも出す。mem は読み込んだときのメモリの目安（MB）
#[derive(Serialize, Deserialize, Clone, Debug, Default)] pub struct Model { pub id: String, pub name: String, pub kind: String, #[serde(default)] pub langs: Vec<String>, #[serde(default)] pub mem: u64, #[serde(default)] pub by: String, #[serde(default)] pub say: String, pub files: Vec<File> }
impl Model {
    pub fn mt(&self) -> bool { matches!(self.kind.as_str(), "plamo" | "chat") }
    pub fn own(&self) -> bool { self.id.starts_with(OWN) }
    pub fn mb(&self) -> u64 { self.files.iter().map(|f| f.size).sum::<u64>() / 1_000_000 }
    pub fn main(&self, d: &Path) -> PathBuf { d.join(&self.files[0].name) }
    /// 名前に part を含むもの。無ければ、同じ所にある tokens.txt など、アプリに付いているもの
    pub fn part(&self, d: &Path, part: &str) -> PathBuf { self.files.iter().find(|f| f.name.rsplit('/').next().is_some_and(|n| n.contains(part) && (n.ends_with(".onnx") || n.ends_with(".txt")))).map_or_else(|| self.main(d).with_file_name(part), |f| d.join(&f.name)) }
    fn text(&self) -> String { format!("{}{}", esc(&self.name), if l("", "e").is_empty() { format!("（{}MB、メモリ約{}MB）", self.mb(), self.mem) } else { format!(" ({} MB, about {} MB of memory)", self.mb(), self.mem) }) }
}
const OWN: &str = "own/";
/// 使う人がモデルを足せるか。細工したモデルを読ませると、読み込む部品の弱点に届きうるので、部品を新しくするまで止めておく。
/// 止めている間は、前に足したものも使わず、おすすめで動かす。ファイルは消さない
pub const ADD: bool = false;
/// おすすめ。足すときはここだけを直す。公開元と検査の結果は licenses/00 About these parts.txt に控えてある
const LIST: &[(&str, &str, &str, &str, u64, &[(&str, &str, u64, &str)])] = &[
    ("plamo08", "PLaMo 3 Translate 0.8B", "plamo", "", 700, &[("plamo08.gguf", "pfnet/plamo-3-translate-0.8b-GGUF@437115d67f543bcf630eac1cdc0735f8cdee4b2e/plamo-3-translate-0.8b-Q4_K_M.gguf", 573126848, "70891ec70dc7ab4205745a38307867c2881b99239f20327927633abfe4bc9ec6")]),
    ("haas", "Haas-ja 1.5", "haas", "ja", 400, &[("haas.gguf", "third-intelligence/Haas-ja-v1.5-GGUF@eee41edbda83f73f995d07d05a6e4444dbb32255/haas-ja-v1.5-q4_k.gguf", 360813344, "fe234ae245c963b980c11db1a4f77bac202442d73224baa2846b5e2748f1a820")]),
    ("parakeet", "Parakeet TDT 0.6B v2", "nemo", "en", 800, &[
        ("parakeet/encoder.int8.onnx", "csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8@c71fb9dd741f3f98f5149db796c59affd29341f3/encoder.int8.onnx", 652282309, "928beda4b0aeebed5f577a60d7047a798228073fc3d32782ed3e7526f5760353"),
        ("parakeet/decoder.int8.onnx", "csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8@c71fb9dd741f3f98f5149db796c59affd29341f3/decoder.int8.onnx", 7257753, "4d097bae3bac5c96018d5293ba39f1b657296102b142affda40378f38b020f41"),
        ("parakeet/joiner.int8.onnx", "csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8@c71fb9dd741f3f98f5149db796c59affd29341f3/joiner.int8.onnx", 1739080, "77a29f3e5ac7d37074e0af465391b80f314015d5b97f0f90c6c7767f1d56f428")]),
    ("parakeet3", "Parakeet TDT 0.6B v3", "nemo", "en de fr es it nl ru pl bg hr et hu lv lt sk sl", 800, &[
        ("parakeet3/encoder.int8.onnx", "csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8@1b9656b62082e659d631466eedad15e7fa75b2e0/encoder.int8.onnx", 653312901, "75746d7d8c3c386eb12e4a853f97bc821c577f2635aba078777ed3466c5dfd2f"),
        ("parakeet3/decoder.int8.onnx", "csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8@1b9656b62082e659d631466eedad15e7fa75b2e0/decoder.int8.onnx", 11845274, "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5"),
        ("parakeet3/joiner.int8.onnx", "csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8@1b9656b62082e659d631466eedad15e7fa75b2e0/joiner.int8.onnx", 6355277, "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98")]),
    ("sense", "SenseVoice Small", "sense", "ja en zh-hans ko", 300, &[("sense/model.int8.onnx", "csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17@2365baeacb507f821a0c8120fcee3d484dba7a07/model.int8.onnx", 239233841, "c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51")]),
    // 資料の中を、意味で探すためのもの。選ぶものではない
    ("e5", "MiniLM", "words", "", 0, &[("e5/model.onnx", "Xenova/paraphrase-multilingual-MiniLM-L12-v2@2c4055b12046f11709e9df2c122e59ffbdc2f900/onnx/model_quantized.onnx", 118308126, "66fc00f5f29afcaff34092e1bdd20008ca3918265a82fb9695a551e510cc4ebc"), ("e5/tokenizer.json", "Xenova/paraphrase-multilingual-MiniLM-L12-v2@2c4055b12046f11709e9df2c122e59ffbdc2f900/tokenizer.json", 17082913, "b60b6b43406a48bf3638526314f3d232d97058bc93472ff2de930d43686fa441")]),
];
fn rec() -> impl Iterator<Item = Model> { LIST.iter().map(|(id, name, kind, langs, mem, f)| Model { id: id.to_string(), name: name.to_string(), kind: kind.to_string(), langs: langs.split_whitespace().map(String::from).collect(), mem: *mem, files: f.iter().map(|(n, at, size, sum)| { let (repo, r) = at.split_once('@').unwrap(); let (rev, path) = r.split_once('/').unwrap(); File { name: n.to_string(), repo: repo.into(), rev: rev.into(), path: path.into(), size: *size, sum: sum.to_string() } }).collect(), ..Default::default() }) }
/// その言葉のおすすめ。lang.rs の印の一文字目
fn best(lang: &str) -> &'static str { match crate::lang::find(lang).and_then(|l| l.ear.chars().next()) { Some('h') => "haas", Some('e') => "parakeet", Some('m') => "parakeet3", _ => "sense" } }
fn book(d: &Path) -> PathBuf { d.join("own/list.json") }
/// 使う人が足したもの
pub fn own(d: &Path) -> Vec<Model> { if !ADD { return vec![] } std::fs::read(book(d)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
/// 一覧が変わったか
pub static NEW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn keep(d: &Path, v: &[Model]) -> Result<()> { crate::log::write(&book(d), &serde_json::to_string_pretty(v)?).context(l("書き込めません", "Cannot write"))?; NEW.store(true, std::sync::atomic::Ordering::SeqCst); Ok(()) }
/// この言葉の聞き取りに使えるもの。lang が空なら翻訳に使えるもの。おすすめが先頭
pub fn choices(d: &Path, lang: &str) -> Vec<Model> { let b = if lang.is_empty() { "plamo08" } else { best(lang) }; let mut v: Vec<Model> = rec().chain(own(d)).filter(|m| if lang.is_empty() { m.mt() } else { !m.mt() && m.kind != "words" && (m.langs.is_empty() || m.langs.iter().any(|x| x == lang)) }).collect(); v.sort_by_key(|m| m.id != b); v }
/// 選んだもの。選んでいないか、もう無ければ、おすすめ
pub fn pick(d: &Path, id: &str, lang: &str) -> Model { let mut v = choices(d, lang); let i = v.iter().position(|m| m.id == id).unwrap_or(0); v.swap_remove(i) }
/// いまの設定で要るもの。聞き取り、二つ目の耳、翻訳、資料の検索
pub fn need(d: &Path, s: &crate::start::Set) -> Vec<Model> { let ear = pick(d, s.ears.get(&s.lang).map_or("", |x| x), &s.lang); let two = second(&s.lang).filter(|_| ear.id != "sense"); let mut v = vec![pick(d, &s.mt, ""), ear]; v.extend(rec().filter(|m| m.id == "e5" || two.is_some_and(|t| m.id == t))); v }
/// 聞き違いを確かめるための、二つ目の耳
pub fn second(lang: &str) -> Option<&'static str> { crate::lang::find(lang).filter(|l| l.ear.len() > 1).map(|_| "sense") }
/// 選ぶ欄。言葉を選び直すと、その言葉のものに入れ替わる
pub fn select(d: &Path, s: &crate::start::Set) -> String {
    let one = |name: &str, title: &str, v: Vec<Model>, now: &str| format!("<label>{title}<select name={name} form=sf>{}</select></label>", v.iter().enumerate().map(|(i, m)| format!("<option value='{}'{}>{}{}</option>", if i == 0 { String::new() } else { esc(&m.id) }, if m.id == now { " selected" } else { "" }, if i == 0 { l("おすすめ: ", "Recommended: ") } else { "" }, m.text())).collect::<String>());
    let ear = if crate::lang::find(&s.lang).is_some_and(|x| !x.ear.is_empty()) { one("ear", l("聞き取り", "Speech recognition"), choices(d, &s.lang), s.ears.get(&s.lang).map_or("", |x| x)) } else { String::new() };
    format!("<div id=pick>{ear}{}</div>", one("mt", l("翻訳", "Translation"), choices(d, ""), &s.mt))
}

// ここから、使う人が足すところ
/// 足している最中の知らせ。空なら何もしていない
static SAY: Mutex<(String, bool)> = Mutex::new((String::new(), false));
fn say(t: String, busy: bool) { *SAY.lock().unwrap() = (t, busy) }
fn bad(t: &str) -> String { format!("<p class=bad>{}</p>", esc(t)) }
/// 足す所と、足したものの一覧
pub fn page(d: &Path) -> String {
    let (t, busy) = SAY.lock().unwrap().clone(); let (n, g) = (fetch::ALL.load(std::sync::atomic::Ordering::SeqCst), fetch::GOT.load(std::sync::atomic::Ordering::SeqCst)); let v = own(d);
    let bar = if busy && n > 0 { format!("<p><progress max={n} value={g}></progress> {} / {} MB</p>", g / 1_000_000, n / 1_000_000) } else { String::new() };
    format!("<div id=models{}><p>{}</p>{}{}<div>{t}{bar}</div>{}</div>", if busy { " hx-get=/models hx-trigger='every 1s' hx-swap=outerHTML" } else { "" },
        l("Hugging Face のモデルや、手元のファイルを足せます。確かめるのは、マルウェアや書き換えの疑いがないかと、このアプリで動く種類かどうかです。質は、使って確かめてください。いつでも、おすすめに戻せます。", "You can add models from Hugging Face or from files you have. Penelope checks for signs of malware or tampering, and whether it can run the model. Judge the quality yourself. You can go back to the recommended one at any time."),
        if busy { String::new() } else { format!("<form hx-post=/models/look hx-target='#models' hx-swap=outerHTML><input name=url required placeholder='https://huggingface.co/…'><button>{}</button></form>", l("調べる", "Look up")) },
        if busy { String::new() } else { format!("<label class=hon-drop><input type=file accept='.gguf,.onnx,.txt,.data,.onnx_data,.weights' multiple onchange='local(this)'><b>{}</b><small>{}</small></label>", l("手元のモデルのファイルを選ぶ", "Choose model files on this computer"), l("GGUFは1つ、ONNXは encoder や tokens.txt など一組をまとめて選びます。", "Choose one GGUF file, or a whole ONNX set such as encoder, decoder and tokens.txt.")) },
        v.iter().map(|m| format!("<form class=own hx-post=/models/drop hx-target='#models' hx-swap=outerHTML><input type=hidden name=id value='{}'><b>{}</b> <small>{} {}</small><button>{}</button></form>", esc(&m.id), m.text(), if m.mt() { l("翻訳", "Translation") } else { l("聞き取り", "Speech recognition") }, esc(&m.say), l("消す", "Delete"))).collect::<String>())
}
/// 足したものを消す。使っていれば、次からおすすめに戻る
pub fn drop_own(d: &Path, id: &str) -> Result<()> { let mut v = own(d); if let Some(i) = v.iter().position(|m| m.id == id) { let m = v.remove(i); keep(d, &v)?; let _ = std::fs::remove_dir_all(d.join(&m.id)); } Ok(()) }
/// 一覧に無いフォルダを片付ける。使っている最中に消したものは、ここで消える。取りかけのものは、続きから取れるように1週間残す
pub fn tidy_up(d: &Path) {
    if !ADD { return }
    let v = own(d); if !v.is_empty() || !book(d).exists() || std::fs::read(book(d)).is_ok_and(|b| serde_json::from_slice::<Vec<Model>>(&b).is_ok()) { for e in std::fs::read_dir(d.join("own")).into_iter().flatten().flatten().filter(|e| e.path().is_dir()) {
        let n = format!("{OWN}{}", e.file_name().to_string_lossy()); let fresh = std::fs::read_dir(e.path()).into_iter().flatten().flatten().any(|f| f.path().extension().is_some_and(|x| x == "part") && f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() < 7 * 86400)); if !fresh && !v.iter().any(|m| m.id == n) { let _ = std::fs::remove_dir_all(e.path()); }
    } }
}
/// 1つのまとまり。GGUF なら1つ、ONNX なら同じ組のファイル
fn sets(names: &[(String, u64)]) -> Vec<Vec<String>> {
    let base = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string(); let dir = |p: &str| p.rsplit_once('/').map_or("", |x| x.0).to_string(); let mut o: Vec<Vec<String>> = names.iter().filter(|n| n.0.ends_with(".gguf") && !n.0.contains("-of-") && !base(&n.0).starts_with("mmproj")).map(|n| vec![n.0.clone()]).collect();
    for (tok, _) in names.iter().filter(|n| n.0.ends_with("tokens.txt")) {
        let d = dir(tok); let pre = base(tok).trim_end_matches("tokens.txt").to_string(); let on: Vec<&String> = names.iter().map(|n| &n.0).filter(|n| dir(n) == d && base(n).starts_with(&pre) && n.ends_with(".onnx")).collect();
        for small in [true, false] { // 小さくした版（int8）と、元の版を分ける
            let get = |p: &str| on.iter().filter(|n| base(n).contains(p)).min_by_key(|n| (n.contains("int8") != small, n.len())).map(|n| n.to_string());
            let mut s: Vec<String> = match (get("encoder"), get("decoder")) { (Some(a), Some(b)) => [Some(a), Some(b), get("joiner")].into_iter().flatten().collect(), _ => get("model").or_else(|| get("")).into_iter().collect() };
            if s.is_empty() || o.iter().any(|x| x[0] == s[0]) { continue } for n in s.clone() { s.extend(names.iter().map(|x| &x.0).filter(|x| **x != n && dir(x) == d && x.starts_with(n.trim_end_matches(".onnx")) && [".data", "_data", ".weights"].iter().any(|e| x.ends_with(e))).cloned()) } s.push(tok.clone()); o.push(s)
        }
    } o
}
/// Hugging Face のアドレスを、置き場、版、ファイルに分ける
fn address(u: &str) -> Option<(String, String, String)> {
    let u = u.trim().split(['?', '#']).next()?; let p = ["https://huggingface.co/", "http://huggingface.co/", "https://hf.co/", "huggingface.co/"].iter().find_map(|h| u.strip_prefix(h)).or((!u.contains("://")).then_some(u))?; let v: Vec<&str> = p.split('/').filter(|x| !x.is_empty()).collect();
    let ok = |s: &&str| !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)); let (a, b) = (v.first().filter(|x| ok(x))?, v.get(1).filter(|x| ok(x))?); let (rev, path) = match v.get(2) { Some(&("blob" | "resolve" | "tree")) => (v.get(3).filter(|x| ok(x))?.to_string(), v[4..].join("/")), None => ("main".into(), String::new()), _ => return None }; Some((format!("{a}/{b}"), rev, path))
}
/// 置き場を調べ、動かせそうなものを並べる
pub fn look(url: &str) {
    say(format!("<p>{}</p>", l("調べています…", "Looking it up…")), true); let r = (|| -> Result<String> {
        let (repo, rev, path) = address(url).context(l("Hugging Face のモデルのアドレスを入れてください（https://huggingface.co/作者/名前）", "Enter the address of a Hugging Face model (https://huggingface.co/author/name)"))?; let (rev, all) = fetch::files(&repo, &rev)?;
        let v: Vec<_> = sets(&all.iter().map(|f| (f.path.clone(), f.size)).collect::<Vec<_>>()).into_iter().filter(|s| path.is_empty() || s.iter().any(|x| *x == path || x.starts_with(&format!("{path}/")))).collect();
        if v.is_empty() { bail!("{}", l("このアプリで動かせる形のものが見つかりません。翻訳は GGUF、聞き取りは sherpa-onnx 用の ONNX（tokens.txt の付いたもの）か Haas の GGUF を使えます。読み込むだけでプログラムが動きうる形式（.bin、.pt、.pkl など）は使いません。", "No model that Penelope can run was found. Translation needs GGUF. Speech recognition needs ONNX made for sherpa-onnx (with tokens.txt) or a Haas GGUF. Formats that can run code when loaded (.bin, .pt, .pkl and so on) are not used.")) }
        Ok(format!("<p>{}: <b>{}</b></p>{}", l("どれを入れますか", "Which one do you want to add?"), esc(&repo), v.iter().map(|s| { let n: u64 = all.iter().filter(|f| s.contains(&f.path)).map(|f| f.size).sum(); format!("<form class=own hx-post=/models/add hx-target='#models' hx-swap=outerHTML><input type=hidden name=repo value='{}'><input type=hidden name=rev value='{rev}'><input type=hidden name=path value='{}'>{} <small>{} MB</small><button>{}</button></form>", esc(&repo), esc(&s[0]), esc(&s[0]), n / 1_000_000, l("確かめて入れる", "Check and add")) }).collect::<String>()))
    })(); say(r.unwrap_or_else(|e| bad(&format!("{e:#}"))), false)
}
/// 選んだものを確かめて取り、試しに動かしてから一覧に足す。sure は、検査の結果が無いことを承知で入れるとき
pub fn add(d: &Path, repo: &str, rev: &str, path: &str, sure: bool) {
    say(format!("<p>{}</p>", l("安全検査の結果を確かめています…", "Checking the security scan results…")), true); let r = (|| -> Result<Option<String>> {
        let (repo, rev, _) = address(&format!("{repo}/tree/{rev}")).context("repo")?; let (rev, all) = fetch::files(&repo, &rev)?; let s = sets(&all.iter().map(|f| (f.path.clone(), f.size)).collect::<Vec<_>>()).into_iter().find(|s| s[0] == path).context(l("もう置かれていません", "It is no longer there"))?;
        let id = format!("{OWN}{}", tidy(&format!("{repo}--{}-{}", path.trim_end_matches(".gguf").trim_end_matches(".onnx"), &rev[..8]))); let mut files: Vec<File> = all.into_iter().filter(|f| s.contains(&f.path)).map(|f| File { name: format!("{id}/{}", tidy(f.path.rsplit('/').next().unwrap())), ..f }).collect(); files.sort_by_key(|f| s.iter().position(|x| *x == f.path));
        let un = fetch::inspect(&files)?; if !un.is_empty() && !sure { return Ok(Some(format!("<p class=bad>{}</p><p>{}</p><form hx-post=/models/add hx-target='#models' hx-swap=outerHTML><input type=hidden name=repo value='{}'><input type=hidden name=rev value='{rev}'><input type=hidden name=path value='{}'><input type=hidden name=sure value=1><button>{}</button></form>", l("Hugging Face の安全検査が、まだ済んでいないファイルがあります。危険と出たわけではありません。", "Hugging Face has not finished its security scan for some files. Nothing dangerous was reported."), esc(&un.join("、")), esc(&repo), esc(path), l("承知のうえで入れる", "Add it anyway")))) }
        say(format!("<p>{}</p>", l("取っています…", "Downloading…")), true); fetch::all(d, &files)?; finish(d, id, format!("{} / {}", repo.split('/').next_back().unwrap(), path.rsplit('/').next().unwrap()), repo.clone(), files).map(Some)
    })(); fetch::ALL.store(0, std::sync::atomic::Ordering::SeqCst); say(r.map(|o| o.unwrap_or_default()).unwrap_or_else(|e| bad(&format!("{e:#}"))), false)
}
fn tidy(s: &str) -> String { let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect(); let t = t.trim_start_matches(['.', '-']); if t.is_empty() { "model".into() } else { t.chars().take(150).collect() } }
/// 手元のファイルを、少しずつ受け取る
pub fn part(d: &Path, name: &str, at: u64, b: &[u8]) -> Result<()> { let p = d.join("own/.in").join(tidy(name)); std::fs::create_dir_all(p.parent().unwrap())?; let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(at == 0).open(&p)?; anyhow::ensure!(f.metadata()?.len() == at, "{}", l("途中が抜けました。もう一度選んでください", "Part of the file is missing. Please choose it again")); f.seek(SeekFrom::Start(at))?; Ok(std::io::Write::write_all(&mut f, b)?) }
/// 受け取った手元のファイルを確かめて足す
pub fn local(d: &Path, names: &[String]) {
    say(format!("<p>{}</p>", l("確かめています…", "Checking…")), true); let tmp = d.join("own/.in"); let r = (|| -> Result<String> {
        let v: Vec<(String, u64)> = names.iter().map(|n| tidy(n)).filter_map(|n| Some((n.clone(), std::fs::metadata(tmp.join(&n)).ok()?.len()))).collect(); let s = sets(&v).into_iter().next().context(l("GGUF を1つか、ONNX と tokens.txt の一組を選んでください", "Choose one GGUF file, or a set of ONNX files with tokens.txt"))?;
        let id = format!("{OWN}{}", tidy(&format!("local-{}-{}", &fetch::sha(&tmp.join(&s[0]))?[..8], s[0].trim_end_matches(".gguf").trim_end_matches(".onnx")))); let to = d.join(&id); if own(d).iter().any(|m| m.id == id) { bail!("{}", l("同じものが、もう入っています", "This model has already been added")) } let _ = std::fs::remove_dir_all(&to); std::fs::create_dir_all(&to)?;
        let files = s.iter().map(|n| { std::fs::rename(tmp.join(n), to.join(n))?; Ok(File { name: format!("{id}/{n}"), size: std::fs::metadata(to.join(n))?.len(), sum: fetch::sha(&to.join(n))?, ..Default::default() }) }).collect::<Result<Vec<_>>>()?;
        Ok(finish(d, id, s[0].clone(), String::new(), files)? + &format!("<p>{}</p>", l("手元のファイルなので、公開元のものと同じかどうかは確かめられません。", "This is a local file, so it cannot be compared with the publisher's copy.")))
    })(); let _ = std::fs::remove_dir_all(&tmp); say(r.unwrap_or_else(|e| bad(&format!("{e:#}"))), false)
}
/// 形を調べ、別のプロセスで試しに動かし、一覧に足す。どこかで駄目なら消す
fn finish(d: &Path, id: String, name: String, by: String, files: Vec<File>) -> Result<String> {
    let go = || -> Result<Model> {
        let mut m = Model { name, by, kind: kind(d, &files)?, mem: files.iter().map(|f| f.size).sum::<u64>() / 800_000, files, id: id.clone(), ..Default::default() };
        say(format!("<p>{}</p>", l("試しに動かしています…", "Trying it out…")), true); m.say = probe(d, &m)?; let mut v = own(d); v.retain(|x| x.id != m.id); v.push(m.clone()); keep(d, &v)?; Ok(m)
    }; match go() { Ok(m) => Ok(format!("<p>{}</p>", if m.mt() { l("入れました。上の「翻訳」で選んで保存すると使えます。", "Added. Choose it under Translation above and save to use it.") } else { l("入れました。上の「聞き取り」で選んで保存すると使えます。", "Added. Choose it under Speech recognition above and save to use it.") })), Err(e) => { if !own(d).iter().any(|m| m.id == id) { let _ = std::fs::remove_dir_all(d.join(&id)); } Err(e) } }
}
/// 試しに動かす。壊れたものや細工されたもので落ちても、アプリは巻き込まれない
fn probe(d: &Path, m: &Model) -> Result<String> {
    let t = d.join(&m.id).join("probe.json"); std::fs::write(&t, serde_json::to_vec(m)?)?; let mut c = std::process::Command::new(std::env::current_exe()?); c.arg("--probe").arg(&t).arg("--models").arg(d).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x08000000); } let mut p = c.spawn()?; let out = t.with_extension("out"); let mut n = 0; let ok = loop { match p.try_wait()? { Some(s) => break s.success(), None if n > 1800 => { let _ = p.kill(); let _ = p.wait(); break false } None => { n += 1; std::thread::sleep(Duration::from_millis(100)) } } };
    let r = std::fs::read_to_string(&out).unwrap_or_default(); let _ = (std::fs::remove_file(&t), std::fs::remove_file(&out)); if ok { return Ok(r) } bail!("{}{r}", if r.is_empty() { l("動かしてみたところ、途中で止まりました。壊れているか、このアプリでは動かせないものです。", "It stopped while being tried. It is damaged, or Penelope cannot run it.") } else { "" })
}
/// 別のプロセスの側。結果を書いて終わる
pub fn probed(t: &Path, d: &Path) -> Result<()> {
    anyhow::ensure!(ADD);
    let m: Model = serde_json::from_slice(&std::fs::read(t)?)?; let r = (|| -> Result<String> {
        if m.mt() { let k = crate::mt::Mt::load(m.main(d), 4, Default::default(), &m.kind)?; let r = k.ask(k.prompt("The weather is nice today, so let's take a walk.", &[], "en", "ja", &[], &Default::default()), "", None)?; anyhow::ensure!(!r.is_empty(), "{}", l("訳が出ませんでした", "It produced no translation")); return Ok(format!("{} {}", l("試した訳:", "Test:"), r.chars().take(60).collect::<String>())) }
        let x: Vec<f32> = (0..32000).map(|i| (i as f32 * 0.05).sin() * 0.05).collect(); if m.kind == "haas" { let e = std::env::current_exe()?.with_file_name(if cfg!(windows) { "haas-gguf.exe" } else { "haas-gguf" }); crate::ear::Haas::new(e, m.main(d), "".into(), vec![], "", 4)?.hear(&x)?; } else { crate::ear::Onnx::open(d, &m, "en", 4)?.hear(&x); } Ok(String::new())
    })(); let ok = r.is_ok(); std::fs::write(t.with_extension("out"), r.unwrap_or_else(|e| format!("{e:#}")))?; std::process::exit(!ok as i32)
}
/// 動かし方を決める。読み込むだけでプログラムが動くことのない形式だけを通す
fn kind(d: &Path, f: &[File]) -> Result<String> {
    let p = d.join(&f[0].name); if f[0].name.ends_with(".gguf") { let (arch, plamo) = gguf(&p).context(l("GGUF の形が壊れています", "The GGUF file is damaged"))?; return Ok(if arch == "haas" { "haas" } else if plamo { "plamo" } else { "chat" }.into()) }
    let on: Vec<&File> = f.iter().filter(|x| x.name.ends_with(".onnx")).collect(); let mut kind = String::new(); for x in &on {
        let o = onnx(&d.join(&x.name)).context(l("ONNX の形が壊れています", "The ONNX file is damaged"))?; if kind.is_empty() { kind = o.kind }
        if let Some(b) = o.domains.iter().find(|x| !matches!(x.as_str(), "" | "ai.onnx" | "ai.onnx.ml" | "ai.onnx.training" | "com.microsoft" | "com.microsoft.nchwc")) { bail!("{}: {b}", l("外の部品を呼び出す ONNX なので使えません", "This ONNX file calls outside code, so it is not used")) }
        if let Some(b) = o.outer.iter().find(|x| x.contains(['/', '\\', ':']) || x.starts_with('.') || !f.iter().any(|y| y.name.rsplit('/').next() == Some(x))) { bail!("{}: {b}", l("この ONNX が使う別のファイルが、同じ組にありません", "This ONNX file refers to another file that is not in the same set")) }
    }
    let has = |p: &str| on.iter().any(|x| x.name.rsplit('/').next().unwrap().contains(p)); let k = kind.to_lowercase();
    Ok(if has("encoder") && has("joiner") { if k.starts_with("encdec") { "nemo" } else { "transducer" } } else if has("encoder") && (k.contains("whisper") || k.is_empty()) { "whisper" } else if k.contains("sense_voice") { "sense" } else if k.contains("paraformer") { "paraformer" } else if k.starts_with("encdecctc") || k.contains("nemo") { "nemo_ctc" } else if k.contains("zipformer2_ctc") { "zipformer_ctc" } else { bail!("{}: {}", l("この種類の聞き取りモデルは、まだ動かせません", "Penelope cannot run this kind of speech model yet"), if k.is_empty() { "?" } else { &k }) }.into())
}
/// GGUF の先頭を読み、種類と、PLaMo翻訳の形かどうかを返す。長さがファイルの大きさを超えていれば断る
fn gguf(p: &Path) -> Result<(String, bool)> {
    let f = std::fs::File::open(p)?; let all = f.metadata()?.len(); let mut r = std::io::BufReader::new(f); let mut h = [0u8; 24]; r.read_exact(&mut h)?; anyhow::ensure!(&h[..4] == b"GGUF" && (2..=3).contains(&u32::from_le_bytes(h[4..8].try_into()?)), "magic"); let (nt, nk) = (u64::from_le_bytes(h[8..16].try_into()?), u64::from_le_bytes(h[16..24].try_into()?)); anyhow::ensure!(nt < 100_000 && nk < 100_000, "count");
    fn n4(r: &mut impl Read) -> Result<u32> { let mut b = [0; 4]; r.read_exact(&mut b)?; Ok(u32::from_le_bytes(b)) } fn n8(r: &mut impl Read) -> Result<u64> { let mut b = [0; 8]; r.read_exact(&mut b)?; Ok(u64::from_le_bytes(b)) } fn st(r: &mut impl Read, all: u64) -> Result<String> { let n = n8(r)?; anyhow::ensure!(n < all.min(1 << 24), "string"); let mut b = vec![0; n as usize]; r.read_exact(&mut b)?; Ok(String::from_utf8_lossy(&b).into_owned()) }
    let wide = |t: u32| Some(match t { 0 | 1 | 7 => 1i64, 2 | 3 => 2, 4..=6 => 4, 10..=12 => 8, _ => return None }); let (mut arch, mut plamo) = (String::new(), false);
    for _ in 0..nk { let k = st(&mut r, all)?; match n4(&mut r)? { 8 => { let v = st(&mut r, all)?; if k == "general.architecture" { arch = v } } 9 => { let t = n4(&mut r)?; let n = n8(&mut r)?; anyhow::ensure!(n < all, "array"); if t == 8 { for _ in 0..n { plamo |= st(&mut r, all)? == "<|plamo:tag|>" } } else { let w = wide(t).context("type")?; r.seek_relative((n as i64).checked_mul(w).context("array")?)? } } t => r.seek_relative(wide(t).context("type")?)? } }
    for _ in 0..nt { st(&mut r, all)?; let n = n4(&mut r)?; anyhow::ensure!(n <= 4, "dims"); for _ in 0..n { n8(&mut r)?; } n4(&mut r)?; anyhow::ensure!(n8(&mut r)? < all, "offset") } anyhow::ensure!(!arch.is_empty(), "arch"); Ok((arch, plamo))
}
#[derive(Default)] struct Onx { kind: String, domains: std::collections::BTreeSet<String>, outer: std::collections::BTreeSet<String> }
/// ONNX の中をたどり、種類の印、使っている部品の出どころ、別のファイルへの参照を集める
fn onnx(p: &Path) -> Result<Onx> {
    /// protobuf の欄を1つずつ渡す。番号、数、中身
    fn walk<'a>(mut b: &'a [u8], f: &mut dyn FnMut(u64, u64, &'a [u8]) -> Result<()>) -> Result<()> { fn var(b: &mut &[u8]) -> Result<u64> { let mut v = 0; for i in 0..10 { let (x, r) = b.split_first().context("end")?; *b = r; v |= ((x & 127) as u64) << (7 * i).min(63); if x & 128 == 0 { return Ok(v) } } bail!("varint") }
        while !b.is_empty() { let k = var(&mut b)?; let (n, v): (usize, u64) = match k & 7 { 0 => (0, var(&mut b)?), 1 => (8, 0), 2 => { let n = var(&mut b)?; (usize::try_from(n)?, 0) } 5 => (4, 0), _ => bail!("wire") }; anyhow::ensure!(n <= b.len(), "length"); let (x, r) = b.split_at(n); b = r; f(k >> 3, v, x)? } Ok(()) }
    fn s(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
    fn tensor(b: &[u8], o: &mut Onx) -> Result<()> { walk(b, &mut |n, _, x| { if n == 13 { let (mut k, mut v) = (String::new(), String::new()); walk(x, &mut |n, _, x| { if n == 1 { k = s(x) } else if n == 2 { v = s(x) } Ok(()) })?; if k == "location" { o.outer.insert(v); } } Ok(()) }) }
    fn graph(b: &[u8], o: &mut Onx, deep: u32) -> Result<()> { anyhow::ensure!(deep < 32, "deep"); walk(b, &mut |n, _, x| match n { 1 => node(x, o, deep), 5 => tensor(x, o), 15 => sparse(x, o), _ => Ok(()) }) }
    fn sparse(b: &[u8], o: &mut Onx) -> Result<()> { walk(b, &mut |n, _, x| if n < 3 { tensor(x, o) } else { Ok(()) }) }
    /// 部品に付いた値。中に別の表や、別の計算が入ることがある
    fn attr(b: &[u8], o: &mut Onx, deep: u32) -> Result<()> { walk(b, &mut |n, _, x| match n { 5 | 10 => tensor(x, o), 22 | 23 => sparse(x, o), 6 | 11 => graph(x, o, deep + 1), _ => Ok(()) }) }
    fn node(b: &[u8], o: &mut Onx, deep: u32) -> Result<()> { let mut op = String::new(); let mut home = String::new(); walk(b, &mut |n, _, x| match n { 4 => { op = s(x); Ok(()) } 7 => { home = s(x); Ok(()) } 5 => attr(x, o, deep), _ => Ok(()) })?; if op == "PyOp" || op == "PythonOp" { home = op } o.domains.insert(home); Ok(()) }
    let b = std::fs::read(p)?; let mut o = Onx::default(); let mut seen = false; let mut own = std::collections::BTreeSet::new();
    walk(&b, &mut |n, _, x| match n { 7 => { seen = true; graph(x, &mut o, 0) } 14 => { let (mut k, mut v) = (String::new(), String::new()); walk(x, &mut |n, _, x| { if n == 1 { k = s(x) } else if n == 2 { v = s(x) } Ok(()) })?; if k == "model_type" { o.kind = v } Ok(()) } 25 => walk(x, &mut |n, _, x| match n { 7 => node(x, &mut o, 0), 11 => attr(x, &mut o, 0), 10 => { own.insert(s(x)); Ok(()) } _ => Ok(()) }), _ => Ok(()) })?;
    anyhow::ensure!(seen, "graph"); o.domains.retain(|d| !own.contains(d)); Ok(o) // 中に自分で定義した部品は、ふつうの部品の組み合わせなので構わない
}
#[cfg(test)] mod t { use super::*;
    #[test] fn addresses() { let a = |u| address(u).map(|(a, b, c)| format!("{a} {b} {c}")); assert_eq!(a("https://huggingface.co/a/b").unwrap(), "a/b main "); assert_eq!(a("https://huggingface.co/a/b/blob/main/x/y.gguf?download=true").unwrap(), "a/b main x/y.gguf"); assert_eq!(a("a/b").unwrap(), "a/b main "); for u in ["https://evil.example/a/b", "https://huggingface.co.evil.example/a/b", "https://huggingface.co/a", "https://huggingface.co/../b", "ftp://huggingface.co/a/b"] { assert!(a(u).is_none(), "{u}") } }
    #[test] fn grouped() { let v = |x: &[&str]| sets(&x.iter().map(|n| (n.to_string(), 1)).collect::<Vec<_>>()); assert_eq!(v(&["README.md", "m.bin", "x.pkl", "tokens.txt"]).len(), 0); assert_eq!(v(&["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"])[0].len(), 4); let w = v(&["small-encoder.onnx", "small-encoder.int8.onnx", "small-decoder.onnx", "small-decoder.int8.onnx", "small-tokens.txt", "small-encoder.weights"]); assert_eq!(w.len(), 2, "{w:?}"); assert!(w[1].contains(&"small-encoder.weights".to_string()), "{w:?}") }
    fn f(n: u8, x: &[u8]) -> Vec<u8> { let mut v = if n < 16 { vec![n << 3 | 2] } else { vec![(n << 3 | 2) | 128, n >> 4] }; let mut k = x.len(); while k > 127 { v.push(k as u8 | 128); k >>= 7 } v.push(k as u8); v.extend(x); v }
    fn onx(domain: &str, out: Option<&str>) -> Vec<u8> { let mut g = f(1, &[f(4, b"Add"), f(7, domain.as_bytes())].concat()); if let Some(o) = out { g.extend(f(5, &f(13, &[f(1, b"location"), f(2, o.as_bytes())].concat()))) } [f(7, &g), { let mut m = f(1, b"model_type"); m.extend(f(2, b"sense_voice_ctc")); let mut v = vec![14 << 3 | 2, m.len() as u8]; v.extend(m); v }].concat() }
    #[test] fn forms() { let d = std::env::temp_dir().join(format!("pm{}", std::process::id())); std::fs::create_dir_all(&d).unwrap(); let k = |b: &[u8], n: &str, more: &[&str]| { std::fs::write(d.join(n), b).unwrap(); kind(&d, &[&[n], more].concat().iter().map(|n| File { name: n.to_string(), ..Default::default() }).collect::<Vec<_>>()).map_err(|e| format!("{e:#}")) };
        assert_eq!(k(&onx("", None), "a.onnx", &[]).unwrap(), "sense"); assert_eq!(k(&onx("", Some("a.data")), "a.onnx", &["a.data"]).unwrap(), "sense"); for (b, w) in [(onx("evil.ops", None), "evil"), (onx("", Some("../../etc/passwd")), "passwd"), (onx("", Some("/etc/passwd")), "passwd"), (onx("", Some("b.data")), "b.data"), (f(7, &f(1, &f(5, &f(22, &f(1, &f(13, &[f(1, b"location"), f(2, b"../x")].concat())))))), "../x"), (b"\x80\x02}q\x00.".to_vec(), ""), (onx("", None)[..9].to_vec(), "")] { let e = k(&b, "a.onnx", &[]).unwrap_err(); assert!(e.contains(w), "{e}") }
        let g = |arch: &str, len: u64| { let mut v = b"GGUF".to_vec(); v.extend(3u32.to_le_bytes()); v.extend(0u64.to_le_bytes()); v.extend(1u64.to_le_bytes()); v.extend(20u64.to_le_bytes()); v.extend(b"general.architecture"); v.extend(8u32.to_le_bytes()); v.extend(len.to_le_bytes()); v.extend(arch.as_bytes()); v }; assert_eq!(k(&g("llama", 5), "m.gguf", &[]).unwrap(), "chat"); assert_eq!(k(&g("haas", 4), "m.gguf", &[]).unwrap(), "haas"); for b in [g("llama", u64::MAX), g("llama", 1 << 40), b"PK\x03\x04not a model at all......".to_vec(), vec![]] { assert!(k(&b, "m.gguf", &[]).is_err()) } let _ = std::fs::remove_dir_all(&d); }
    #[test] fn closed() { if ADD { return } let d = std::env::temp_dir().join(format!("pc{}", std::process::id())); std::fs::create_dir_all(d.join("own/x")).unwrap(); let m = |id: &str, kind: &str| Model { id: id.into(), kind: kind.into(), files: vec![File::default()], ..Default::default() }; std::fs::write(book(&d), serde_json::to_vec(&[m("own/x", "chat"), m("own/y", "sense")]).unwrap()).unwrap();
        assert_eq!(pick(&d, "own/x", "").id, "plamo08"); assert_eq!(pick(&d, "own/y", "ja").id, "haas"); tidy_up(&d); assert!(d.join("own/x").exists() && book(&d).exists()); let _ = std::fs::remove_dir_all(&d); }
    #[test] fn recommended() { for l in crate::lang::speak() { let c = choices(Path::new("/none"), l.code); assert_eq!(c[0].id, best(l.code), "{}", l.code); assert!(c[0].langs.iter().any(|x| x == l.code), "{}", l.code) } assert_eq!(choices(Path::new("/none"), "")[0].id, "plamo08"); assert!(rec().flat_map(|m| m.files).all(|f| f.rev.len() == 40 && f.sum.len() == 64)) }
}
