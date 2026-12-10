//! Groups recognized lines into blocks in reading order (SPEC-003 AC-003-05).
//!
//! Horizontal text: boxes on the same visual row are joined left → right unless they are
//! ≥ 1.5 line heights apart (separate cells, AC-007-10; tabs also split). Segments that
//! are close vertically (gap ≤ 0.8 × line height) and aligned on the left edge, centre or
//! right edge (within one line height, AC-007-09) merge into one block — except cells of
//! a table layout (AC-007-11), which stay separate. Blocks are ordered top → bottom,
//! left → right.
//!
//! Vertical Japanese text (every box much taller than wide): columns are read right → left
//! and neighbouring columns (gap ≤ 0.8 × column width, tops aligned) form one block.

use super::normalize::is_cjk;
use super::{Rect, TextBlock};

/// Max vertical gap between two lines of one block, as a fraction of the line height.
pub const LINE_GAP_RATIO: f32 = 0.8;
/// Max difference between left edges (or tops for vertical text), in line heights.
pub const ALIGN_TOLERANCE: f32 = 1.0;

fn top(r: &Rect) -> i64 {
    i64::from(r.y)
}
fn bottom(r: &Rect) -> i64 {
    i64::from(r.y) + i64::from(r.height)
}
fn left(r: &Rect) -> i64 {
    i64::from(r.x)
}
fn right(r: &Rect) -> i64 {
    i64::from(r.x) + i64::from(r.width)
}

fn union(a: &Rect, b: &Rect) -> Rect {
    let x = left(a).min(left(b));
    let y = top(a).min(top(b));
    let r = right(a).max(right(b));
    let btm = bottom(a).max(bottom(b));
    Rect {
        x: i32::try_from(x).unwrap_or(i32::MAX),
        y: i32::try_from(y).unwrap_or(i32::MAX),
        width: u32::try_from(r - x).unwrap_or(0),
        height: u32::try_from(btm - y).unwrap_or(0),
    }
}

/// Joins `parts` into one block: texts separated by a space (normalization later drops
/// spaces between CJK characters), bbox = union, confidence weighted by text length.
fn join(parts: &[TextBlock]) -> Option<TextBlock> {
    join_with(parts, ' ')
}

/// Like [`join`] with a custom separator; blocks use `'\n'` so each OCR line stays a
/// line in the original text (AC-040-30, AC-005-18).
fn join_with(parts: &[TextBlock], sep: char) -> Option<TextBlock> {
    let first = parts.first()?;
    let mut bbox = first.bbox;
    let mut weight = 0.0f32;
    let mut conf = 0.0f32;
    let mut text = String::new();
    for p in parts {
        bbox = union(&bbox, &p.bbox);
        let n = p.text.chars().count().max(1) as f32;
        weight += n;
        conf += p.confidence * n;
        if !text.is_empty() {
            text.push(sep);
        }
        text.push_str(p.text.trim());
    }
    Some(TextBlock {
        text,
        bbox,
        confidence: if weight > 0.0 { conf / weight } else { 0.0 },
        lang: first.lang,
    })
}

fn is_vertical(b: &TextBlock) -> bool {
    let chars = b.text.chars().filter(|c| !c.is_whitespace()).count();
    chars >= 2
        && u64::from(b.bbox.height) >= 2 * u64::from(b.bbox.width)
        && b.text.chars().filter(|c| !c.is_whitespace()).all(is_cjk)
}

/// Merges raw OCR boxes (lines or words) into reading-order blocks.
pub fn merge_blocks(raw: Vec<TextBlock>) -> Vec<TextBlock> {
    let boxes: Vec<TextBlock> = raw
        .into_iter()
        .filter(|b| !b.text.trim().is_empty())
        .collect();
    if boxes.is_empty() {
        return Vec::new();
    }
    let vertical = boxes.iter().filter(|b| is_vertical(b)).count() * 2 > boxes.len();
    if vertical {
        merge_vertical(boxes)
    } else {
        merge_horizontal(boxes)
    }
}

/// Two boxes of one row further apart than this (in line heights) are separate cells
/// (AC-007-10); closer boxes are words of one line.
pub const CELL_GAP_RATIO: f64 = 1.5;
/// Table cells are short: median cell length at most this many characters (AC-007-11).
pub const MAX_CELL_CHARS: usize = 24;

