# 組み立て方

Linux（x86-64）の上で、Linux版、Windows版、Mac版（Apple Silicon）を組み立てています。Rust 1.100.1（2024 edition）、cmake、clang、llvm-18 を使いました。
試験用のLinux版だけなら、`bash scripts/setup.sh linux` のあと `cd rs && cargo build --release` で足ります。

## 最初に用意するもの

1. **lib/sys**（翻訳の土台）と **sherpa-onnx 2.0.4**（聞き取り）: `scripts/setup.sh linux windows mac` が、照合値を確かめて取ってくる。
   - lib/sys は、crates.io の `llama-cpp-sys-2` 0.1.161 の中の `llama.cpp` を、ggml-org/llama.cpp のタグ `v1.0.0` に入れ替えて、`lib/patches` の3つの差分を当てたもの（GPUの部品を使わない、待ち合わせの直し、公開元の 50518b64 と 838d9424 から取った CVE-2026-133710 の直し）。
   - sherpa-onnx は、PyPI の `sherpa-onnx-core` 2.0.4 の wheel の中の `sherpa_onnx/lib`。Pythonは動かさない。
2. **haas-gguf**（日本語の聞き取りの子プロセス）: https://github.com/third-intelligence/haas-asr の `e8764a8b01a3db66b1260eb43b424c3a3536828a`、`ondevice/gguf`。
   - `cmake -B build -DCMAKE_BUILD_TYPE=Release && cmake --build build --target haas-gguf`。BLAS、CUDA、Vulkan は切る。ggml 1.2.0 は CMake が照合値を確かめて取ってくる。
   - 組み立てる前に、haas-asr の一番上で `git apply lib/patches/haas-gguf-confidence.patch`。引数 `--confidence` を付けたときだけ、文字ごとの確かさを3つ目の欄に出す。聞き取る文は変わらない。アプリはこの引数を使うので、当てていないものは動かない。
   - Windows: `-DCMAKE_TOOLCHAIN_FILE=lib/mingw.cmake -DCMAKE_EXE_LINKER_FLAGS="-static lib/utf8.res"`。`utf8.res` は `x86_64-w64-mingw32-windres lib/utf8.rc -O coff -o lib/utf8.res`。
   - Mac: `patches/haas-gguf-mac.patch` を当て、`-DCMAKE_TOOLCHAIN_FILE=lib/mac/arm.cmake`。
   - 取ってきた ggml（`build/_deps/ggml-src`）に `patches/ggml-1.2.0-haas-gguf.patch` を当ててから組み立てる（待ち合わせの直しなど、lib/sys と同じ内容）。
3. **規則**: 配布版を作るときだけ、非公開の規則一式を `rs/kisoku/private` に置く。無ければ `rs/kisoku/sample` の見本で組み立て、配布の形にするスクリプトは止まる。
4. **Macだけ**: zig 0.17.1（PyPI の `ziglang`）を `lib/mac/zig`、apple-codesign（rcodesign）0.29.0 を `lib/mac/cs/bin`。`lib/mac/sdk` には Apple の SDK を入れず、`stub.py` で作る借り口（tbd）と zig のヘッダーを使う。
5. **モデル**: 組み立てには要らない。配る形にするときだけ、小さい `vad.onnx`（Silero VAD）、各 `tokens.txt`、`e5/model.json` を 環境変数 `PENELOPE_MODELS` のフォルダ（書かなければ `~/m`）から取る。大きいモデルは、はじめて開いたときにアプリが取る。

## 組み立て

    cd rs && cargo build --release                                   # Linux（ブラウザーで見る試験用）
    cargo build --release --features gtk --target-dir target-gtk     # Linux（配布版。窓とマイクが付く。GTKとWebKitGTKが要る）
    bash win.sh   && bash ../lib/win_pack.sh <DLLのフォルダ> && python3 ../lib/win_zip.py
    bash mac.sh   && bash ../lib/mac/pack.sh && python3 ../lib/mac/zip.py

`<DLLのフォルダ>` には WebView2Loader.dll、haas-gguf.exe、onnxruntime.dll、sherpa-onnx-c-api.dll を置く。Windowsの組み立てには mingw-w64（posix）が要る。
Rustの部品の使用条件の一覧は、Windowsでは `win_pack.sh` が作る。Macは `python3 lib/mac/lic.py aarch64-apple-darwin "lib/mac/licenses/Rust crates.txt"` で、部品を変えたときに作り直す。

### Linuxの配布版
古い glibc でも動くよう、`lib/linux/Dockerfile` の Ubuntu 22.04 の中で組み立てる。`~/.cargo` と `~/.rustup` は、外のものをそのまま見せる。

    docker build -t penelope-linux lib/linux
    docker run --rm -v ~/.cargo:/root/.cargo -v ~/.rustup:/root/.rustup -v "$PWD":/p -v <モデルのフォルダ>:/m -e PENELOPE_MODELS=/m penelope-linux bash -c '
      export PATH=/root/.cargo/bin:$PATH; bash /p/lib/linux/haas.sh; cd /p/rs && cargo build --release --features gtk --target-dir target-gtk && bash /p/lib/linux/pack.sh /p/dist'

`dist` に、Arch系の `.pkg.tar.zst`、Debian系の `.deb`、Fedora と openSUSE の `.rpm`、そのほかの `.tar.gz` ができる。GTK、WebKitGTK、ALSA は各ディストリビューションのものを使い、同梱しない。
設定と記録は `~/.local/share/penelope` に置く。マイクは PulseAudio の口（PipeWire も持っている）から取り、無ければ ALSA を使う。

`lib/linux/test/t.sh` は、入れたパッケージを、仮の画面（Xvfb）と仮のマイクで動かし、声から字幕までを画像と記録に残す。

## 試験

    bash scripts/check.sh kisoku dokusho app

規則の試験は、本物の規則があればその試験、無ければ見本の試験になる。窓の試験は `cd rs && cargo test --release --features gtk`。

rs/.cargo/config.toml の `target-cpu=x86-64-v3` は Linux と Windows の両方に効く。AVX2 の無いPCでは動かない。

## 使っているモデルと取得元

版（コミット）、大きさ、SHA-256 は `rs/src/model.rs` の `LIST` に固定してある。すべて Hugging Face。
- 翻訳: `pfnet/plamo-3-translate-0.8b-GGUF`（PLaMo Community License。「Built with PLaMo」の表示が要る。商用は条件あり）
- 日本語: `third-intelligence/Haas-ja-v1.5-GGUF`（Apache-2.0）
- 英語と欧州の言葉: `csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8` と `-v3-int8`（NVIDIA、CC BY 4.0）
- 日中韓英と二つ目の耳: `csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17`（SenseVoiceSmall、FunASR の使用条件）
- 資料の検索: `Xenova/paraphrase-multilingual-MiniLM-L12-v2`（Apache-2.0）
- 声の区切り: Silero VAD（MIT）
くわしい表示と使用条件は `lib/mac/licenses/`。画面の部品は htmx 2.0.11（同梱）。
