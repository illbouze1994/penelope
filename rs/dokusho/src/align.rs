//! 原書と翻訳の文を対応させる。段落どうしの意味のつながりも求める。
use crate::emb::{dot, read_npy};
use anyhow::Result;
use rayon::prelude::*;
use regex::Regex;
use rusqlite::{Connection, params};
use std::{collections::HashMap, path::Path};

const MOVES: [(usize, usize); 8] = [(1, 1), (1, 2), (2, 1), (1, 3), (3, 1), (2, 2), (1, 0), (0, 1)];
/// 原文の始まりと終わり、訳文の始まりと終わり、近さ
pub type Bead = (usize, usize, usize, usize, f64);

/// 文の数の列。dim 個ずつ並ぶ。
#[derive(Clone, Copy)]
struct M<'a> { v: &'a [f32], dim: usize }
impl<'a> M<'a> {
    fn n(&self) -> usize { self.v.len() / self.dim }
    fn row(&self, i: usize) -> &'a [f32] { &self.v[i * self.dim..(i + 1) * self.dim] }
    fn cut(&self, a: usize, b: usize) -> M<'a> { M { v: &self.v[a * self.dim..b * self.dim], dim: self.dim } }
}
fn unit(v: &mut [f32]) { let n = v.iter().map(|x| x * x).sum::<f32>().sqrt() + 1e-9; v.iter_mut().for_each(|x| *x /= n); }

/// 長いときは8文ずつの塊で大まかに合わせ、その近くだけを1文ずつ調べる。
fn align2(a: M, b: M, la: &[f32], lb: &[f32], whole: bool) -> Vec<Bead> {
    let (n, m, k) = (a.n(), b.n(), 8usize);
    if n * m < 40000 { return dp(a, b, la, lb, None); }
    let f = |x: M, l: &[f32]| -> Vec<f32> {
        let mut o = vec![0f32; x.n().div_ceil(k) * x.dim];
        o.par_chunks_mut(x.dim).enumerate().for_each(|(i, d)| {
            for j in i * k..((i + 1) * k).min(x.n()) { for (d, v) in d.iter_mut().zip(x.row(j)) { *d += v * l[j]; } }
            unit(d);
        });
        o
    };
    let (x, y) = (f(a, la), f(b, lb));
    let (x, y) = (M { v: &x, dim: a.dim }, M { v: &y, dim: a.dim });
    let (p, q) = (x.n(), y.n());
    let mut s: Vec<Vec<f64>> = (0..p).into_par_iter().map(|i| (0..q).map(|j| dot(x.row(i), y.row(j)) as f64).collect()).collect();
    let rm: Vec<f64> = s.iter().map(|r| r.iter().sum::<f64>() / q as f64).collect();
    let cm: Vec<f64> = (0..q).map(|j| s.iter().map(|r| r[j]).sum::<f64>() / p as f64).collect();
    let all = rm.iter().sum::<f64>() / p as f64;
    for (r, rm) in s.iter_mut().zip(&rm) { for (v, cm) in r.iter_mut().zip(&cm) { *v = *v - rm - cm + all - 0.06; } }
    let mut t = vec![0f64; q + 1];
    let mut d = vec![vec![0u8; q + 1]; p + 1];
    for i in 1..=p {
        let mut row = vec![0f64; q + 1];
        for j in 1..=q {
            let (u, v) = (t[j - 1] + s[i - 1][j - 1], t[j]);
            let best = if u > v { d[i][j] = 1; u } else { d[i][j] = 2; v };
            row[j] = if row[j - 1] > best + 1e-12 { d[i][j] = 3; row[j - 1] } else { best };
        }
        t = row;
    }
    let (mut i, mut j, mut pts) = (p, q, vec![]);
    while i > 0 && j > 0 { match d[i][j] { 1 => { pts.push((i as i64 - 1, j as i64 - 1)); i -= 1; j -= 1; } 2 => i -= 1, _ => j -= 1 } }
    pts.reverse();
    // 続いて合っている所だけを使う
    let good: Vec<(i64, i64)> = pts.iter().enumerate().filter(|(q, p)| pts[q.saturating_sub(4)..(q + 5).min(pts.len())].iter().filter(|r| ((r.1 - r.0) - (p.1 - p.0)).abs() <= 4).count() >= 6).map(|x| *x.1).collect();
    if good.len() < 3 { return vec![]; }
    let kf = k as f64;
    let mut xs: Vec<f64> = good.iter().map(|p| p.0 as f64 * kf + kf / 2.).collect();
    let mut ys: Vec<f64> = good.iter().map(|p| p.1 as f64 * kf + kf / 2.).collect();
    let lohi = |v: &[f64], n: usize| ((v[0] - 2. * kf).max(0.) as usize, ((v[v.len() - 1] + 2. * kf) as usize).min(n));
    let ((mut i0, mut i1), (mut j0, mut j1)) = (lohi(&xs, n), lohi(&ys, m));
    if whole { (i0, i1, j0, j1) = (0, n, 0, m); xs.insert(0, 0.); xs.push(n as f64); ys.insert(0, 0.); ys.push(m as f64); }   // 同じ節どうしなら端まで対応する
    let c: Vec<f64> = (i0..=i1).map(|i| {
        let x = i as f64; let k = xs.partition_point(|v| *v <= x);
        let y = if k == 0 { ys[0] } else if k == xs.len() { ys[k - 1] } else { ys[k - 1] + (ys[k] - ys[k - 1]) * (x - xs[k - 1]) / (xs[k] - xs[k - 1]) };
        y - j0 as f64
    }).collect();
    dp(a.cut(i0, i1), b.cut(j0, j1), &la[i0..i1], &lb[j0..j1], Some(&c)).into_iter().map(|(p, q, r, t, z)| (p + i0, q + i0, r + j0, t + j0, z)).collect()
}

