---
title: "Cài FlashTransAI trên macOS, Windows, Linux"
description: "Cách cài FlashTransAI theo từng hệ điều hành: yêu cầu hệ thống, cài trên macOS, Windows, Linux, kiểm tra tệp tải bằng SHA-256 và lần chạy đầu tiên."
order: 1
updated: "2026-11-20"
---

Cài FlashTransAI mất vài phút: tải bộ cài đúng hệ điều hành ở trang [Tải xuống](/download/), cài như mọi ứng dụng khác, rồi tải một model dịch trong lần chạy đầu. App không cần tài khoản.

<h2 id="requirements">Yêu cầu hệ thống</h2>

- **Hệ điều hành:** macOS 13 trở lên, Windows 10 (64-bit) trở lên, Linux Ubuntu 22.04 trở lên (phiên làm việc X11).
- **Cấu hình tối thiểu:** CPU 64-bit 4 nhân, 8 GB RAM, trống 3 GB ổ đĩa. Không cần GPU.
- **Khuyến nghị:** 16 GB RAM, trống 6 GB ổ đĩa, để dùng model 4B dịch tự nhiên hơn.

Máy dưới mức tối thiểu vẫn cài được; hãy chọn model nhẹ nhất, xem [chọn model dịch](/help/choose-model/).

<h2 id="macos">Cài trên macOS</h2>

1. Tải đúng bản cho chip của máy: `FlashTransAI_<phiên bản>_aarch64.dmg` cho Apple Silicon (M1 trở lên), `FlashTransAI_<phiên bản>_x64.dmg` cho máy Intel. Không chắc chip nào, mở menu Apple → Giới thiệu về máy Mac để xem.
2. Mở tệp `.dmg` rồi kéo **FlashTransAI** vào thư mục **Applications**.
3. Mở FlashTransAI từ Launchpad hoặc thư mục Applications. Bản đã ký và công chứng chỉ hiện hộp thoại chuẩn "được tải từ Internet, bạn có muốn mở không".
4. Bản chưa ký hoặc chưa công chứng (tên tệp có hậu tố `-unsigned`) sẽ bị macOS chặn. Vào Cài đặt hệ thống (System Settings) → Quyền riêng tư & Bảo mật (Privacy & Security), kéo xuống mục Bảo mật, bấm **Vẫn mở (Open Anyway)** cho FlashTransAI rồi mở lại app.
5. Lần đầu dịch, macOS sẽ cần quyền Ghi màn hình: xem [cấp quyền trên macOS](/help/permissions/#macos-screen-recording).

<h2 id="windows">Cài trên Windows</h2>

1. Tải `FlashTransAI_<phiên bản>_x64-setup.exe`.
2. Chạy tệp vừa tải. Bộ cài chỉ cài cho tài khoản Windows hiện tại nên không đòi quyền quản trị (không có hộp thoại UAC).
3. Nếu hiện màn hình SmartScreen "Windows protected your PC" với bản chưa ký, bấm **Thông tin khác (More info)** rồi **Vẫn chạy (Run anyway)**. Bản đã ký hiện tên nhà phát hành.
4. Mở FlashTransAI từ Start menu. Để đọc chữ, Windows cần gói ngôn ngữ OCR cho ngôn ngữ nguồn: xem [gói OCR trên Windows](/help/permissions/#windows-ocr-language-pack).

<h2 id="linux">Cài trên Linux</h2>

Chọn một trong hai gói; cả hai đều dành cho x64.

- **AppImage:** `chmod +x FlashTransAI_<phiên bản>_amd64.AppImage` rồi chạy tệp đó. Nếu máy báo thiếu FUSE, cài gói `libfuse2` (Ubuntu 24.04: `libfuse2t64`).
- **Gói .deb:** `sudo apt install ./FlashTransAI_<phiên bản>_amd64.deb`. Gói tự kéo các thư viện cần thiết (`libwebkit2gtk-4.1-0`, `libgtk-3-0`, `libayatana-appindicator3-1`) và thêm app vào menu ứng dụng. Bản cài bằng `.deb` không tự cập nhật tại chỗ: khi có bản mới, app mở trang tải để bạn tải gói `.deb` mới.

FlashTransAI hỗ trợ đầy đủ trên phiên làm việc **X11**. Ubuntu mặc định đăng nhập bằng Wayland; xem [giới hạn của Wayland](/help/permissions/#linux-wayland).

<h2 id="verify-sha256">Kiểm tra tệp tải bằng SHA-256</h2>

Trang [Tải xuống](/download/) ghi mã SHA-256 của từng bộ cài. Tính mã của tệp bạn vừa tải rồi so với mã trên trang; hai mã phải giống hệt nhau, nếu khác thì đừng cài mà tải lại.

- **macOS:** `shasum -a 256 <tên tệp>`
- **Windows (PowerShell):** `Get-FileHash <tên tệp> -Algorithm SHA256`
- **Linux:** `sha256sum <tên tệp>`

<h2 id="first-run">Lần chạy đầu tiên</h2>

Lần mở đầu, app hiện hướng dẫn 4 bước: chọn ngôn ngữ, tải model, cấp quyền (chỉ macOS) và khoanh thử một vùng. Bạn bỏ qua được ở mọi bước và xem lại sau trong Cài đặt → "Hướng dẫn lần đầu".

- Chưa biết nên tải model nào: xem [chọn model dịch](/help/choose-model/).
- Phím tắt để khoanh vùng: xem [bảng phím tắt](/help/shortcuts/).
- Gặp lỗi: xem [xử lý sự cố](/help/troubleshooting/).
