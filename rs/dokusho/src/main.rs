//! 確認用。本体のアプリはライブラリとして使う。
use dokusho::Shelf;
use std::{path::{Path, PathBuf}, time::Instant};

fn main() -> anyhow::Result<()> {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let mut opt = |k: &str| -> Option<String> { let i = a.iter().position(|x| x == k)?; a.remove(i); Some(a.remove(i)) };
    let model = opt("--model").map(PathBuf::from);
    let threads: usize = opt("--threads").map(|x| x.parse()).transpose()?.unwrap_or(4);
    let jiten = opt("--jisho").or_else(|| opt("--jiten")).unwrap_or("jisho".into());
    let port: u16 = opt("--port").map(|x| x.parse()).transpose()?.unwrap_or(8765);
    let k: usize = opt("-k").map(|x| x.parse()).transpose()?.unwrap_or(5);
    let add = dokusho::Add { id: opt("--id"), lang: opt("--lang"), role: opt("--role"), title: opt("--title"), translation_of: opt("--translation-of"), toc: opt("--toc").map(PathBuf::from), path: PathBuf::new(), url: None };
    let gpu = a.iter().position(|x| x == "--gpu").map(|i| a.remove(i)).is_some();
    let club = || -> anyhow::Result<_> { Shelf::open(Path::new(&a[1]), Path::new(&jiten), model.as_deref(), threads, gpu) };
    match a.first().map(String::as_str) {
        // 1行に1つの問いを読み、結果をJSONで返す
        Some("batch") => {
            let t = Instant::now(); let s = club()?; eprintln!("開くまで {:.2}秒", t.elapsed().as_secs_f64());
            if model.is_some() { s.wait(); eprintln!("モデルまで {:.2}秒", t.elapsed().as_secs_f64()); }
            for q in std::io::stdin().lines() {
                let q = q?; let t = Instant::now(); let h = s.search(&q, k, None)?;
                println!("{}", serde_json::json!({"q": q, "ms": t.elapsed().as_secs_f64() * 1e3, "hits": h}));
            }
        }
        // 関数を呼んだ結果をそのまま出す（Python版との照合用）。1行に「関数<TAB>引数…」
        Some("call") => {
            let s = club()?;
            for l in std::io::stdin().lines() {
                let l = l?; let p: Vec<&str> = l.split('\t').collect();
                let v = match p[0] {
                    "page" => serde_json::to_value(s.page(p[1], p[2], p.get(3).unwrap_or(&""))?)?,
                    "related" => serde_json::to_value(s.related(p[1], p[2].parse()?)?)?,
                    "jiten" => serde_json::to_value(s.jiten(p[1], 3)?)?,
                    "terms" => serde_json::to_value(s.terms()?)?,
                    "terms_json" => s.terms_json()?,
                    x => anyhow::bail!("知らない関数: {x}"),
                };
                println!("{v}");
            }
        }
        // 文字を段落と文に分けた結果だけを見る: parse ファイル [en|ja] [目次] [--fix]
        Some("parse") => {
            let fix = a.iter().any(|x| x == "--fix"); let t = Instant::now();
            let s = dokusho::text::read(Path::new(&a[1]))?; let t1 = t.elapsed().as_secs_f64();
            let ja = match a.get(2).map(String::as_str) { Some("en") => false, Some("ja") => true, _ => dokusho::text::guess_ja(&s) };
            let toc = match a.get(3).filter(|x| *x != "--fix") { Some(p) => std::fs::read_to_string(p)?.lines().filter_map(|l| { let v: Vec<String> = l.split('\t').map(String::from).collect(); v.try_into().ok() }).collect(), None => vec![] };
            let b = dokusho::text::book(&s, ja, &toc, fix);
            eprintln!("読む {t1:.2}秒 分ける {:.2}秒 日本語{ja} {} 頁{} 印刷番号{} 段落{} 文{}", t.elapsed().as_secs_f64() - t1, dokusho::text::quality(&s, ja).1, s.len(), b.labels.iter().flatten().count(), b.paras.len(), b.sents.len());
            println!("{}", serde_json::json!({"labels": b.labels, "parts": b.parts, "heads": b.heads, "paras": b.paras.iter().map(|p| (&p.sec, p.pdf, p.pdf_end, &p.text)).collect::<Vec<_>>(), "sents": b.sents.iter().map(|p| (p.para, p.pdf, p.pdf_end, &p.text)).collect::<Vec<_>>()}));
        }
        // 紙面の行をそのまま見る: lines ファイル 頁番目…
        Some("lines") => { let t = Instant::now(); let s = dokusho::text::read(Path::new(&a[1]))?; eprintln!("{}枚 {:.1}秒", s.len(), t.elapsed().as_secs_f64()); for i in &a[2..] { for l in &s[i.parse::<usize>()?].lines { println!("{i}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{}", l.x0, l.y0, l.x1, l.y1, l.t); } } }
        // 本を足す: add 会のフォルダ ファイル [--id --lang --role --title --translation-of --toc]
        Some("add") => {
            let s = club()?; let t = Instant::now();
            let (id, h) = s.add(dokusho::Add { path: PathBuf::from(&a[2]), url: Some(a[2].clone()).filter(|x| x.starts_with("http://") || x.starts_with("https://")), ..add })?;
            println!("{id} 言葉で探せるまで {:.2}秒", t.elapsed().as_secs_f64());
            h.join().map_err(|_| anyhow::anyhow!("途中で止まりました"))??;
            println!("すべて {:.1}秒 {}", t.elapsed().as_secs_f64(), s.sources()?.iter().find(|x| x.id == id).and_then(|x| x.seconds.clone()).unwrap_or_default());
        }
        // 用語表だけを作り直す
        Some("terms") => { let s = club()?; s.wait(); let c = dokusho::db::open(&s.dir)?; let t = Instant::now(); println!("{}語 {:.1}秒", dokusho::terms::run(&s, &c, &a[2])?, t.elapsed().as_secs_f64()); }
        // 辞書: jisho 会のフォルダ [add ファイル… | off 名前 | on 名前]
        Some("jisho") => {
            let s = club()?; let t = Instant::now();
            match a.get(2).map(String::as_str) { Some("add") => println!("{:?} {:.2}秒", s.jisho.add(&a[3..].iter().map(PathBuf::from).collect::<Vec<_>>(), None, None)?, t.elapsed().as_secs_f64()), Some(x @ ("on" | "off")) => s.jisho.set(&a[3], x == "on")?, _ => {} }
            s.refresh().join().map_err(|_| anyhow::anyhow!("途中で止まりました"))?;
            for x in s.jisho.list() { println!("{} {} {}項目 {}組 {}", if x.on { "○" } else { "×" }, x.name, x.entries, x.pairs, x.note.replace('\n', " ")); }
            println!("用語 {}語 {:.1}秒", s.terms()?.len(), t.elapsed().as_secs_f64());
        }
        // 辞書から拾った語だけを作り直す
        Some("quick") => { let s = club()?; let c = dokusho::db::open(&s.dir)?; for x in s.sources()? { dokusho::terms::quick(&s, &c, &x.id, x.lang == "ja")?; } dokusho::db::bump(&c)?; println!("{}語", s.terms()?.len()); }
        // 対訳とつながりだけを作り直す
        Some("align") => { let s = club()?; s.wait(); let c = dokusho::db::open(&s.dir)?; let t = Instant::now(); let v = s.dir.join(&s.conf.vec);
            for x in s.sources()? { if let Some(o) = &x.translation_of { println!("{} {}組 {:.1}秒", x.id, dokusho::align::align(&c, &v, s.conf.dim, o, &x.id)?, t.elapsed().as_secs_f64()); } }
            dokusho::align::related(&c, &v, s.conf.dim, 5)?; println!("つながり {:.1}秒", t.elapsed().as_secs_f64()); }
        _ => println!("dokusho add|jisho|batch|call|parse 会のフォルダ [--model フォルダ] [--jisho 辞書のフォルダ] [--threads 4] [--gpu]"),
    }
    Ok(())
}
