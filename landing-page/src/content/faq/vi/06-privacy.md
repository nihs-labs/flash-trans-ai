---
question: "FlashTransAI có gửi nội dung màn hình lên mạng không?"
order: 6
updated: "2026-11-20"
home: true
---

Không, ảnh chụp vùng chọn, chữ đọc được và bản dịch không bao giờ rời khỏi máy bạn.

OCR và dịch đều chạy bằng AI trên máy. App chỉ dùng mạng vào ba việc: tải model (có kiểm tra checksum), kiểm tra và tải bản cập nhật (có chữ ký số), và kích hoạt hoặc gia hạn license key. Bản miễn phí không gửi gì tới máy chủ license; chỉ khi bạn đã nhập key, app mới gửi `device_hash` (mã máy đã băm có muối) tới máy chủ license. App không có tài khoản.

Chi tiết từng việc ở trang [FlashTransAI dùng mạng vào việc gì](/help/privacy/).
