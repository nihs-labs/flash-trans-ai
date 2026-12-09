# Giấy phép dữ liệu bên thứ ba — Từ điển tiếng Nhật (SPEC-014)

> Kiểm tra ngày **2026-11-20** bằng cách đọc trực tiếp trang license gốc (trừ những mục ghi "chưa đọc được trang gốc").
> **Đây không phải ý kiến pháp lý.** Trước khi phát hành bản thương mại, cần luật sư xem lại, nhất là phạm vi của điều khoản "share-alike".

## 1. Kết luận nhanh

| Nguồn | Dùng cho | License | Thương mại | Trạng thái |
|-------|----------|---------|------------|------------|
| JMdict (EDRDG) | Từ vựng, cách đọc, từ loại, nghĩa tiếng Anh | CC BY-SA 4.0 | ✅ **Cho phép rõ ràng** | Đã đọc trang gốc |
| KANJIDIC2 (EDRDG) | Kanji: On/Kun, số nét, bộ thủ, JLPT (cũ) | CC BY-SA 4.0 | ✅ — **trừ một số trường** (§3.1) | Đã đọc trang gốc |
| KanjiVG | Thứ tự nét viết | CC BY-SA 3.0 | ✅ có điều kiện (không DRM, kèm license) | Đã đọc trang gốc |
| Unicode Unihan (`kVietnamese`) | Âm Hán Việt | Unicode License v3 (dễ dãi, không share-alike) | ✅ | Đã đọc trang gốc; **cần xem header file** để chắc `kVietnamese` không có điều khoản riêng |
| Lindera (code) | Tách từ | MIT | ✅ | Đã đọc trang gốc |
| UniDic (NINJAL, bản hiện tại) | Từ điển tách từ / cách đọc | GPL 2 / LGPL 2.1 / **BSD** (chọn BSD) | ✅ NINJAL ghi rõ "営利目的での利用は自由" | Đã đọc trang gốc |
| IPADIC | (phương án dự phòng) | Giấy phép NAIST cũ | ⚠️ Không cấm, nhưng không ghi rõ cho phép thương mại | **Không dùng** — chọn UniDic |
| Tatoeba | Câu ví dụ | CC BY 2.0 FR (một số câu CC0) | ✅ theo wiki và diễn đàn chính thức của Tatoeba | ⚠️ Trang Terms of Use lỗi 502 khi kiểm tra → **phải xác minh lại** |
| Danh sách JLPT (Jonathan Waller, tanos.co.uk) | Cấp JLPT của **từ** | CC BY (theo các repo bên thứ ba) | ✅ nếu đúng là CC BY | ⚠️ Website không truy cập được → **chưa xác minh**; xem phương án thay thế §3.6 |
| Wiktionary tiếng Việt (bản trích xuất Kaikki) | Nghĩa tiếng Việt bổ sung | CC BY-SA 4.0 + GFDL | ✅ có điều kiện (share-alike) | Đã đọc trang license Wiktionary; trang Kaikki **không ghi license riêng** → coi như CC BY-SA kế thừa |
| Nghĩa tiếng Việt dịch máy từ JMdict / KANJIDIC2 (FlashTransAI, SPEC-042, ADR-018) | Nghĩa tiếng Việt cho danh sách kết quả, chi tiết từ, kanji | **CC BY-SA 4.0** (tác phẩm phái sinh của JMdict / KANJIDIC2: bản dịch từng nghĩa, kế thừa share-alike) | ✅ có điều kiện (§2 mục 11) | Dữ liệu do `dictmt` tạo trên máy dev bằng **một model Apache-2.0** cho cả giai đoạn A và B: `qwen/qwen3-235b-a22b-2507` (profile `a` / `a2`, DeepInfra fp8, qua OpenRouter; §5b). File phát hành `jmdict-vi-mt-2026.11.27.tsv.zst` (sha256 `c25fd9fb…`). Chất lượng đã đo (phiên Opus chấm): A 240 / 54 / 6 (Đúng / Chấp nhận được / Sai, AC-042-48, đạt); B 77 / 17 / 6 (Q20, Sai 6 % vượt ngưỡng 3 %, user chấp nhận phát hành theo SPEC-042 §4.8e) |

**Kết luận:** dùng được cho app thương mại, mã nguồn đóng. EDRDG viết rõ:
- "there is NO restriction placed on commercial use of the files"
- "The files can be bundled with software and sold"
- "Software using these files does not have to be under any form of open-source licence"

