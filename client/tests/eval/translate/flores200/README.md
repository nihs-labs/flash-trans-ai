# FLORES-200 devtest — 100 câu đầu (vi / en / ja)

Dữ liệu đánh giá chất lượng dịch cho `pnpm eval` (SPEC-023, ADR-002). **Chỉ dùng để đánh giá**, không đưa vào bộ cài (AC-023-22).

- **Bộ dữ liệu:** FLORES-200 (NLLB Team, Meta AI).
- **Giấy phép:** CC BY-SA 4.0 — <https://creativecommons.org/licenses/by-sa/4.0/>. Bản văn giấy phép nằm ở `LICENSE` cùng thư mục. Điều kiện share-alike chỉ áp dụng cho chính dữ liệu này (và bản chỉnh sửa của nó), không áp dụng cho mã nguồn đọc dữ liệu.
- **Nội dung:** 100 câu đầu của tập devtest, không chỉnh sửa, cho `vie_Latn`, `eng_Latn`, `jpn_Jpan` (mỗi dòng một câu; dòng thứ *n* của ba file là cùng một câu).
- **Nguồn tải gốc:** `https://dl.fbaipublicfiles.com/nllb/flores200_dataset.tar.gz` (đường dẫn rút gọn chính thức: `https://tinyurl.com/flores200dataset`), file nén `flores200_dataset.tar.gz`, sha256 `b8b0b76783024b85797e5cc75064eb83fc5288b41e9654dabc7be6ae944011f6`. Các file lấy từ `flores200_dataset/devtest/<mã>.devtest`, cắt bằng `head -n 100`.
- **Mốc đo:** `MANIFEST.json` giữ sha256 từng file; test AC-023-20 báo lỗi nếu file bị sửa.

## Trích dẫn

- NLLB Team, Marta R. Costa-jussà, et al. (2022). *No Language Left Behind: Scaling Human-Centered Machine Translation.* arXiv:2207.04672.
- Naman Goyal, Cynthia Gao, Vishrav Chaudhary, et al. (2022). *The Flores-101 Evaluation Benchmark for Low-Resource and Multilingual Machine Translation.* Transactions of the Association for Computational Linguistics 10.

## Lưu ý

FLORES có thể đã nằm trong dữ liệu huấn luyện của model (nhiễm dữ liệu), nên chrF có thể cao hơn thực tế. Bộ câu ngắn `../short/` giúp giảm rủi ro này.