/// 意味の近さと順番で文を対応づける。計算するのは順番から見て近い帯の中だけ。
fn dp(a: M, b: M, la: &[f32], lb: &[f32], center: Option<&[f64]>) -> Vec<Bead> {
    let (n, m, dim) = (a.n(), b.n(), a.dim);
    if n == 0 || m == 0 { return vec![]; }
    let mean = |x: M| { let mut o = vec![0f64; dim]; for i in 0..x.n() { for (o, v) in o.iter_mut().zip(x.row(i)) { *o += *v as f64; } } let n = x.n() as f64; o.iter_mut().for_each(|v| *v /= n); o };
    let base: f64 = mean(a).iter().zip(&mean(b)).map(|(x, y)| x * y).sum();
    let ce = |i: usize| center.map_or(i as f64 * m as f64 / n as f64, |c| c[i]);
    let w = if center.is_some() { 26. } else { 24. + 0.12 * m as f64 };
    let cl = |x: f64| (x.trunc().max(0.) as usize).min(m);
    let mut lo: Vec<usize> = (0..=n).map(|i| cl(ce(i) - w)).collect(); lo[0] = 0;
    let mut hi: Vec<usize> = (0..=n).map(|i| cl(ce(i) + w)).collect(); hi[n] = m;
    for (h, l) in hi.iter_mut().zip(&lo) { *h = (*h).max(*l); }
    // k文ずつまとめた意味
    let join = |x: M, l: &[f32], k: usize| -> Vec<f32> {
        if x.n() < k { return vec![]; }
        let mut o = vec![0f32; (x.n() - k + 1) * dim];
        o.par_chunks_mut(dim).enumerate().for_each(|(i, d)| { for j in i..i + k { for (d, v) in d.iter_mut().zip(x.row(j)) { *d += v * l[j]; } } unit(d); });
        o
    };
    let (ja, jb): (Vec<_>, Vec<_>) = ((1..=3).map(|k| join(a, la, k)).collect(), (1..=3).map(|k| join(b, lb, k)).collect());
    let sims: Vec<Vec<Vec<f32>>> = MOVES[..6].iter().map(|&(p, q)| {
        let (x, y) = (M { v: &ja[p - 1], dim }, M { v: &jb[q - 1], dim });
        let s = (p + q) as f64;
        (0..x.n()).into_par_iter().map(|i| (lo[i]..(hi[i] + 1).min(y.n())).map(|j| ((dot(x.row(i), y.row(j)) as f64 - base - 0.06) * s / 2. - 0.02 * (s - 2.)) as f32).collect()).collect()
    }).collect();
    let mut t: Vec<Vec<f64>> = (0..=n).map(|i| vec![-1e9; hi[i] - lo[i] + 1]).collect();
    let mut kk: Vec<Vec<i8>> = (0..=n).map(|i| vec![-1; hi[i] - lo[i] + 1]).collect();
    t[0][0] = 0.;
    for i in 0..=n { for j in lo[i]..=hi[i] {
        let (mut best, mut bk) = (t[i][j - lo[i]], kk[i][j - lo[i]]);
        for (k, &(p, q)) in MOVES.iter().enumerate() {
            if i < p || j < q { continue; }
            let (i2, j2) = (i - p, j - q);
            if j2 < lo[i2] || j2 > hi[i2] { continue; }
            let u = t[i2][j2 - lo[i2]];
            if u < -1e8 { continue; }
            let v = u + if p > 0 && q > 0 { match sims[k][i2].get(j2 - lo[i2]) { Some(s) => *s as f64, None => continue } } else { -0.01 };
            if v > best { best = v; bk = k as i8; }
        }
        t[i][j - lo[i]] = best; kk[i][j - lo[i]] = bk;
    } }
    let (mut i, mut j, mut out) = (n, m, vec![]);
    while i > 0 || j > 0 {
        let k = kk[i][j - lo[i]];
        if k < 0 { break; }
        let (p, q) = MOVES[k as usize];
        i -= p; j -= q;
        if p > 0 && q > 0 { out.push((i, i + p - 1, j, j + q - 1, sims[k as usize][i][j - lo[i]] as f64 * 2. / (p + q) as f64 + base + 0.06)); }
    }
    out.reverse();
    out
}

