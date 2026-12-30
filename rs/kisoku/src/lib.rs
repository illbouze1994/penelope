//! 発言を訳す前と後の規則。規則そのものは private/（無ければ見本の sample/）にあり、組み立てるときに埋め込む。ここには言語に依らない骨組みだけを置く。
pub mod re; pub mod store; pub mod rules; pub mod num; pub mod subject; pub mod fixup; pub mod prep; pub mod sound; pub mod talk; pub mod style;
