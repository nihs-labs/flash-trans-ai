---
title: "Fix common FlashTransAI problems"
description: "Fix 12 common FlashTransAI problems: no text read, Vietnamese diacritics, permissions, failed model download, slow translation, monitors, updates, license."
order: 5
updated: "2026-11-20"
---

Each section below starts with the message you see in the app (if any) and then the fix. The messages are quoted as they appear when the app is set to English.

<h2 id="no-text-detected">No text is read in the region</h2>

Check these in order:

1. Is the region big enough and tight around the text? A region smaller than 16×16 pixels is ignored. Very small or blurry text is also hard to read; try selecting a larger area or zooming the content.
2. Is the source language right? Open Settings → "Translate" → "Source language" and pick the language instead of leaving it on automatic.
3. Do you see "No OCR model yet. Download the PaddleOCR model in the Library to read text."? Download that model, see [choosing a model](/en/help/choose-model/#ocr).
4. macOS: check the [Screen Recording permission](#permission-denied). Windows: check the [OCR language pack](#windows-ocr-language-pack).

<h2 id="vietnamese-diacritics-linux">"This computer can't read Vietnamese text with diacritics yet" (Linux)</h2>

On Linux FlashTransAI reads text with PaddleOCR, and that model cannot recognize Vietnamese diacritics. So on Linux:

- Japanese and English sources work normally.
- A Vietnamese source with diacritics cannot be read: translating from Vietnamese needs macOS (Apple Vision) or Windows with the [Vietnamese language pack](#windows-ocr-language-pack).

The same message also appears on Windows when the Vietnamese OCR pack is missing; in that case follow the next section.

<h2 id="windows-ocr-language-pack">Windows: "Windows has no text recognition (OCR) pack for …"</h2>

The full message names the language that is missing. Open Settings → Time & Language → Language & region (`ms-settings:regionlanguage`) and install the missing language pack. Detailed steps are in [the OCR language pack on Windows](/en/help/permissions/#windows-ocr-language-pack).

<h2 id="permission-denied">macOS: "Screen Recording permission hasn't been granted"</h2>

Turn on FlashTransAI in System Settings → Privacy & Security → Screen Recording. macOS may ask you to quit and reopen the app. Full steps are in [Screen Recording permission on macOS](/en/help/permissions/#macos-screen-recording).

<h2 id="model-download-failed">Model download failed</h2>

Common messages and what to do:

- **"Network error: …"**: check your connection, firewall or proxy, then download again. A download that stopped midway can be resumed.
- **"Not enough disk space: … short"**: free up the amount of space the message names, or pick a smaller model.
- **"The download source isn't allowed"**: the app only downloads from servers on an allow-list; update the app to the latest version.
- **"Update the app before downloading models"**: update the app and try again, see [update failed](#update-failed).
- **"This model is part of the Pro plan"**: you need to activate a license, see [license](#license-activation).

<h2 id="checksum-mismatch">"The downloaded file is damaged (checksum mismatch: …)"</h2>

The app checks the SHA-256 checksum of every model file and does not use a file that does not match. This is usually caused by an interrupted connection or by network or antivirus software touching the file. Download again; if it still fails, try another network. Do not copy a model from another source into the app's folder.

<h2 id="not-enough-ram">Not enough RAM for the model</h2>

A model that is too heavy for your RAM is tagged "Not enough RAM" in the Library. Running it makes the PC much slower because the operating system has to swap memory to disk. Pick a lighter model from the table in [choosing a model](/en/help/choose-model/#model-table), and close browsers with many tabs and heavy games while translating.

<h2 id="slow-translation">Translation is slow</h2>

- Use a lighter model (Qwen3 1.7B) and select a smaller region.
- Open Settings → "Performance": check "CPU threads for the model" (0 means automatic) and "Battery saver". Battery saver makes the app capture less often and use fewer CPU threads; "Auto" turns it on when the PC runs on battery, so plug in or choose off if you need speed.
- If you set "Free the model after being idle for", the first translation after a pause is slower because the model has to load again.
- Close heavy apps to free RAM and CPU.

<h2 id="multi-monitor-hidpi">Multiple monitors and high-resolution screens</h2>

- When you select a region, every monitor opens its own overlay; drag inside one monitor. The app converts coordinates using the display scale (HiDPI) of that very monitor.
- Region is offset or wrong after changing the resolution or the monitor arrangement: click "Select again" to select the region again.
- Unplugging a secondary monitor that holds the region: the Translate page says the monitor holding the region is no longer connected and asks you to select again.
- macOS: the selection overlay can sit under the menu bar, so you cannot select a region inside the menu bar.

<h2 id="overlay-reads-itself">The overlay translation is read again, or flickers</h2>

In overlay mode the app has to keep the translation out of the screenshot, otherwise it reads its own translation. On macOS and Windows 10 (version 2004 or later) the overlay window is excluded from capture. On Linux and older Windows the app hides the overlay for the instant of capture, so it may flicker; Settings warns that "Overlay mode may flicker on this computer". Fix: open Settings → "Display" and choose **"Use the result panel"**.

<h2 id="update-failed">Update failed</h2>

- **"Can't reach the update server…"**: check your network and try again.
- **"Couldn't install the update…"**: try again; if it still fails, download the new installer from the [Download](/en/download/) page and install it over the old version. Models and settings live in the app's own data folder, not in the installer.
- **"This build isn't set up for automatic updates"**: download the new version from the website.
- An app installed from the `.deb` package on Linux does not update in place; it opens the download page so you can fetch the new package.

The app only installs updates with a valid signature. For how the update check uses the network, see [app updates](/en/help/privacy/#app-update).

<h2 id="license-activation">License activation does not work</h2>

Enter the key in Settings → "License" and click "Activate". Common messages:

- **"The key format is wrong"**: a key looks like `FTAI-` followed by groups of characters; paste the whole key you received.
- **"The key has a mistyped character"**: re-check each group of characters.
- **"This key wasn't found"**: check the key you bought.
- **"The key is already activated on the maximum number of devices"**: the app opens the device list; remove a device you no longer use and activate again.
- **"You removed devices more than 5 times in 30 days"**: wait a few days and try again.
- **"The license server isn't responding right now"** or a network error: try again later; activation and renewal need the network.
- **"This key has been revoked"** or **"The plan for this key has expired"**: contact the place where you bought the key.

After activation the app works offline for several days; the temporary license renews itself when a connection is available. For what is sent during activation, see [privacy](/en/help/privacy/#license-activation).
