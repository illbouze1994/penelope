//! 会話の題材になる本や資料を取り込み、引くライブラリ。
//! 使い方: `let s = Shelf::open(会のフォルダ, 辞書のフォルダ, モデルのフォルダ, true)?; s.search("思考の風", 5, None)?;`
pub mod add;
pub mod align;
pub mod club;
pub mod db;
pub mod docs;
pub mod emb;
pub mod jipdf;
pub mod jisho;
pub mod jiten;
pub mod raw;
pub mod terms;
pub mod text;
pub mod web;
pub use add::Add;
pub use club::{Hit, Pair, Shelf};
/// 画面の言葉。true なら英語
pub static EN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 画面に出す言葉を、日本語と英語から選ぶ
pub fn l<'a>(ja: &'a str, en: &'a str) -> &'a str { if EN.load(std::sync::atomic::Ordering::Relaxed) { en } else { ja } }