/// Splits a box whose text contains tabs into one box per cell, sharing the width in
/// proportion to the character count (AC-007-10).
fn split_tabs(b: TextBlock) -> Vec<TextBlock> {
    if !b.text.contains('\t') {
        return vec![b];
    }
    let total = b.text.chars().count().max(1) as f64;
    let w = f64::from(b.bbox.width);
    let mut out = Vec::new();
    let mut start = 0usize;
    for part in b.text.split('\t') {
        let len = part.chars().count();
        let lead = part.chars().take_while(|c| c.is_whitespace()).count();
        let trimmed = part.trim();
        if !trimmed.is_empty() {
            let s = (start + lead) as f64;
            let n = trimmed.chars().count() as f64;
            let x0 = f64::from(b.bbox.x) + w * s / total;
            let x1 = f64::from(b.bbox.x) + w * (s + n) / total;
            out.push(TextBlock {
                text: trimmed.to_string(),
                bbox: Rect {
                    x: x0.round() as i32,
                    y: b.bbox.y,
                    width: (x1.round() - x0.round()).max(1.0) as u32,
                    height: b.bbox.height,
                },
                confidence: b.confidence,
                lang: b.lang,
            });
        }
        start += len + 1;
    }
    out
}

/// A line segment: boxes of one visual row joined left → right.
struct Seg {
    block: TextBlock,
    row: usize,
    cell: bool,
}

/// Groups boxes into visual rows (vertical overlap ≥ 50% of the smaller height), then
/// splits each row into segments at horizontal gaps ≥ [`CELL_GAP_RATIO`] line heights.
fn segments_of(mut boxes: Vec<TextBlock>) -> Vec<Seg> {
    boxes.sort_by_key(|b| (top(&b.bbox), left(&b.bbox)));
    let mut rows: Vec<Vec<TextBlock>> = Vec::new();
    for b in boxes {
        let target = rows.iter_mut().find(|row| {
            row.iter().any(|o| {
                let overlap = bottom(&o.bbox).min(bottom(&b.bbox)) - top(&o.bbox).max(top(&b.bbox));
                let min_h = i64::from(o.bbox.height.min(b.bbox.height));
                min_h > 0 && overlap * 2 >= min_h
            })
        });
        match target {
            Some(row) => row.push(b),
            None => rows.push(vec![b]),
        }
    }
    let mut out = Vec::new();
    for (ri, mut row) in rows.into_iter().enumerate() {
        row.sort_by_key(|b| left(&b.bbox));
        let mut cur: Vec<TextBlock> = Vec::new();
        for b in row {
            if let Some(prev) = cur.last() {
                let h = f64::from(prev.bbox.height.min(b.bbox.height).max(1));
                let gap = (left(&b.bbox) - right(&prev.bbox)) as f64;
                if gap >= CELL_GAP_RATIO * h {
                    out.extend(join(&cur).map(|block| Seg {
                        block,
                        row: ri,
                        cell: false,
                    }));
                    cur.clear();
                }
            }
            cur.push(b);
        }
        out.extend(join(&cur).map(|block| Seg {
            block,
            row: ri,
            cell: false,
        }));
    }
    out
}

/// Sorts blocks top → bottom, left → right; blocks whose tops are within half a line of
/// the first block of a band are on the same visual row.
fn reading_order(blocks: &mut Vec<TextBlock>) {
    blocks.sort_by_key(|b| (top(&b.bbox), left(&b.bbox)));
    let mut band = 0usize;
    let mut band_top = i64::MIN;
    let mut keyed: Vec<(usize, i64, TextBlock)> = Vec::with_capacity(blocks.len());
    for b in blocks.drain(..) {
        let half = i64::from(b.bbox.height.max(1)) / 2;
        if keyed.is_empty() || top(&b.bbox) > band_top + half {
            if !keyed.is_empty() {
                band += 1;
            }
            band_top = top(&b.bbox);
        }
        keyed.push((band, left(&b.bbox), b));
    }
    keyed.sort_by_key(|(band, l, _)| (*band, *l));
    blocks.extend(keyed.into_iter().map(|(_, _, b)| b));
}

/// Centres within `tol` (compared on doubled coordinates).
fn centre_aligned(a: &Rect, b: &Rect, tol: f64) -> bool {
    ((left(a) + right(a)) - (left(b) + right(b))).abs() as f64 <= 2.0 * tol
}

fn edge_or_centre_aligned(a: &Rect, b: &Rect, tol: f64) -> bool {
    (left(a) - left(b)).abs() as f64 <= tol
        || (right(a) - right(b)).abs() as f64 <= tol
        || centre_aligned(a, b, tol)
}

