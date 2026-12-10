# Ca rò ngữ cảnh dịch (SPEC-004 AC-004-13)

Ngữ cảnh người dùng chỉ là **gợi ý chủ đề**. Với câu nguồn không liên quan tới ngữ cảnh, bản dịch không được chứa chữ của ngữ cảnh. Lỗi gốc (2026-11-30, Qwen3 1.7B Q4_K_M): ngữ cảnh "Tài liệu IT" làm `駅の近くに新しいパン屋ができました。` (ja→vi) thành "Cách mạng IT".

## Dữ liệu — `cases.json`
- `contexts[]`: `id`, `text` (ngữ cảnh, ≤ 500 ký tự; gồm 3 ngữ cảnh ngắn người dùng hay gõ và 3 mẫu nhanh của app — `PRESETS` trong `src-tauri/src/translate/context.rs`), `forbid.<mã ngôn ngữ đích>`: chữ không được xuất hiện trong bản dịch. Chữ viết hoa ASCII (`IT`, `API`) so khớp phân biệt hoa thường (để "ít" không bị coi là "IT"); chữ khác không phân biệt. Luôn so nguyên từ. "cách mạng" có trong mọi danh sách `vi` vì đó là chữ model 1.7B bịa ra khi bị ngữ cảnh kéo lệch (đo 2026-12-01).
- `sentences[]`: `id`, `source`, `target`, `text`. Câu do nhóm dev viết (câu đời thường, không chép từ nguồn có bản quyền), cố ý **không** liên quan tới mọi ngữ cảnh. Không có bản dịch tham chiếu: bộ này chỉ đo rò, không đo chrF.

`cargo test --test context_leak_eval` (trong `test:all`) kiểm dữ liệu hợp lệ và bộ dò rò.

## Chạy với model thật (máy dev, không chạy trong CI)
Trong `client/`:

```bash
FLASHTRANS_TRANSLATE_MODEL=<…>/models/qwen3-1.7b-q4km/model.gguf \
FLASHTRANS_TRANSLATE_MODEL_ID=qwen3-1.7b-q4km \
FLASHTRANS_LLAMA_SERVER=$PWD/src-tauri/binaries/llama/llama-server \
  cargo test --test context_leak_eval -- --ignored --nocapture
```

Mỗi câu chạy với từng ngữ cảnh (và không ngữ cảnh làm mốc), ở hai chế độ: `alone` (không câu trước) và `chained` (gửi kèm 1 câu trước như mặc định `realtime.context_sentences = 1`; mỗi chế độ một engine, cache rỗng). Kết quả in ra màn hình và ghi `tests/eval/out/context-leak-<model>.json` (không theo dõi bằng git). Test fail khi có bản dịch rò chữ của ngữ cảnh hoặc rỗng.
