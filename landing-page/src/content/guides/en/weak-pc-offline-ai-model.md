---
title: "Can a low-end PC run offline AI translation? Which model"
description: "A low-end PC without a GPU can still run offline AI translation with FlashTransAI. How to pick a model by RAM: Qwen3 1.7B for 8 GB, a 4B model for 16 GB."
answer: "Yes, a low-end PC can run offline AI translation with FlashTransAI because it only needs a CPU: use Qwen3 1.7B with 8 GB of RAM, and a 4B model with 16 GB or more for more natural results."
order: 2
updated: "2026-11-28"
steps:
  - name: "Check your RAM"
    text: "macOS: Apple menu → About This Mac. Windows: Settings → System → About. Linux: run free -h."
  - name: "Open the Library"
    text: "The Library shows how much RAM each model needs and marks the ones that fit your computer."
  - name: "Download the suggested model"
    text: "8 GB of RAM: Qwen3 1.7B. 16 GB or more: Qwen3 4B or TranslateGemma 4B."
  - name: "Close heavy apps while translating"
    text: "Browsers with many tabs and other heavy apps use RAM; close some so the model runs smoothly."
---

## Why no GPU is needed

FlashTransAI's translation models are quantized (compressed) to run with llama.cpp on the CPU. An office PC with a 4-core 64-bit CPU is enough.

## Light model vs 4B model

- **Qwen3 1.7B**: light and responsive, good for short passages, system screens and short sentences.
- **Qwen3 4B, TranslateGemma 4B**: more natural for long sentences and documents, need more RAM.

See the table of RAM needed and download size for each model in [Choose an AI translation model for your RAM](/en/help/choose-model/).

## Below the minimum

You can still install the app. Use the lightest model and close other apps while translating.