Đổi lại, có **các nghĩa vụ ở §2** và **các trường dữ liệu phải loại bỏ ở §3**.

## 2. Nghĩa vụ bắt buộc (đưa vào SPEC-014 / SPEC-015)

1. **Tách dữ liệu khỏi app:** gói từ điển là **file riêng** tải qua Thư viện, không biên dịch vào binary. Gói mang license **CC BY-SA 4.0**; KanjiVG CC BY-SA 3.0 được phép phát hành phần phái sinh theo bản 4.0. Mã nguồn app giữ license riêng (đóng).
2. **Màn hình "Nguồn dữ liệu & giấy phép"** (trong Từ điển và trong Giới thiệu / About). Không chỉ đặt ở màn hình khởi động; EDRDG yêu cầu một màn hình riêng. Màn hình này liệt kê từng nguồn, license, tác giả và link:
   - JMdict / KANJIDIC2: link `https://www.edrdg.org/wiki/index.php/JMdict-EDICT_Dictionary_Project` và `…/KANJIDIC_Project`;
   - KanjiVG: "© Ulrich Apel, CC BY-SA 3.0" kèm link;
   - Unihan: toàn văn thông báo Unicode License v3;
   - Tatoeba: link tới từng câu theo ID;
   - Wiktionary: link tới mục từ gốc;
   - Lindera (MIT) và UniDic (BSD, © The UniDic Consortium).
3. **Kèm bản license đầy đủ** trong gói dữ liệu (`LICENSES/`) và trong tài liệu app.
4. **Không DRM, không mã hoá** gói dữ liệu (KanjiVG 4(a)). Gói là SQLite thường; chỉ ký checksum để chống hỏng file.
5. **EULA của app** phải ghi rõ: dữ liệu bên thứ ba theo license của nó; EULA không hạn chế các quyền mà CC BY-SA cho người dùng đối với dữ liệu đó.
6. **Không tuyên bố bản quyền** với dữ liệu EDRDG ("must NOT claim copyright").
7. **Ghi rõ đã chỉnh sửa:** gói ghi "Dữ liệu đã được chuyển đổi và bổ sung bởi FlashTrans", nghĩa tiếng Việt do FlashTrans tạo (dịch máy / AI) cũng theo CC BY-SA 4.0.
8. **Cập nhật dữ liệu định kỳ:** EDRDG yêu cầu "a procedure for regular updating of the data from the most recent versions". Cơ chế đồng bộ snapshot + delta (SPEC-015) đáp ứng yêu cầu này; build lại gói **ít nhất mỗi tháng**.
9. **Không dùng tên** Unicode, NINJAL / UniDic Consortium, EDRDG để quảng bá sản phẩm.
10. **Khuyến nghị:** EDRDG gợi ý (không bắt buộc) đóng góp tiền cho nhóm khi có doanh thu.
11. **Dữ liệu dịch máy (SPEC-042):** (a) ghi nguồn: "Based on JMdict/KANJIDIC2 © EDRDG (CC BY-SA 4.0); Vietnamese machine translation by FlashTransAI using <model>@<commit>" (file backend local) hoặc "… using <model> (provider …) … via OpenRouter" (file openrouter); (b) ghi rõ **đã chỉnh sửa / dịch máy**, có thể chưa chính xác (màn "Nguồn dữ liệu & giấy phép", nhãn "Dịch máy" ở chi tiết từ); (c) file kết quả phát hành riêng (`jmdict-vi-mt-<phiên bản>.tsv.zst`) kèm dòng `# license: CC-BY-SA-4.0` và license đầy đủ; (d) gói vẫn là SQLite không DRM.

## 3. Dữ liệu phải LOẠI BỎ khi build gói (SPEC-015)

