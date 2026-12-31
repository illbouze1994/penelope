//! 相手と知り合いの画面。入れるかを聞き、前に会った相手かを見せ、番号を比べ、2人の言葉を見せる。
use crate::{app::App, link::{Link, Peer}, pair::{Friend, People}, web::esc};
use axum::{Form, extract::{Query, State}, http::StatusCode, response::{Html, IntoResponse, Response}};
use dokusho::l;
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc};
type S = State<(Arc<App>, Arc<Link>)>;
/// 押すと、id の相手に op をするボタン
fn button(op: &str, id: &str, more: &str, t: &str) -> String { format!("<button hx-post=/who hx-target='#who' hx-swap=outerHTML hx-vals='{}'>{t}</button> ", esc(&serde_json::json!({"op": op, "id": id, "old": more}).to_string())) }
/// 機械が確かめられたことだけを言う。「本人」とは言わない
fn level(p: &Peer, f: Option<&Friend>, all: &People) -> &'static str {
    match f { Some(f) if !f.was.is_empty() => l("前に外した機器", "Device you replaced"), Some(f) if f.sure && (p.proved || p.num.same) => l("確かめた相手", "Checked"), Some(f) if all.old(f) => if p.can > 0 { l("前と同じ相手", "Same as before") } else { l("前と同じ機器", "Same device as before") }, _ => l("はじめて", "New") }
}
fn six(n: u32) -> String { format!("{:03} {:03}", n / 1000, n % 1000) }
fn note(t: &str) -> String { format!("<p class=bad>{t}</p>") }
/// 名乗った名前と、前の知り合いとの食い違い
fn doubts(name: &str, id: &str, f: Option<&Friend>, all: &People) -> String {
    let en = l("", "e") == "e"; let mut o = String::new();
    if let Some(f) = f && !f.name.is_empty() && f.name != name { let n = esc(&f.name); o += &note(&if en { format!("You knew this person as {n}.") } else { format!("前に会ったときの名前は「{n}」です。") }) }
    if let Some(x) = all.like(name, id) { let n = esc(&x.name); o += &note(&if en { format!("Not confirmed to be the {n} you met before. Anyone can use the same name.") } else { format!("前に会った「{n}」とは確かめられていません。同じ名前は、だれでも名乗れます。") }) } o
}
/// 「入れる」を待っている人。どの画面でも、上の帯に出す
pub fn asking(k: &Link) -> String {
    let p = k.peers.lock().unwrap(); let all = k.app().friends.lock().unwrap(); let mut v: Vec<String> = p.iter().filter(|p| !p.1.ok && p.1.on > 0 && !p.1.asks.is_empty()).map(|(id, p)| { let id = id.to_string(); let n = esc(&p.asks); let en = l("", "e") == "e"; let by = if p.by.is_empty() { String::new() } else if en { format!(" (introduced by {})", esc(&p.by)) } else { format!("（{}の紹介）", esc(&p.by)) }; let f = p.friend.as_ref().and_then(|f| all.get(f));
        format!("<span class=ask>{}{by} {}{}</span>{}", if en { format!("{n} wants to join") } else { format!("{n}が入ろうとしています") }, button("let", &id, "", l("入れる", "Let in")), button("no", &id, "", l("断る", "Refuse")), if f.is_some() || all.like(&p.asks, "").is_some() { format!("<span class=bad>{}</span>", l("前の知り合いとは確かめられていません", "Not confirmed as someone you met before")) } else { String::new() }) }).collect(); v.sort(); v.concat()
}
/// つながっている相手
fn now(k: &Link) -> String {
    let en = l("", "e") == "e"; let p = k.peers.lock().unwrap(); let all = k.app().friends.lock().unwrap(); let here: Vec<&String> = p.values().filter(|p| p.on > 0).filter_map(|p| p.friend.as_ref()).collect();
    let mut v: Vec<String> = p.iter().filter(|p| p.1.ok && p.1.on > 0 && !p.1.asks.is_empty()).map(|(id, p)| {
        let id = id.to_string(); let f = p.friend.as_ref().and_then(|f| all.get(f)); let fid = f.map_or("", |f| f.id.as_str()); let lost = f.is_some_and(|f| !f.was.is_empty());
        let mut o = format!("<div class=own><b>{}</b> <span class=tier>{}</span>{}", esc(if p.name.is_empty() { &p.asks } else { &p.name }), level(p, f, &all), if p.by.is_empty() { String::new() } else if en { format!(" <small>introduced by {}</small>", esc(&p.by)) } else { format!(" <small>{}の紹介</small>", esc(&p.by)) });
        if p.wait { return o + &format!("<p>{}</p></div>", l("相手が「入れる」を押すのを待っています。", "Waiting for them to let you in.")) } o += &doubts(&p.asks, fid, f, &all);
        if lost { let f = f.unwrap(); let n = esc(&f.name); return o + &note(&if en { format!("There are two devices claiming to be {n}. You replaced this one earlier. If it was lost or stolen, someone else may be using it. Nothing the two of you share is sent to it.") } else { format!("「{n}」が2人います。これは、前に別の機器へ代わったほうです。なくしたか盗まれた機器なら、ほかの人が使っているかもしれません。2人の言葉は渡していません。") }) + &button("no", &id, "", l("この機器を外す", "Remove this device")) + &button("real", &id, fid, l("こちらが本物。新しいほうを外す", "This one is real; remove the newer one")) + "</div>" }
        if p.can == 0 { return o + &format!("<p><small>{}</small></p></div>", l("相手のPenelopeが古いので、番号を比べることと、次に確かめることができません。相手が新しい版にすると、できるようになります。", "Their Penelope is an older version, so you cannot compare numbers or recognise them reliably next time. This works once they update.")) }
        // 番号。声でも映像でもよいので、このアプリの外で読み合う
        o += &if let Some(n) = p.num.show { format!("<p class=six>{}</p><p>{}</p>{}{}", six(n), l("相手の画面の番号を、MeetやDiscordなど、いつもの通話で読み合ってください。", "Read this out to each other on your usual call, such as Meet or Discord."), button("same", &id, "", l("同じ", "Same")), button("diff", &id, "", l("違う", "Different"))) }
            else if p.num.bad { note(l("番号を出せませんでした。もう一度やり直してください。", "The numbers could not be made. Please try again.")) + &button("num", &id, "", l("番号を比べる", "Compare numbers")) }
            else if p.num.asked() { format!("<p>{}</p>{}", l("相手が、番号を比べようとしています。", "They want to compare numbers."), button("num", &id, "", l("番号を比べる", "Compare numbers"))) }
            else if p.num.waits() { format!("<p>{}</p>", l("相手が「番号を比べる」を押すのを待っています。", "Waiting for them to press \"Compare numbers\".")) }
            else if f.is_some() { button("num", &id, "", if f.is_some_and(|f| f.sure) { l("もう一度、番号を比べる", "Compare numbers again") } else { l("番号を比べる", "Compare numbers") }) } else { String::new() };
        if let Some(f) = f && !all.old(f) {
            if let Some(x) = p.claim.as_ref().and_then(|c| all.get(c)) { let (n, m) = (esc(&x.name), x.words.len()); o += &format!("<p>{}</p>", if en { format!("Is this really the {n} you met before? If you confirm, {n}'s earlier device is removed and the {m} terms you share are sent to this device.") } else { format!("この人は、本当に前の「{n}」ですか？ 認めると、前の機器は外れ、2人の用語 {m}組をこの機器に送ります。") });
                o += &if f.sure { button("yes", &id, "", l("前と同じ人だと認める", "Yes, it is the same person")) } else { format!("<p>{}</p>", l("先に、顔が見える通話で「番号を比べる」をしてください。声だけなら、まねされることがあります。", "First compare numbers on a call where you can see them. A voice alone can be faked.")) }; o += &button("back", &id, "", l("やめる", "Cancel")) }
            else { let c: String = all.list.iter().filter(|x| x.id != f.id && x.was.is_empty() && !here.contains(&&x.id)).map(|x| format!("<option value='{}'>{}</option>", esc(&x.id), esc(&x.name))).collect(); if !c.is_empty() { o += &format!("<details><summary>{}</summary><form hx-post=/who hx-target='#who' hx-swap=outerHTML><input type=hidden name=op value=claim><input type=hidden name=id value='{id}'><p>{}</p><select name=old>{c}</select> <button>{}</button></form></details>", l("前に会った人が、機器を替えたとき", "If someone you met before changed devices"), l("機器を全部なくした人は「はじめて」と出ます。前のだれなのかを選びます。", "Someone who lost all their devices appears as new. Choose who they were."), l("選ぶ", "Choose")) } } }
        o + &format!("<details><summary>{}</summary>{}</details></div>", l("外す", "Remove"), button("no", &id, "", l("この相手との接続を切る", "Disconnect this person")))
    }).collect(); v.sort(); v.concat()
}
/// 知り合いの記録を読めないか、書けないとき
fn stuck(k: &Link) -> String { match k.app().friends.lock().unwrap().stuck() { (true, _) => note(l("知り合いの記録を、まだ読めません。ほかのソフトが使っているのかもしれません。記録は消えていません。読めるまでは、前に会った人も「はじめて」と出ます。", "The record of people you have met cannot be read yet. Another program may be using it. Nothing has been deleted. Until it can be read, people you have met also appear as new.")), (_, true) => note(l("知り合いの記録を保存できていません。やり直しています。この表示が消えるまで、アプリを閉じないでください。", "The record of people you have met has not been saved. Trying again. Please keep the app open until this message goes away.")), _ => String::new() } }
pub fn page(k: &Link) -> String { let b = stuck(k) + &asking(k) + &now(k); let h = hash(&b); format!("<div id=who hx-get='/who?h={h:x}' hx-trigger='every 1s' hx-target=this hx-swap=outerHTML>{}</div>", if b.is_empty() { format!("<p>{}</p>", l("まだ誰ともつながっていません", "Not connected to anyone yet")) } else { b }) }
pub async fn get(State((_, k)): S, Query(v): Query<HashMap<String, String>>) -> Response { fresh(page(&k), &v) }
#[derive(Deserialize)] pub struct Do { op: String, id: String, #[serde(default)] old: String }
pub async fn act(State((_, k)): S, Form(f): Form<Do>) -> Html<String> {
    match f.op.as_str() { "let" => k.admit(&f.id), "no" => k.refuse(&f.id), "num" => k.compare(&f.id), "same" => k.matched(&f.id, true), "diff" => k.matched(&f.id, false), "claim" => k.claim(&f.id, Some(f.old)), "back" => k.claim(&f.id, None), "yes" => k.restore(&f.id), "real" => k.real(&f.id, &f.old), _ => {} } Html(page(&k))
}
/// 知り合いの一覧。人を入れたり言葉が増えたりしたら、開いたままでも入れ替わる。中を開いて見ている間は、勝手に閉じないように待つ
pub fn friends(a: &App) -> String { let b = list(a); let h = hash(&b); format!("<div id=friends hx-get='/friends?h={h:x}' hx-trigger='every 2s [!this.querySelector(\"details[open]\")]' hx-target=this hx-swap=outerHTML>{b}</div>") }
/// 前と同じなら、何も返さない
fn fresh(t: String, v: &HashMap<String, String>) -> Response { if v.get("h").is_some_and(|h| t.contains(&format!("h={h}'"))) { StatusCode::NO_CONTENT.into_response() } else { Html(t).into_response() } }
fn hash(b: &str) -> u64 { use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); b.hash(&mut h); h.finish() }
pub async fn known(State((a, _)): S, Query(v): Query<HashMap<String, String>>) -> Response { fresh(friends(&a), &v) }
/// 知り合いと、2人の言葉
fn list(a: &App) -> String {
    let all = a.friends.lock().unwrap(); let en = l("", "e") == "e"; let day = |s: u64| (crate::app::now() / 1_000_000).saturating_sub(s) / 86400; let mut o = format!("<p>{}</p>", l("前に会った人と、2人の会話に出た用語と訳の組です。次に会ったとき、2人の聞き取りと訳に使います。相手の手元にも同じものが残り、片方がなくしても戻ります。発言の文は残しません。この記録は、ほかの人には送りません。", "People you have met, and the terms with translations that came up between the two of you. They are used for both of you when you meet again. Each of you keeps a copy, so if one loses it, it comes back. Sentences are not kept, and this record is not sent to anyone else."));
    if all.list.is_empty() { return o + &format!("<p>{}</p>", l("まだいません。", "Nobody yet.")) } let mut v: Vec<&Friend> = all.list.iter().collect(); v.sort_by_key(|f| std::cmp::Reverse(f.last));
    for f in v { let d = day(f.last); let when = if d == 0 { l("今日", "today").to_string() } else if en { format!("{d} days ago") } else { format!("{d}日前") }; let id = esc(&f.id);
        let w: String = f.words.iter().map(|w| format!("<form hx-post=/friends><input type=hidden name=op value=word><input type=hidden name=id value='{id}'><input type=hidden name=e value='{0}'><input type=hidden name=j value='{1}'>{0} = {1} <small>{2}</small><button aria-label='{3}'>×</button></form>", esc(&w.e), esc(&w.j), w.n, l("消す", "Remove"))).collect();
        o += &format!("<details class=own><summary>{} <small>{when}{}</small></summary>{}<form hx-post=/friends><input type=hidden name=op value=forget><input type=hidden name=id value='{id}'><p>{}</p><button>{}</button></form></details>", esc(&f.name), if !f.was.is_empty() { l("、機器が代わった", ", replaced by another device") } else if f.sure { l("、番号を比べた", ", numbers compared") } else { "" }, if w.is_empty() { format!("<p>{}</p>", l("2人の言葉は、まだありません。", "No shared terms yet.")) } else { format!("<div class='chips shared'>{w}</div>") }, l("忘れると、このPCから、この人の印と言葉が消えます。次に会ったときは「はじめて」になります。相手の手元の記録は消えません。", "Forgetting removes this person and your shared terms from this computer. Next time they will appear as new. Their own copy is not removed."), l("この人を忘れる", "Forget this person")) }
    o + "</div>"
}
#[derive(Deserialize)] pub struct Edit { op: String, id: String, #[serde(default)] e: String, #[serde(default)] j: String }
pub async fn edit(State((a, k)): S, Form(f): Form<Edit>) -> Html<String> { match f.op.as_str() { "forget" => k.forget(&f.id), "word" => { a.friends.lock().unwrap().unword(&f.id, &f.e, &f.j); a.changed.send_modify(|v| *v += 1) } _ => {} } Html(friends(&a)) }
/// 試験用。いまの様子を、そのまま読める形で返す
pub async fn state(State((_, k)): S) -> String {
    let p = k.peers.lock().unwrap(); let all = k.app().friends.lock().unwrap(); let g = |f: &Friend| serde_json::json!({"id": f.id, "name": f.name, "sure": f.sure, "was": f.was, "words": f.words});
    serde_json::json!({"peers": p.iter().map(|(id, p)| serde_json::json!({"id": id.to_string(), "name": p.name, "asks": p.asks, "ok": p.ok, "on": p.on, "can": p.can, "wait": p.wait, "by": p.by, "proved": p.proved, "level": level(p, p.friend.as_ref().and_then(|f| all.get(f)), &all), "friend": p.friend, "number": p.num.show, "asked": p.num.asked()})).collect::<Vec<_>>(), "friends": all.list.iter().map(g).collect::<Vec<_>>()}).to_string()
}
