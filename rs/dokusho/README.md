# 本の取り込みと検索（Rust）

Node.js も Python も使わない。GPU も要らない。文字起こし（OCR）と資料を外へ送る機能は入っていない。通信するのは、Webページをアドレスで入れるときだけ。

## 本体のアプリへのつなぎ方
```toml
dokusho = { path = "dokusho" }        # このフォルダ
```
```rust
use dokusho::{Add, Shelf};
// 会のフォルダ、辞書のフォルダ（空でも無くてもよい）、モデルのフォルダ、計算に使うスレッド数、GPUを試すか
let shelf = Shelf::open("arendt_lom", "jisho", Some("model".as_ref()), 2, false)?;   // Arc<Shelf>
let hits = shelf.search("悪魔が来て、もう一度この人生をやるかと聞く話", 5, None)?;
let page = shelf.page("ja1", "87", "")?;        // 資料のid、印刷ページ、部（無ければ空）
let rel  = shelf.related("en", 2000)?;           // hits の src と n
let dic  = shelf.jiten("natality", 3)?;
let d    = shelf.add_jisho(&["辞書.csv".into()], None, None)?;   // 事典のPDFが分かれているときは、まとめて渡す
shelf.set_jisho(&d.id, false)?;                  // 外す。true で戻す。ファイルは消えない
let terms = shelf.terms_json()?;                 // 本体の用語表と同じ形
let (id, h) = shelf.add(Add { path: "本.pdf".into(), role: Some("book".into()), ..Default::default() })?;
// add から返った時点で言葉の検索ができる。h は残り（意味、対訳、用語）が終わるのを待ちたいときだけ join する
let app = axum::Router::new().nest("/hon", dokusho::web::router(shelf));     // htmx の断片。場所は /hon に固定
```
- 関数は止まって待つ形なので、tokio の中では `spawn_blocking` で呼ぶ。`web::router` の中ではそうしてある
- 画面: `/hon`（全部入りの確認用）、断片は `/hon/search?q=` `/hon/related?src=&n=` `/hon/page?src=&page=&part=` `/hon/jiten?q=`（引く） `/hon/jisho`（辞書の一覧と入れる欄） `/hon/sources` `/hon/add-form`、足すのは `POST /hon/add`、辞書は `POST /hon/jisho/add`（multipart。file は複数可、name は任意）と `POST /hon/jisho/set`（id、on=1/0）。同じものの JSON は `/hon/api/…`、用語表は `/hon/api/terms.json`
- 会のフォルダに `app.json`（本体の `arendt_lom.json` と同じ形）を置くと、`terms_json` はそれを土台にして、無い語だけを足す。`status` が「確認済み」以外の訳は自動で選んだもの
- ログイン確認は入っていない。人を限るのは本体の側で行う

- 片仮名は表記の違い（長音、ヴ・バ・ウィ、小さい字、中黒）を無視して照らす。ペネロペでペネローペが見つかる
- 用語表の、辞書から拾った語は、辞書を入れる・外すと裏で自動で作り直す。辞書のフォルダを手で変えたときも、次に開いたときに作り直す

## 辞書
辞書は最初は1つも入っていない。それが標準で、無くても全部の機能が動く。使う人があとから入れる。
- 1つの辞書が、辞書のフォルダの `.db` 1つになる。複数を同時に使える。外すと名前が `.db.off` になるだけで、消えない
- 入れた辞書は、引いて読むのと、用語表（訳と聞き取り）の両方に使う。索引と、本の原文と翻訳から取った訳があるときは、そちらを優先する
- `terms_json` の辞書の語: 訳が1つに決まるものは confidence 0.7、訳が割れるものやふつうの会話によく出る語は 0.3。訳に使うのは 0.6 以上がよい。3000項目以下の辞書は、本に出てこない語も `"status":"辞書"` で足す
- 読める形: CSV・TSV・Excel（1行目に列の名前。「見出し」と、「英語」「原語」「解説」のどれか。「読み」も使う）、英辞郎の形、PDIC の1行の形、Yomitan の zip、事典の PDF。文字コードは自動で見分ける
- 表の先頭に `# 名前: …` `# 出典: …` と書くと、辞書の名前と説明になる
- 事典の PDF: 文字の入った、横書き2段組みで、見出しが1字下げで始まるもの。五十音などで分かれていても、1つでもよい。文字が無い、文字化けしている、切り分けられない PDF は、理由と直し方を返す。2GB まで
- コマンド: `dokusho jisho 会のフォルダ --jisho 辞書のフォルダ`（一覧）、続けて `add ファイル…`、`off 名前`、`on 名前`
- `mihon/哲学の見本辞書.csv` は試すための見本（64項目）。文はこのために新しく書いたもので、専門家の確認は受けていない。自由に配ってよい

