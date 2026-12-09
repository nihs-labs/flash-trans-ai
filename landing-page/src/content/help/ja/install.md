---
title: "FlashTransAI のインストール（macOS・Windows・Linux）"
description: "OS ごとの FlashTransAI のインストール方法：動作環境、macOS・Windows・Linux へのインストール、SHA-256 によるファイルの検証、初回起動までの流れ。"
order: 1
updated: "2026-12-10"
---

FlashTransAI のインストールは数分で終わります。[ダウンロード](/ja/download/)ページでお使いの OS 用のインストーラーを入手し、通常のアプリと同じようにインストールして、初回起動時に翻訳モデルをダウンロードします。アカウントは不要です。

<h2 id="requirements">動作環境</h2>

- **OS：** macOS 13 以降、Windows 10（64 ビット）以降、Linux は Ubuntu 22.04 以降（X11 セッション）。
- **最小構成：** 4 コアの 64 ビット CPU、RAM 8 GB、空きディスク 3 GB。GPU は不要です。
- **推奨：** RAM 16 GB、空きディスク 6 GB。より自然な翻訳ができる 4B モデルを使えます。

最小構成に満たない PC でもインストールはできます。最も軽いモデルを選んでください。[翻訳モデルの選び方](/ja/help/choose-model/)を参照してください。

<h2 id="macos">macOS へのインストール</h2>

1. お使いの Mac のチップに合う `.dmg` をダウンロードします。Apple Silicon（M1 以降、`arm64`）は `FlashTransAI_<バージョン>_aarch64.dmg`、Intel Mac（`x64`）は `FlashTransAI_<バージョン>_x64.dmg` です。どちらか分からない場合は、Apple メニュー →「この Mac について」で確認できます。
2. `.dmg` を開き、**FlashTransAI** を **アプリケーション** フォルダにドラッグします。
3. 一度アプリを開くと、このビルドは署名・公証されていない（ファイル名の末尾が `-unsigned`）ため、開発元を確認できないと表示されます。システム設定 › プライバシーとセキュリティ › このまま開く（「セキュリティ」までスクロール）で FlashTransAI の **このまま開く** をクリックし、もう一度アプリを開いてください。
4. 初めて翻訳するとき、macOS から画面収録の許可を求められます。[macOS の権限](/ja/help/permissions/#macos-screen-recording)を参照してください。

「このまま開く」が表示されない場合（macOS 15 以降）の代替手段として、ターミナルで次を実行します。

<pre><code>xattr -dr com.apple.quarantine /Applications/FlashTransAI.app</code></pre>

このコマンドは、このアプリだけから「インターネットからダウンロード」のフラグを外します。

<p data-note="tcc-reset">アップデートのたびに、macOS が画面収録の許可を再度求めることがあります。再度許可する場所: macOS 15 以降: システム設定 › プライバシーとセキュリティ › 画面収録とシステムオーディオ録音。macOS 14: システム設定 › プライバシーとセキュリティ › 画面収録。</p>

<h2 id="windows">Windows へのインストール</h2>

1. `FlashTransAI_<バージョン>_x64-setup.exe` をダウンロードして実行します。インストーラーは現在の Windows アカウントにだけインストールするため、管理者権限は求められません（UAC の確認は出ません）。
2. SmartScreen が止めた場合: 「詳細情報」→「実行」。このビルドはまだコード署名されていません（SignPath の署名が使えるまで）。
3. スタートメニューから FlashTransAI を開きます。文字を読み取るには、元の言語に対応した OCR の言語パックが Windows に必要です。[Windows の OCR 言語パック](/ja/help/permissions/#windows-ocr-language-pack)を参照してください。

<h2 id="linux">Linux へのインストール</h2>

次の 2 つのパッケージのどちらかを選びます。どちらも x64 用です。

1. **AppImage：** <code>chmod +x FlashTransAI_*.AppImage</code> を実行してから、そのファイルを起動します。FUSE が見つからないと表示される場合は `libfuse2` パッケージをインストールしてください（Ubuntu 24.04 では `libfuse2t64`）。
2. **Debian / Ubuntu（.deb）：** <code>sudo apt install ./FlashTransAI_*_amd64.deb</code> を実行します。必要なライブラリは自動で入り、アプリケーションメニューにも追加されます。
3. `.deb` は自動更新されません。新しい版をダウンロードして再インストールしてください。AppImage はアプリ内で更新されます。

FlashTransAI は **X11** セッションで全機能に対応しています。Ubuntu は標準で Wayland でログインします。[Wayland の制限](/ja/help/permissions/#linux-wayland)を参照してください。

<h2 id="verify-sha256">SHA-256 でダウンロードしたファイルを検証する</h2>

[GitHub Releases](https://github.com/nihs-labs/flash-trans-ai/releases) の各リリースには `SHA256SUMS` ファイルがあります。ダウンロードしたファイルの SHA-256 チェックサムを計算し、`SHA256SUMS` 内の同じファイル名の行と比べてください。完全に一致する必要があります。違う場合はインストールせず、もう一度ダウンロードしてください。

- **macOS：** <code>shasum -a 256 FlashTransAI_*.dmg</code>
- **Windows（PowerShell）：** <code>Get-FileHash -Algorithm SHA256 .\FlashTransAI_*.exe</code>
- **Linux：** <code>sha256sum FlashTransAI_*.AppImage</code>

<h2 id="first-run">初回起動</h2>

初めてアプリを開くと、4 ステップのガイドが表示されます。言語の選択、モデルのダウンロード、権限の許可（macOS のみ）、範囲を囲んで試す、の順です。どのステップもスキップでき、後から設定 →「初回ガイド」で見直せます。かぎ括弧で囲んだ名前は、アプリの表示言語を日本語にしたときに実際に表示されるラベルです。

- どのモデルをダウンロードするか迷ったら：[翻訳モデルの選び方](/ja/help/choose-model/)を参照してください。
- 範囲を選ぶキー：[ショートカット一覧](/ja/help/shortcuts/)を参照してください。
- 問題が起きたら：[トラブルシューティング](/ja/help/troubleshooting/)を参照してください。