1. **KANJIDIC2 — mã SKIP** (Jack Halpern): wiki EDRDG ghi license **CC BY-NC-SA** (phi thương mại) → **không đưa vào gói**.
2. **KANJIDIC2 — các mã của người đóng góp riêng** (Pinyin của Wittern & Yasuoka; Four Corner, Morohashi của Urs App; mô tả S&H; âm Hàn của Charles Muller; mã De Roo): họ giữ bản quyền, không nêu license → **loại bỏ** (app không cần).
3. **JMdict — nghĩa bằng ngôn ngữ khác tiếng Anh** (Đức, Nga, Pháp…): "covered by separate copyright" → **chỉ dùng phần tiếng Nhật và tiếng Anh** (`JMdict_e`).
4. **Unihan — các trường dữ liệu bên thứ ba** (`kGSR`, `kJapanese`, `kMojiJoho`, `kMorohashi`…) → **chỉ trích `kVietnamese`** (và các trường cơ bản của Unicode nếu cần), sau khi xác nhận nguồn của `kVietnamese` trong header `Unihan_Readings.txt`.
5. **Tatoeba — file âm thanh:** license theo từng người thu âm, có loại phi thương mại → **không dùng audio**, chỉ dùng câu chữ.
6. **Cấp JLPT của từ:** chỉ dùng danh sách Waller **sau khi xác minh** CC BY trên tanos.co.uk (hoặc xin xác nhận từ tác giả). Nếu chưa xác minh được: dùng cấp JLPT của **kanji** trong KANJIDIC2 (CC BY-SA, an toàn) và **ẩn nhãn JLPT của từ** cho tới khi có nguồn hợp lệ.
7. **Tần suất (frequency):** chỉ dùng nhãn ưu tiên của JMdict (`news1`, `ichi1`… để hiện "Thông dụng"). Không dùng dữ liệu tần suất có điều khoản riêng.

## 4. Việc còn phải xác minh trước khi phát hành
- [ ] Trang Terms of Use của Tatoeba (`https://tatoeba.org/en/terms_of_use`) — lỗi 502 ngày 2026-11-20.
- [ ] License danh sách JLPT trên `tanos.co.uk` — không truy cập được ngày 2026-11-20.
- [ ] Nguồn và điều khoản của trường `kVietnamese` trong header `Unihan_Readings.txt`.
- [ ] License của bản trích xuất Kaikki / wiktextract (file LICENSE trong repo `tatuylonen/wiktextract`).
- [ ] Luật sư xác nhận phạm vi share-alike (app đóng + gói dữ liệu CC BY-SA tách riêng).

## 5. Nguồn đã đọc
- EDRDG: https://www.edrdg.org/edrdg/license.html ; https://www.edrdg.org/dokuwiki/doku.php?id=wiki_index.php_kanjidic_project ; https://www.edrdg.org/dokuwiki/doku.php?id=wiki_index.php_jmdict-edict_dictionary_project
- KanjiVG: https://kanjivg.tagaini.net/ ; https://github.com/KanjiVG/kanjivg/blob/master/COPYING
- Unicode: https://www.unicode.org/license.txt ; https://www.unicode.org/copyright.html ; https://www.unicode.org/reports/tr38/
- Lindera: https://raw.githubusercontent.com/lindera/lindera/main/LICENSE ; NOTICE của lindera-ipadic / lindera-unidic
- UniDic: https://clrd.ninjal.ac.jp/unidic/commerce_use.html ; https://clrd.ninjal.ac.jp/unidic/download.html ; https://clrd.ninjal.ac.jp/unidic/copying/BSD
- IPADIC: https://github.com/taku910/mecab/blob/master/mecab-ipadic/COPYING
- Wiktionary: https://en.wiktionary.org/wiki/Wiktionary:Copyrights ; Kaikki: https://kaikki.org/dictionary/rawdata.html
- Tatoeba (gián tiếp): https://en.wiki.tatoeba.org/articles/show/cc0-contributions
- JLPT (gián tiếp): https://github.com/Bluskyo/JLPT_Vocabulary

## 5b. Model dùng để dịch nghĩa lúc build (SPEC-042, ADR-018)

- **Hai backend** (SPEC-042 §4.8a, ADR-018 sửa đổi 2026-11-24). Backend local (dự phòng): model **Apache-2.0** qua `llama-server` loopback (`dictmt` từ chối endpoint khác). Backend **OpenRouter** (mặc định của `dictmt-part.sh`): chỉ gửi tới `https://openrouter.ai/api/v1`, với các profile ghim ở `server/tools/dictbuild/mt.toml`. Dòng `# profile <id>: …` trong file kết quả ghi đúng model, nhà cung cấp, license / điều khoản đã dùng cho từng dòng (cột `src`).
- Model đã dùng thật trong file phát hành (theo dòng `# profile`):

