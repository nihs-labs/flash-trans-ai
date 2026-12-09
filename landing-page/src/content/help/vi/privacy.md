---
title: "FlashTransAI dùng mạng vào việc gì? Quyền riêng tư"
description: "Nội dung màn hình không rời khỏi máy. Giải thích dễ hiểu 3 việc FlashTransAI dùng mạng: tải model, kiểm tra và tải bản cập nhật, kích hoạt license key."
order: 6
updated: "2026-11-25"
---

Ảnh chụp màn hình, chữ đọc được và bản dịch không bao giờ rời khỏi máy bạn. FlashTransAI chỉ dùng mạng vào đúng ba việc: tải model, kiểm tra và tải bản cập nhật, kích hoạt hoặc gia hạn license key. App không có tài khoản. Văn bản pháp lý đầy đủ ở [Chính sách quyền riêng tư](/privacy/).

<h2 id="screen-content">Nội dung màn hình ở lại trên máy</h2>

- Ảnh chụp vùng bạn chọn được xử lý trong bộ nhớ của máy để đọc chữ (OCR), không gửi đi đâu.
- Việc dịch chạy bằng model AI ngay trên máy; chương trình dịch chỉ nhận kết nối từ chính máy bạn (địa chỉ 127.0.0.1).
- Lịch sử dịch mặc định tắt; nếu bạn bật, lịch sử chỉ lưu trên máy này.
- Mọi tính năng đọc chữ và dịch vẫn chạy khi bạn ngắt mạng, sau khi đã tải model.

<h2 id="model-download">Tải model và dữ liệu</h2>

Khi bạn bấm tải một model trong Thư viện, app tải tệp từ máy chủ nằm trong danh sách cho phép (Hugging Face hoặc máy chủ phân phối của dự án) và kiểm tra checksum SHA-256 từng tệp; tệp sai checksum không được dùng. App cũng lấy danh mục model có chữ ký số từ máy chủ của dự án và tải gói dữ liệu từ điển có chữ ký; việc tự cập nhật dữ liệu tắt được ở Cài đặt → Dữ liệu.

Các yêu cầu này không chứa định danh máy hay người dùng, không có cookie. Giống mọi lần tải tệp qua Internet, máy chủ chứa tệp thấy địa chỉ IP của bạn.

<h2 id="app-update">Kiểm tra và tải bản cập nhật</h2>

App hỏi máy chủ của dự án xem có bản mới không và tải ghi chú phát hành. Yêu cầu chỉ chứa nền tảng của bạn (ví dụ macos-aarch64), kênh phát hành và số phiên bản app; không có định danh máy hay người dùng, không cookie. Gói cập nhật được ký số; app chỉ cài gói có chữ ký hợp lệ.

<h2 id="license-activation">Kích hoạt và gia hạn license key</h2>

Bản miễn phí không cần key và không gửi gì. Khi bạn nhập license key (để dùng model Pro), app liên hệ máy chủ license để kích hoạt, gia hạn giấy phép tạm và, nếu bạn yêu cầu, gỡ máy:

- App chỉ gửi `device_hash` (mã máy đã băm có muối theo license) cùng key, phiên bản app và tên hệ điều hành, và **chỉ khi bạn đã nhập key**. Mã máy gốc không bao giờ rời khỏi máy; vì có muối theo license nên máy chủ không nối được cùng một máy giữa các license khác nhau.
- Máy chủ chỉ lưu bản băm của key. Không có email, tên hay tài khoản trên máy chủ; email của người mua (nếu có) chỉ nằm ở nơi bán.
- Giấy phép tạm có hạn 14 ngày và kiểm được offline; app tự gia hạn ngầm khi có mạng.

<h2 id="translation-cache">Bộ nhớ dịch trên máy bạn</h2>

Để câu đã dịch hiện lại ngay ở lần sau, app nhớ bản dịch trên máy bạn. Bộ nhớ này không bao giờ được gửi đi đâu và không chứa ảnh chụp màn hình.

- **Lưu gì:** chỉ các bản dịch đã hoàn tất. Câu gốc **không** được lưu dưới dạng chữ: app chỉ giữ một mã băm HMAC của nó để tra cứu (không đọc ngược được thành câu gốc). Bản dịch được mã hoá; khoá mã hoá do app tự sinh và nằm cùng thư mục, chỉ tài khoản người dùng của bạn đọc được.
- **Ở đâu:** thư mục `translation-cache/` trong thư mục dữ liệu của app. Trên macOS thư mục này được loại khỏi Time Machine.
- **Bao lâu:** tối đa 20 MB; mục không dùng 30 ngày tự bị xoá, mục cũ nhất bị bỏ trước khi đầy.
- **Bộ nhớ khung hình:** trong lúc chạy, app còn nhớ tối đa 32 khung hình gần đây, mỗi mục gồm một ảnh thu nhỏ (độ phân giải thấp, thang xám) và kết quả đã có của khung đó. Chỉ nằm trong RAM, không ghi ra đĩa, mất khi thoát app; nhờ vậy khi màn hình quay lại nội dung cũ thì bản dịch hiện ngay.
- **Tắt hoặc xoá:** vào Cài đặt → Riêng tư: tắt công tắc "Nhớ bản dịch trên máy này", hoặc bấm "Xoá bộ nhớ dịch". Đổi ngôn ngữ, model, thuật ngữ hay bấm "Dịch lại" cũng làm các mục liên quan không còn được dùng.
- **Chỉ đọc chữ** không dùng và không ghi bộ nhớ này.

<h2 id="verify">Tự kiểm chứng</h2>

Bạn có thể dùng tường lửa hoặc công cụ theo dõi mạng của hệ điều hành để thấy app chỉ kết nối trong ba việc trên. Muốn chắc chắn, hãy ngắt mạng sau khi tải model: đọc chữ và dịch vẫn chạy bình thường.
