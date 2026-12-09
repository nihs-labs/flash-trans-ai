---
title: "Chọn model dịch AI theo RAM của máy"
description: "Bảng model dịch trong FlashTransAI với RAM cần và dung lượng tải, cách chọn theo RAM của máy, model OCR theo hệ điều hành, model Pro và cách quản lý model."
order: 3
updated: "2026-11-20"
---

Máy 8 GB RAM dùng Qwen3 1.7B; máy từ 16 GB RAM dùng model 4B để dịch tự nhiên hơn. Bảng trên là danh sách model dịch trong app, con số lấy thẳng từ danh mục của app.

<h2 id="by-ram">Chọn theo RAM của máy</h2>

1. Xem RAM: macOS dùng menu Apple → Giới thiệu về máy Mac; Windows dùng Cài đặt → Hệ thống → Giới thiệu; Linux chạy `free -h`.
2. **Từ 8 GB RAM trở xuống:** chọn **Qwen3 1.7B**. Nhanh nhất trên CPU, hợp đoạn ngắn, màn hình hệ thống, câu ngắn; dịch sang tiếng Nhật còn yếu.
3. **Từ 16 GB RAM:** chọn **Qwen3 4B Instruct 2507** (hỗ trợ ngữ cảnh và thuật ngữ) hoặc **TranslateGemma 4B** (dịch sang tiếng Nhật tốt nhất nhóm nhưng tốn RAM hơn và không dùng ngữ cảnh / thuật ngữ).
4. Trong Thư viện, model hợp với RAM của máy có nhãn **Đề xuất**; model quá nặng có nhãn **Không đủ RAM**.

Cột "RAM cần" là mức bộ nhớ khi model đang chạy; hệ điều hành và các app khác còn dùng thêm. Nếu máy chậm hoặc đầy RAM, xem [dịch chậm](/help/troubleshooting/#slow-translation) và [không đủ RAM](/help/troubleshooting/#not-enough-ram).

<h2 id="ocr">Model OCR</h2>

- **macOS:** dùng OCR có sẵn của hệ điều hành (Apple Vision), không cần tải model OCR.
- **Windows:** dùng OCR có sẵn của Windows nên cần [gói ngôn ngữ OCR](/help/permissions/#windows-ocr-language-pack); không phải tải model OCR.
- **Linux:** cần tải model **PaddleOCR — Nhật / Anh** trong Thư viện. Model này không đọc được dấu tiếng Việt, xem [dấu tiếng Việt trên Linux](/help/troubleshooting/#vietnamese-diacritics-linux).
- **PaddleOCR — Anh (siêu nhẹ)** chỉ đọc tiếng Anh, dành cho máy rất yếu khi chỉ cần dịch từ tiếng Anh.

<h2 id="pro">Model Pro</h2>

Model có nhãn **Pro** (cột "Gói" trong bảng) cần giấy phép Pro: kích hoạt key trong Cài đặt → Giấy phép. Model không có nhãn Pro dùng được ngay, không cần key. Về việc kích hoạt dùng mạng thế nào, xem [kích hoạt giấy phép](/help/privacy/#license-activation).

<h2 id="manage">Tải và quản lý model</h2>

- Mở Thư viện, bấm tải. Bạn tạm dừng, tiếp tục hoặc huỷ lượt tải được, và xoá model bất cứ lúc nào để lấy lại ổ đĩa.
- Ổ đĩa cần còn trống ít nhất bằng cột "Dung lượng tải".
- App chỉ tải từ nguồn nằm trong danh sách cho phép và kiểm tra checksum từng tệp. Lỗi tải xem [tải model thất bại](/help/troubleshooting/#model-download-failed).
- Để lấy lại RAM khi không dịch, đặt "Giải phóng model khi không dùng sau" trong Cài đặt → Hiệu năng.