| Profile | Model (OpenRouter) | Nhà cung cấp ghim | License / điều khoản | Dùng cho |
|---------|--------------------|-------------------|----------------------|----------|
| `a` | `qwen/qwen3-235b-a22b-2507` (Qwen3-235B-A22B-Instruct-2507) | DeepInfra, fp8 | **Apache-2.0** (trọng số mở, `https://huggingface.co/Qwen/Qwen3-235B-A22B-Instruct-2507`); Apache-2.0 không hạn chế cách dùng đầu ra | giai đoạn A (prompt v1) |
| `a2` | `qwen/qwen3-235b-a22b-2507` (cùng model, nhà cung cấp, tham số với `a`; chỉ khác prompt v2) | DeepInfra, fp8 | **Apache-2.0** (như trên) | dịch lại có chọn lọc ở A và toàn bộ giai đoạn B (SPEC-042 §4.8b, §4.8e) |

- File phát hành chỉ chứa dòng `src` = `a` / `a2`; **0 dòng** `src = b` (profile `b` trong `mt.toml` chỉ để đối chiếu, không dùng cho dữ liệu phát hành, SPEC-042 Q17).
- **Kết quả chấm đã đo**: giai đoạn A 240 / 54 / 6 trên 300 nghĩa (AC-042-48, đạt; chấm trên file A sau dịch lại, trước `fix-paren` — `fix-paren` chỉ đổi "(của " thành "(nói về " ở gloss động từ, SPEC-042 §4.8d); giai đoạn B 77 / 17 / 6 trên 100 nghĩa (Q20: Đúng + Chấp nhận được 94 %, Sai 6 % vượt ngưỡng ≤ 3 %). User chấp nhận phát hành B cho **đúng file** sha256 `c25fd9fb416de952132f75625a0986372dabc8540c53e65735391b6fa8d8f719` (SPEC-042 §4.8e, 2026-11-27); bản dữ liệu khác phải chấm lại với seed mới và đạt ngưỡng. Dịch lại B bằng model mạnh hơn để sau. Nghĩa dịch máy luôn có nhãn "Dịch máy" và đổi được sang English (§2 mục 11).
- **Đường truy cập:** OpenRouter (một khoá API riêng, không commit; Q22; trần chi tổng 8,5 USD theo SPEC-042, đã chi 7,71 USD cho A + B), nhà cung cấp ghim bằng `provider.only` + `allow_fallbacks: false`; `provider` thực tế của từng phản hồi được ghi vào `report.json`. Model API không ghim được theo commit (Q18) nên **file kết quả** là thứ được ghim (sha256 trong `sources.toml`), không chạy lại model trong build / CI.
- **Dữ liệu gửi đi** chỉ là gloss tiếng Anh, mặt chữ, cách đọc, từ loại của JMdict / KANJIDIC2 (công khai); không có nội dung màn hình, dữ liệu người dùng, tên máy hay đường dẫn (AC-042-86). Đây là công cụ dev phía server; app không có đường mạng mới (ADR-004 không đổi).
- **Lý do không dùng API khác** (OpenAI, Google, DeepL, Anthropic…): điều khoản dịch vụ có thể cấm dùng đầu ra để huấn luyện / phát hành lại dữ liệu hoặc ràng buộc license; chi phí (Opus / Sonnet 5.5 ~150 / ~75 USD cho toàn bộ, vượt ngân sách ban đầu 5 USD, và cả trần 8,5 USD sau này). OpenRouter với các profile trên là ngoại lệ duy nhất.
- Backend local: ứng viên (Q3) Qwen3 30B-A3B Instruct 2507, Hy-MT2 7B, Qwen3 4B Instruct 2507 — bảng §6; trước khi dùng Hy-MT2 phải đọc lại `LICENSE.txt` ở **đúng commit** đã ghim. `mt.toml` ghim Qwen3 4B Instruct 2507 (đã cài trên máy dev).
- Phát hành dữ liệu cần: `mt_gold.tsv` do người biết tiếng Việt duyệt, chấm tay 300 nghĩa A (AC-042-48) và 100 nghĩa B (`src = a2` ngoài phạm vi A, Q20; kết quả và quyết định của user theo SPEC-042 §4.8e / AC-042-127) trong `server/tests/manual/SPEC-042-mt-quality.md`.

## 6. Model AI — phân phối lại (bản sao nguội, SPEC-017 / ADR-005)

> Kiểm tra ngày **2026-11-20**. Không phải ý kiến pháp lý.

