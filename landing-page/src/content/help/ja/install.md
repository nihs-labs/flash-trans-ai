---
title: "FlashTransAI のインストール（macOS・Windows・Linux）"
description: "OS ごとの FlashTransAI のインストール方法：動作環境、macOS・Windows・Linux へのインストール、SHA-256 によるファイルの検証、初回起動までの流れ。"
order: 1
updated: "2026-11-20"
---

FlashTransAI のインストールは数分で終わります。[ダウンロード](/ja/download/)ページでお使いの OS 用のインストーラーを入手し、通常のアプリと同じようにインストールして、初回起動時に翻訳モデルをダウンロードします。アカウントは不要です。

<h2 id="requirements">動作環境</h2>

- **OS：** macOS 13 以降、Windows 10（64 ビット）以降、Linux は Ubuntu 22.04 以降（X11 セッション）。
- **最小構成：** 4 コアの 64 ビット CPU、RAM 8 GB、空きディスク 3 GB。GPU は不要です。
- **推奨：** RAM 16 GB、空きディスク 6 GB。より自然な翻訳ができる 4B モデルを使えます。

最小構成に満たない PC でもインストールはできます。最も軽いモデルを選んでください。[翻訳モデルの選び方](/ja/help/choose-model/)を参照してください。

<h2 id="macos">macOS へのインストール</h2>

1. お使いの Mac のチップに合うものをダウンロードします。Apple Silicon（M1 以降）は `FlashTransAI_<バージョン>_aarch64.dmg`、Intel Mac は `FlashTransAI_<バージョン>_x64.dmg` です。どちらか分からない場合は、Apple メニュー →「この Mac について」で確認できます。
2. `.dmg` ファイルを開き、**FlashTransAI** を **アプリケーション** フォルダにドラッグします。
3. Launchpad またはアプリケーションフォルダから FlashTransAI を開きます。署名と公証が済んだビルドでは、「インターネットからダウンロードされました。開きますか？」という標準の確認だけが表示されます。
4. 未署名または未公証のビルド（ファイル名の末尾が `-unsigned`）は macOS にブロックされます。システム設定 → プライバシーとセキュリティ を開き、「セキュリティ」までスクロールして FlashTransAI の **このまま開く** をクリックし、もう一度アプリを開いてください。
5. 初めて翻訳するとき、macOS から画面収録の許可を求められます。[macOS の権限](/ja/help/permissions/#macos-screen-recording)を参照してください。

<h2 id="windows">Windows へのインストール</h2>

1. `FlashTransAI_<バージョン>_x64-setup.exe` をダウンロードします。
2. ファイルを実行します。インストーラーは現在の Windows アカウントにだけインストールするため、管理者権限は求められません（UAC の確認は出ません）。
3. 未署名のビルドで SmartScreen の「Windows によって PC が保護されました」画面が出たら、**詳細情報** をクリックして **実行** を選びます。署名済みのビルドでは発行元の名前が表示されます。
4. スタートメニューから FlashTransAI を開きます。文字を読み取るには、元の言語に対応した OCR の言語パックが Windows に必要です。[Windows の OCR 言語パック](/ja/help/permissions/#windows-ocr-language-pack)を参照してください。

<h2 id="linux">Linux へのインストール</h2>

次の 2 つのパッケージのどちらかを選びます。どちらも x64 用です。

- **AppImage：** `chmod +x FlashTransAI_<バージョン>_amd64.AppImage` を実行してから、そのファイルを起動します。FUSE が見つからないと表示される場合は `libfuse2` パッケージをインストールしてください（Ubuntu 24.04 では `libfuse2t64`）。
- **.deb パッケージ：** `sudo apt install ./FlashTransAI_<バージョン>_amd64.deb` を実行します。必要なライブラリ（`libwebkit2gtk-4.1-0`、`libgtk-3-0`、`libayatana-appindicator3-1`）は自動で入り、アプリケーションメニューにも追加されます。`.deb` でインストールしたアプリはその場では更新されません。新しいバージョンが出ると、アプリがダウンロードページを開くので、新しい `.deb` を取得してください。

FlashTransAI は **X11** セッションで全機能に対応しています。Ubuntu は標準で Wayland でログインします。[Wayland の制限](/ja/help/permissions/#linux-wayland)を参照してください。

<h2 id="verify-sha256">SHA-256 でダウンロードしたファイルを検証する</h2>

[ダウンロード](/ja/download/)ページには各インストーラーの SHA-256 チェックサムが載っています。ダウンロードしたファイルのチェックサムを計算し、ページの値と比べてください。完全に一致する必要があります。違う場合はインストールせず、もう一度ダウンロードしてください。

- **macOS：** `shasum -a 256 <ファイル名>`
- **Windows（PowerShell）：** `Get-FileHash <ファイル名> -Algorithm SHA256`
- **Linux：** `sha256sum <ファイル名>`

<h2 id="first-run">初回起動</h2>

初めてアプリを開くと、4 ステップのガイドが表示されます。言語の選択、モデルのダウンロード、権限の許可（macOS のみ）、範囲を囲んで試す、の順です。どのステップもスキップでき、後から設定 →「初回ガイド」で見直せます。かぎ括弧で囲んだ名前は、アプリの表示言語を日本語にしたときに実際に表示されるラベルです。

- どのモデルをダウンロードするか迷ったら：[翻訳モデルの選び方](/ja/help/choose-model/)を参照してください。
- 範囲を選ぶキー：[ショートカット一覧](/ja/help/shortcuts/)を参照してください。
- 問題が起きたら：[トラブルシューティング](/ja/help/troubleshooting/)を参照してください。
