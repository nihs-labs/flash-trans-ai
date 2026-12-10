# Bộ câu ngắn (subtitle / game / UI / tech)

**status: skeleton** — chưa có câu nào. `short.jsonl` đang rỗng nên `pnpm eval` ghi các dòng của bộ này là `SKIP` ("bộ câu ngắn chưa có") và `translate.chrf_min_short` chưa có ngưỡng.

## Vì sao là khung
SPEC-023 §8 Q5: bản tham chiếu phải do **người** viết và duyệt (người đọc thạo từng ngôn ngữ). Câu do AI sinh ra không được dùng làm tham chiếu, vì sẽ thiên vị model cùng họ. Spec chưa có người viết / duyệt nên chưa điền dữ liệu.

## Định dạng (JSON Lines, mỗi dòng một mục)
```json
{"id":"sub-001","group":"subtitle","vi":"…","en":"…","ja":"…"}
```
- `group` ∈ `subtitle`, `game`, `ui`, `tech`; mỗi nhóm ≥ 12 mục; tổng ≥ 60.
- `vi`, `en`, `ja` không rỗng, Unicode NFC; `en` dài 2–15 từ; ≥ 10 mục chứa chữ số; `id` không trùng.

## Khi có dữ liệu
1. Người viết điền `short.jsonl`; ghi dưới đây: người viết, người duyệt ja / vi / en, ngày duyệt, giấy phép (đề xuất CC BY 4.0), cam kết không chép từ phụ đề / game / phần mềm có bản quyền.
2. Đổi dòng đầu thành `**status: reviewed**` — từ lúc đó test AC-023-23 bắt buộc các điều kiện trên.
3. Chạy `pnpm eval`, đặt `translate.chrf_min_short.<model>.<chiều>` = số đo − 3 trong `../../thresholds.json`, chạy lại và commit `reports/latest.json`.

## Người duyệt
Chưa có.