App tải model từ nguồn gốc (Hugging Face, ghim commit). Server dự án **không** lưu file model, trừ **bản sao nguội** (R2) cho model mặc định / khuyên dùng. Bản sao nguội là **phân phối lại**, nên chỉ làm khi license cho phép. Server từ chối URL bản sao cho license khác (SPEC-017 AC-06).

| Model | License | Phân phối lại | Điều kiện | Quyết định |
|-------|---------|---------------|-----------|------------|
| PaddleOCR ONNX (`monkt/paddleocr-onnx`) | Apache-2.0 | ✅ | Kèm LICENSE (+ NOTICE nếu repo có); ghi rõ nếu đã sửa file | Được sao chép |
| Qwen3 1.7B / Qwen3 4B Instruct 2507 (GGUF của `unsloth`) | Apache-2.0 | ✅ | Như trên | Được sao chép |
| TranslateGemma 4B (GGUF của `mradermacher`) | Gemma Terms of Use (model card ghi "License: gemma"; Terms sửa lần cuối 2026-04-01, nay ở `gemma.ai/resources/terms`) | ✅ **có điều kiện** | §3.1: (1) đưa các hạn chế sử dụng §3.2 (gồm Prohibited Use Policy) thành điều khoản ràng buộc trong thoả thuận với người dùng và thông báo cho họ; (2) kèm bản Gemma Terms; (3) file đã sửa phải có thông báo rõ là đã sửa (bản GGUF lượng tử hoá có thể là "Model Derivative" theo §1.1(e)); (4) file `NOTICE` có câu "Gemma is provided under and subject to the Gemma Terms of Use found at gemma.ai/resources/terms" | **Chưa sao chép** cho tới khi EULA có điều khoản §3.2. Khi sao chép: `license_files` phải có `NOTICE` và `TERMS` |
| Hy-MT2 1.8B / 7B / 30B-A3B (GGUF của `tencent`) | Apache-2.0 (cardmeta `license: apache-2.0`; `LICENSE.txt` ở gốc repo GGUF, đã đọc bản 7B, SPEC-026) | ✅ | Kèm LICENSE; chưa nằm trong bản sao nguội (SPEC-026 ngoài phạm vi) | Được sao chép (chưa làm) |
| Gemma 4 E2B / 12B (GGUF của `unsloth`, gốc `google/gemma-4-*-it`) | **Apache-2.0** (Q7 SPEC-026, kiểm 2026-11-21): cardmeta `license: apache-2.0` và dòng "License: Apache 2.0" trong model card ở cả repo Google (`google/gemma-4-12B-it` @ `43c9d014b231474fa7212dbb48a762566c2b255d`, `google/gemma-4-E2B-it` @ `4adf15748de9e1a0097b6274cee9c15836c41c37`) lẫn repo unsloth; `license_link` (`ai.google.dev/gemma/docs/gemma_4_license`) chuyển hướng tới `gemma.ai/resources/apache-2/`. **Không có file LICENSE riêng** trong các repo, chưa đọc nội dung trang đích đầy đủ | ✅ | Như Apache-2.0 | Được sao chép (chưa làm); người duyệt nên đọc trang `gemma.ai/resources/apache-2/` trước khi sao chép |
| TranslateGemma 12B (GGUF của `mradermacher`) | Gemma Terms of Use (như bản 4B) | ✅ **có điều kiện** | Như TranslateGemma 4B | **Chưa sao chép** |
| Qwen3 30B-A3B Instruct 2507 (GGUF của `unsloth`) | Apache-2.0 (repo gốc `Qwen/Qwen3-30B-A3B-Instruct-2507` có file LICENSE Apache-2.0) | ✅ | Như trên | Được sao chép (chưa làm) |

Ghi chú Gemma:
- §3.2: Google giữ quyền hạn chế (kể cả từ xa) việc dùng Gemma nếu cho rằng vi phạm. §4.5: chấm dứt thoả thuận thì phải xoá các bản sao. Đây là quan hệ giữa Google và người dùng / bên phân phối. **App không cài cơ chế khoá model từ xa** (SPEC-017 AC-20).
- Model Gemma 4 dùng Apache-2.0 (xem bảng), nhưng TranslateGemma (cả 4B và 12B) dựa trên Gemma 3, nên vẫn theo Gemma Terms.

Nguồn đã đọc: https://ai.google.dev/gemma/terms (chuyển hướng tới https://gemma.ai/resources/terms/) ; https://huggingface.co/google/translategemma-4b-it ; https://www.apache.org/licenses/LICENSE-2.0