## 動かすのに要るもの
- ONNX Runtime 1.24 以上（聞き取りの sherpa-onnx に付いてくる 1.28.2 で確認）。`onnxruntime.dll`（Linux は `libonnxruntime.so`）を実行ファイルと同じフォルダに置くか、環境変数 `ORT_DYLIB_PATH` で指す。
  置き忘れると Windows に元からある古い版（1.17）を拾い、意味の検索が使えず言葉の検索だけになる
- モデルのフォルダ: `model.onnx` `tokenizer.json` `model.json`。
  もとは Hugging Face の `Xenova/paraphrase-multilingual-MiniLM-L12-v2`（Apache-2.0）の `onnx/model_quantized.onnx` と `tokenizer.json`。`model.json` の中身は
  `{"vec": "vec-minilm", "dim": 384, "even": true, "near": 0.25, "lex": 0.1}`
- どちらも無くても、言葉の検索、ページ、つながり、辞典、用語表は動く

## 入れられるもの
- 文字の入った PDF、パワポ（.pptx。ノート、表、図の中の文字も）、Word（.docx。表と注も）、Excel（.xlsx）、CSV・TSV、テキスト、Markdown、HTML、EPUB、Webページ（アドレスで）
- 文字起こし済みの `.txt`（改ページ文字か `--- 12 ---` の行で頁を分ける）、文字起こしの結果の `.json`（Azure の形）は、本と同じように頁で扱う
- どれも「文字を読む → 言葉の検索がすぐ使える → 裏で意味、用語」の同じ流れに入る
- 古い .ppt・.doc・.xls、画像だけの資料、壊れたもの、大きすぎるもの（600MB、広げて300MB、文字2000万字、読むのに3分）は、理由と直し方を返す
- Webページは `Add { url: Some(…) , ..}`。通信するのはこのときだけで、送るのはアドレスだけ。PC の中や家・社内のネットワークのアドレスは、転送された先も含めて断る。JavaScript で中身を作るページと、ログインが要るページは読めない
- 場所: 本ではない資料は `place`（「スライド3」「シート「用語集」」、見出し）が付く。人に見せるときは `page` より `place` を使う。`sources` の `kind` は slide / section / sheet、本は null
- 用語の訳: 資料の中に「志向性（intentionality）」のように並べて書かれたものと、英語と日本語の列が並ぶ表からだけ取る（`"status":"資料の中の併記"`、confidence 0.7）。切れ目や訳が決まらないもの、略語、ふつうの会話によく出る語は入れない。片方の言語だけの資料では、入れた辞書にある語の訳だけが付く
- 同じ題（Webページは同じアドレス）でもう一度入れると、入れ替わる

## ビルド
`sh b.sh`（Windows 用）、`sh b.sh linux`。Docker の中だけで行い、PC には何も入れない。最初に `docker build -t dokusho-build .`。
Windows 用は Debian trixie の mingw-w64（gcc 14）で作る。bookworm の gcc 12 で作ると、起動した瞬間に落ちた（0xC0000005）。

## 部品
PDF を読む pdf_oxide（MIT/Apache-2.0）、Excel の calamine、HTML の scraper、XML の quick-xml、通信の ureq と rustls（ring）、ort、tokenizers、rusqlite、axum、htmx。`assets/freq_*.tsv` は wordfreq の語の頻度から作った表（CC BY-SA 4.0。配るときは出典を書く）。