pub fn align(c: &Connection, vec: &Path, dim: usize, src: &str, tr: &str) -> Result<usize> {
    let mut g: Vec<(Vec<f32>, Vec<(String, Vec<(i64, f32)>)>)> = vec![];
    for x in [src, tr] {
        let mut d: Vec<(String, Vec<(i64, f32)>)> = vec![];
        let mut at: HashMap<String, usize> = HashMap::new();
        for r in c.prepare("select s.n,p.sec,length(s.text) from sents s join paras p on p.src=s.src and p.n=s.para where s.src=? order by s.n")?.query_map([x], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get::<_, i64>(2)?)))? {
            let (n, s, l) = r?;
            let i = *at.entry(s.clone()).or_insert_with(|| { d.push((s, vec![])); d.len() - 1 });
            d[i].1.push((n, l as f32));
        }
        g.push((read_npy(&vec.join(format!("{x}.npy")))?, d));
    }
    let (b, a) = (g.pop().unwrap(), g.pop().unwrap());
    let get = |d: &Vec<(String, Vec<(i64, f32)>)>, k: &str| d.iter().find(|x| x.0 == k).map(|x| x.1.clone());
    let all = |d: &Vec<(String, Vec<(i64, f32)>)>| { let mut v: Vec<(i64, f32)> = d.iter().filter(|x| x.0 != "index").flat_map(|x| x.1.iter().copied()).collect(); v.sort_by_key(|x| x.0); v };
    let mut jobs: Vec<(Vec<(i64, f32)>, Vec<(i64, f32)>, bool)> = a.1.iter().filter(|(k, _)| !k.is_empty() && k != "front" && k != "index").filter_map(|(k, v)| Some((v.clone(), get(&b.1, k)?, true))).collect();
    if jobs.is_empty() { jobs.push((all(&a.1), all(&b.1), false)); }
    let pick = |v: &[f32], ix: &[(i64, f32)]| -> Vec<f32> { ix.iter().flat_map(|(n, _)| v[*n as usize * dim..(*n as usize + 1) * dim].iter().copied()).collect() };
    let out: Vec<(i64, i64, i64, i64, f64)> = jobs.par_iter().flat_map_iter(|(x, y, whole)| {
        let (va, vb) = (pick(&a.0, x), pick(&b.0, y));
        let (la, lb): (Vec<f32>, Vec<f32>) = (x.iter().map(|x| x.1).collect(), y.iter().map(|x| x.1).collect());
        align2(M { v: &va, dim }, M { v: &vb, dim }, &la, &lb, *whole).into_iter().map(|(p, q, r, s, z)| (x[p].0, x[q].0, y[r].0, y[s].0, z)).collect::<Vec<_>>()
    }).collect();
    let t = c.unchecked_transaction()?;
    t.execute("delete from align where src=? and tr=?", [src, tr])?;
    { let mut q = t.prepare("insert into align values(?,?,?,?,?,?,?)")?; for (a, b, x, y, z) in &out { q.execute(params![src, a, b, tr, x, y, z])?; } }
    t.commit()?;
    Ok(out.len())
}

