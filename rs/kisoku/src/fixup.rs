//! 字幕の本体が使う小さな道具。文の切れ目、つなぎ、相づち、名前の読み。
use crate::{k, re::*, store::lang};
/// 言いよどみ、同じ言葉のくり返しを取り除く
pub fn clean(t: &str) -> String { clean_in(t, "ja") }
pub fn clean_in(t: &str, l: &str) -> String { let l = lang(l); let mut t = t.trim().to_string(); for _ in 0..4 { let x = l.run(k!("clean"), &t, &mut vec![]); if x == t { break } t = x } t }
/// 文が途中で切れているか。続きが来たら、つないで訳し直す
pub fn unfinished(t: &str, l: &str) -> bool {
    let (t, r, ja) = (t.trim(), lang(l), l == "ja"); if !ja { return !r.has(k!("u.end"), t) || (!r.has(k!("u.done"), t) && r.has(k!("u.open"), t)) }
    if t.chars().count() > 6 && !r.has(k!("u.end"), t) { return true } // 言い終わりなら句点が付く
    !r.has(k!("u.done"), t) && r.has(k!("u.open"), t) && !r.has(k!("u.not"), t)
}
/// 切れた文を続きとつなぐ
pub fn join(a: &str, b: &str, l: &str) -> String { let a = a.trim(); if l == "zh" { return format!("{}{}", a.trim_end_matches(['。', '，']), b.trim()) } if l != "ja" { return format!("{} {}", a.trim_end_matches(['.', ',']), b.trim()) } let c = a.trim_end_matches(['。', '、']); let b = b.trim(); if c.ends_with(['て', 'で', 'は', 'ど', 'と', 'が', 'し', 'ら', 'ば']) { format!("{c}、{b}") } else { format!("{c}{b}") } }
/// 言葉の途中で切れた文の、最後の句。区切りのよい所で終わっていれば空
pub fn tail(t: &str) -> String { let t = t.trim(); if lang("ja").has(k!("t.end"), t) { return String::new() } let x = t.rsplit(['、', '。', '？']).next().unwrap_or(""); if x.chars().count() <= 30 { x.into() } else { String::new() } }
/// 前の文の続きから始まっているか。「〜になった。」「とは言えない」のように切れると、意味が逆になる
pub fn follows(t: &str, l: &str) -> bool { lang(l).has(k!("follow"), t.trim_start_matches(['、', '。'])) }
/// 短い相づちか
pub fn nod(t: &str) -> bool { nod_in(t, "ja") }
pub fn nod_in(t: &str, l: &str) -> bool { lang(l).has(k!("nod"), t.trim()) }
/// 前の版との互換のために残す。取り違えは、題材のデータを持つ prep が直すので、ここでは何もしない
pub fn sound(t: &str, _prev: &[String]) -> String { t.into() }
/// 参加者の名前。ローマ字なら片仮名の読みにする
pub fn kana(n: &str) -> String {
    if !n.chars().all(|c| c.is_ascii_alphabetic()) { return n.into() } let s = sub(r"([b-df-hj-mp-tv-z])\1", "${1}", &n.to_lowercase()); let s = re(r"(?:ey|ie|y)$").replace(&s, "i").into_owned(); let mut o = String::new(); let mut i = 0;
    const T: &str = "kya=キャ kyu=キュ kyo=キョ sha=シャ shi=シ shu=シュ sho=ショ cha=チャ chi=チ chu=チュ cho=チョ tsu=ツ ka=カ ki=キ ku=ク ke=ケ ko=コ sa=サ si=シ su=ス se=セ so=ソ ta=タ ti=ティ tu=ツ te=テ to=ト na=ナ ni=ニ nu=ヌ ne=ネ no=ノ ha=ハ hi=ヒ hu=フ fu=フ he=ヘ ho=ホ ma=マ mi=ミ mu=ム me=メ mo=モ ya=ヤ yu=ユ yo=ヨ ra=ラ ri=リ ru=ル re=レ ro=ロ la=ラ li=リ lu=ル le=レ lo=ロ wa=ワ ga=ガ gi=ギ gu=グ ge=ゲ go=ゴ za=ザ ji=ジ zu=ズ ze=ゼ zo=ゾ ja=ジャ ju=ジュ jo=ジョ da=ダ di=ディ de=デ do=ド ba=バ bi=ビ bu=ブ be=ベ bo=ボ pa=パ pi=ピ pu=プ pe=ペ po=ポ va=ヴァ vi=ヴィ a=ア i=イ u=ウ e=エ o=オ n=ン m=ム k=ク s=ス t=ト d=ド l=ル r=ル b=ブ p=プ g=グ c=ク h=";
    while i < s.len() { if let Some((k, v)) = T.split(' ').filter_map(|x| x.split_once('=')).find(|(k, _)| s[i..].starts_with(k)) { o += v; i += k.len() } else { i += 1 } } o
}
/// 二つの聞き取りがどれだけ重なるか（0から1）。同じ字がどれだけあるかで見る
pub fn alike(a: &str, b: &str) -> f32 { let f = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<Vec<_>>(); let (a, mut b) = (f(a), f(b)); let n = a.len().max(b.len()); if n == 0 { return 1. } let k = a.iter().filter(|c| b.iter().position(|d| d == *c).map(|i| b.remove(i)).is_some()).count(); k as f32 / n as f32 }
