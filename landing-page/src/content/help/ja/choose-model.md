---
title: "RAM に合わせた AI 翻訳モデルの選び方"
description: "FlashTransAI の翻訳モデル一覧と必要な RAM・ダウンロードサイズ、RAM 別の選び方、OS ごとの OCR モデル、Pro モデル、モデルの管理方法。"
order: 3
updated: "2026-11-20"
---

RAM 8 GB なら Qwen3 1.7B、16 GB 以上なら 4B モデルを使うと、より自然に翻訳できます。上の表はアプリ内の翻訳モデルの一覧で、数値はアプリのカタログからそのまま取得しています。

<h2 id="by-ram">RAM で選ぶ</h2>

1. RAM を確認します。macOS は Apple メニュー →「この Mac について」、Windows は 設定 → システム → バージョン情報、Linux は `free -h` を実行します。
2. **RAM 8 GB 以下：** **Qwen3 1.7B** を選びます。CPU で最速で、短い段落、システム画面、短い文に向いています。日本語への翻訳はやや弱めです。
3. **RAM 16 GB 以上：** **Qwen3 4B Instruct 2507**（コンテキストと用語集に対応）または **TranslateGemma 4B**（3 つの中で日本語への翻訳が最も得意ですが、RAM を多く使い、コンテキスト・用語集は使えません）を選びます。
4. ライブラリでは、RAM に合うモデルに「おすすめ」、重すぎるモデルに「RAM 不足」と表示されます。

「必要な RAM」の列はモデル実行中のメモリ量で、OS や他のアプリはこれに加えてメモリを使います。PC が遅い、または RAM が足りない場合は、[翻訳が遅い](/ja/help/troubleshooting/#slow-translation)と[RAM が足りない](/ja/help/troubleshooting/#not-enough-ram)を参照してください。

<h2 id="ocr">OCR モデル</h2>

- **macOS：** OS 標準の OCR（Apple Vision）を使うため、OCR モデルのダウンロードは不要です。
- **Windows：** Windows 標準の OCR を使うため、[OCR 言語パック](/ja/help/permissions/#windows-ocr-language-pack)が必要です。OCR モデルのダウンロードは不要です。
- **Linux：** ライブラリで **PaddleOCR — 日本語 / 英語** モデルをダウンロードします。このモデルはベトナム語の声調記号を読めません。[Linux でのベトナム語の声調記号](/ja/help/troubleshooting/#vietnamese-diacritics-linux)を参照してください。
- **PaddleOCR — 英語（超軽量）** は英語だけを読み取ります。英語からだけ翻訳する非常に非力な PC 向けです。

<h2 id="pro">Pro モデル</h2>

**Pro** と表示されるモデル（表の「プラン」列）には Pro ライセンスが必要です。設定 →「ライセンス」でキーを有効化してください。Pro 表示のないモデルは、キーなしですぐに使えます。有効化で通信がどう使われるかは、[ライセンスの有効化](/ja/help/privacy/#license-activation)を参照してください。

<h2 id="manage">モデルのダウンロードと管理</h2>

- ライブラリを開き、ダウンロードをクリックします。ダウンロードは一時停止・再開・キャンセルでき、モデルはいつでも削除してディスク容量を取り戻せます。
- 空きディスク容量は、少なくとも「ダウンロードサイズ」の列の値以上にしてください。
- アプリは許可リストにあるサーバーからだけダウンロードし、各ファイルのチェックサムを検証します。ダウンロードエラーは[モデルのダウンロードに失敗する](/ja/help/troubleshooting/#model-download-failed)を参照してください。
- 翻訳していないときに RAM を戻すには、設定 →「パフォーマンス」の「未使用でモデルを解放するまでの時間」を設定します。