/// Marks the segments of a table layout as cells (AC-007-11): ≥ 2 rows with ≥ 2
/// segments, ≥ 2 columns shared by ≥ 2 of those rows, short cell texts.
fn mark_table_cells(segs: &mut [Seg]) {
    let mut per_row: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (i, s) in segs.iter().enumerate() {
        per_row.entry(s.row).or_default().push(i);
    }
    let multi: Vec<usize> = per_row
        .values()
        .filter(|v| v.len() >= 2)
        .flatten()
        .copied()
        .collect();
    let multi_rows = per_row.values().filter(|v| v.len() >= 2).count();
    if multi_rows < 2 {
        return;
    }
    let mut lens: Vec<usize> = multi
        .iter()
        .map(|&i| segs[i].block.text.chars().count())
        .collect();
    lens.sort_unstable();
    if lens[lens.len() / 2] > MAX_CELL_CHARS {
        return;
    }
    // Column clusters over the segments of multi-segment rows.
    let tol_of = |a: &Rect, b: &Rect| f64::from(a.height.max(b.height));
    let mut cols: Vec<Vec<usize>> = Vec::new();
    for &i in &multi {
        let b = &segs[i].block.bbox;
        let target = cols.iter_mut().find(|c| {
            c.iter().any(|&j| {
                let o = &segs[j].block.bbox;
                segs[j].row != segs[i].row && edge_or_centre_aligned(o, b, tol_of(o, b))
            })
        });
        match target {
            Some(c) => c.push(i),
            None => cols.push(vec![i]),
        }
    }
    let shared: Vec<&Vec<usize>> = cols
        .iter()
        .filter(|c| {
            let mut rows: Vec<usize> = c.iter().map(|&i| segs[i].row).collect();
            rows.sort_unstable();
            rows.dedup();
            rows.len() >= 2
        })
        .collect();
    if shared.len() < 2 {
        return;
    }
    let (y0, y1) = multi.iter().fold((i64::MAX, i64::MIN), |(a, b), &i| {
        (
            a.min(top(&segs[i].block.bbox)),
            b.max(bottom(&segs[i].block.bbox)),
        )
    });
    let column_boxes: Vec<Rect> = shared
        .iter()
        .flat_map(|c| c.iter().map(|&i| segs[i].block.bbox))
        .collect();
    let multi_set: std::collections::HashSet<usize> = multi.iter().copied().collect();
    for (i, s) in segs.iter_mut().enumerate() {
        let b = s.block.bbox;
        let inside = top(&b) >= y0 && bottom(&b) <= y1;
        let in_column = column_boxes
            .iter()
            .any(|c| edge_or_centre_aligned(c, &b, tol_of(c, &b)));
        let short = s.block.text.chars().count() <= MAX_CELL_CHARS;
        if multi_set.contains(&i) || (inside && in_column && short) {
            s.cell = true;
        }
    }
}

fn merge_horizontal(boxes: Vec<TextBlock>) -> Vec<TextBlock> {
    let boxes: Vec<TextBlock> = boxes.into_iter().flat_map(split_tabs).collect();
    let mut segs = segments_of(boxes);
    mark_table_cells(&mut segs);
    segs.sort_by_key(|s| (top(&s.block.bbox), left(&s.block.bbox)));
    // Each block = list of segments; a segment joins the first block whose last
    // segment is close below it and aligned (left, centre or right). Table cells and
    // segments of the same row never merge vertically.
    let mut blocks: Vec<Vec<Seg>> = Vec::new();
    for seg in segs {
        let target = if seg.cell {
            None
        } else {
            blocks.iter_mut().find(|blk| {
                blk.last().is_some_and(|last| {
                    let (a, b) = (&last.block.bbox, &seg.block.bbox);
                    let h = f64::from(a.height.max(b.height));
                    let gap = (top(b) - bottom(a)) as f64;
                    !last.cell
                        && last.row != seg.row
                        && gap <= f64::from(LINE_GAP_RATIO) * h
                        && edge_or_centre_aligned(a, b, f64::from(ALIGN_TOLERANCE) * h)
                })
            })
        };
        match target {
            Some(blk) => blk.push(seg),
            None => blocks.push(vec![seg]),
        }
    }
    let mut out: Vec<TextBlock> = blocks
        .into_iter()
        .filter_map(|b| join_with(&b.into_iter().map(|s| s.block).collect::<Vec<_>>(), '\n'))
        .collect();
    reading_order(&mut out);
    out
}

