---
title: "低スペック PC でオフライン AI 翻訳は動く？モデルの選び方"
description: "GPU のない低スペック PC でも FlashTransAI ならオフライン AI 翻訳が動きます。RAM 別のモデルの選び方：8 GB なら Qwen3 1.7B、16 GB なら 4B モデル。"
answer: "はい、FlashTransAI は CPU だけで動くので、低スペック PC でもオフライン AI 翻訳が使えます。RAM 8 GB なら Qwen3 1.7B、16 GB 以上なら 4B モデルでより自然な翻訳になります。"
order: 2
updated: "2026-11-28"
steps:
  - name: "RAM を確認する"
    text: "macOS：アップルメニュー →「この Mac について」。Windows：設定 → システム → バージョン情報。Linux：free -h を実行。"
  - name: "ライブラリを開く"
    text: "ライブラリには各モデルに必要な RAM が表示され、お使いのパソコンに合うモデルに印が付きます。"
  - name: "おすすめのモデルを入れる"
    text: "RAM 8 GB：Qwen3 1.7B。16 GB 以上：Qwen3 4B または TranslateGemma 4B。"
  - name: "翻訳中は重いアプリを閉じる"
    text: "タブの多いブラウザや重いアプリは RAM を使います。いくつか閉じるとモデルが快適に動きます。"
---

## GPU が不要な理由

FlashTransAI の翻訳モデルは量子化（軽量化）されており、llama.cpp で CPU 上で動作します。4 コア 64 ビット CPU の事務用 PC で十分です。

## 軽量モデルと 4B モデルの違い

- **Qwen3 1.7B**：軽くて反応が速く、短い段落、システム画面、短い文に向いています。
- **Qwen3 4B、TranslateGemma 4B**：長文や資料をより自然に訳せますが、RAM を多く使います。

各モデルに必要な RAM とダウンロードサイズの表は、[RAM に合わせた AI 翻訳モデルの選び方](/ja/help/choose-model/)にあります。

## 最小要件を下回る場合

アプリのインストールはできます。いちばん軽いモデルを使い、翻訳中はほかのアプリを閉じてください。
