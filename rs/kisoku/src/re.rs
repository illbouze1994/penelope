//! 正規表現の小さな道具。同じ式は一度だけ組み立てて使い回す。
use fancy_regex::Regex;
pub type Captures<'t> = fancy_regex::Captures<'t, str>;
use std::{collections::HashMap, sync::{LazyLock, RwLock}};
static C: LazyLock<RwLock<HashMap<String, &'static Regex>>> = LazyLock::new(Default::default);
/// 組み立てられない式は、何にも当たらない式として扱う。式の中身は、画面にも記録にも出さない
pub fn re(p: &str) -> &'static Regex {
    if let Some(r) = C.read().unwrap_or_else(|e| e.into_inner()).get(p) { return r; }
    let r: &'static Regex = Box::leak(Box::new(Regex::new(p).unwrap_or_else(|_| Regex::new("$^").unwrap())));
    C.write().unwrap_or_else(|e| e.into_inner()).insert(p.into(), r); r
}
pub fn has(p: &str, t: &str) -> bool { re(p).is_match(t).unwrap_or(false) }
pub fn cap<'t>(p: &str, t: &'t str) -> Option<Captures<'t>> { re(p).captures(t).ok().flatten() }
pub fn caps<'t>(p: &str, t: &'t str) -> Vec<Captures<'t>> { re(p).captures_iter(t).flatten().collect() }
pub fn g<'t>(c: &Captures<'t>, i: usize) -> &'t str { c.get(i).map_or("", |m| m.as_str()) }
/// n=0 なら全部置き換える
pub fn subf(p: &str, t: &str, n: usize, f: impl Fn(&Captures) -> String) -> String { let mut o = String::new(); let mut at = 0; for (i, c) in re(p).captures_iter(t).flatten().enumerate() { if n > 0 && i >= n { break } let m = c.get(0).unwrap(); o += &t[at..m.start()]; o += &f(&c); at = m.end() } o + &t[at..] }
pub fn sub(p: &str, r: &str, t: &str) -> String { re(p).try_replacen(t, 0, r).map(|x| x.into_owned()).unwrap_or_else(|_| t.into()) }
pub fn cap1(s: &str) -> String { let mut c = s.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase()) }
pub fn up1(s: &str) -> String { let mut c = s.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) }
