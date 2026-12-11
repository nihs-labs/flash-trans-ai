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
- App không có server riêng: kiểm tra phiên bản, danh mục model và gói dữ liệu đọc file tĩnh trên [GitHub Releases](https://github.com/nihs-labs/flash-trans-ai/releases) của repo này. Khi dev, đặt `FLASHTRANS_DISABLE_UPDATE_CHECK=1` để không kiểm tra phiên bản.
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
| `src-tauri/src/` | Core Rust: `region` (chọn vùng), `pipeline` (vòng chụp → OCR → dịch), `ocr`, `translate` (llama.cpp sidecar), `overlay`, `dictionary`, `history`, `models`, `update`, `content`, `tray`, `power`, `perf`, `settings` |
| `src-tauri/resources/` | Danh mục model tích hợp sẵn và tài nguyên đóng gói |
| `crates/` | `protocol` (định dạng danh mục, chính sách phiên bản, release notes có chữ ký), `jptext` (chữ Nhật), `contentpack` (gói dữ liệu) |
| `contract/` | Mẫu hợp đồng (file mẫu + khoá TEST công khai) cho test của 3 crate trên; không sửa tay |
| `tests/unit/` | Test Vitest ngoài component |
| `tests/eval/` | Dữ liệu, ngưỡng (`thresholds.json`) và báo cáo eval |
| `scripts/` | `fetch-llama.sh`, `eval.mjs`, `check-eval-report.mjs`, `release/` (kiểm phát hành) |

## Biến build

| Biến | Tác dụng | Thiếu thì |
|------|----------|-----------|
| `FLASHTRANS_RELEASE_REPO` | Repo GitHub phát hành bản cập nhật, danh mục, gói dữ liệu | `nihs-labs/flash-trans-ai` (bản phát hành phải giữ mặc định) |
| `FLASHTRANS_MANIFEST_BASE` | Chỉ bản debug: trỏ manifest tới server thử cục bộ | `…/releases/download/manifests/` của repo trên |
| `FLASHTRANS_CATALOG_PUBKEYS` | Ghi đè khoá công khai kiểm chữ ký danh mục model và chính sách phiên bản (SPEC-017) | dùng khoá trong `src-tauri/resources/release-keys.json` |
| `FLASHTRANS_CONTENT_PUBKEYS` | Ghi đè khoá công khai kiểm chữ ký gói dữ liệu (SPEC-015) | dùng khoá trong `src-tauri/resources/release-keys.json` |
| `TAURI_SIGNING_PRIVATE_KEY` (+ `_PASSWORD`) | Khoá ký gói cập nhật (secret của CI, không bao giờ commit) | không có gói cập nhật; bản phát hành là prerelease (bản rc đặt `FLASHTRANS_ALLOW_NO_UPDATER=1`) — xem `.github/workflows/release.yml`, `pnpm release:check` |

Biến lúc chạy: `FLASHTRANS_DISABLE_UPDATE_CHECK=1` tắt kiểm tra phiên bản; `FLASHTRANS_LOG` chỉnh mức log.

## Quy ước

- Mọi I/O nặng (OCR, dịch) chạy trên tokio task, huỷ được; không block UI thread.
- Không thêm đường mạng mới ngoài những gì spec cho phép (tải model có checksum, cập nhật và dữ liệu có chữ ký từ GitHub Releases).
- Test UI dùng Vitest + happy-dom + Testing Library; tên test chứa mã AC, ví dụ `it('AC-003-02: …')`, `fn ac_003_02_…()`.
