# Fixture chrF (AC-023-28)

`chrf-sacrebleu.json`: 20 cặp (hypothesis, reference) cho mỗi ngôn ngữ đích vi / en / ja, kèm điểm chrF câu và chrF cấp bộ do **sacrebleu 2.4.3** tính (`CHRF(char_order=6, word_order=0, beta=2)`). Reference = FLORES-200 devtest (`../flores200/`); hypothesis = output của Qwen3 1.7B trong lần đo ADR-002 (cách mỗi 5 câu).

Sinh lại (một lần, cần Python có `sacrebleu`; không nằm trong repo): đọc reference ở `../flores200/*.devtest.100.txt` và hypothesis `<model>.<chiều>.txt` của lần đo, rồi
`CHRF(char_order=6, word_order=0, beta=2).sentence_score(hyp, [ref])` cho từng cặp và `.corpus_score(hyps, [refs])` cho cả bộ 20 cặp.
