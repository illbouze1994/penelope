//! 文の意味を数の列にする。
use anyhow::{Result, anyhow};
use half::f16;
use ndarray::Array2;
use ort::{ep, session::{Session, builder::GraphOptimizationLevel}, value::Tensor};
use std::{io::{Read, Write}, path::Path, sync::{Mutex, OnceLock}};
use tokenizers::Tokenizer;

/// モデルのフォルダの model.json。無ければ bge-m3 とみなす。
#[derive(serde::Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Conf {
    /// 数の置き場所（会のフォルダの中）。モデルごとに分ける
    pub vec: String,
    pub dim: usize,
    /// 探す文と、探される文の頭に付ける語
    pub query: String,
    pub passage: String,
    /// 意味の近さを、問いごとに平均0.4・幅0.08の点にそろえる（モデルごとに近さの幅が違うため）
    pub even: bool,
    /// 前後の文の意味をどれだけ混ぜるか。短い文でも話の流れで見つかるようにする
    pub near: f32,
    /// 語の一致の重み
    pub lex: f64,
}
impl Default for Conf {
    fn default() -> Self { Self { vec: "vec".into(), dim: 1024, query: String::new(), passage: String::new(), even: false, near: 0., lex: 0.15 } }
}
impl Conf {
    pub fn read(model: &Path) -> Result<Self> {
        let p = model.join("model.json");
        if p.exists() { Ok(serde_json::from_slice(&std::fs::read(p)?)?) } else { Ok(Self::default()) }
    }
}

pub struct Emb {
    tok: Tokenizer,
    s: Mutex<Session>,
    pub gpu: bool,
    pub conf: Conf,
    typ: bool,
    out: String,
}

/// ONNX Runtime を実行時に読む。順に、環境変数 ORT_DYLIB_PATH、実行ファイルと同じフォルダ。
/// 聞き取りの部品と同じファイルを使える。無ければエラーを返し、検索は語だけで動く。
fn env() -> Result<&'static ort::environment::Environment> {
    static E: OnceLock<std::result::Result<ort::environment::Environment, String>> = OnceLock::new();
    E.get_or_init(|| {
        let name = if cfg!(windows) { "onnxruntime.dll" } else { "libonnxruntime.so" };
        let p = std::env::var_os("ORT_DYLIB_PATH").map(std::path::PathBuf::from)
            .or_else(|| std::env::current_exe().ok().and_then(|x| x.parent().map(|d| d.join(name))).filter(|p| p.exists()))
            .unwrap_or_else(|| name.into());
        ort::init_from(&p).map_err(|x| format!("{}: {x}", p.display()))?.with_name("dokusho").build().map_err(|x| x.to_string())
    }).as_ref().map_err(|x| anyhow!("ONNX Runtime が読めない: {x}"))
}

fn e<T: std::fmt::Display>(x: T) -> anyhow::Error {
    anyhow!("{x}")
}

impl Emb {
    /// threads は計算に使うスレッド数。0なら任せる。gpu は使えれば速くなるだけで、無くても動く。
    pub fn open(model: &Path, threads: usize, gpu: bool) -> Result<Self> {
        let conf = Conf::read(model)?;
        let mut tok = Tokenizer::from_file(model.join("tokenizer.json")).map_err(e)?;
        tok.with_padding(None);
        tok.with_truncation(None).map_err(e)?;
        let f = model.join("model.onnx");
        let mut got = None;
        if gpu {
            let r = (|| -> Result<Session> {
                Session::builder(env()?).map_err(e)?
                    .with_memory_pattern(false).map_err(e)?
                    .with_execution_providers([ep::DirectML::default().build().error_on_failure()]).map_err(e)?
                    .commit_from_file(&f).map_err(e)
            })();
            match r {
                Ok(s) => got = Some(s),
                Err(x) => eprintln!("GPUが使えないのでCPUで計算します: {x}"),
            }
        }
        let gpu = got.is_some();
        let s = match got {
            Some(s) => s,
            None => {
                let mut b = Session::builder(env()?).map_err(e)?;
                if threads > 0 { b = b.with_intra_threads(threads).map_err(e)?; }
                // 待つ間に空回りしない（聞き取りと翻訳の邪魔をしない）
                b = b.with_intra_op_spinning(false).map_err(e)?;
                if conf.vec == "vec" { b = b.with_optimization_level(GraphOptimizationLevel::Level1).map_err(e)?; }
                b.commit_from_file(&f).map_err(e)?
            }
        };
        let typ = s.inputs().iter().any(|x| x.name() == "token_type_ids");
        let names: Vec<String> = s.outputs().iter().map(|x| x.name().to_string()).collect();
        let out = names.iter().find(|x| *x == "sentence_embedding").unwrap_or(&names[0]).clone();
        Ok(Self { tok, s: Mutex::new(s), gpu, conf, typ, out })
    }
    pub fn query(&self, t: &str) -> Result<Vec<f32>> { self.run(&[format!("{}{t}", self.conf.query)], |_| {}) }
    /// 本の文。進んだ数を知らせる。
    pub fn passages<S: AsRef<str>>(&self, t: &[S], step: impl FnMut(usize)) -> Result<Vec<f32>> {
        self.run(&t.iter().map(|x| format!("{}{}", self.conf.passage, x.as_ref())).collect::<Vec<_>>(), step)
    }

