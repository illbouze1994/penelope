//! 規則のしまい方を選ぶ。非公開の `../private/seal.rs` があればそれを、無ければ、そのまま入れるだけの `plain.rs` を使う。
fn main() {
    let p = "../private/seal.rs"; let from = if std::path::Path::new(p).exists() { p } else { "src/plain.rs" };
    println!("cargo:rerun-if-changed={}\ncargo:rerun-if-changed=src/plain.rs\ncargo:rerun-if-changed=build.rs", if from == p { p } else { "../private/.none" });
    std::fs::copy(from, format!("{}/seal.rs", std::env::var("OUT_DIR").unwrap())).unwrap();
}
