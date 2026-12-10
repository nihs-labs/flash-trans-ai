# client — App desktop FlashTransAI

App Tauri 2 dịch realtime vi / en / ja cho một vùng màn hình: chụp vùng → phát hiện thay đổi → OCR → dịch bằng LLM chạy trên CPU → hiển thị (khung kết quả, cửa sổ nổi hoặc overlay). Mọi xử lý nội dung màn hình đều chạy trên máy (ADR-004).

Folder này là project độc lập (SPEC-024): chỉ cần checkout `client/` là build và test được, không phụ thuộc folder khác.

## Yêu cầu

- Node ≥ 22.12, pnpm 10 (`corepack enable pnpm`).
- Rust theo `rust-toolchain.toml` (rustup tự cài).
- macOS: Xcode Command Line Tools. Windows / Linux: yêu cầu hệ thống của Tauri 2.
- `llama-server` (llama.cpp, bản CPU ghim `b12551`) nằm ở `src-tauri/binaries/llama/` — tải bằng `bash client/scripts/fetch-llama.sh` (tự chọn nền tảng, kiểm SHA-256).

## Chạy

```bash
pnpm -C client install
FLASHTRANS_DISABLE_UPDATE_CHECK=1 pnpm -C client tauri dev
```
- Bản dev tự trỏ tới server cục bộ `http://127.0.0.1:8787` (xem `server/README.md`). Không chạy server thì đặt `FLASHTRANS_DISABLE_UPDATE_CHECK=1`.
- macOS hỏi quyền **Screen Recording** khi chọn vùng lần đầu (cấp quyền xong có thể phải mở lại app).
- Với `tauri dev`, macOS gán quyền cho app terminal. Muốn thử quyền đúng như app thật, build bundle (`pnpm -C client tauri build --debug --bundles app --no-sign`) rồi ký lại bằng `bash client/scripts/sign-dev-macos.sh client/target/debug/bundle/macos/FlashTransAI.app`: bundle id dev `io.github.nihs-labs.flashtransai.dev`, chữ ký ad-hoc theo bundle id nên quyền đã cấp giữ được qua các lần build lại.
- Model OCR / dịch tải trong app (màn hình hướng dẫn lần đầu hoặc Thư viện). Danh mục cho phép tải nằm ở `src-tauri/resources/model-catalog.json` (URL ghim theo commit, có `sha256` + `size`). macOS lưu model ở `~/Library/Application Support/io.github.nihs-labs.flashtransai/models/`.

## Lệnh

| Lệnh | Việc |
|------|------|
| `pnpm -C client tauri dev` | Chạy app (hot reload frontend) |
| `pnpm -C client test:all` | build → lint → Vitest → `cargo test --workspace` → `eval:check` (CI chạy lệnh này) |
| `pnpm -C client test` | Vitest (UI + script Node) |
| `pnpm -C client test:rust` | Test Rust (app + 3 crate, gồm test hợp đồng) |
| `pnpm -C client lint` | Prettier, ESLint, svelte-check, `cargo fmt --check`, clippy `-D warnings` |
| `pnpm -C client format` | Định dạng code |
| `pnpm -C client eval` | Đo chất lượng OCR / dịch với model thật (máy dev, ghi báo cáo vào `tests/eval/reports/`) |
| `pnpm -C client eval:check` | Kiểm báo cáo eval còn khớp code / dữ liệu |
| `pnpm -C client eval:perf` | Đo độ trễ / RAM với model thật (đặt `FLASHTRANS_PERF_MODEL=<file .gguf>`) |
| `pnpm -C client release:check` | Kiểm cấu hình phát hành chạy được trên máy dev |

Test không dùng model thật (mock `OcrEngine` / `Translator`); test với model thật nằm trong `tests/eval/` và các test `#[ignore]`.

## Cấu trúc

| Đường dẫn | Nội dung |
|-----------|----------|
| `src/` | Frontend SvelteKit (SPA, `adapter-static`). Route chính `src/routes/+page.svelte`, gọi Rust qua `src/lib/api.ts` |
| `src/lib/design/tokens.css`, `src/lib/icons/paths.ts` | Màu và icon duy nhất của giao diện (SPEC-011) — component dùng `var(--…)`, không hex, không thư viện icon |
| `src-tauri/src/` | Core Rust: `region` (chọn vùng), `pipeline` (vòng chụp → OCR → dịch), `ocr`, `translate` (llama.cpp sidecar), `overlay`, `dictionary`, `history`, `models`, `license`, `update`, `content`, `tray`, `power`, `perf`, `settings` |
| `src-tauri/resources/` | Danh mục model tích hợp sẵn và tài nguyên đóng gói |
| `crates/` | `protocol` (kiểu dữ liệu app ↔ server), `jptext` (chữ Nhật), `contentpack` (gói dữ liệu) — **bản chép riêng**, server có bản của nó |
| `contract/` | Mẫu hợp đồng giống hệt `server/contract/`; không sửa tay — sinh lại ở server rồi chép sang |
| `tests/unit/` | Test Vitest ngoài component |
| `tests/manual/` | Checklist kiểm tay theo spec (traceability tính là đã kiểm chứng) |
| `tests/eval/` | Dữ liệu, ngưỡng (`thresholds.json`) và báo cáo eval |
| `scripts/` | `fetch-llama.sh`, `eval.mjs`, `check-eval-report.mjs`, `release/` (kiểm phát hành) |

## Biến build

| Biến | Tác dụng | Thiếu thì |
|------|----------|-----------|
| `FLASHTRANS_API_URL` | URL server (bản phát hành phải là `https`) | bản dev dùng `127.0.0.1:8787` |
| `FLASHTRANS_CATALOG_PUBKEYS` | Khoá kiểm chữ ký danh mục model (SPEC-017) | chỉ dùng danh mục tích hợp |
| `FLASHTRANS_CONTENT_BASE` + `FLASHTRANS_CONTENT_PUBKEYS` | CDN và khoá kiểm gói dữ liệu (SPEC-015) | tắt cập nhật dữ liệu online |

Biến lúc chạy: `FLASHTRANS_DISABLE_UPDATE_CHECK=1` tắt kiểm tra phiên bản.

## Quy ước

- Mọi I/O nặng (OCR, dịch) chạy trên tokio task, huỷ được; không block UI thread.
- Không thêm đường mạng mới ngoài những gì spec cho phép (tải model có checksum, cập nhật có chữ ký, license).
- Test UI dùng Vitest + happy-dom + Testing Library; tên test chứa mã AC, ví dụ `it('AC-003-02: …')`, `fn ac_003_02_…()`.
- Hướng dẫn chi tiết cho AI agent: [CLAUDE.md](CLAUDE.md).
