//! 省かれた主語を、前の発言に出た人の呼び方で補う。誰も出ていなければ、本文は変えずに別の候補にだけ回す。
//! 主語を省く言語だけが、規則に s.* の形を持つ。
use crate::{k, re::*, store::Lang};
/// 題材の人名も含めて、人を指す言葉を探す
pub struct Who<'a> { pub l: &'a Lang, pub people: &'a [(String, String)], pub author: Option<&'a str> }
impl Who<'_> {
    /// 文に出る人のうち、最後の人。lax なら、人かどうか分からない片仮名の名前も含める
    fn last(&self, t: &str, lax: bool) -> Option<String> {
        let mut best: Option<(usize, usize, String)> = None; let mut put = |a: usize, b: usize, s: &str| { if best.as_ref().is_none_or(|x| b > x.1 || (b == x.1 && a < x.0)) { best = Some((a, b, s.into())) } };
        for k in [k!("s.role"), k!("s.titled")] { if let Some(p) = self.l.pat(k) { for m in caps(p, t) { let m = m.get(0).unwrap(); put(m.start(), m.end(), m.as_str()) } } }
        for (n, _) in self.people { if let Some(i) = t.rfind(n.as_str()) { put(i, i + n.len(), n) } }
        if best.is_none() && lax { if let (Some(p), Some(a)) = (self.l.pat(k!("s.kana")), self.l.pat(k!("s.after"))) { if let Some(m) = cap(&format!("(?:{p}){a}"), t) { let m = m.get(0).unwrap(); return Some(m.as_str().into()) } } }
        best.map(|x| x.2)
    }
    fn near(&self, prev: &[String], lax: bool) -> Option<String> { prev.iter().rev().take(3).enumerate().find_map(|(i, s)| self.last(s, lax && i == 0)) }
    /// 直前が人についての問いかけなら、その人
    fn asked(&self, prev: &[String]) -> Option<String> { let q = prev.last()?.trim(); if self.l.has(k!("s.ask"), q) { self.last(q, self.l.has(k!("s.life"), q)) } else { None } }
    pub fn fill(&self, t: &str, prev: &[String], used: &mut Vec<&'static str>) -> (String, Option<String>) {
        let l = self.l; let Some(cut) = l.pat(k!("cut")) else { return (t.into(), None) }; let has_ = |k, t: &str| l.has(k, t); let p1 = |k| l.pat(k).unwrap_or(""); let (wa, ga, wo) = (p1(k!("s.wa")), p1(k!("s.gawd")), p1(k!("s.wo"))); let mut t = t.to_string(); let mut maybe = None;
        // 「それは〜書いた」「亡くなったのは」。前に人が出ているときだけ
        if !has_(k!("s.endq"), &t) && !has_(k!("s.bare"), &t) { if let Some(m) = l.cap(k!("s.wrote"), &t) { if let Some(w) = self.near(prev, false) { t = format!("{}{w}{wa}{}{wo}{}", g(&m, 1), g(&m, 2), &t[m.get(0).unwrap().end()..]); used.push("s2") } } }
        if self.last(&t, false).is_none() { if let (Some(m), Some(w)) = (l.cap(k!("s.when"), &t), self.near(prev, true)) { let e = m.get(0).unwrap().end(); t = format!("{}{w}{ga}{}", &t[..e], &t[e..]); used.push("s2") } }
        let mut r = String::new(); let mut a = 0; let mut xs = vec![]; for m in caps(cut, &t) { let e = m.get(0).unwrap().end(); xs.push(&t[a..e]); a = e } xs.push(&t[a..]);
        for x in xs {
            if x.is_empty() { continue } let mut x = x.to_string();
            // 「〜けど、〜と思う」の後ろは話し手
            if let Some(q) = l.cap(k!("s.but"), &x) { let (a, b) = (g(&q, 1), g(&q, 2)); if has_(k!("s.topic"), a) && !has_(k!("s.but2"), b) && !has_(k!("s.but3"), &x) { let who = self.last(a, false).filter(|_| has_(k!("s.but4"), b)).map_or(String::new(), |p| format!("{p}{ga}")); x = format!("{a}{}{who}{b}", p1(k!("s.i"))); used.push("s1") } }
            let head = l.cap(k!("s.head"), &x).map_or(0, |m| g(&m, 0).len()); let (head, body) = (x[..head].to_string(), x[head..].to_string()); let out = l.pat(k!("s.quote")).map_or(body.clone(), |p| sub(p, "", &body)); let quoted = out != body;
            let known = |s: &str| self.people.iter().any(|(n, _)| [wa, ga].iter().any(|j| s.contains(&format!("{n}{j}"))));
            let topic = has_(k!("s.topic"), &l.pat(k!("s.adv")).map_or(out.clone(), |p| sub(p, "", &out))) || has_(k!("s.human"), &out) || has_(k!("s.lead"), &body) || known(&body);
            if body.chars().count() > 5 && !topic && !has_(k!("s.me"), &out) && !has_(k!("s.endq"), &x) {
                let say = has_(k!("s.say"), &x); let life = has_(k!("s.life"), &out); let w = self.asked(prev); let p = w.clone().or_else(|| self.near(prev, life));
                let mut go = life; if w.is_some() && has_(k!("s.pred"), &x) && !has_(k!("s.exist"), &out) { go = true } if quoted && has_(k!("s.say3"), &body) { go = p.is_some() }
                match p {
                    Some(p) if go || say => { if !has_(k!("s.self"), &p) && !body.starts_with(&format!("{p}{wa}")) { x = format!("{head}{p}{wa}{body}"); used.push("s2") } }
                    Some(p) if has_(k!("s.tell2"), &x) && !has_(k!("s.ga"), &out) => maybe = Some(format!("{head}{p}{wa}{body}")),
                    // 誰も出ていなければ、題材の書き手の生涯の話とみなす。書き手が分からない題材では何もしない
                    None if life && !quoted && self.last(&out, false).is_none_or(|_| say) && (say || has_(k!("s.tell"), &x)) && self.author.is_some() => { x = format!("{head}{}{wa}{body}", self.author.unwrap_or("")); used.push("s2") }
                    None if say && has_(k!("s.write"), &out) => maybe = Some(format!("{head}{}{wa}{body}", p1(k!("s.author")))),
                    _ => {}
                }
            }
            r += &x;
        }
        (r, maybe)
    }
    /// 訳の he を she にしてよいか。人が女性だけだと分かるときだけ
    pub fn she(&self, src: &str, prev: &[String]) -> bool {
        for t in std::iter::once(src).chain(prev.last().map(|x| x.as_str())) {
            let g = |x: &str| self.people.iter().any(|(n, s)| s == x && t.contains(n.as_str())); let f = self.l.has(k!("fem"), t) || g("f"); let m = self.l.pat(k!("fem")).is_some_and(|p| self.l.has(k!("masc"), &sub(p, "", t))) || g("m");
            if m { return false } if f { return true }
        }
        false
    }
}
