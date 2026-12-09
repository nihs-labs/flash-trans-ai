---
title: "Xử lý sự cố FlashTransAI thường gặp"
description: "Cách xử lý 12 sự cố hay gặp của FlashTransAI: không đọc được chữ, thiếu dấu tiếng Việt, quyền, tải model lỗi, dịch chậm, nhiều màn hình, cập nhật và license."
order: 5
updated: "2026-11-20"
---

Mỗi mục dưới đây bắt đầu bằng thông báo bạn thấy trong app (nếu có) rồi tới cách xử lý. Thông báo được trích nguyên văn theo giao diện tiếng Việt của app.

<h2 id="no-text-detected">Không đọc được chữ nào trong vùng</h2>

Kiểm tra lần lượt:

1. Vùng đủ lớn và ôm sát chữ chưa? Vùng nhỏ hơn 16×16 điểm ảnh bị bỏ qua. Chữ quá nhỏ hoặc quá mờ cũng khó đọc; thử khoanh rộng hơn hoặc phóng to nội dung.
2. Ngôn ngữ nguồn đúng chưa? Vào Cài đặt → Dịch → Ngôn ngữ nguồn, chọn đúng ngôn ngữ thay vì để tự nhận.
3. Thấy "Chưa có model OCR. Hãy tải model PaddleOCR trong Thư viện để đọc chữ."? Tải model đó, xem [chọn model](/help/choose-model/#ocr).
4. macOS: kiểm tra [quyền Ghi màn hình](#permission-denied). Windows: kiểm tra [gói ngôn ngữ OCR](#windows-ocr-language-pack).

<h2 id="vietnamese-diacritics-linux">"Máy này chưa đọc được chữ tiếng Việt có dấu" (Linux)</h2>

Trên Linux FlashTransAI đọc chữ bằng PaddleOCR, và model này không nhận dạng được dấu tiếng Việt. Vì vậy trên Linux:

- Nguồn tiếng Nhật và tiếng Anh dùng bình thường.
- Nguồn tiếng Việt có dấu chưa đọc được: dịch từ tiếng Việt cần macOS (Apple Vision) hoặc Windows có [gói ngôn ngữ tiếng Việt](#windows-ocr-language-pack).

Thông báo này cũng hiện trên Windows khi thiếu gói OCR tiếng Việt; khi đó làm theo mục tiếp theo.

<h2 id="windows-ocr-language-pack">Windows: "chưa có gói nhận dạng chữ (OCR)"</h2>

Thông báo đầy đủ là "Windows chưa có gói nhận dạng chữ (OCR) cho …" kèm tên ngôn ngữ. Mở Settings → Time & Language → Language & region (`ms-settings:regionlanguage`) và cài gói ngôn ngữ còn thiếu. Các bước chi tiết ở [gói ngôn ngữ OCR trên Windows](/help/permissions/#windows-ocr-language-pack).

<h2 id="permission-denied">macOS: "Chưa cấp quyền ghi màn hình"</h2>

Bật FlashTransAI trong Cài đặt hệ thống → Quyền riêng tư & Bảo mật → Ghi màn hình. macOS có thể yêu cầu thoát app rồi mở lại. Các bước đầy đủ ở [quyền Ghi màn hình trên macOS](/help/permissions/#macos-screen-recording).

<h2 id="model-download-failed">Tải model thất bại</h2>

Thông báo thường gặp và cách xử lý:

- **"Lỗi mạng: …"**: kiểm tra kết nối, tường lửa hoặc proxy, rồi bấm tải lại. Lượt tải dừng giữa chừng có thể tiếp tục.
- **"Không đủ dung lượng ổ đĩa: còn thiếu …"**: giải phóng ổ đĩa theo số dung lượng thiếu được báo, hoặc chọn model nhỏ hơn.
- **"Nguồn tải không được phép"**: app chỉ tải từ máy chủ nằm trong danh sách cho phép; hãy cập nhật app lên bản mới nhất.
- **"Cần cập nhật app trước khi tải model"**: cập nhật app rồi tải lại, xem [cập nhật thất bại](#update-failed).
- **"Model này thuộc gói Pro"**: cần kích hoạt giấy phép, xem [license](#license-activation).

<h2 id="checksum-mismatch">"File tải về bị lỗi (sai checksum: …)"</h2>

App kiểm tra checksum SHA-256 của từng tệp model và không dùng tệp không khớp. Lỗi này thường do đường truyền bị ngắt hoặc phần mềm mạng / diệt virus can thiệp vào tệp. Bấm tải lại; nếu vẫn lỗi, thử mạng khác. Đừng chép model từ nguồn khác vào thư mục của app.

<h2 id="not-enough-ram">Máy không đủ RAM cho model</h2>

Model quá nặng với RAM của máy có nhãn "Không đủ RAM" trong Thư viện. Chạy model như vậy làm máy chậm hẳn vì hệ điều hành phải đẩy bộ nhớ ra đĩa. Hãy chọn model nhẹ hơn theo bảng ở [chọn model](/help/choose-model/#model-table) và đóng bớt trình duyệt nhiều tab, game nặng khi dịch.

<h2 id="slow-translation">Dịch chậm</h2>

- Dùng model nhẹ hơn (Qwen3 1.7B) và khoanh vùng nhỏ hơn.
- Vào Cài đặt → Hiệu năng: kiểm tra "Số luồng CPU cho model" (0 là tự động) và "Tiết kiệm pin". Chế độ Tiết kiệm pin làm app chụp thưa hơn và dùng ít luồng CPU hơn; "Tự động" bật khi máy chạy bằng pin, nên cắm sạc hoặc chọn "Tắt" nếu cần tốc độ.
- Nếu đặt "Giải phóng model khi không dùng sau", lần dịch đầu tiên sau khi nghỉ chậm hơn vì phải nạp lại model.
- Đóng bớt ứng dụng nặng để có thêm RAM và CPU.

<h2 id="multi-monitor-hidpi">Nhiều màn hình và màn hình độ phân giải cao</h2>

- Khi chọn vùng, mỗi màn hình mở một lớp phủ riêng; hãy kéo trong một màn hình. App tự quy đổi theo tỉ lệ hiển thị (HiDPI) của chính màn hình đó.
- Vùng bị lệch hoặc không còn đúng sau khi đổi độ phân giải hay cách sắp xếp màn hình: bấm Chọn lại để khoanh lại vùng.
- Rút màn hình phụ đang chứa vùng: trang Dịch báo "Màn hình chứa vùng không còn kết nối — hãy chọn lại".
- macOS: lớp phủ chọn vùng có thể nằm dưới thanh menu, nên không khoanh được vùng nằm trong thanh menu.

<h2 id="overlay-reads-itself">Bản dịch đè bị đọc lại, nhấp nháy</h2>

Ở chế độ đè, app phải để bản dịch không lọt vào ảnh chụp, nếu không nó sẽ đọc lại chính bản dịch. Trên macOS và Windows 10 (bản 2004 trở lên) cửa sổ đè được loại khỏi ảnh chụp. Trên Linux và Windows cũ hơn, app ẩn cửa sổ đè trong khoảnh khắc chụp, nên có thể nhấp nháy; Cài đặt sẽ cảnh báo "Chế độ đè có thể nhấp nháy trên máy này". Cách xử lý: vào Cài đặt → Cách hiển thị rồi chọn **Dùng khung kết quả**.

<h2 id="update-failed">Cập nhật thất bại</h2>

- **"Không kết nối được máy chủ cập nhật…"**: kiểm tra mạng rồi thử lại.
- **"Không cài được bản cập nhật…"**: thử lại; nếu vẫn lỗi hãy tải bộ cài mới ở trang [Tải xuống](/download/) và cài đè lên bản cũ. Model và cài đặt nằm trong thư mục dữ liệu riêng của app, không nằm trong bộ cài.
- **"Bản build này chưa được cấu hình để tự cập nhật"**: tải bản mới từ trang chủ.
- Bản cài bằng gói `.deb` trên Linux không tự cập nhật tại chỗ; app mở trang tải để bạn tải gói mới.

App chỉ cài bản cập nhật có chữ ký hợp lệ. Về việc kiểm tra cập nhật dùng mạng thế nào, xem [cập nhật app](/help/privacy/#app-update).

<h2 id="license-activation">Kích hoạt license không được</h2>

Nhập key trong Cài đặt → Giấy phép rồi bấm Kích hoạt. Thông báo thường gặp:

- **"Key không đúng định dạng"**: key có dạng `FTAI-` cộng các nhóm ký tự; hãy dán nguyên key đã nhận.
- **"Key có ký tự bị gõ sai"**: kiểm tra lại từng nhóm ký tự.
- **"Không tìm thấy key này"**: kiểm tra key đã mua.
- **"Key đã được kích hoạt trên số máy tối đa"**: app mở danh sách máy; gỡ một máy không dùng nữa rồi kích hoạt lại.
- **"Bạn đã gỡ máy quá 5 lần trong 30 ngày"**: đợi vài ngày rồi thử lại.
- **"Máy chủ giấy phép tạm thời không phản hồi"** hoặc lỗi mạng: thử lại sau; kích hoạt và gia hạn cần mạng.
- **"Key này đã bị thu hồi"** hoặc **"Gói của key này đã hết hạn"**: liên hệ nơi bạn mua key.

Sau khi kích hoạt, app dùng được offline nhiều ngày; giấy phép tạm tự gia hạn khi có mạng. Dữ liệu gửi đi khi kích hoạt xem ở [quyền riêng tư](/help/privacy/#license-activation).
