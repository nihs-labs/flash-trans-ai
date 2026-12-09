---
title: "Cài FlashTransAI trên macOS, Windows, Linux"
description: "Cách cài FlashTransAI theo từng hệ điều hành: yêu cầu hệ thống, cài trên macOS, Windows, Linux, kiểm tra tệp tải bằng SHA-256 và lần chạy đầu tiên."
order: 1
updated: "2026-12-10"
---

Cài FlashTransAI mất vài phút: tải bộ cài đúng hệ điều hành ở trang [Tải xuống](/download/), cài như mọi ứng dụng khác, rồi tải một model dịch trong lần chạy đầu. App không cần tài khoản.

<h2 id="requirements">Yêu cầu hệ thống</h2>

- **Hệ điều hành:** macOS 13 trở lên, Windows 10 (64-bit) trở lên, Linux Ubuntu 22.04 trở lên (phiên làm việc X11).
- **Cấu hình tối thiểu:** CPU 64-bit 4 nhân, 8 GB RAM, trống 3 GB ổ đĩa. Không cần GPU.
- **Khuyến nghị:** 16 GB RAM, trống 6 GB ổ đĩa, để dùng model 4B dịch tự nhiên hơn.

Máy dưới mức tối thiểu vẫn cài được; hãy chọn model nhẹ nhất, xem [chọn model dịch](/help/choose-model/).

<h2 id="macos">Cài trên macOS</h2>

1. Tải đúng bản cho chip của máy: `FlashTransAI_<phiên bản>_aarch64.dmg` cho Apple Silicon (M1 trở lên, `arm64`), `FlashTransAI_<phiên bản>_x64.dmg` cho máy Intel (`x64`). Không chắc chip nào, mở menu Apple → Giới thiệu về máy Mac để xem.
2. Mở tệp `.dmg` rồi kéo **FlashTransAI** vào thư mục **Applications**.
3. Mở app một lần; macOS báo không xác minh được nhà phát triển, vì bản này chưa ký và chưa công chứng (tên tệp có hậu tố `-unsigned`). Vào Cài đặt hệ thống › Quyền riêng tư & Bảo mật › Vẫn mở (kéo xuống mục Bảo mật), bấm **Vẫn mở** cho FlashTransAI rồi mở lại app.
4. Lần đầu dịch, macOS sẽ cần quyền Ghi màn hình: xem [cấp quyền trên macOS](/help/permissions/#macos-screen-recording).

Cách dự phòng khi nút "Vẫn mở" không hiện (macOS 15 trở lên), chạy trong Terminal:

<pre><code>xattr -dr com.apple.quarantine /Applications/FlashTransAI.app</code></pre>

Lệnh này chỉ gỡ cờ "tải từ Internet" của đúng app này.

<p data-note="tcc-reset">Sau mỗi lần cập nhật, macOS có thể hỏi lại quyền Ghi màn hình. Cấp lại tại: macOS 15 trở lên: Cài đặt hệ thống › Quyền riêng tư & Bảo mật › Ghi màn hình & âm thanh hệ thống. macOS 14: Cài đặt hệ thống › Quyền riêng tư & Bảo mật › Ghi màn hình.</p>

<h2 id="windows">Cài trên Windows</h2>

1. Tải `FlashTransAI_<phiên bản>_x64-setup.exe` rồi chạy tệp đó. Bộ cài chỉ cài cho tài khoản Windows hiện tại nên không đòi quyền quản trị (không có hộp thoại UAC).
2. Nếu SmartScreen chặn: "Thông tin thêm" → "Vẫn chạy". Bản này chưa ký số (cho tới khi có chữ ký SignPath).
3. Mở FlashTransAI từ Start menu. Để đọc chữ, Windows cần gói ngôn ngữ OCR cho ngôn ngữ nguồn: xem [gói OCR trên Windows](/help/permissions/#windows-ocr-language-pack).

<h2 id="linux">Cài trên Linux</h2>

Chọn một trong hai gói; cả hai đều dành cho x64.

1. **AppImage:** chạy <code>chmod +x FlashTransAI_*.AppImage</code> rồi chạy tệp đó. Nếu máy báo thiếu FUSE, cài gói `libfuse2` (Ubuntu 24.04: `libfuse2t64`).
2. **Debian / Ubuntu (.deb):** chạy <code>sudo apt install ./FlashTransAI_*_amd64.deb</code>. Gói tự kéo các thư viện cần thiết và thêm app vào menu ứng dụng.
3. Bản `.deb` không tự cập nhật; tải bản mới và cài lại. AppImage tự cập nhật trong app.

FlashTransAI hỗ trợ đầy đủ trên phiên làm việc **X11**. Ubuntu mặc định đăng nhập bằng Wayland; xem [giới hạn của Wayland](/help/permissions/#linux-wayland).

<h2 id="verify-sha256">Kiểm tra tệp tải bằng SHA-256</h2>

Mỗi bản phát hành trên [GitHub Releases](https://github.com/nihs-labs/flash-trans-ai/releases) có tệp `SHA256SUMS`. Tính mã SHA-256 của tệp bạn vừa tải rồi so với dòng cùng tên tệp trong `SHA256SUMS`; hai mã phải giống hệt nhau, nếu khác thì đừng cài mà tải lại.

- **macOS:** <code>shasum -a 256 FlashTransAI_*.dmg</code>
- **Windows (PowerShell):** <code>Get-FileHash -Algorithm SHA256 .\FlashTransAI_*.exe</code>
- **Linux:** <code>sha256sum FlashTransAI_*.AppImage</code>

<h2 id="first-run">Lần chạy đầu tiên</h2>

Lần mở đầu, app hiện hướng dẫn 4 bước: chọn ngôn ngữ, tải model, cấp quyền (chỉ macOS) và khoanh thử một vùng. Bạn bỏ qua được ở mọi bước và xem lại sau trong Cài đặt → "Hướng dẫn lần đầu".

- Chưa biết nên tải model nào: xem [chọn model dịch](/help/choose-model/).
- Phím tắt để khoanh vùng: xem [bảng phím tắt](/help/shortcuts/).
- Gặp lỗi: xem [xử lý sự cố](/help/troubleshooting/).
