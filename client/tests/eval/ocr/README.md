# Bộ ảnh mẫu OCR (SPEC-003, ADR-001)

12 ảnh tổng hợp = 3 ngôn ngữ (`ja`, `en`, `vi`) × 4 loại:

| Loại | Mô tả | Kích thước |
|------|-------|------------|
| `subtitle` | phụ đề video: chữ trắng viền đen trên nền gradient tối, 2 dòng căn giữa, 44pt | 1200×150 |
| `game` | hộp thoại game: chữ trắng trên nền xanh đậm, khung viền, 36pt | 1000×160 |
| `web` | chữ xám đậm trên nền trắng, 24–26pt | 1000×110 |
| `doc` | tài liệu: chữ đen trên nền giấy, 3 dòng, 28pt | 900×170 |

- `<lang>-<loại>.png` — ảnh; `<lang>-<loại>.txt` — đáp án (mỗi dòng một dòng chữ).
- Font: Hiragino Sans (ja), Helvetica Neue (en, vi) của macOS.
- Tạo lại: `swift client/tests/eval/ocr/render_fixtures.swift client/tests/eval/ocr` (chỉ chạy trên macOS).

Đây là ảnh **render sạch** (không nén, không nhiễu, không chụp từ video thật) → CER đo trên bộ này là
cận dưới; cần bổ sung ảnh chụp màn hình thật (video nén, game pixel font, chữ dọc) trước khi chốt ngưỡng
cho bản phát hành.

## Chạy đánh giá (AC-003-04)
```bash
# CER + độ trễ, so với client/tests/eval/thresholds.json
cargo test -p flashtrans-ai --release --test ocr_eval -- --ignored --nocapture
# Engine thật (Vision trên macOS, PaddleOCR nếu đã cài model)
cargo test -p flashtrans-ai --test ocr_engines -- --ignored --nocapture
```
Model PaddleOCR lấy từ `FLASHTRANS_OCR_MODEL_DIR`, mặc định
`~/Library/Application Support/io.github.nihs-labs.flashtransai/models/paddleocr-ja-en` (macOS).
`FLASHTRANS_OCR_THREADS` đặt số luồng ONNX Runtime cho eval (mặc định 4).

CER = khoảng cách Levenshtein theo ký tự / độ dài đáp án, sau khi chuẩn hoá (NFC, gộp khoảng trắng và
xuống dòng thành 1 dấu cách, bỏ khoảng trắng giữa ký tự CJK).
