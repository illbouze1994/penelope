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

OSV-Scannerが見るのは Rust の部品だけです。`scripts/setup.sh` が取ってくる llama.cpp と sherpa-onnx（ONNX Runtime）、同梱の htmx は対象に入りません。版を上げるときに、公開元のお知らせを見てください。

### Medium以下の記録（2026-12-30）
どれも「保守終了」のお知らせで、弱点が見つかったわけではありません。

| 部品 | 使っている経路 | 判断 |
|---|---|---|
| paste 1.0.15 | tokenizers → paste。組み立てのときだけ動き、アプリには入らない | 害なし。tokenizers 1.0 で無くなるが、出て間もない大きな書き直しなので、落ち着いてから上げる |
| ttf-parser 0.25.1 | pdf_oxide → ttf-parser。PDFを入れたときに動く | unsafe を使わない作りで、壊れたPDFでもメモリは壊れない。pdf_oxide の最新版もまだ使っているので、待つ |
| chrono 0.4.46 | iroh → netwatch → chrono。Windowsだけ | iroh の最新版もまだ使っているので、待つ |

## 2. 配布物の検査と公開
1. Windows版、Mac版、Linux版を組み立てます（[build.md](build.md)）。
2. `scripts/release.sh Penelope_Windows.zip Penelope_Mac.zip penelope*`: 上の検査を全部通し、ClamAVで配布物と展開した中身を調べ、合格したものだけを、照合値と一緒に下書きのReleaseに置きます。
3. GitHubの「Try on Mac」ワークフローをタグを指定して動かすと、下書きのMac版を本物のMac（Apple Silicon）で開き、読み上げの録音から字幕が出るかを確かめます。マイク、Gatekeeperの警告、相手との接続は見ません。中身は `scripts/try-mac.sh` です。
4. GitHubの「Release」ワークフローをタグを指定して動かすと、下書きの配布物をもう一度調べ、合格したら公開します。

ClamAVの検出には深刻度がないので、1件でも見つかれば不合格です。誤検知と確かめたものだけ、`clamav-allow.toml` に理由と期限を書いて外せます。定義を新しくできないときも不合格にします。

## コミットの書き方
[Conventional Commits](https://www.conventionalcommits.org/ja/v1.0.0/) の形にします。例: `feat: …`、`fix: …`、`docs: …`、`ci: …`。
