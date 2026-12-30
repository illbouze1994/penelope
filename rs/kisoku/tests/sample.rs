//! 見本の規則（sample/）で組み立てたときの試験。本物の規則の試験は、規則と一緒に非公開の側にある。
#![cfg(sample)]
use kisoku::{prep::Kisoku, store};
fn k() -> Kisoku { Kisoku::new("{}").unwrap() }
#[test] fn fillers_go() { assert_eq!(k().prep("えっと、明日は雨です。", "ja", &[]).plain, "明日は雨です。"); assert_eq!(k().prep("um, I like this book.", "en", &[]).plain, "I like this book."); }
#[test] fn negation_is_seen() { assert_eq!(k().prep("I do not like this book.", "en", &[]).pol, "neg"); assert_eq!(k().prep("I like this book.", "en", &[]).pol, "pos"); }
#[test] fn terms_are_found() { assert_eq!(k().prep("光合成について話します。", "ja", &[]).terms[0].1, "photosynthesis"); }
#[test] fn fixed_replies() { assert_eq!(store::pair("ja", "en").say.get(&store::norm("なるほど。")).map(String::as_str), Some("I see.")); }
#[test] fn unknown_language_passes_through() { assert_eq!(k().prep_to("Xyz 12", "sv", "ja", &[]).plain, "Xyz 12"); }