    /// 長さ1にそろえた数の列を、文の順に返す。
    fn run(&self, texts: &[String], mut step: impl FnMut(usize)) -> Result<Vec<f32>> {
        let dim = self.conf.dim;
        let enc: Vec<Vec<i64>> = self.tok.encode_batch(texts.to_vec(), true).map_err(e)?
            .iter().map(|x| {
                let mut v: Vec<i64> = x.get_ids().iter().map(|&i| i as i64).collect();
                if v.len() > 512 { v.truncate(511); v.push(2); }
                v
            }).collect();
        let mut out = vec![0f32; enc.len() * dim];
        let mut order: Vec<usize> = (0..enc.len()).collect();
        order.sort_by_key(|&i| enc[i].len());
        let mut i = 0;
        while i < order.len() {
            let mut bs = if self.gpu { 128 } else { 16 };
            while bs > 1 && bs * enc[order[(i + bs).min(order.len()) - 1]].len() > if self.gpu { 9000 } else { 2000 } { bs /= 2; }
            let ix = &order[i..(i + bs).min(order.len())];
            let l = enc[*ix.last().unwrap()].len();
            let l = if self.gpu { l.div_ceil(16) * 16 } else { l };
            let mut ids = Array2::<i64>::from_elem((ix.len(), l), 1);
            let mut m = Array2::<i64>::zeros((ix.len(), l));
            for (r, &j) in ix.iter().enumerate() {
                for (k, &t) in enc[j].iter().enumerate() { ids[[r, k]] = t; m[[r, k]] = 1; }
            }
            let mut inp = ort::inputs!["input_ids" => Tensor::from_array(ids).map_err(e)?, "attention_mask" => Tensor::from_array(m.clone()).map_err(e)?];
            if self.typ { inp.push(("token_type_ids".into(), Tensor::from_array(Array2::<i64>::zeros((ix.len(), l))).map_err(e)?.into())); }
            let mut s = self.s.lock().unwrap();
            let o = s.run(inp).map_err(e)?;
            let (sh, v) = o[self.out.as_str()].try_extract_tensor::<f32>().map_err(e)?;
            let per_token = sh.len() == 3;
            for (r, &j) in ix.iter().enumerate() {
                let d = &mut out[j * dim..(j + 1) * dim];
                if per_token {
                    for t in 0..enc[j].len() { for (d, a) in d.iter_mut().zip(&v[(r * l + t) * dim..]) { *d += a; } }
                } else { d.copy_from_slice(&v[r * dim..(r + 1) * dim]); }
                let n = d.iter().map(|a| a * a).sum::<f32>().sqrt();
                d.iter_mut().for_each(|x| *x /= n);
            }
            step((i + bs).min(order.len()));
            i += bs;
        }
        Ok(out)
    }
}

/// numpy の .npy（半精度、行の順）を読む。前に取り込んだデータをそのまま使うため。
pub fn read_npy(p: &Path) -> Result<Vec<f32>> {
    let mut b = vec![];
    std::fs::File::open(p)?.read_to_end(&mut b)?;
    if b.len() < 10 || &b[..6] != b"\x93NUMPY" { return Err(anyhow!("npyではない: {}", p.display())); }
    let h = if b[6] == 1 { 10 + u16::from_le_bytes([b[8], b[9]]) as usize } else { 12 + u32::from_le_bytes([b[8], b[9], b[10], b[11]]) as usize };
    let head = String::from_utf8_lossy(&b[10..h]).to_string();
    if !head.contains("'<f2'") || head.contains("'fortran_order': True") { return Err(anyhow!("半精度のnpyではない: {head}")); }
    Ok(b[h..].chunks_exact(2).map(|x| f16::from_le_bytes([x[0], x[1]]).to_f32()).collect())
}

/// 書きかけを読まれないよう、別の名前で書いてから入れ替える。
pub fn write_npy(p: &Path, v: &[f32], dim: usize) -> Result<()> {
    let mut h = format!("{{'descr': '<f2', 'fortran_order': False, 'shape': ({}, {dim}), }}", v.len() / dim);
    while (10 + h.len() + 1) % 64 != 0 { h.push(' '); }
    h.push('\n');
    let mut b = Vec::with_capacity(10 + h.len() + v.len() * 2);
    b.extend_from_slice(b"\x93NUMPY\x01\x00");
    b.extend_from_slice(&(h.len() as u16).to_le_bytes());
    b.extend_from_slice(h.as_bytes());
    for x in v { b.extend_from_slice(&f16::from_f32(*x).to_le_bytes()); }
    let t = p.with_extension("tmp");
    std::fs::File::create(&t)?.write_all(&b)?;
    std::fs::rename(t, p)?;
    Ok(())
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut s = [0f32; 16];
    let (ca, cb) = (a.chunks_exact(16), b.chunks_exact(16));
    for (x, y) in ca.zip(cb) { for i in 0..16 { s[i] += x[i] * y[i]; } }
    s.iter().sum()
}
