---
title: "Choose an AI translation model for your RAM"
description: "The translation models in FlashTransAI with the RAM they need and their download size, how to choose by RAM, OCR models per OS, Pro models and managing models."
order: 3
updated: "2026-11-20"
---

With 8 GB of RAM use Qwen3 1.7B; with 16 GB of RAM or more use a 4B model for more natural translations. The table above lists the translation models in the app, with figures taken straight from the app's catalog.

<h2 id="by-ram">Choose by your RAM</h2>

1. Check your RAM: on macOS use the Apple menu → About This Mac; on Windows Settings → System → About; on Linux run `free -h`.
2. **8 GB of RAM or less:** choose **Qwen3 1.7B**. Fastest on a CPU, good for short passages, system screens and short sentences; weaker when translating into Japanese.
3. **16 GB of RAM or more:** choose **Qwen3 4B Instruct 2507** (supports context and glossary) or **TranslateGemma 4B** (best into Japanese of the three, but uses more RAM and ignores context / glossary).
4. In the Library, a model that fits your RAM is tagged "Recommended"; one that is too heavy is tagged "Not enough RAM".

The "RAM needed" column is the memory while the model runs; the operating system and other apps use more on top. If the PC is slow or short on RAM, see [slow translation](/en/help/troubleshooting/#slow-translation) and [not enough RAM](/en/help/troubleshooting/#not-enough-ram).

<h2 id="ocr">OCR models</h2>

- **macOS:** uses the operating system's own OCR (Apple Vision); no OCR model to download.
- **Windows:** uses Windows' own OCR, so it needs the [OCR language pack](/en/help/permissions/#windows-ocr-language-pack); no OCR model to download.
- **Linux:** download the **PaddleOCR — Japanese / English** model in the Library. It cannot read Vietnamese diacritics, see [Vietnamese diacritics on Linux](/en/help/troubleshooting/#vietnamese-diacritics-linux).
- **PaddleOCR — English (ultra light)** reads English only, for very weak PCs that only translate from English.

<h2 id="pro">Pro models</h2>

A model tagged **Pro** (the "Plan" column in the table) needs a Pro license: activate your key in Settings → "License". Models without the Pro tag work right away, with no key. For how activation uses the network, see [license activation](/en/help/privacy/#license-activation).

<h2 id="manage">Download and manage models</h2>

- Open the Library and click download. You can pause, resume or cancel a download, and delete a model at any time to get the disk space back.
- Free disk space should be at least the "Download size" column.
- The app only downloads from sources on an allow-list and verifies the checksum of each file. For download errors see [model download failed](/en/help/troubleshooting/#model-download-failed).
- To get RAM back when you are not translating, set "Free the model after being idle for" in Settings → "Performance".
