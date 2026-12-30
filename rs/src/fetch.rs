//! 聞き取りと翻訳の部品を、公開元の Hugging Face から取ってくる。途中で切れても続きから始められる。
//! 取る前に、公開元の示す版、大きさ、照合値、安全検査の結果を確かめる。取った後は、中身の照合が済むまで本来の名前で置かない。
use crate::model::{self, File};
use anyhow::{Context, Result, anyhow, bail};
use dokusho::l;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, HashMap}, io::Read, path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Mutex, atomic::{AtomicU64, Ordering::SeqCst}}, time::Duration};
pub static ALL: AtomicU64 = AtomicU64::new(0); pub static GOT: AtomicU64 = AtomicU64::new(0);
#[cfg(test)] static SITE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
fn site() -> &'static str { #[cfg(test)] if let Some(s) = SITE.get() { return s } "https://huggingface.co" }
/// 転送されてよい先か。Hugging Face とその配信元だけ、HTTPS だけ
fn trusted(u: &str) -> bool { #[cfg(test)] if SITE.get().is_some_and(|s| u.starts_with(s)) { return true } u.strip_prefix("https://").and_then(|r| r.split(['/', '?', '#']).next()).is_some_and(|h| { let h = h.strip_suffix(":443").unwrap_or(h); h.chars().all(|c| c.is_ascii_alphanumeric() || "-.".contains(c)) && (h == "huggingface.co" || h.ends_with(".huggingface.co") || h.ends_with(".hf.co")) }) }
/// 転送は自分では追わせない。先を確かめてから、改めて頼む
fn curl() -> Command { let mut c = Command::new(if cfg!(windows) { "curl.exe" } else { "/usr/bin/curl" }); c.args(["-q", "-g", "-sS", "--proto", if cfg!(test) { "=http,https" } else { "=https" }, "--connect-timeout", "20"]).stdin(Stdio::null()).stderr(Stdio::null()); #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x08000000); } c }
fn offline() -> anyhow::Error { anyhow!("{}", l("部品をダウンロードできませんでした。インターネットにつながっているか、空きが2GB以上あるかを確かめて、もう一度押してください。続きから始めます。", "The download did not work. Check that you are online and have at least 2 GB free, then try again. It will continue where it stopped.")) }
fn json(path: &str, body: Option<String>) -> Result<serde_json::Value> { let mut r = once(path, &body); for i in 0..3 { if r.is_ok() || r.as_ref().is_err_and(|e| e.to_string() != offline().to_string()) { break } std::thread::sleep(Duration::from_secs(if cfg!(test) { 0 } else { 2 << i })); r = once(path, &body) } r }
fn once(path: &str, body: &Option<String>) -> Result<serde_json::Value> { let mut c = curl(); c.args(["--max-time", "60", "--max-filesize", "50000000", "-w", "\n%{http_code}"]); if let Some(b) = body { c.args(["-H", "Content-Type: application/json", "-d", b]); } let o = c.arg(format!("{}{path}", site())).output()?; let t = String::from_utf8_lossy(&o.stdout); let (t, code) = t.rsplit_once('\n').unwrap_or(("", "")); match code { "200" => Ok(serde_json::from_str(t)?), "401" | "403" | "404" => bail!("{}", l("そのモデルは見つからないか、ログインが要ります", "That model was not found, or it needs a login")), c => { eprintln!("公開元に尋ねられません: {path} {c} {}", o.status); Err(offline()) } } }
/// 置き場の中身を、いまの版に固定して調べる
pub fn files(repo: &str, rev: &str) -> Result<(String, Vec<File>)> {
    let j = json(&format!("/api/models/{repo}/revision/{rev}?blobs=true"), None)?; let rev = j["sha"].as_str().filter(|r| r.len() == 40 && r.chars().all(|c| c.is_ascii_hexdigit())).context(l("版が分かりません", "The version is unknown"))?.to_string(); if j["gated"].as_bool() != Some(false) && !j["gated"].is_null() { bail!("{}", l("このモデルは、Hugging Face にログインして同意しないと取れません。自分で取ったファイルを足してください", "This model can only be downloaded after logging in to Hugging Face and agreeing to its terms. Download it yourself and add the file")) }
    let v = j["siblings"].as_array().into_iter().flatten().filter_map(|s| Some(File { name: String::new(), repo: repo.into(), rev: rev.clone(), path: s["rfilename"].as_str()?.into(), size: s["size"].as_u64()?, sum: match s["lfs"]["sha256"].as_str() { Some(h) => h.into(), None => format!("git:{}", s["blobId"].as_str()?) } })).collect(); Ok((rev, v))
}
/// 公開元の示すものが控えと合い、安全検査で危険と出ていないかを見る。検査の結果がまだ無いものの名前を返す
pub fn inspect(f: &[File]) -> Result<Vec<String>> {
    let mut by: BTreeMap<(&str, &str), Vec<&File>> = BTreeMap::new(); for x in f { by.entry((&x.repo, &x.rev)).or_default().push(x) } let mut wait = vec![];
    for ((repo, rev), v) in by {
        let j = json(&format!("/api/models/{repo}/paths-info/{rev}"), Some(serde_json::json!({"paths": v.iter().map(|x| &x.path).collect::<Vec<_>>(), "expand": true}).to_string()))?;
        for x in v {
            let i = j.as_array().into_iter().flatten().find(|i| i["path"] == x.path.as_str()).with_context(|| changed(x))?; let sum = i["lfs"]["oid"].as_str().map_or_else(|| format!("git:{}", i["oid"].as_str().unwrap_or("")), String::from); if sum != x.sum || i["size"] != x.size { bail!(changed(x)) }
            match i["securityFileStatus"]["status"].as_str().unwrap_or("") { s @ ("unsafe" | "suspicious") => bail!("{}: {} ({s})", l("Hugging Face の安全検査で危険と出ているので、取りません", "Hugging Face's security scan reports this file as dangerous, so it was not downloaded"), x.path), "safe" | "innocuous" | "caution" => {} _ => wait.push(x.path.clone()) }
        }
    } Ok(wait)
}
fn changed(x: &File) -> String { format!("{}: {}/{}", l("公開元のファイルが、アプリの控えと違います。書き換えられた疑いがあるので、取りません", "The publisher's file differs from what Penelope expects. It may have been altered, so it was not downloaded"), x.repo, x.path) }
/// 公開元に場所を尋ね、版と照合値と転送先を確かめて、実際に取る場所を返す
fn place_of(x: &File) -> Result<String> {
    let mut u = format!("{}/{}/resolve/{}/{}", site(), x.repo, x.rev, x.path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>()); let mut known = false;
    for _ in 0..5 {
        let o = curl().args(["-I", "--max-time", "60"]).arg(&u).output()?; let t = String::from_utf8_lossy(&o.stdout); let t = t.trim_end().rsplit("\r\n\r\n").next().unwrap_or(""); let code = t.split_whitespace().nth(1).unwrap_or(""); let h: HashMap<String, &str> = t.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.to_lowercase(), v.trim())).collect(); if code.is_empty() || code.starts_with('5') || code == "429" { eprintln!("配信元につながりません: {} {code} {}", x.path, o.status); return Err(offline()) }
        if h.get("x-repo-commit").is_some_and(|r| *r != x.rev) { bail!(changed(x)) } if let Some(e) = h.get("x-linked-etag") { known = true; if e.trim_matches('"') != x.sum.trim_start_matches("git:") || h.get("x-linked-size").is_some_and(|n| *n != x.size.to_string()) { bail!(changed(x)) } }
        match (code, h.get("location")) { ("200", _) if known => return Ok(u), ("301" | "302" | "303" | "307" | "308", Some(to)) => { let to = if to.starts_with('/') && !to.starts_with("//") { format!("{}{to}", site()) } else { to.to_string() }; if !trusted(&to) { bail!("{}: {}", l("決めた配信元ではない所へ転送されたので、取りません", "The download was redirected to an unexpected site, so it was stopped"), to.split(['?', '#']).next().unwrap_or("").chars().take(120).collect::<String>()) } if !to.starts_with(site()) { return if known { Ok(to) } else { Err(anyhow!(changed(x))) } } u = to } _ => bail!(changed(x)) }
    } bail!(changed(x))
}
fn hex(b: impl AsRef<[u8]>) -> String { b.as_ref().iter().map(|x| format!("{x:02x}")).collect() }
fn read(p: &Path, mut f: impl FnMut(&[u8])) -> Result<()> { let mut r = std::fs::File::open(p)?; let mut b = vec![0u8; 1 << 20]; loop { let k = r.read(&mut b)?; if k == 0 { return Ok(()) } f(&b[..k]) } }
pub fn sha(p: &Path) -> Result<String> { let mut h = Sha256::new(); read(p, |b| h.update(b))?; Ok(hex(h.finalize())) }
fn same(p: &Path, x: &File) -> Result<bool> { Ok(match x.sum.strip_prefix("git:") { None => sha(p)? == x.sum, Some(g) => { let mut h = Sha1::new(); h.update(format!("blob {}\0", x.size)); read(p, |b| h.update(b))?; hex(h.finalize()) == g } }) }
fn size(p: &Path) -> u64 { std::fs::metadata(p).map_or(0, |m| m.len()) }
/// 前に照合したときの控え。大きさと書き換えた時刻が同じなら、起動のたびに全部を読み直さない
type Seen = BTreeMap<String, (u64, u64, String)>; static LOCK: Mutex<()> = Mutex::new(());
fn stamp(p: &Path, x: &File) -> (u64, u64, String) { (size(p), std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_nanos() as u64), x.sum.clone()) }
fn note(d: &Path, x: &File) { let _g = LOCK.lock(); let f = d.join("checked.json"); let mut m: Seen = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(); m.insert(x.name.clone(), stamp(&d.join(&x.name), x)); let _ = crate::log::write(&f, &serde_json::to_string(&m).unwrap()); }
/// 置いてあるファイルが、控えのとおりか。違えば消して、取り直させる
fn good(d: &Path, x: &File) -> Result<bool> {
    let p = d.join(&x.name); if !p.exists() { return Ok(false) } let m: Seen = std::fs::read(d.join("checked.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(); if size(&p) == x.size && m.get(&x.name) == Some(&stamp(&p, x)) { return Ok(true) }
    if size(&p) == x.size && same(&p, x)? { note(d, x); return Ok(true) } eprintln!("中身が控えと違うので消します: {}", x.name); std::fs::remove_file(&p)?; Ok(false)
}
/// 部品を置く場所。アプリに全部入っていればそこを使い、入っていなければ書き込める場所を使う
pub fn place(here: &Path, home: &Path) -> PathBuf { let a = here.join("models"); if a.join("plamo08.gguf").exists() { a } else { home.join("models") } }
/// まだ足りない大きさ（MB）
pub fn short(d: &Path, s: &crate::start::Set) -> u64 { model::need(d, s).iter().flat_map(|m| &m.files).filter(|f| size(&d.join(&f.name)) != f.size).map(|f| f.size).sum::<u64>() / 1_000_000 }
/// 足りない部品をそろえる。小さいものはアプリに入っているので写すだけ
pub fn get(from: &Path, to: &Path, s: &crate::start::Set) -> Result<()> {
    if from != to { for f in ["vad.onnx", "sense/tokens.txt", "parakeet/tokens.txt", "parakeet3/tokens.txt", "e5/model.json"] { let (a, b) = (from.join(f), to.join(f)); if a.exists() && !b.exists() { std::fs::create_dir_all(b.parent().unwrap())?; std::fs::copy(a, b)?; } } }
    let v: Vec<File> = model::need(to, s).into_iter().flat_map(|m| m.files).collect(); let r = all(to, &v); ALL.store(0, SeqCst); r
}
/// 確かめながら取る。もう正しいものが置いてあれば取らない
pub fn all(d: &Path, files: &[File]) -> Result<()> {
    let mut need = vec![]; for f in files { if !good(d, f)? { need.push(f) } } if need.is_empty() { return Ok(()) } if let Some(f) = need.iter().find(|f| f.repo.is_empty()) { bail!("{}: {}", l("足したモデルのファイルが無いか、中身が変わっています。設定で、おすすめに戻すか、入れ直してください", "A file of the model you added is missing or has changed. Go back to the recommended model in Settings, or add it again"), f.name) }
    ALL.store(need.iter().map(|f| f.size).sum(), SeqCst); GOT.store(0, SeqCst); let mut base = 0; // おすすめは中身を控えてあるので、検査の結果を聞けないときも、版と照合値の確かめだけで進める
    let wait = match inspect(&need.iter().map(|f| (*f).clone()).collect::<Vec<_>>()) { Err(e) if e.to_string() == offline().to_string() && need.iter().all(|f| !f.name.starts_with("own/")) => vec!["?".into()], r => r? }; if !wait.is_empty() { eprintln!("安全検査がまだ済んでいません: {wait:?}") }
    for x in need {
        let f = d.join(&x.name); let t = d.join(format!("{}.part", x.name)); std::fs::create_dir_all(f.parent().unwrap())?; let mut bad = 0; eprintln!("部品を取ります: {}", x.name);
        while size(&t) != x.size || x.size == 0 {
            if size(&t) > x.size { std::fs::remove_file(&t)? } let was = size(&t); let at = match place_of(x) { Ok(u) => u, Err(e) if e.to_string() == offline().to_string() && bad < 2 => { bad += 1; std::thread::sleep(Duration::from_secs(3)); continue } Err(e) => return Err(e) };
            let mut p = curl().args(["-f", "--speed-limit", "1000", "--speed-time", "60", "-C", &was.to_string()]).arg(at).stdout(Stdio::piped()).spawn().context(l("ダウンロードを始められません", "Cannot start the download"))?; // 受け取るのはこちら側なので、アプリを閉じれば取る側も止まる
            let mut i = p.stdout.take().unwrap(); let mut o = std::fs::OpenOptions::new().create(true).append(true).open(&t)?; let mut b = vec![0u8; 1 << 18]; let mut at = was; loop { let k = i.read(&mut b)?; if k == 0 { break } at += k as u64; if at > x.size { break } std::io::Write::write_all(&mut o, &b[..k]).context(l("空きが足りないか、書き込めません", "The disk is full or cannot be written to"))?; GOT.store(base + at, SeqCst) } if at > x.size { let _ = p.kill(); let _ = p.wait(); drop(o); std::fs::remove_file(&t)?; bail!(changed(x)) } let r = p.wait()?; if x.size == 0 { break }
            if size(&t) != x.size { eprintln!("途中で切れました: {} {}/{} ({r})", x.name, size(&t), x.size); bad = if size(&t) > was { 0 } else { bad + 1 }; if bad >= 3 { return Err(offline()) } std::thread::sleep(Duration::from_secs(3)) }
        }
        if !same(&t, x)? { std::fs::remove_file(&t)?; bail!("{}: {}", l("ダウンロードした中身が照合値と違うので、消しました。壊れているか、書き換えられています。もう一度試してください", "The downloaded file did not match its checksum, so it was deleted. It is damaged or was altered. Please try again"), x.path) }
        std::fs::rename(&t, &f)?; note(d, x); base += x.size; GOT.store(base, SeqCst);
    } Ok(())
}
#[cfg(test)] mod t { use super::*; use std::io::{BufRead, BufReader, Write};
    #[test] fn hosts() { for u in ["https://us.aws.cdn.hf.co/a?b", "https://huggingface.co/x", "https://cdn-lfs-us-1.hf.co:443/x"] { assert!(trusted(u), "{u}") } for u in ["http://huggingface.co/x", "https://hf.co.evil.example/x", "https://evilhf.co/x", "https://huggingface.co@evil.example/x", "https://evil.example/huggingface.co", "https://huggingface.co:8443/x", "file:///etc/passwd", "//evil.example/"] { assert!(!trusted(u), "{u}") } }
    /// 作り物の公開元。ふるまいを置き場の名前で変え、どの場合も止まることを確かめる
    #[test] fn attacks() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let me = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port()); SITE.set(me.clone()).unwrap(); let body = b"good model bytes".to_vec(); let sum = hex(Sha256::digest(&body)); const R: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"; let (b2, s2) = (body.clone(), sum.clone());
        std::thread::spawn(move || for c in l.incoming().flatten() { let (body, sum, me) = (b2.clone(), s2.clone(), me.clone()); std::thread::spawn(move || {
            let mut c = c; let mut r = BufReader::new(c.try_clone().unwrap()); let mut q = String::new(); r.read_line(&mut q).unwrap(); let (mut n, mut from) = (0, 0usize); loop { let mut h = String::new(); r.read_line(&mut h).unwrap(); let h = h.trim().to_lowercase(); if h.is_empty() { break } if let Some(v) = h.strip_prefix("content-length: ") { n = v.parse().unwrap() } if let Some(v) = h.strip_prefix("range: bytes=") { from = v.trim_end_matches('-').parse().unwrap() } } let mut b = vec![0; n]; r.read_exact(&mut b).unwrap();
            let k = |s: &str| q.contains(&format!("/x/{s}/")); let p = q.split(' ').nth(1).unwrap().to_string(); let mut o = |code: &str, h: String, b: &[u8]| { let _ = c.write_all(format!("HTTP/1.1 {code}\r\nConnection: close\r\nContent-Length: {}\r\n{h}\r\n", b.len()).as_bytes()); if !q.starts_with("HEAD") { let _ = c.write_all(b); } };
            if p.starts_with("/api/") { let st = if k("virus") { "unsafe" } else if k("odd") { "suspicious" } else if k("new") { "queued" } else { "safe" }; let s = if k("swapped") { "0".repeat(64) } else { sum }; o("200 OK", String::new(), serde_json::json!([{"path": "m.gguf", "size": body.len(), "lfs": {"oid": s}, "securityFileStatus": {"status": st}}]).to_string().as_bytes()) }
            else if p.starts_with("/cdn/") { let b = if k("tamper") { b"evil model bytes".to_vec() } else if k("long") { [body, vec![0; 99]].concat() } else { body }; o(if from > 0 { "206 Partial Content" } else { "200 OK" }, format!("Content-Range: bytes {from}-{}/{}\r\n", b.len() - 1, b.len()), &b[from.min(b.len())..]) }
            else { let to = if k("hijack") { "http://localhost:1/m.gguf".into() } else { format!("{me}/cdn{}", p) }; let to = if k("deep") { format!("https://evil.example/{to}") } else { to }; o("302 Found", format!("Location: {to}\r\nX-Repo-Commit: {}\r\nX-Linked-Size: {}\r\nX-Linked-ETag: \"{}\"\r\n", if k("version") { "b".repeat(40) } else { R.into() }, body.len(), if k("header") { "1".repeat(64) } else { sum }), b"") }
        }); });
        let d = std::env::temp_dir().join(format!("pf{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let x = |r: &str| File { name: format!("{r}.gguf"), repo: format!("x/{r}"), rev: R.into(), path: "m.gguf".into(), size: 16, sum: sum.clone() };
        // cdn の側は、置き場の名前を場所から読む
        all(&d, &[x("ok")]).unwrap(); assert_eq!(std::fs::read(d.join("ok.gguf")).unwrap(), body); assert_eq!(inspect(&[x("new")]).unwrap(), ["m.gguf"]);
        for r in ["virus", "odd", "swapped", "version", "header", "hijack", "deep", "tamper", "long"] { let e = all(&d, &[x(r)]).unwrap_err(); println!("{r}: {e:#}"); assert!(!d.join(format!("{r}.gguf")).exists() && (!d.join(format!("{r}.gguf.part")).exists()), "{r}"); assert_ne!(e.to_string(), offline().to_string(), "{r}") }
        // 途中まで取れていれば続きから。置いた後に書き換えられたら、気づいて取り直す
        std::fs::write(d.join("ok2.gguf.part"), &body[..5]).unwrap(); all(&d, &[x("ok2")]).unwrap(); assert_eq!(std::fs::read(d.join("ok2.gguf")).unwrap(), body); std::thread::sleep(Duration::from_millis(20)); std::fs::write(d.join("ok.gguf"), b"evil model bytes").unwrap(); all(&d, &[x("ok")]).unwrap(); assert_eq!(std::fs::read(d.join("ok.gguf")).unwrap(), body);
        let mut own = x("ok"); own.repo.clear(); std::thread::sleep(Duration::from_millis(20)); std::fs::write(d.join("ok.gguf"), b"evil model bytes").unwrap(); assert!(all(&d, &[own]).is_err()); let _ = std::fs::remove_dir_all(&d);
    }
}
