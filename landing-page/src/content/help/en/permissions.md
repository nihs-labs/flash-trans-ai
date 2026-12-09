---
title: "Permissions for FlashTransAI: screen recording, OCR pack"
description: "Which permissions FlashTransAI needs on each OS: Screen Recording on macOS, an OCR language pack on Windows, and the limits of Wayland on Linux."
order: 2
updated: "2026-11-20"
---

Only macOS asks you to grant the Screen Recording permission. Windows needs an OCR language pack for the source language, and Linux asks for no permission but Wayland is limited. Screenshots are only used to read text on your computer and are never sent anywhere: see [what FlashTransAI uses the network for](/en/help/privacy/#screen-content).

<h2 id="overview">Summary by operating system</h2>

- **macOS:** needs the **Screen Recording** permission, see the section right below.
- **Windows:** no special permission; needs an **OCR language pack** for the source language.
- **Linux:** no permission; use an X11 session for the full feature set.

<h2 id="macos-screen-recording">macOS: Screen Recording permission</h2>

macOS blocks every app from reading the screen until you allow it. Without this permission the app cannot read text in the translation region and reports that screen recording permission is missing. Selecting a region does not need the permission.

1. In the permission step of the first-run guide (or on the Translate page), click **Open System Settings**. Or open System Settings yourself.
2. Go to Privacy & Security → Screen Recording and turn on **FlashTransAI**.
3. Return to the app. It re-checks the permission every 2 seconds and moves on once it is on.
4. **macOS may ask you to quit FlashTransAI and open it again** for the permission to take effect. If the app still says the permission is missing after you turned it on, quit it completely (from the app menu or the menu bar icon) and reopen it.

<h2 id="windows-ocr-language-pack">Windows: OCR language pack</h2>

On Windows, FlashTransAI reads text with the OCR built into the operating system (Windows.Media.Ocr). It can only read languages that have a text recognition pack installed. When one is missing, the app shows a warning that Windows has no OCR pack for the named language.

1. Open Settings → Time & Language → Language & region. Quick way: open the Run dialog (press the Windows key and R), type `ms-settings:regionlanguage` and press Enter.
2. Add the missing language (Vietnamese, Japanese or English) and install its language pack as Windows guides you; if there is an Optical character recognition option, keep it on.
3. Restart FlashTransAI if the warning does not go away.

Until the pack is installed, if the source is Japanese or English and you have downloaded the PaddleOCR OCR model in the Library, the app temporarily uses PaddleOCR. PaddleOCR cannot read Vietnamese diacritics, so a Vietnamese source requires the Windows language pack.

<h2 id="linux-wayland">Linux: Wayland only supports Panel mode</h2>

Wayland does not let an app place a window over the full screen or at an arbitrary position, and screen capture has to go through the system's permission portal (the system may ask you to confirm in every session). So on a Wayland session FlashTransAI only supports **Panel mode**: the translation appears in the app's own result window instead of on top of the original text.

For the full feature set (including overlay mode), log out and choose an **X11** session on the login screen (on Ubuntu, "Ubuntu on Xorg"). Choose the result panel in Settings → "Display" → "Use the result panel".
