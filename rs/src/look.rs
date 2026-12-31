//! 字幕の見た目。話者の色は名前から自動で決め、選び直した色だけを覚える。
use crate::web::esc;
use dokusho::l;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};
#[derive(Serialize, Deserialize, Clone, PartialEq)] #[serde(default)]
pub struct Look { pub lines: usize, pub size: u32, pub top: bool, pub all: bool, pub show: String, pub hold: u64, /** 字幕の窓をクロマキー用の単色にするか。しないときは画面と同じ黒 */ pub key: bool, pub back: String, /** 元の発言の色 */ pub src: String, /** 訳の色 */ pub out: String, /** 自分で選んだ名前の色。自動より優先する */ pub colors: BTreeMap<String, String>, /** いま会にいる人と、自動で決めた色 */ #[serde(skip)] met: BTreeMap<String, usize> }
impl Default for Look { fn default() -> Self { Self { lines: 2, size: 34, top: false, all: true, show: "both".into(), hold: 12, key: true, back: "#00ff00".into(), src: "#ffffff".into(), out: "#ffe08a".into(), colors: BTreeMap::new(), met: BTreeMap::new() } } }
/// 画面の地と、発言の枠の色。style.css と同じ
const GROUND: [&str; 2] = ["#080d1a", "#121b33"];
/// 名前の色。黒い地で読め、クロマキーの緑でも消えず、互いに見分けられるもの
const NAMES: [&str; 7] = ["#7cc4ff", "#ff9ec4", "#ffab57", "#a68cff", "#ff7d70", "#e8cfae", "#e58cff"];
fn rgb(c: &str) -> Option<[f32; 3]> { let h = c.strip_prefix('#')?; if h.len() != 6 || !h.is_ascii() { return None } let v = u32::from_str_radix(h, 16).ok()?; Some([(v >> 16 & 255) as f32 / 255., (v >> 8 & 255) as f32 / 255., (v & 255) as f32 / 255.]) }
/// OBSのクロマキーと同じ、明るさを除いた色の近さ。初めの設定では 0.4 までが消え、0.48 までが薄くなる
fn near(a: &str, b: &str) -> bool { let c = |x: &str| rgb(x).map(|[r, g, b]| (-0.1687 * r - 0.3313 * g + 0.5 * b, 0.5 * r - 0.4187 * g - 0.0813 * b)); match (c(a), c(b)) { (Some(a), Some(b)) => (a.0 - b.0).hypot(a.1 - b.1) < 0.48, _ => true } }
/// 明るさの差が、読める目安の 4.5 倍に届かないか
fn dim(a: &str, b: &str) -> bool { let y = |x: &str| rgb(x).map_or(0., |v| { let [r, g, b] = v.map(|c| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }); 0.2126 * r + 0.7152 * g + 0.0722 * b }); let (a, b) = (y(a), y(b)); (a.max(b) + 0.05) / (a.min(b) + 0.05) < 4.5 }
impl Look {
    pub fn load(d: &Path) -> Self { std::fs::read(d.join("look.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    pub fn save(&self, d: &Path) { if let Err(e) = crate::log::write(&d.join("look.json"), &serde_json::to_string_pretty(self).unwrap()) { eprintln!("見た目の設定を書けません: {e}") } }
    /// 話者の色を名前から決める。同じ人はいつも同じ色で、ほかの人と重なったときだけ次の色にずらす
    pub fn meet(&mut self, who: &str) { if who.is_empty() || self.met.contains_key(who) { return } let h = who.trim().bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)); let h = (h ^ h >> 32) as usize; let i = (0..NAMES.len()).map(|n| (h + n) % NAMES.len()).min_by_key(|i| self.met.values().filter(|x| *x == i).count()).unwrap(); self.met.insert(who.into(), i); }
    pub fn known(&self, who: &str) -> bool { self.met.contains_key(who) }
    fn color(&self, who: &str) -> &str { self.colors.get(who).map_or_else(|| self.met.get(who).map_or("#ffffff", |i| NAMES[*i]), |c| c) }
    /// 画面から届いた値で置き換える。おかしな値は前のまま
    pub fn set(&mut self, f: &[(String, String)]) {
        let g = |k: &str| f.iter().find(|x| x.0 == k).map(|x| x.1.as_str()); let c = |k: &str| g(k).filter(|v| rgb(v).is_some()).map(String::from); let mut who = "";
        if let Some(v) = g("lines").and_then(|v| v.parse().ok()) { self.lines = usize::clamp(v, 1, 10) } if let Some(v) = g("size").and_then(|v| v.parse().ok()) { self.size = u32::clamp(v, 12, 120) } if let Some(v) = g("hold").and_then(|v| v.parse().ok()) { self.hold = u64::min(v, 600) }
        if let Some(v) = g("pos") { self.top = v == "top" } if let Some(v) = g("who") { self.all = v == "all" } if let Some(v) = g("show").filter(|v| ["both", "src", "out"].contains(v)) { self.show = v.into() } if let Some(v) = g("bg") { self.key = v == "key" }
        if let Some(v) = c("back") { self.back = v } if let Some(v) = c("src") { self.src = v } if let Some(v) = c("out") { self.out = v }
        for (k, v) in f { if k == "name" { who = v } else if k == "color" && rgb(v).is_some() && self.known(who) && self.color(who) != v { self.colors.insert(who.into(), v.clone()); } }
    }
    /// 色だけを、はじめの状態に戻す
    pub fn plain(&mut self) { let d = Self::default(); (self.back, self.src, self.out, self.colors) = (d.back, d.src, d.out, d.colors) }
    fn warn(&self) -> Vec<String> {
        let ja = l("", "e").is_empty(); let v = self.met.keys().map(|n| (if ja { format!("「{n}」の名前") } else { format!("the name \"{n}\"") }, self.color(n))).chain([(l("元の発言", "the original").to_string(), self.src.as_str()), (l("訳", "the translation").to_string(), &self.out)]);
        let mut w: Vec<String> = v.flat_map(|(t, c)| [(self.key && near(c, &self.back)).then(|| if ja { format!("{t}の色が字幕の窓の背景に近いので、クロマキーで一緒に消えます。別の色にしてください。") } else { format!("The colour of {t} is too close to the background of the subtitle window, so chroma key will remove it too. Please pick another colour.") }), GROUND.iter().any(|g| dim(c, g)).then(|| if ja { format!("{t}の色が暗いので、画面で読みにくくなります。") } else { format!("The colour of {t} is dark and will be hard to read on the screen.") })]).flatten().collect();
        if self.key && near("#111111", &self.back) { w.push(l("この背景の色だと、文字の縁も一緒に消えます。緑か青の、はっきりした色にしてください。", "With this background, chroma key will remove the outline of the letters too. Use a strong green or blue.").into()) } w
    }
    /// 訳と元の発言の色。どの画面でも同じものを使う
    pub fn tint(&self) -> String { format!(":root{{--src:{};--out:{}}}", self.src, self.out) }
    pub fn css(&self) -> String { format!("<style>{}html,body{{background:{}}}#s{{justify-content:{};font-size:{}px}}</style>", self.tint(), if self.key { &self.back } else { GROUND[0] }, if self.top { "flex-start" } else { "flex-end" }, self.size) }
    pub fn name(&self, who: &str) -> String { format!("<b style='color:{}'>{}", self.color(who), esc(who)) }
    /// 見本に出す人。まだ一人なら、相手の例を足す
    pub fn cast(&self) -> Vec<String> { let mut v: Vec<String> = self.met.keys().cloned().collect(); if v.len() < 2 { v.push(l("相手", "Guest").into()) } v }
    pub fn form(&self) -> String {
        let r = |n: &str, v: &str, on: bool, t: &str| format!("<label><input type=radio name={n} value={v}{}>{t}</label>", if on { " checked" } else { "" }); let num = |n: &str, v: String, t: &str| format!("<label>{t}<input type=number name={n} value={v}></label>"); let c = |n: &str, v: &str, t: &str| format!("<label><input type=color name={n} value='{v}'>{t}</label>");
        format!("<form class=look hx-post=/look hx-trigger=change hx-target='#warn'><fieldset><legend>{}</legend>{}{}</fieldset><fieldset><legend>{}</legend>{}{}</fieldset><fieldset><legend>{}</legend>{}{}{}</fieldset><fieldset><legend>{}</legend>{}{}</fieldset><fieldset>{}{}{}</fieldset><details><summary>{}</summary><fieldset><legend>{}</legend>{}</fieldset><fieldset><legend>{}</legend>{}{}{}</fieldset><p><button type=button hx-post=/look/plain hx-target='#look'>{}</button></p></details></form><div id=warn>{}</div>",
            l("背景", "Background"), r("bg", "key", self.key, l("クロマキー用の単色", "Solid colour for chroma key")), r("bg", "dark", !self.key, l("画面と同じ黒", "Same dark colour as the app")),
            l("出す人", "People shown"), r("who", "all", self.all, l("全員", "Everyone")), r("who", "me", !self.all, l("自分だけ", "Only me")), l("出す文", "Text shown"), r("show", "both", self.show == "both", l("元の発言と訳", "Original and translation")), r("show", "out", self.show == "out", l("訳だけ", "Translation only")), r("show", "src", self.show == "src", l("元の発言だけ", "Original only")), l("位置", "Position"), r("pos", "bottom", !self.top, l("下", "Bottom")), r("pos", "top", self.top, l("上", "Top")),
            num("size", self.size.to_string(), l("文字の大きさ", "Text size")), num("lines", self.lines.to_string(), l("発言の数", "Number of lines")), num("hold", self.hold.to_string(), l("消えるまでの秒数（0なら消さない）", "Seconds until hidden (0 = keep)")),
            l("色を細かく変える", "Change the colours"), l("名前", "Names"), self.met.keys().map(|n| format!("<label><input type=hidden name=name value='{}'><input type=color name=color value='{}'>{}</label>", esc(n), self.color(n), esc(n))).collect::<String>(), l("字幕", "Subtitles"), c("src", &self.src, l("元の発言", "Original")), c("out", &self.out, l("訳", "Translation")), c("back", &self.back, l("クロマキーの背景", "Chroma key background")),
            l("色を自動に戻す", "Back to automatic colours"), self.warned())
    }
    pub fn warned(&self) -> String { self.warn().iter().map(|w| format!("<p class=bad>{}</p>", esc(w))).collect() }
}
#[cfg(test)] mod t { use super::*;
    #[test] fn auto() {
        let of = |v: &[&str]| { let mut l = Look::default(); for n in v { l.meet(n) } assert!(l.warn().is_empty(), "{:?}", l.warn()); v.iter().map(|n| l.color(n).to_string()).collect::<Vec<_>>() };
        let a = of(&["あ", "い", "う", "え", "お", "か", "き"]); assert_eq!(a.iter().collect::<std::collections::HashSet<_>>().len(), 7); assert_eq!(of(&["う"]), of(&["う"])); assert_eq!(of(&["Mori", "Anna"])[0], of(&["Mori"])[0]);
        for c in NAMES { assert!(!near(c, "#00ff00") && GROUND.iter().all(|g| !dim(c, g)), "{c}") }
        assert!(include_str!("web/style.css").contains(GROUND[0]) && include_str!("web/style.css").contains(GROUND[1])) }
    #[test] fn keyed() { let mut l = Look::default(); for n in ["い", "う"] { l.meet(n) } let u = l.color("う").to_string();
        l.set(&[("name".into(), "い".into()), ("color".into(), "#30ff20".into()), ("name".into(), "う".into()), ("color".into(), "red;}".into())]); assert_eq!(l.warn().len(), 1); assert_eq!(l.color("う"), u); assert_eq!(l.colors.len(), 1);
        l.set(&[("name".into(), "う".into()), ("color".into(), u.clone())]); assert_eq!(l.colors.len(), 1); l.set(&[("out".into(), "#203060".into())]); assert!(l.warn().iter().any(|w| w.contains("暗い"))); l.plain(); assert!(l.warn().is_empty()); l.set(&[("back".into(), "#808080".into())]); assert!(l.warn().len() > 2) } }
