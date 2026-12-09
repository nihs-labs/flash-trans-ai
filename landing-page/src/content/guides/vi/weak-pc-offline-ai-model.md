---
title: "Máy yếu có chạy được dịch AI offline không? Chọn model nào"
description: "Máy yếu, không có GPU vẫn chạy được dịch AI offline với FlashTransAI. Hướng dẫn chọn model theo RAM: Qwen3 1.7B cho máy 8 GB, model 4B cho máy 16 GB."
answer: "Có, máy yếu vẫn chạy được dịch AI offline với FlashTransAI vì app chỉ cần CPU: máy 8 GB RAM dùng Qwen3 1.7B, máy từ 16 GB RAM dùng model 4B để dịch tự nhiên hơn."
order: 2
updated: "2026-11-28"
steps:
  - name: "Xem RAM của máy"
    text: "macOS: menu Apple → Giới thiệu về máy Mac. Windows: Cài đặt → Hệ thống → Giới thiệu. Linux: lệnh free -h."
  - name: "Mở Thư viện"
    text: "Thư viện hiển thị RAM mỗi model cần và đánh dấu model hợp với máy bạn."
  - name: "Tải model gợi ý"
    text: "8 GB RAM: Qwen3 1.7B. Từ 16 GB RAM: Qwen3 4B hoặc TranslateGemma 4B."
  - name: "Đóng bớt app nặng khi dịch"
    text: "Trình duyệt nhiều tab và ứng dụng nặng chiếm RAM; đóng bớt để model chạy mượt hơn."
---

## Vì sao không cần GPU

Model dịch của FlashTransAI được lượng tử hoá (rút gọn) để chạy bằng llama.cpp trên CPU. Máy văn phòng có CPU 4 nhân 64-bit là đủ dùng.

## Model nhẹ và model 4B khác gì

- **Qwen3 1.7B**: nhẹ, phản hồi nhanh, hợp với đoạn ngắn, màn hình hệ thống và câu ngắn.
- **Qwen3 4B, TranslateGemma 4B**: dịch câu dài, văn phong tài liệu tự nhiên hơn, cần nhiều RAM hơn.

Xem bảng RAM cần và dung lượng tải của từng model ở trang [Chọn model dịch AI theo RAM của máy](/help/choose-model/).

## Máy dưới mức tối thiểu

Bạn vẫn cài được app. Hãy dùng model nhẹ nhất và đóng các ứng dụng khác khi dịch.
