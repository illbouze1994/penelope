//! 言葉の一覧。足すときはここだけを直す。
//! 読める言葉は PLaMo 3 Translate の対応表、話せる言葉はそのうち、聞き取りの部品の対応表にもあるもの。
/// どの部品で聞き取るか。h: Haas、e: Parakeet v2、m: Parakeet v3、s: SenseVoice。二つ目の文字は、確かめるための耳。空なら読むだけ
pub struct Lang { pub code: &'static str, ja: &'static str, pub en: &'static str, pub ear: &'static str }
const fn g(code: &'static str, ja: &'static str, en: &'static str, ear: &'static str) -> Lang { Lang { code, ja, en, ear } }
pub const ALL: &[Lang] = &[
    g("ja", "日本語", "Japanese", "hs"), g("en", "英語", "English", "es"), g("zh-hans", "中国語（簡体字）", "Chinese (Simplified)", "s"), g("zh-hant", "中国語（繁体字）", "Chinese (Traditional)", ""), g("ko", "韓国語", "Korean", "s"),
    g("de", "ドイツ語", "German", "m"), g("fr", "フランス語", "French", "m"), g("es", "スペイン語", "Spanish", "m"), g("it", "イタリア語", "Italian", "m"), g("nl", "オランダ語", "Dutch", "m"), g("ru", "ロシア語", "Russian", "m"), g("pl", "ポーランド語", "Polish", "m"),
    g("bg", "ブルガリア語", "Bulgarian", "m"), g("hr", "クロアチア語", "Croatian", "m"), g("et", "エストニア語", "Estonian", "m"), g("hu", "ハンガリー語", "Hungarian", "m"), g("lv", "ラトビア語", "Latvian", "m"), g("lt", "リトアニア語", "Lithuanian", "m"), g("sk", "スロバキア語", "Slovak", "m"), g("sl", "スロベニア語", "Slovenian", "m"),
    g("ar", "アラビア語", "Arabic", ""), g("id", "インドネシア語", "Indonesian", ""), g("th", "タイ語", "Thai", ""), g("vi", "ベトナム語", "Vietnamese", ""), g("hi", "ヒンディー語", "Hindi", ""), g("az", "アゼルバイジャン語", "Azerbaijani", ""), g("hy", "アルメニア語", "Armenian", ""),
    g("ur", "ウルドゥー語", "Urdu", ""), g("uz", "ウズベク語", "Uzbek", ""), g("kk", "カザフ語", "Kazakh", ""), g("ca", "カタルーニャ語", "Catalan", ""), g("gu", "グジャラート語", "Gujarati", ""), g("km", "クメール語", "Khmer", ""), g("ka", "ジョージア語", "Georgian", ""), g("jv", "ジャワ語", "Javanese", ""), g("si", "シンハラ語", "Sinhala", ""), g("sw", "スワヒリ語", "Swahili", ""), g("ceb", "セブアノ語", "Cebuano", ""), g("sr", "セルビア語", "Serbian", ""), g("tl", "タガログ語", "Tagalog", ""), g("ta", "タミル語", "Tamil", ""), g("te", "テルグ語", "Telugu", ""), g("ne", "ネパール語", "Nepali", ""), g("eu", "バスク語", "Basque", ""), g("pa", "パンジャブ語", "Punjabi", ""), g("my", "ビルマ語", "Burmese", ""), g("he", "ヘブライ語", "Hebrew", ""), g("be", "ベラルーシ語", "Belarusian", ""), g("fa", "ペルシア語", "Persian", ""), g("bn", "ベンガル語", "Bengali", ""), g("mr", "マラーティー語", "Marathi", ""), g("ml", "マラヤーラム語", "Malayalam", ""), g("ms", "マレー語", "Malay", ""),
];
impl Lang {
    /// 画面に出す名前。聞き違いの多い3つの言葉と、読むだけの言葉には、試験中と添える
    pub fn name(&self) -> String { let n = dokusho::l(self.ja, self.en); if !self.ear.is_empty() && !matches!(self.code, "lv" | "lt" | "sl") { n.into() } else { format!("{n}{}", dokusho::l("（試験中）", " (experimental)")) } }
}
pub fn find(c: &str) -> Option<&'static Lang> { ALL.iter().find(|l| l.code == c) }
/// 話せる言葉
pub fn speak() -> impl Iterator<Item = &'static Lang> { ALL.iter().filter(|l| !l.ear.is_empty()) }
/// XLIFF に書く、言葉の印
pub fn tag(c: &str) -> &str { match c { "zh-hans" => "zh-Hans", "zh-hant" => "zh-Hant", c => c } }
/// 規則の側での呼び方。規則の無い言葉を渡しても、そのまま訳に回るだけ
pub fn rule(l: &str) -> &str { if l == "zh-hans" { "zh" } else { l } }
/// 日本語と英語のほかで、規則と用語を持つ言葉
pub fn extra<'a>(v: impl IntoIterator<Item = &'a str>) -> std::collections::BTreeSet<String> { v.into_iter().map(rule).filter(|l| !known(l) && kisoku::store::langs().contains(l)).map(String::from).collect() }
/// 切れ目を、規則だけで決めてよい言葉か
pub fn known(l: &str) -> bool { matches!(l, "ja" | "en") }
/// 途中で切れた文か。ほかの言葉では、終わりの印が無いときも切れたと見る
pub fn unfinished(t: &str, l: &str) -> bool { let r = rule(l); !known(l) && !t.trim().ends_with(['.', '。', '!', '！', '?', '？', '…']) || (known(l) || kisoku::store::langs().contains(&r)) && kisoku::fixup::unfinished(t, r) }
pub fn join(a: &str, b: &str, l: &str) -> String { kisoku::fixup::join(a, b, rule(l)) }
/// 1つの字幕に入れる長さ
pub fn long(l: &str) -> usize { if matches!(l, "ja" | "zh-hans" | "ko") { 50 } else { 150 } }
#[cfg(test)]
#[test]
fn table() { assert_eq!(ALL.len(), 53); assert_eq!(speak().count(), 19); let mut v: Vec<_> = ALL.iter().map(|l| l.code).collect(); v.sort(); v.dedup(); assert_eq!(v.len(), 53) }