/// 段落どうしの意味のつながり。同じ節の中は除き、離れた箇所と別の資料から選ぶ。翻訳は原書側に任せる。
pub fn related(c: &Connection, vec: &Path, dim: usize, k: usize) -> Result<()> {
    let skip = Regex::new("front|index|notes")?;
    let (mut v, mut meta): (Vec<f32>, Vec<(String, i64, String)>) = (vec![], vec![]);
    let ids: Vec<String> = c.prepare("select id from sources where translation_of is null")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    for id in ids {
        let Ok(e) = read_npy(&vec.join(format!("{id}.npy"))) else { continue };
        for r in c.prepare("select s.n,s.para,p.sec,length(p.text) from sents s join paras p on p.src=s.src and p.n=s.para where s.src=? order by s.n")?.query_map([&id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default(), r.get::<_, i64>(3)?)))? {
            let (n, pa, sec, l) = r?;
            let Some(x) = e.get(n as usize * dim..(n as usize + 1) * dim) else { continue };
            if l <= 200 || skip.is_match(&sec) { continue; }
            if meta.last().is_none_or(|m| m.0 != id || m.1 != pa) { meta.push((id.clone(), pa, sec)); v.resize(v.len() + dim, 0.); }
            let o = v.len() - dim;
            for (d, x) in v[o..].iter_mut().zip(x) { *d += x; }
        }
    }
    if meta.is_empty() { return Ok(()); }
    v.par_chunks_mut(dim).for_each(unit);
    let mut mean = vec![0f32; dim];
    for r in v.chunks(dim) { for (m, x) in mean.iter_mut().zip(r) { *m += x / meta.len() as f32; } }
    v.par_chunks_mut(dim).for_each(|r| { for (x, m) in r.iter_mut().zip(&mean) { *x -= m; } unit(r); });
    let out: Vec<(usize, usize, f32)> = (0..meta.len()).into_par_iter().flat_map_iter(|i| {
        let a = &v[i * dim..(i + 1) * dim]; let (s, pa, sec) = &meta[i];
        let mut t: Vec<(f32, usize)> = (0..meta.len()).filter(|&j| { let (s2, p2, c2) = &meta[j]; !(s == s2 && (sec == c2 && !sec.is_empty() || (pa - p2).abs() < 5)) }).map(|j| (dot(a, &v[j * dim..(j + 1) * dim]), j)).collect();
        let q = k.min(t.len());
        if q > 0 && t.len() > q { t.select_nth_unstable_by(q - 1, |x, y| y.0.total_cmp(&x.0)); }
        t.truncate(q); t.sort_by(|x, y| y.0.total_cmp(&x.0));
        t.into_iter().map(move |(s, j)| (i, j, s)).collect::<Vec<_>>()
    }).collect();
    let t = c.unchecked_transaction()?;
    t.execute("delete from related", [])?;
    { let mut q = t.prepare("insert into related values(?,?,?,?,?)")?; for (i, j, s) in out { q.execute(params![meta[i].0, meta[i].1, meta[j].0, meta[j].1, s as f64])?; } }
    t.commit()?;
    Ok(())
}

