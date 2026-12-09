---
title: "FlashTransAI dùng mạng vào việc gì? Quyền riêng tư"
description: "Nội dung màn hình không rời khỏi máy. App dùng mạng để tải model từ Hugging Face; kiểm tra bản cập nhật, danh mục, gói từ điển từ GitHub Releases."
order: 6
updated: "2026-11-25"
---

Ảnh chụp màn hình, chữ đọc được và bản dịch không bao giờ rời khỏi máy bạn. FlashTransAI chỉ nói chuyện với hai nơi: Hugging Face (tải model) và GitHub Releases (kiểm tra bản cập nhật, danh mục model và gói dữ liệu từ điển). Ngoài ra chỉ có máy chủ AI do chính bạn chỉ định (nếu bạn bật) và việc mở một issue trên GitHub khi bạn tự bấm nút. App không có tài khoản. Văn bản pháp lý đầy đủ ở [Chính sách quyền riêng tư](/privacy/).

<h2 id="screen-content">Nội dung màn hình ở lại trên máy</h2>

- Ảnh chụp vùng bạn chọn được xử lý trong bộ nhớ của máy để đọc chữ (OCR), không gửi đi đâu.
- Việc dịch chạy bằng model AI ngay trên máy; chương trình dịch chỉ nhận kết nối từ chính máy bạn (địa chỉ 127.0.0.1).
- Lịch sử dịch mặc định tắt; nếu bạn bật, lịch sử chỉ lưu trên máy này.
- Mọi tính năng đọc chữ và dịch vẫn chạy khi bạn ngắt mạng, sau khi đã tải model.

<h2 id="model-download">Tải model</h2>

Khi bạn bấm tải một model trong Thư viện, app tải tệp từ Hugging Face và kiểm tra checksum SHA-256 từng tệp; tệp sai checksum không được dùng. Các yêu cầu này không chứa định danh máy hay người dùng, không có cookie.

<h2 id="app-update">Kiểm tra và tải bản cập nhật, danh mục, gói dữ liệu</h2>

App hỏi GitHub Releases của dự án xem có bản mới không, tải ghi chú phát hành, danh mục model và các gói dữ liệu từ điển có chữ ký; việc tự cập nhật dữ liệu tắt được ở Cài đặt → Dữ liệu. Yêu cầu chỉ chứa nền tảng của bạn (ví dụ macos-aarch64), kênh phát hành và số phiên bản app; không có định danh máy hay người dùng, không cookie. Gói cập nhật được ký số; app chỉ cài gói có chữ ký hợp lệ.

GitHub và Hugging Face thấy địa chỉ IP của bạn khi tải.

<h2 id="other-network">Việc khác dùng mạng</h2>

- **Máy chủ AI do bạn chỉ định:** chỉ khi bạn tự bật và nhập địa chỉ; app gửi văn bản cần dịch (không bao giờ gửi ảnh) tới đúng địa chỉ đó.
- **Mở issue trên GitHub:** chỉ khi bạn bấm nút báo lỗi; app mở trang GitHub trong trình duyệt, không tự gửi gì.

<h2 id="translation-cache">Bộ nhớ dịch trên máy bạn</h2>

Để câu đã dịch hiện lại ngay ở lần sau, app nhớ bản dịch trên máy bạn. Bộ nhớ này không bao giờ được gửi đi đâu và không chứa ảnh chụp màn hình.

- **Lưu gì:** chỉ các bản dịch đã hoàn tất. Câu gốc **không** được lưu dưới dạng chữ: app chỉ giữ một mã băm HMAC của nó để tra cứu (không đọc ngược được thành câu gốc). Bản dịch được mã hoá; khoá mã hoá do app tự sinh và nằm cùng thư mục, chỉ tài khoản người dùng của bạn đọc được.
- **Ở đâu:** thư mục `translation-cache/` trong thư mục dữ liệu của app. Trên macOS thư mục này được loại khỏi Time Machine.
- **Bao lâu:** tối đa 20 MB; mục không dùng 30 ngày tự bị xoá, mục cũ nhất bị bỏ trước khi đầy.
- **Bộ nhớ khung hình:** trong lúc chạy, app còn nhớ tối đa 32 khung hình gần đây, mỗi mục gồm một ảnh thu nhỏ (độ phân giải thấp, thang xám) và kết quả đã có của khung đó. Chỉ nằm trong RAM, không ghi ra đĩa, mất khi thoát app; nhờ vậy khi màn hình quay lại nội dung cũ thì bản dịch hiện ngay.
- **Tắt hoặc xoá:** vào Cài đặt → Riêng tư: tắt công tắc "Nhớ bản dịch trên máy này", hoặc bấm "Xoá bộ nhớ dịch". Đổi ngôn ngữ, model, thuật ngữ hay bấm "Dịch lại" cũng làm các mục liên quan không còn được dùng.
- **Chỉ đọc chữ** không dùng và không ghi bộ nhớ này.

<h2 id="verify">Tự kiểm chứng</h2>

Bạn có thể dùng tường lửa hoặc công cụ theo dõi mạng của hệ điều hành để thấy app chỉ kết nối trong các việc trên. Muốn chắc chắn, hãy ngắt mạng sau khi tải model: đọc chữ và dịch vẫn chạy bình thường.
