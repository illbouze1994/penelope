# 検査と公開の手順

## 1. ソースの検査
`scripts/check.sh` が、手元でもCIでも同じ検査を回します。ふだんは手元で回し、公開する版の候補ができたら、GitHubの「Check」ワークフローを手で動かして確かめます。

| 名前 | 見ること |
|---|---|
| `guard` | 非公開の規則、モデル、配布物、会話の記録、鍵が混ざっていないか |
| `osv` | OSV-Scanner。`Cargo.lock` の部品に、知られている弱点がないか |
| `kisoku` `dokusho` `app` | 組み立てと試験 |

合格の条件:
- **High以上（CVSS 7.0以上）**: 1件でもあれば不合格です。直した版か、避ける方法があれば直します。どちらも無いときだけ、`osv-scanner.toml` に理由と期限を書いて外します。期限が過ぎると不合格に戻ります。
- **Medium以下**: 止めません。使っている経路にあるかを調べ、直せるなら直し、結果を下の表に書きます。

OSV-Scannerが見るのは Rust の部品だけです。C と C++ の部品と、同梱の htmx は対象に入らないので、公開の前に、版のコミット番号で [OSV](https://osv.dev/) に問い合わせ、公開元の変更履歴も見て、結果を下の表に書きます。

### Medium以下の記録（2026-12-30）
どれも「保守終了」のお知らせで、弱点が見つかったわけではありません。

| 部品 | 使っている経路 | 判断 |
|---|---|---|
| paste 1.0.15 | tokenizers → paste。組み立てのときだけ動き、アプリには入らない | 害なし。tokenizers 1.0 で無くなるが、出て間もない大きな書き直しなので、落ち着いてから上げる |
| ttf-parser 0.25.1 | pdf_oxide → ttf-parser。PDFを入れたときに動く | unsafe を使わない作りで、壊れたPDFでもメモリは壊れない。pdf_oxide の最新版もまだ使っているので、待つ |
| chrono 0.4.46 | iroh → netwatch → chrono。Windowsだけ | iroh の最新版もまだ使っているので、待つ |

### C と C++ の部品の記録（2026-12-31）

| 部品 | 知られている弱点 | 判断 |
|---|---|---|
| llama.cpp v1.0.0 | CVE-2026-133710（細工した GGUF でメモリの外に書く） | 公開元の直しを `lib/patches` で当てる。1.0.0では、自分で選んだモデルを足せないようにした |
| llama.cpp v1.0.0 | CVE-2026-134540、137057、137567、158483 | llama-server、文法、RPC の弱点。どれも使っていない |
| sherpa-onnx 2.0.4 | CVE-2026-108954（細工したモデルの値を疑わない） | 直した版がまだ無い。使えるモデルを、照合値を控えたものだけにして避ける |
| ONNX Runtime 1.28.2 | この版に当たる CVE は無い。後の版で、細工したモデルに対する直しが入っている | 同じ理由で避ける。sherpa-onnx に合わせて上げる |
| SQLite 3.55.0 | FTS3〜5、R-Tree、json_each、細工した DB の弱点が13件 | どの機能も使わず、DB はアプリが自分で作ったものだけを開く |
| KissFFT | CVE-2025-34297、CVE-2026-41445 | 32ビット版と、多次元の関数の弱点。どちらも使っていない |

ggml 1.2.0、WebView2Loader、htmx 2.0.11 には見つかっていません。

## 2. 配布物の検査と公開
1. Windows版、Mac版、Linux版を組み立てます（[build.md](build.md)）。
2. `scripts/release.sh Penelope_Windows.zip Penelope_Mac.zip penelope*`: 上の検査を全部通し、ClamAVで配布物と展開した中身を調べ、合格したものだけを、照合値と一緒に下書きのReleaseに置きます。
3. GitHubの「Try on Mac」ワークフローをタグを指定して動かすと、下書きのMac版を本物のMac（Apple Silicon）で開き、読み上げの録音から字幕が出るかを確かめます。マイク、Gatekeeperの警告、相手との接続は見ません。中身は `scripts/try-mac.sh` です。
4. GitHubの「Release」ワークフローをタグを指定して動かすと、下書きの配布物をもう一度調べ、合格したら公開します。

ClamAVの検出には深刻度がないので、1件でも見つかれば不合格です。誤検知と確かめたものだけ、`clamav-allow.toml` に理由と期限を書いて外せます。定義を新しくできないときも不合格にします。

## コミットの書き方
[Conventional Commits](https://www.conventionalcommits.org/ja/v1.0.0/) の形にします。例: `feat: …`、`fix: …`、`docs: …`、`ci: …`。
