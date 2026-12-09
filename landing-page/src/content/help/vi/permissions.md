---
title: "Cấp quyền cho FlashTransAI: ghi màn hình, gói OCR"
description: "FlashTransAI cần quyền gì trên từng hệ điều hành: Ghi màn hình trên macOS, gói ngôn ngữ OCR trên Windows, giới hạn của Wayland trên Linux."
order: 2
updated: "2026-11-20"
---

Chỉ macOS đòi cấp quyền Ghi màn hình. Windows cần cài gói ngôn ngữ OCR cho ngôn ngữ nguồn, còn Linux không đòi quyền nào nhưng Wayland bị giới hạn. Ảnh chụp chỉ dùng để đọc chữ trên máy bạn và không bao giờ được gửi đi: xem [FlashTransAI dùng mạng vào việc gì](/help/privacy/#screen-content).

<h2 id="overview">Tóm tắt theo hệ điều hành</h2>

- **macOS:** cần quyền **Ghi màn hình** (Screen Recording), xem mục ngay dưới.
- **Windows:** không cần quyền đặc biệt; cần **gói ngôn ngữ OCR** cho ngôn ngữ nguồn.
- **Linux:** không cần quyền; dùng phiên X11 để có đủ tính năng.

<h2 id="macos-screen-recording">macOS: quyền Ghi màn hình</h2>

macOS chặn mọi app đọc nội dung màn hình cho tới khi bạn cho phép. Không có quyền này app không đọc được chữ trong vùng dịch và báo "Chưa cấp quyền ghi màn hình". Chọn vùng thì không cần quyền.

1. Ở bước cấp quyền của hướng dẫn lần đầu (hoặc ở trang Dịch), bấm **Mở Cài đặt hệ thống**. Hoặc tự mở Cài đặt hệ thống (System Settings).
2. Vào Quyền riêng tư & Bảo mật (Privacy & Security) → Ghi màn hình (Screen Recording), bật **FlashTransAI**.
3. Quay lại app. App tự kiểm tra lại quyền mỗi 2 giây và sang bước tiếp theo khi quyền đã bật.
4. **macOS có thể yêu cầu thoát FlashTransAI rồi mở lại** để quyền có hiệu lực. Nếu app vẫn báo chưa có quyền sau khi bật, hãy thoát hẳn (từ menu app hoặc biểu tượng trên thanh menu) rồi mở lại.

<h2 id="windows-ocr-language-pack">Windows: gói ngôn ngữ OCR</h2>

Trên Windows, FlashTransAI đọc chữ bằng bộ OCR có sẵn của hệ điều hành (Windows.Media.Ocr). Bộ này chỉ đọc được ngôn ngữ nào đã có gói nhận dạng chữ. Khi thiếu, app hiện cảnh báo "Windows chưa có gói nhận dạng chữ (OCR) cho …" kèm tên ngôn ngữ.

1. Mở Settings → Time & Language → Language & region. Cách nhanh: mở hộp thoại Run (nhấn phím Windows và R), nhập `ms-settings:regionlanguage` rồi Enter.
2. Thêm ngôn ngữ còn thiếu (Tiếng Việt, 日本語 hoặc English) và cài gói ngôn ngữ của nó theo hướng dẫn của Windows; nếu có tuỳ chọn nhận dạng chữ (Optical character recognition) thì giữ bật.
3. Khởi động lại FlashTransAI nếu cảnh báo chưa mất.

Trong lúc chưa cài gói, nếu nguồn là tiếng Nhật hoặc tiếng Anh và bạn đã tải model OCR PaddleOCR trong Thư viện, app tạm dùng PaddleOCR. PaddleOCR không đọc được dấu tiếng Việt, nên với nguồn tiếng Việt bắt buộc phải có gói ngôn ngữ của Windows.

<h2 id="linux-wayland">Linux: Wayland chỉ hỗ trợ chế độ Panel</h2>

Wayland không cho một app tự đặt cửa sổ lên toàn màn hình hay ở vị trí tuỳ ý, và việc chụp màn hình phải đi qua cổng xin phép của hệ thống (hệ thống có thể hỏi xác nhận mỗi phiên). Vì vậy trên phiên Wayland FlashTransAI chỉ hỗ trợ **chế độ Panel**: bản dịch hiện trong khung kết quả riêng của app, không đè lên chữ gốc.

Để dùng đủ tính năng (kể cả chế độ đè), đăng xuất rồi chọn phiên **X11** ở màn hình đăng nhập (trên Ubuntu là "Ubuntu on Xorg"). Chọn khung kết quả trong Cài đặt → Cách hiển thị.
