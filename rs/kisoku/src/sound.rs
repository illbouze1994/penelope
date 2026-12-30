//! 二つの語が、どれくらい似た音か。言語ごとに、おおよその音の文字列に直して比べる
use std::{collections::HashMap, sync::LazyLock};
type Read = HashMap<char, Vec<&'static str>>;
static ON: LazyLock<Read> = LazyLock::new(|| read(&[include_str!("../data/kanji_on.txt")]));
static JA: LazyLock<Read> = LazyLock::new(|| read(&[include_str!("../data/kanji_on.txt"), include_str!("../data/kanji_kun.txt")]));
fn read(ts: &[&'static str]) -> Read { let mut m = Read::new(); for t in ts { for l in t.lines() { if let Some((a, b)) = l.split_once('\t') { m.entry(a.chars().next().unwrap_or(' ')).or_default().extend(b.split(' ')) } } } m }
static ZH: LazyLock<HashMap<char, &'static str>> = LazyLock::new(|| include_str!("../data/pinyin.txt").lines().filter_map(|l| l.split_once('\t')).flat_map(|(p, s)| s.chars().map(move |c| (c, p))).collect());
const ROWS: &[(&str, &str)] = &[("", "あいうえお"), ("k", "かきくけこ"), ("g", "がぎぐげご"), ("s", "さしすせそ"), ("z", "ざじずぜぞ"), ("t", "たちつてと"), ("d", "だぢづでど"), ("n", "なにぬねの"), ("h", "はひふへほ"), ("b", "ばびぶべぼ"), ("p", "ぱぴぷぺぽ"), ("m", "まみむめも"), ("r", "らりるれろ")];
/// かなを、子音と母音の並びに
fn roma(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() { let c = if ('ァ'..='ヶ').contains(&c) { char::from_u32(c as u32 - 96).unwrap_or(c) } else { c };
        if let Some((r, i)) = ROWS.iter().find_map(|(r, k)| k.chars().position(|x| x == c).map(|i| (r, i))) { o += r; o.push("aiueo".chars().nth(i).unwrap_or('a')); continue }
        match c { 'や' => o += "ya", 'ゆ' => o += "yu", 'よ' => o += "yo", 'わ' => o += "wa", 'を' => o += "o", 'ん' => o += "n", 'ゔ' => o += "bu", 'っ' => o += "q", 'ゃ' | 'ゅ' | 'ょ' => { o.pop(); o += match c { 'ゃ' => "ya", 'ゅ' => "yu", _ => "yo" } }, 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' => { o.pop(); o.push(match c { 'ぁ' => 'a', 'ぃ' => 'i', 'ぅ' => 'u', 'ぇ' => 'e', _ => 'o' }) }, 'ー' => {}, c if c.is_alphanumeric() => o.extend(c.to_lowercase()), _ => {} } }
    o.replace("ou", "o").replace("oo", "o").replace("uu", "u").replace("ei", "e")
}
/// その言語での、音の書き方。漢字は読みが分かれるので、いくつか返す
pub fn sounds(w: &str, l: &str) -> Vec<String> {
    match l {
        "ja" => { let many = w.chars().filter(|c| ('一'..='龥').contains(c)).count() > 1; /* 二字以上の熟語は音読みで */ let mut o = vec![String::new()]; for c in w.chars() { let mut buf = [0; 4]; let own: &str = c.encode_utf8(&mut buf); let r: Vec<&str> = (if many { ON.get(&c).or_else(|| JA.get(&c)) } else { JA.get(&c) }).map_or(vec![own], |v| v.iter().take(6).copied().collect()); if o.len() * r.len() > 256 { for a in &mut o { a.push_str(r[0]) } continue } o = o.iter().flat_map(|a| r.iter().map(move |b| format!("{a}{b}"))).collect() } let mut o: Vec<String> = o.iter().map(|x| roma(x)).collect(); o.sort(); o.dedup(); o }
        "zh" => vec![w.chars().map(|c| ZH.get(&c).map_or(c.to_string(), |p| p.to_string())).collect::<String>().replace("zh", "z").replace("ch", "c").replace("sh", "s").replace("ng", "n")],
        "ko" => vec![w.chars().flat_map(|c| { let n = c as u32; if (0xac00..0xd7a4).contains(&n) { let n = n - 0xac00; vec![n / 588 + 1000, n % 588 / 28 + 2000, n % 28 + 1100].into_iter().filter(|x| *x != 1100).filter_map(|x| char::from_u32(x + 0x4000)).collect() } else { vec![c] } }).collect()],
        _ => vec![latin(w, l)],
    }
}
fn latin(w: &str, l: &str) -> String {
    let mut s: String = w.to_lowercase().chars().filter(|c| c.is_alphanumeric()).map(|c| match c { 'á' | 'à' | 'â' | 'ä' => 'a', 'é' | 'è' | 'ê' | 'ë' => 'e', 'í' | 'î' | 'ï' => 'i', 'ó' | 'ô' | 'ö' => 'o', 'ú' | 'ù' | 'û' | 'ü' => 'u', 'ç' => 's', 'ñ' => 'n', 'ё' => 'е', c => c }).collect();
    let r: &[(&str, &str)] = match l { "en" => &[("tion", "shn"), ("sion", "shn"), ("ph", "f"), ("ght", "t"), ("ck", "k"), ("qu", "kw"), ("ce", "s"), ("ci", "si"), ("c", "k"), ("x", "ks"), ("wh", "w"), ("kn", "n"), ("wr", "r"), ("z", "s"), ("ee", "i"), ("ea", "i"), ("oo", "u"), ("ou", "u"), ("y", "i")], "de" => &[("sch", "s"), ("ph", "f"), ("v", "f"), ("tz", "z"), ("dt", "t"), ("ck", "k"), ("ß", "s"), ("ie", "i"), ("d", "t"), ("b", "p"), ("g", "k")], "fr" => &[("eau", "o"), ("au", "o"), ("ph", "f"), ("qu", "k"), ("ç", "s"), ("ce", "se"), ("ci", "si"), ("c", "k"), ("ai", "e"), ("ei", "e"), ("h", ""), ("y", "i")], "es" => &[("h", ""), ("v", "b"), ("qu", "k"), ("ce", "se"), ("ci", "si"), ("z", "s"), ("c", "k"), ("ll", "y"), ("j", "x"), ("ge", "xe"), ("gi", "xi")], "ru" => &[("тся", "ца"), ("ться", "ца"), ("д", "т"), ("б", "п"), ("г", "к"), ("з", "с"), ("в", "ф"), ("о", "а"), ("ь", ""), ("ъ", "")], _ => &[] };
    for (a, b) in r { s = s.replace(a, b) } if ["en", "fr"].contains(&l) && s.len() > 2 { s = s.trim_end_matches('e').to_string() }
    let mut o = String::new(); for c in s.chars() { if !o.ends_with(c) { o.push(c) } } o
}
/// 0〜1。1なら同じ音
pub fn alike(a: &str, b: &str, l: &str) -> f32 {
    let (x, y) = (sounds(a, l), sounds(b, l)); let mut best = 0f32;
    for p in &x { let p: Vec<char> = p.chars().collect(); for q in &y { let q: Vec<char> = q.chars().collect(); let n = p.len().max(q.len()); if n > 0 && n < 60 { best = best.max(1. - crate::prep::edit(&p, &q) as f32 / n as f32) } } } best
}
