---
title: "Install FlashTransAI on macOS, Windows, Linux"
description: "How to install FlashTransAI on each OS: system requirements, installing on macOS, Windows and Linux, verifying the download with SHA-256, and first run."
order: 1
updated: "2026-11-20"
---

Installing FlashTransAI takes a few minutes: download the installer for your operating system from the [Download](/en/download/) page, install it like any other app, then download a translation model on first run. The app needs no account.

<h2 id="requirements">System requirements</h2>

- **Operating system:** macOS 13 or later, Windows 10 (64-bit) or later, Linux Ubuntu 22.04 or later (X11 session).
- **Minimum hardware:** 4-core 64-bit CPU, 8 GB of RAM, 3 GB of free disk space. No GPU needed.
- **Recommended:** 16 GB of RAM and 6 GB of free disk space, to use a 4B model for more natural translations.

A PC below the minimum can still install the app; pick the lightest model, see [choosing a translation model](/en/help/choose-model/).

<h2 id="macos">Install on macOS</h2>

1. Download the build for your Mac's chip: `FlashTransAI_<version>_aarch64.dmg` for Apple Silicon (M1 or later), `FlashTransAI_<version>_x64.dmg` for Intel Macs. Not sure which you have? Open the Apple menu → About This Mac.
2. Open the `.dmg` file and drag **FlashTransAI** into the **Applications** folder.
3. Open FlashTransAI from Launchpad or the Applications folder. A signed and notarized build only shows the standard "downloaded from the Internet, are you sure you want to open it" prompt.
4. An unsigned or un-notarized build (the file name ends in `-unsigned`) is blocked by macOS. Go to System Settings → Privacy & Security, scroll to the Security section, click **Open Anyway** for FlashTransAI, then open the app again.
5. The first time you translate, macOS needs the Screen Recording permission: see [permissions on macOS](/en/help/permissions/#macos-screen-recording).

<h2 id="windows">Install on Windows</h2>

1. Download `FlashTransAI_<version>_x64-setup.exe`.
2. Run the file. The installer installs for the current Windows account only, so it does not ask for administrator rights (no UAC prompt).
3. If an unsigned build shows the SmartScreen screen "Windows protected your PC", click **More info** and then **Run anyway**. A signed build shows the publisher name.
4. Open FlashTransAI from the Start menu. To read text, Windows needs an OCR language pack for the source language: see [the OCR language pack on Windows](/en/help/permissions/#windows-ocr-language-pack).

<h2 id="linux">Install on Linux</h2>

Pick one of the two packages; both are for x64.

- **AppImage:** `chmod +x FlashTransAI_<version>_amd64.AppImage`, then run that file. If the system complains about missing FUSE, install the `libfuse2` package (Ubuntu 24.04: `libfuse2t64`).
- **.deb package:** `sudo apt install ./FlashTransAI_<version>_amd64.deb`. The package pulls in the libraries it needs (`libwebkit2gtk-4.1-0`, `libgtk-3-0`, `libayatana-appindicator3-1`) and adds the app to the application menu. An app installed from the `.deb` does not update in place: when a new version is out, the app opens the download page so you can fetch the new `.deb`.

FlashTransAI is fully supported on an **X11** session. Ubuntu logs in with Wayland by default; see [Wayland limits](/en/help/permissions/#linux-wayland).

<h2 id="verify-sha256">Verify the download with SHA-256</h2>

The [Download](/en/download/) page lists the SHA-256 checksum of each installer. Compute the checksum of the file you downloaded and compare it with the one on the page; they must be identical. If they differ, do not install, download the file again.

- **macOS:** `shasum -a 256 <file name>`
- **Windows (PowerShell):** `Get-FileHash <file name> -Algorithm SHA256`
- **Linux:** `sha256sum <file name>`

<h2 id="first-run">First run</h2>

The first time you open the app it shows a 4-step guide: choose languages, download a model, grant permission (macOS only) and try selecting a region. You can skip any step and review the guide later in Settings → "First-run guide". Names in quotation marks are the labels you will see when the app is set to English.

- Not sure which model to download: see [choosing a translation model](/en/help/choose-model/).
- Keys to select a region: see the [shortcuts table](/en/help/shortcuts/).
- Something went wrong: see [troubleshooting](/en/help/troubleshooting/).
