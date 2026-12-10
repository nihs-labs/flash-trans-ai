//! SPEC-024 AC-024-28 — bảng chuẩn hoá chữ Nhật dùng chung (`contract/jptext/normalize.tsv`).
//! File này giống hệt ở client và server: chuẩn hoá lúc build gói (server) phải khớp lúc tra từ (client).

use std::path::PathBuf;

use flashtrans_jptext as jp;

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[test]
fn ac_024_28_normalize_table_matches_every_row() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contract/jptext/normalize.tsv");
    let text = std::fs::read_to_string(&path).unwrap();
    let rows: Vec<&str> = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .collect();
    assert!(rows.len() >= 200, "cần ≥ 200 dòng, có {}", rows.len());
    let mut wrong = Vec::new();
    for row in &rows {
        let cols: Vec<&str> = row.split('\t').collect();
        assert_eq!(cols.len(), 3, "dòng sai định dạng: {row:?}");
        let input = unescape(cols[1]);
        let got = match cols[0] {
            "to_hiragana" => Some(jp::to_hiragana(&input)),
            "to_katakana" => Some(jp::to_katakana(&input)),
            "fold_vi" => Some(jp::fold_vi(&input)),
            "romaji_to_kana" => jp::romaji_to_kana(&input),
            "kana_to_romaji" => Some(jp::kana_to_romaji(&input)),
            f => panic!("hàm không rõ: {f}"),
        };
        let expected = if cols[2] == "\\0none" {
            None
        } else {
            Some(unescape(cols[2]))
        };
        if got != expected {
            wrong.push(format!(
                "{}({:?}) = {:?}, mẫu {:?}",
                cols[0], input, got, expected
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} dòng lệch:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    // phủ các nhóm cần có
    for needle in ["ｶ", "ＡＢＣ", "\\t", "😀", "𠮷"] {
        assert!(text.contains(needle), "bảng thiếu nhóm mẫu {needle}");
    }
}
