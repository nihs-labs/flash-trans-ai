//! Per-block decision: translate or keep as is (SPEC-036 §4.1).

use crate::lang::Lang;
use crate::translate::engine::KeepReason;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Keep(KeepReason),
    /// Translate from this source language.
    Translate(Lang),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub text: String,
    pub action: Action,
}

/// Classifies each block (AC-036-11/12). The block language is always detected,
/// even with a fixed source (Q2); a fixed source then wins for blocks that need
/// translating (Q3). When unsure the block is translated (Q1).
pub fn plan_blocks(blocks: &[String], fixed: Option<Lang>, target: Lang) -> Vec<Planned> {
    blocks
        .iter()
        .map(|text| {
            let action = match crate::ocr::detect_lang(text) {
                None => Action::Keep(KeepReason::NoLetters),
                Some(l) if l == target => Action::Keep(KeepReason::SameAsTarget),
                Some(l) => Action::Translate(fixed.unwrap_or(l)),
            };
            Planned {
                text: text.clone(),
                action,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::{Keep, Translate};
    use KeepReason::{NoLetters, SameAsTarget};

    fn run(target: Lang, rows: &[(&str, Action)]) {
        let texts: Vec<String> = rows.iter().map(|(t, _)| (*t).to_string()).collect();
        let got = plan_blocks(&texts, None, target);
        for (g, (t, want)) in got.iter().zip(rows) {
            assert_eq!(g.action, *want, "block {t:?} -> {target}");
        }
    }

    #[test]
    fn ac_036_11_table_for_vietnamese_target() {
        run(
            Lang::Vi,
            &[
                ("Tôi đi học", Keep(SameAsTarget)),
                ("Về nhà", Keep(SameAsTarget)),
                ("Bấm Save để lưu", Keep(SameAsTarget)),
                ("Vie\u{0323}t", Keep(SameAsTarget)),
                ("OK", Translate(Lang::En)),
                ("Xin chao", Translate(Lang::En)),
                ("Settings", Translate(Lang::En)),
                ("保存", Translate(Lang::Ja)),
                ("カタカナ OK", Translate(Lang::Ja)),
                ("2024", Keep(NoLetters)),
                ("Café", Keep(SameAsTarget)),
                ("Save (保存)", Translate(Lang::En)),
            ],
        );
    }

    #[test]
    fn ac_036_12_table_for_english_and_japanese_targets() {
        run(
            Lang::En,
            &[
                ("Settings", Keep(SameAsTarget)),
                ("Press A to continue", Keep(SameAsTarget)),
                ("Xin chào", Translate(Lang::Vi)),
                ("保存", Translate(Lang::Ja)),
            ],
        );
        run(
            Lang::Ja,
            &[
                ("保存", Keep(SameAsTarget)),
                ("今日は", Keep(SameAsTarget)),
                ("Hello", Translate(Lang::En)),
                ("Tôi", Translate(Lang::Vi)),
            ],
        );
    }

    #[test]
    fn ac_036_09_fixed_source_wins_for_blocks_that_need_translating() {
        let got = plan_blocks(&["Press A".to_string()], Some(Lang::Ja), Lang::Vi);
        assert_eq!(got[0].action, Translate(Lang::Ja));
    }

    #[test]
    fn ac_036_08_fixed_source_still_keeps_blocks_already_in_target() {
        let got = plan_blocks(
            &["Tôi chưa bao giờ nghĩ".to_string()],
            Some(Lang::En),
            Lang::Vi,
        );
        assert_eq!(got[0].action, Keep(SameAsTarget));
    }

    #[test]
    fn ac_036_10_blocks_without_letters_are_kept() {
        let texts: Vec<String> = ["12:30", "100%", "— ★ —"].map(String::from).to_vec();
        let got = plan_blocks(&texts, None, Lang::Vi);
        assert!(got.iter().all(|p| p.action == Keep(NoLetters)));
    }

    /// AC-036-22 without a clock: planning is one independent step per block
    /// (no cross-block work), so 50 blocks cost 50 single-block plans and the
    /// result does not depend on the load of the machine.
    #[test]
    fn ac_036_22_planning_50_blocks_is_per_block_and_deterministic() {
        let block: String = "Tôi chưa bao giờ nghĩ rằng điều này sẽ xảy ra. "
            .repeat(5)
            .chars()
            .take(200)
            .collect();
        let texts = vec![block.clone(); 50];
        let all = plan_blocks(&texts, None, Lang::Vi);
        let one = plan_blocks(&[block], None, Lang::Vi);
        assert_eq!(all.len(), 50);
        assert!(all.iter().all(|p| p == &one[0]));
    }

    /// The time limit of AC-036-22 is measured on release builds only: a debug
    /// build on a loaded machine says nothing about it.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "đo thời gian chỉ ở bản release")]
    fn ac_036_22_planning_50_blocks_is_fast() {
        let block: String = "Tôi chưa bao giờ nghĩ rằng điều này sẽ xảy ra. "
            .repeat(5)
            .chars()
            .take(200)
            .collect();
        let texts = vec![block; 50];
        let t0 = std::time::Instant::now();
        let got = plan_blocks(&texts, None, Lang::Vi);
        let took = t0.elapsed();
        assert_eq!(got.len(), 50);
        assert!(took.as_millis() <= 1, "took {took:?}");
    }
}
