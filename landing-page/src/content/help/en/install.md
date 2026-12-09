---
title: "Install FlashTransAI on macOS, Windows, Linux"
description: "How to install FlashTransAI on each OS: system requirements, installing on macOS, Windows and Linux, verifying the download with SHA-256, and first run."
order: 1
updated: "2026-12-10"
---

Installing FlashTransAI takes a few minutes: download the installer for your operating system from the [Download](/en/download/) page, install it like any other app, then download a translation model on first run. The app needs no account.

<h2 id="requirements">System requirements</h2>

- **Operating system:** macOS 13 or later, Windows 10 (64-bit) or later, Linux Ubuntu 22.04 or later (X11 session).
- **Minimum hardware:** 4-core 64-bit CPU, 8 GB of RAM, 3 GB of free disk space. No GPU needed.
- **Recommended:** 16 GB of RAM and 6 GB of free disk space, to use a 4B model for more natural translations.

A PC below the minimum can still install the app; pick the lightest model, see [choosing a translation model](/en/help/choose-model/).

<h2 id="macos">Install on macOS</h2>

1. Download the build for your Mac's chip: `FlashTransAI_<version>_aarch64.dmg` for Apple Silicon (M1 or later, `arm64`), `FlashTransAI_<version>_x64.dmg` for Intel Macs (`x64`). Not sure which you have? Open the Apple menu → About This Mac.
2. Open the `.dmg` file and drag **FlashTransAI** into the **Applications** folder.
3. Open the app once; macOS says it cannot verify the developer, because this build is not signed or notarized (the file name ends in `-unsigned`). Go to System Settings › Privacy & Security › Open Anyway (scroll to the Security section), click **Open Anyway** for FlashTransAI, then open the app again.
4. The first time you translate, macOS needs the Screen Recording permission: see [permissions on macOS](/en/help/permissions/#macos-screen-recording).

Fallback when the Open Anyway button does not show (macOS 15 and later), run in Terminal:

<pre><code>xattr -dr com.apple.quarantine /Applications/FlashTransAI.app</code></pre>

This command only removes the "downloaded from the Internet" flag from this one app.

<p data-note="tcc-reset">macOS may ask for Screen Recording permission again after each update. Grant it again at: macOS 15 and later: System Settings › Privacy & Security › Screen & System Audio Recording. macOS 14: System Settings › Privacy & Security › Screen Recording.</p>

<h2 id="windows">Install on Windows</h2>

1. Download `FlashTransAI_<version>_x64-setup.exe` and run it. The installer installs for the current Windows account only, so it does not ask for administrator rights (no UAC prompt).
2. If SmartScreen blocks it: "More info" → "Run anyway". This build is not code-signed yet (until the SignPath signature is available).
3. Open FlashTransAI from the Start menu. To read text, Windows needs an OCR language pack for the source language: see [the OCR language pack on Windows](/en/help/permissions/#windows-ocr-language-pack).

<h2 id="linux">Install on Linux</h2>

Pick one of the two packages; both are for x64.

1. **AppImage:** run <code>chmod +x FlashTransAI_*.AppImage</code>, then run that file. If the system complains about missing FUSE, install the `libfuse2` package (Ubuntu 24.04: `libfuse2t64`).
2. **Debian / Ubuntu (.deb):** run <code>sudo apt install ./FlashTransAI_*_amd64.deb</code>. The package pulls in the libraries it needs and adds the app to the application menu.
3. The `.deb` does not update itself; download the new version and install again. The AppImage updates inside the app.

FlashTransAI is fully supported on an **X11** session. Ubuntu logs in with Wayland by default; see [Wayland limits](/en/help/permissions/#linux-wayland).

<h2 id="verify-sha256">Verify the download with SHA-256</h2>

Every release on [GitHub Releases](https://github.com/nihs-labs/flash-trans-ai/releases) has a `SHA256SUMS` file. Compute the SHA-256 checksum of the file you downloaded and compare it with the line of the same file name in `SHA256SUMS`; they must be identical. If they differ, do not install, download the file again.

- **macOS:** <code>shasum -a 256 FlashTransAI_*.dmg</code>
- **Windows (PowerShell):** <code>Get-FileHash -Algorithm SHA256 .\FlashTransAI_*.exe</code>
- **Linux:** <code>sha256sum FlashTransAI_*.AppImage</code>

<h2 id="first-run">First run</h2>

The first time you open the app it shows a 4-step guide: choose languages, download a model, grant permission (macOS only) and try selecting a region. You can skip any step and review the guide later in Settings → "First-run guide". Names in quotation marks are the labels you will see when the app is set to English.

- Not sure which model to download: see [choosing a translation model](/en/help/choose-model/).
- Keys to select a region: see the [shortcuts table](/en/help/shortcuts/).
- Something went wrong: see [troubleshooting](/en/help/troubleshooting/).