fn merge_vertical(mut cols: Vec<TextBlock>) -> Vec<TextBlock> {
    // Right → left, then top → bottom.
    cols.sort_by_key(|c| (-right(&c.bbox), top(&c.bbox)));
    let mut blocks: Vec<Vec<TextBlock>> = Vec::new();
    for col in cols {
        let target = blocks.iter_mut().find(|blk| {
            blk.last().is_some_and(|last| {
                let w = f64::from(last.bbox.width.max(col.bbox.width));
                let gap = (left(&last.bbox) - right(&col.bbox)) as f64;
                let dy = (top(&col.bbox) - top(&last.bbox)).abs() as f64;
                gap <= f64::from(LINE_GAP_RATIO) * w && dy <= f64::from(ALIGN_TOLERANCE) * w
            })
        });
        match target {
            Some(blk) => blk.push(col),
            None => blocks.push(vec![col]),
        }
    }
    let mut out: Vec<TextBlock> = blocks.iter().filter_map(|b| join_with(b, '\n')).collect();
    out.sort_by_key(|b| (-right(&b.bbox), top(&b.bbox)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tb(text: &str, x: i32, y: i32, w: u32, h: u32) -> TextBlock {
        TextBlock {
            text: text.into(),
            bbox: Rect {
                x,
                y,
                width: w,
                height: h,
            },
            confidence: 0.9,
            lang: None,
        }
    }

    /// Block texts with the line breaks shown as spaces (grouping is what these tests check).
    fn texts(blocks: &[TextBlock]) -> Vec<String> {
        blocks.iter().map(|b| b.text.replace('\n', " ")).collect()
    }

    #[test]
    fn ac_040_30_lines_of_one_block_stay_separate_lines() {
        let raw = vec![
            tb("今日はとても暑いですね", 0, 0, 220, 20),
            tb("明日は雨が降るでしょう", 0, 25, 220, 20),
        ];
        let out = merge_blocks(raw);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].text,
            "今日はとても暑いですね\n明日は雨が降るでしょう"
        );
    }

    #[test]
    fn ac_003_05_close_left_aligned_lines_merge_into_one_block() {
        // Line height 20, gap 10 (≤ 0.8 × 20 = 16), same left edge.
        let raw = vec![
            tb("second line", 12, 30, 300, 20),
            tb("first line", 10, 0, 280, 20),
        ];
        let out = merge_blocks(raw);
        assert_eq!(texts(&out), vec!["first line second line"]);
        assert_eq!(
            out[0].bbox,
            Rect {
                x: 10,
                y: 0,
                width: 302,
                height: 50
            }
        );
    }

    #[test]
    fn ac_003_05_far_or_misaligned_lines_stay_separate_blocks() {
        let raw = vec![
            tb("title", 10, 0, 100, 20),
            // gap 40 > 16 → new block
            tb("body", 10, 60, 100, 20),
            // close vertically but left edge 200px away → new block
            tb("aside", 210, 85, 100, 20),
        ];
        let out = merge_blocks(raw);
        assert_eq!(texts(&out), vec!["title", "body", "aside"]);
    }

    #[test]
    fn ac_003_05_reading_order_top_to_bottom_left_to_right() {
        // Words of one row arrive shuffled; rows arrive bottom-first.
        let raw = vec![
            tb("world", 120, 2, 80, 20),
            tb("C", 300, 200, 20, 20),
            tb("Hello", 10, 0, 100, 22),
            tb("B", 10, 200, 20, 20),
        ];
        let out = merge_blocks(raw);
        assert_eq!(texts(&out), vec!["Hello world", "B", "C"]);
    }

    #[test]
    fn ac_003_05_vertical_japanese_reads_right_to_left() {
        // Three columns 30px wide, 10px apart, read right → left.
        let raw = vec![
            tb("みっつ", 10, 0, 30, 120),
            tb("ひとつ", 90, 0, 30, 120),
            tb("ふたつ", 50, 0, 30, 120),
        ];
        let out = merge_blocks(raw);
        assert_eq!(texts(&out), vec!["ひとつ ふたつ みっつ"]);
    }

    #[test]
    fn ac_003_05_empty_boxes_are_dropped() {
        assert!(merge_blocks(vec![tb("  ", 0, 0, 10, 10)]).is_empty());
    }

    #[test]
    fn ac_007_09_centred_two_line_subtitle_merges_into_one_block() {
        // Line height 30, gap 6, lengths differ (left edges 60px apart), same centre.
        let raw = vec![
            tb("今日はとても", 100, 400, 400, 30),
            tb("いい天気ですね", 160, 436, 280, 30),
        ];
        let out = merge_blocks(raw);
        assert_eq!(texts(&out), vec!["今日はとても いい天気ですね"]);
    }

    #[test]
    fn ac_007_09_left_aligned_paragraph_merges_into_one_block() {
        let raw = vec![
            tb("The quick brown fox jumps over", 20, 0, 420, 20),
            tb("the lazy dog and keeps running", 20, 26, 410, 20),
            tb("until the end.", 20, 52, 180, 20),
        ];
        let out = merge_blocks(raw);
        assert_eq!(out.len(), 1);
        assert!(out[0].text.starts_with("The quick") && out[0].text.ends_with("the end."));
    }

    #[test]
    fn ac_007_09_right_aligned_lines_merge() {
        let raw = vec![
            tb("Total", 300, 0, 100, 20),
            tb("incl. tax", 240, 24, 160, 20),
        ];
        assert_eq!(texts(&merge_blocks(raw)), vec!["Total incl. tax"]);
    }

    #[test]
    fn ac_007_10_far_apart_boxes_on_one_row_are_separate_blocks() {
        // Gap 40 ≥ 1.5 × 20 → two cells; words 8px apart stay one line.
        let raw = vec![
            tb("Unit", 260, 0, 60, 20),
            tb("Product", 10, 0, 90, 20),
            tb("name", 108, 0, 60, 20),
        ];
        assert_eq!(texts(&merge_blocks(raw)), vec!["Product name", "Unit"]);
    }

    #[test]
    fn ac_007_10_tab_separated_text_is_split_into_cells() {
        let raw = vec![tb("名前\t年齢\t住所", 0, 0, 300, 20)];
        let out = merge_blocks(raw);
        assert_eq!(texts(&out), vec!["名前", "年齢", "住所"]);
        // Widths follow the character share: 8 chars → 300px, 2 chars ≈ 75px each.
        assert_eq!(out[0].bbox.x, 0);
        assert!((out[1].bbox.x - 113).abs() <= 1, "{:?}", out[1].bbox);
        assert!(out.iter().all(|b| b.bbox.width >= 70 && b.bbox.width <= 80));
    }

    #[test]
    fn ac_007_11_three_by_three_grid_is_not_merged() {
        // Excel-like: columns at x = 10 / 200 / 390, rows 24px apart (gap 4 ≤ 16).
        let mut raw = Vec::new();
        for (r, row) in [
            ["名前", "数量", "単価"],
            ["りんご", "3", "120"],
            ["みかん", "10", "80"],
        ]
        .iter()
        .enumerate()
        {
            for (c, t) in row.iter().enumerate() {
                raw.push(tb(t, 10 + 190 * c as i32, 24 * r as i32, 60, 20));
            }
        }
        let out = merge_blocks(raw);
        assert_eq!(
            texts(&out),
            vec![
                "名前",
                "数量",
                "単価",
                "りんご",
                "3",
                "120",
                "みかん",
                "10",
                "80"
            ]
        );
    }

    #[test]
    fn ac_007_11_grid_cells_become_one_line_each_in_panel_text() {
        let raw = vec![
            tb("Name", 10, 0, 60, 20),
            tb("Qty", 200, 0, 40, 20),
            tb("Apple", 10, 24, 60, 20),
            tb("3", 200, 24, 12, 20),
        ];
        let out = crate::ocr::service::build_output(raw, Some(crate::lang::Lang::En), "mock");
        assert_eq!(out.text, "Name\nQty\nApple\n3");
    }

    #[test]
    fn ac_007_11_two_column_prose_is_not_a_table() {
        // Long lines (> 24 chars) in two columns: each column merges into a paragraph.
        let raw = vec![
            tb("Left column first line of text", 10, 0, 300, 20),
            tb("Right column first line of text", 400, 0, 300, 20),
            tb("left column second line here", 10, 24, 290, 20),
            tb("right column second line here", 400, 24, 290, 20),
        ];
        let out = merge_blocks(raw);
        assert_eq!(
            texts(&out),
            vec![
                "Left column first line of text left column second line here",
                "Right column first line of text right column second line here",
            ]
        );
    }
}
