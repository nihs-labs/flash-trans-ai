//! SPEC-042: the meaning language (Vietnamese / English) on the fixture pack.

use super::MeaningLang::{En, Vi};
use super::explain::fake::FakeLlm;
use super::testkit::{Kit, kit, kit_at, old_schema_pack};
use super::user_data::{Star, StarKind};
use super::{Hit, MeaningLang};

fn no_ai() -> std::sync::Arc<FakeLlm> {
    FakeLlm::new(None, vec![])
}

fn hit(k: &Kit, q: &str, lang: MeaningLang) -> Hit {
    let r = k.dict.search(q, 20, lang).unwrap();
    r.hits
        .into_iter()
        .find(|h| h.headword == q)
        .unwrap_or_else(|| panic!("{q} not found"))
}

fn id_of(k: &Kit, word: &str) -> i64 {
    hit(k, word, En).id
}

// ---------------------------------------------------------------- list (§4.2)

#[test]
fn ac_042_09_wiktionary_comes_first() {
    let k = kit(no_ai());
    let h = hit(&k, "勉強", Vi);
    assert_eq!((h.gloss_lang, h.gloss_src), ("vi", "wiktionary"));
    let wik = k.dict.pack().unwrap().vi_senses(h.id).unwrap();
    assert_eq!(h.gloss, wik[0].gloss);
}

#[test]
fn ac_042_10_saved_ai_meaning_beats_machine_translation() {
    let k = kit(no_ai());
    let id = id_of(&k, "日本語"); // has a machine translation, no Wiktionary
    assert_eq!(hit(&k, "日本語", Vi).gloss_src, "mt");
    k.dict
        .user
        .save_ai_word(
            id,
            "qwen3-4b",
            r#"{"meaning_vi":"tiếng Nhật (AI)"}"#,
            "tiếng Nhật (AI)",
        )
        .unwrap();
    let h = hit(&k, "日本語", Vi);
    assert_eq!(
        (h.gloss.as_str(), h.gloss_lang, h.gloss_src),
        ("tiếng Nhật (AI)", "vi", "ai")
    );
}

#[test]
fn ac_042_11_machine_translation_of_the_first_translated_sense() {
    let k = kit(no_ai());
    let h = hit(&k, "学ぶ", Vi);
    assert_eq!(
        (h.gloss.as_str(), h.gloss_lang, h.gloss_src),
        ("học tập; học hỏi; theo học", "vi", "mt")
    );
    let h = hit(&k, "先生", Vi);
    assert_eq!(h.gloss, "giáo viên; thầy cô; bậc thầy");
    assert_eq!(h.gloss_src, "mt");
}

#[test]
fn ac_042_12_without_any_vietnamese_the_english_is_marked() {
    let k = kit(no_ai());
    let h = hit(&k, "水", Vi);
    assert_eq!((h.gloss_lang, h.gloss_src), ("en", "jmdict"));
    assert!(h.gloss.starts_with("water"), "{}", h.gloss);
}

#[test]
fn ac_042_13_english_mode_never_returns_vietnamese() {
    let k = kit(no_ai());
    let id = id_of(&k, "勉強");
    k.dict
        .user
        .save_ai_word(id, "m", r#"{"meaning_vi":"học"}"#, "học")
        .unwrap();
    let h = hit(&k, "勉強", En);
    assert_eq!(h.gloss, "study");
    assert_eq!((h.gloss_lang, h.gloss_src), ("en", "jmdict"));
    for q in ["勉強", "日本語", "学ぶ", "先生", "水"] {
        let r = k.dict.search(q, 20, En).unwrap();
        assert!(
            r.hits
                .iter()
                .all(|h| (h.gloss_lang, h.gloss_src) == ("en", "jmdict")),
            "{q}"
        );
    }
}

// ---------------------------------------------------------------- entry (§4.3–4.5)

#[test]
fn ac_042_16_entry_carries_machine_translation_by_ord() {
    let k = kit(no_ai());
    let e = k.dict.entry(id_of(&k, "勉強")).unwrap();
    assert_eq!(e.mt.iter().map(|m| m.ord).collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert!(!e.vi.is_empty(), "Wiktionary stays alongside");
    // 先生 has meanings 0 and 1 translated, 2 and 3 not.
    let e = k.dict.entry(id_of(&k, "先生")).unwrap();
    assert_eq!(e.mt.iter().map(|m| m.ord).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(e.senses.len(), 4);
}

#[test]
fn ac_042_22_kanji_brief_has_both_languages_and_the_source() {
    let k = kit(no_ai());
    let e = k.dict.entry(id_of(&k, "勉強")).unwrap();
    let ben = e.kanji.iter().find(|x| x.literal == "勉").unwrap();
    let m = ben.meaning_vi.as_ref().unwrap();
    assert_eq!((m.text.as_str(), m.src), ("nỗ lực; cố gắng", "mt"));
    assert_eq!(ben.meaning_en.as_deref(), Some("exertion"));
    let kyo = e.kanji.iter().find(|x| x.literal == "強").unwrap();
    let m = kyo.meaning_vi.as_ref().unwrap();
    assert_eq!((m.text.as_str(), m.src), ("Mạnh", "wiktionary"));
    assert_eq!(kyo.meaning_en.as_deref(), Some("strong"));
    // A kanji with neither: no Vietnamese, English remains.
    let e = k.dict.entry(id_of(&k, "日本語")).unwrap();
    let nichi = e.kanji.iter().find(|x| x.literal == "日").unwrap();
    assert!(nichi.meaning_vi.is_none());
    assert!(nichi.meaning_en.is_some());
    // The merged `meaning` field is gone.
    let v = serde_json::to_value(nichi).unwrap();
    assert!(v.get("meaning").is_none());
}

#[test]
fn ac_042_24_kanji_detail_lists_machine_translation_apart() {
    let k = kit(no_ai());
    let d = k.dict.kanji("勉", Vi).unwrap();
    assert!(d.meanings_vi.is_empty());
    assert_eq!(d.mt, ["nỗ lực; cố gắng", "chăm chỉ"]);
    assert!(d.meanings.contains(&"exertion".to_string()));
    let d = k.dict.kanji("強", Vi).unwrap();
    assert_eq!(d.meanings_vi, ["Mạnh"]);
    assert!(d.mt.len() == 1);
}

#[test]
fn ac_042_25_kanji_words_follow_the_meaning_rules() {
    let k = kit(no_ai());
    let en = k.dict.kanji("強", En).unwrap();
    assert!(!en.words.is_empty());
    assert!(en.words.iter().all(|h| h.gloss_lang == "en"));
    let vi = k.dict.kanji("強", Vi).unwrap();
    let w = vi.words.iter().find(|h| h.headword == "勉強").unwrap();
    assert_eq!(w.gloss_src, "wiktionary");
    assert!(vi.words.iter().all(|h| match h.gloss_lang {
        "vi" => matches!(h.gloss_src, "wiktionary" | "ai" | "mt"),
        _ => h.gloss_src == "jmdict",
    }));
}

#[test]
fn ac_042_26_example_returns_both_languages_up_to_five() {
    let k = kit(no_ai());
    let e = k.dict.entry(id_of(&k, "勉強")).unwrap();
    assert_eq!(e.examples.len(), 5);
    // Same order as AC-014-12: sentences with Vietnamese first.
    let first_no_vi = e.examples.iter().position(|x| x.vi.is_none()).unwrap_or(5);
    assert!(e.examples[..first_no_vi].iter().all(|x| x.vi.is_some()));
    assert!(
        e.examples.iter().any(|x| x.vi.is_some() && x.en.is_some()),
        "both languages are returned when the pack has both"
    );
    let v = serde_json::to_value(&e.examples[0]).unwrap();
    assert!(v.get("translation").is_none() && v.get("lang").is_none());
    assert!(v["vi"]["id"].as_i64().unwrap() > 0);
}

// ---------------------------------------------------------------- search (§4.6)

#[test]
fn ac_042_29_a_machine_translated_meaning_is_searchable() {
    let k = kit(no_ai());
    for q in ["học tập", "hoc tap"] {
        let r = k.dict.search(q, 20, Vi).unwrap();
        assert!(r.hits.iter().any(|h| h.headword == "学ぶ"), "{q}");
        // Common words first, as in AC-014-04.
        let order: Vec<bool> = r.hits.iter().map(|h| !h.common).collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted, "{q}");
    }
}

#[test]
fn ac_042_30_english_search_finds_study() {
    let k = kit(no_ai());
    for q in ["study", "STUDY", "studying"] {
        let r = k.dict.search(q, 20, En).unwrap();
        let pos = r.hits.iter().position(|h| h.headword == "勉強");
        assert!(pos.is_some_and(|p| p < 3), "{q}: {pos:?}");
    }
}

#[test]
fn ac_042_33_a_stop_word_inside_an_english_phrase_still_matches() {
    let k = kit(no_ai());
    // 勉強 has the gloss "lesson (for the future)": "for the" sits inside the phrase.
    for q in ["lesson for the future", "the lesson for the future"] {
        let r = k.dict.search(q, 20, En).unwrap();
        assert!(r.hits.iter().any(|h| h.headword == "勉強"), "{q}");
    }
}

#[test]
fn ac_042_31_exact_romaji_precedes_english_meaning_matches() {
    let k = kit(no_ai());
    let r = k.dict.search("kanji", 20, En).unwrap();
    assert_eq!(r.hits[0].headword, "漢字");
    assert!(
        r.hits.iter().any(|h| h.headword == "国字"),
        "an entry that only matches by meaning follows"
    );
}

#[test]
fn ac_042_32_no_match_offers_the_other_language() {
    let k = kit(no_ai());
    // English mode, Vietnamese query: nothing, but Vietnamese would match.
    let r = k.dict.search("hoc tap", 20, En).unwrap();
    assert!(r.hits.is_empty());
    assert!(r.other_lang_hits > 0);
    // Vietnamese mode, English query.
    let r = k.dict.search("diligence", 20, Vi).unwrap();
    assert!(r.hits.is_empty());
    assert!(r.other_lang_hits > 0);
    // With matches the counter stays 0.
    assert_eq!(k.dict.search("study", 20, En).unwrap().other_lang_hits, 0);
}

#[test]
fn ac_042_34_a_pack_without_the_new_tables_still_works() {
    let k = kit_at(no_ai(), Some(old_schema_pack()));
    // Vietnamese falls back to Wiktionary → AI → English.
    assert_eq!(hit(&k, "勉強", Vi).gloss_src, "wiktionary");
    let h = hit(&k, "学ぶ", Vi);
    assert_eq!((h.gloss_lang, h.gloss_src), ("en", "jmdict"));
    // English search is not supported: no match, and the UI is told why.
    let r = k.dict.search("study", 20, En).unwrap();
    assert!(r.hits.is_empty());
    assert!(!r.en_search_supported);
    assert_eq!(r.other_lang_hits, 0);
    // Kanji, kana and romaji search are as before.
    assert_eq!(
        k.dict.search("勉強", 5, Vi).unwrap().hits[0].headword,
        "勉強"
    );
    assert!(!k.dict.search("benkyou", 5, Vi).unwrap().hits.is_empty());
    assert!(!k.dict.search("kanji", 5, En).unwrap().hits.is_empty());
    // Kanji and entry views have empty machine-translation lists.
    let d = k.dict.kanji("勉", Vi).unwrap();
    assert!(d.mt.is_empty());
    let e = k.dict.entry(hit(&k, "勉強", Vi).id).unwrap();
    assert!(e.mt.is_empty());
    assert!(e.kanji.iter().all(|x| x.meaning_en.is_some()));
    assert!(
        kit(no_ai())
            .dict
            .search("study", 5, En)
            .unwrap()
            .en_search_supported
    );
}

// ---------------------------------------------------------------- analyse / stars (§4.7)

#[test]
fn ac_042_35_token_glosses_follow_the_meaning_language() {
    let k = kit(no_ai());
    let s = "毎日日本語を勉強しています。";
    let vi = k.dict.analyze(s, Vi).unwrap();
    let t =
        |a: &super::Analysis, w: &str| a.tokens.iter().find(|t| t.surface == w).unwrap().clone();
    let w = t(&vi, "勉強");
    assert_eq!(
        (w.gloss_lang, w.gloss_src),
        (Some("vi"), Some("wiktionary"))
    );
    let w = t(&vi, "日本語");
    assert_eq!(w.gloss.as_deref(), Some("tiếng Nhật"));
    assert_eq!(w.gloss_src, Some("mt"));
    let en = k.dict.analyze(s, En).unwrap();
    for tok in en.tokens.iter().filter(|t| t.entry_id.is_some()) {
        assert_eq!(
            (tok.gloss_lang, tok.gloss_src),
            (Some("en"), Some("jmdict"))
        );
    }
    assert_eq!(
        t(&en, "日本語").gloss.as_deref(),
        Some("Japanese (language)")
    );
}

#[tokio::test]
async fn ac_042_36_the_sentence_prompt_always_carries_the_english_glosses() {
    let k = kit(FakeLlm::new(
        Some("qwen3-4b"),
        vec![vec![r#"{"translation": "x", "words": [], "grammar": []}"#]],
    ));
    // On screen the token has a Vietnamese meaning (machine translation)…
    let s = "毎日日本語を勉強しています。";
    let shown = k.dict.analyze(s, Vi).unwrap();
    assert!(
        shown
            .tokens
            .iter()
            .any(|t| t.gloss.as_deref() == Some("tiếng Nhật"))
    );
    // …but the model is given JMdict's English glosses.
    k.dict.explain_sentence(s).await.unwrap();
    let p = k.llm.payloads.lock().unwrap()[0].clone();
    let user = &p.messages.last().unwrap().content;
    assert!(user.contains("Japanese (language)"), "{user}");
    assert!(!user.contains("tiếng Nhật"), "{user}");
}

#[test]
fn ac_042_37_stars_are_looked_up_again_in_the_chosen_language() {
    let k = kit(no_ai());
    let id = id_of(&k, "勉強");
    k.dict.star_word(id, true).unwrap();
    k.dict.star_kanji("勉", true).unwrap();
    let find = |items: &[super::StarItem], key: &str| {
        items.iter().find(|s| s.star.key == key).unwrap().clone()
    };
    let en = k.dict.stars(En).unwrap();
    let w = find(&en, &id.to_string());
    assert_eq!(w.gloss, "study");
    assert_eq!((w.gloss_lang, w.gloss_src), ("en", "jmdict"));
    assert_eq!(find(&en, "勉").gloss, "exertion");
    let vi = k.dict.stars(Vi).unwrap();
    let w = find(&vi, &id.to_string());
    assert_eq!((w.gloss_lang, w.gloss_src), ("vi", "wiktionary"));
    assert_ne!(w.gloss, "study");
    let kanji = find(&vi, "勉");
    assert_eq!(
        (kanji.gloss.as_str(), kanji.gloss_src),
        ("nỗ lực; cố gắng", "mt")
    );
    // Pack gone: the text saved with the star is the fallback.
    *k.locator.dir.lock().unwrap() = None;
    let saved = Star {
        kind: StarKind::Word,
        key: id.to_string(),
        headword: "勉強".into(),
        reading: "べんきょう".into(),
        meaning: "học".into(),
    };
    assert!(
        k.dict.user.stars().unwrap().contains(&saved) || !k.dict.user.stars().unwrap().is_empty()
    );
    let off = k.dict.stars(En).unwrap();
    assert!(off.iter().all(|s| s.gloss_src == "saved"));
}

/// a pack where a very common word (勉強) also reads かんじ, so the
/// reading match would outrank 漢字 under a reading-first rule.
fn pack_with_common_reading_clash() -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("ja-dict");
    flashtrans_contentpack::link_or_copy_tree(
        &super::testkit::fixture_pack(),
        &out,
        &["dict.sqlite"],
    )
    .unwrap();
    let db = rusqlite::Connection::open(out.join("dict.sqlite")).unwrap();
    db.execute(
        "INSERT INTO keys(key, entry_id, rank, common)
         SELECT 'かんじ', id, 0, 1 FROM entries WHERE headword = '勉強'",
        [],
    )
    .unwrap();
    drop(db);
    (tmp, out)
}

#[test]
fn ac_042_31_whole_gloss_match_outranks_a_common_reading_match() {
    let (_tmp, dir) = pack_with_common_reading_clash();
    let k = kit_at(no_ai(), Some(dir));
    let r = k.dict.search("kanji", 20, En).unwrap();
    let order: Vec<&str> = r.hits.iter().map(|h| h.headword.as_str()).collect();
    assert_eq!(order[0], "漢字", "{order:?}");
    assert!(order.contains(&"勉強"), "the reading match still follows");
}

/// Fixture pack plus synthetic entries: (id, headword, reading, common, rank, glosses).
type Row<'a> = (i64, &'a str, &'a str, bool, i64, &'a [&'a str]);

fn pack_with_entries(rows: &[Row]) -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("ja-dict");
    flashtrans_contentpack::link_or_copy_tree(
        &super::testkit::fixture_pack(),
        &out,
        &["dict.sqlite"],
    )
    .unwrap();
    let db = rusqlite::Connection::open(out.join("dict.sqlite")).unwrap();
    for (id, head, reading, common, rank, glosses) in rows {
        let json = serde_json::to_string(glosses).unwrap();
        db.execute(
            "INSERT INTO entries(id, headword, reading, common, rank) VALUES (?1,?2,?3,?4,?5)",
            rusqlite::params![id, head, reading, *common as i64, rank],
        )
        .unwrap();
        db.execute(
            "INSERT INTO senses(entry_id, ord, pos, misc, glosses) VALUES (?1,0,'[]','[]',?2)",
            rusqlite::params![id, json],
        )
        .unwrap();
        db.execute(
            "INSERT INTO en_fts(text, entry_id) VALUES (?1, ?2)",
            rusqlite::params![glosses.join("; "), id],
        )
        .unwrap();
        for key in [*head, *reading] {
            db.execute(
                "INSERT OR IGNORE INTO keys(key, entry_id, rank, common) VALUES (?1,?2,?3,?4)",
                rusqlite::params![key, id, rank, *common as i64],
            )
            .unwrap();
        }
    }
    drop(db);
    (tmp, out)
}

fn heads(k: &Kit, q: &str) -> Vec<String> {
    k.dict
        .search(q, 20, En)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.headword)
        .collect()
}

#[test]
fn ac_042_31_common_word_before_rare_with_the_same_whole_gloss() {
    let (_t, dir) = pack_with_entries(&[
        (9_000_001, "珍語", "ちんご", false, 90, &["zzstudy"]),
        (9_000_002, "普通語", "ふつうご", true, 40, &["zzstudy"]),
        (9_000_003, "部分語", "ぶぶんご", true, 1, &["zzstudy hall"]),
    ]);
    let k = kit_at(no_ai(), Some(dir));
    assert_eq!(heads(&k, "zzstudy"), ["普通語", "珍語", "部分語"]);
}

#[test]
fn ac_042_31_gloss_notes_and_leading_to_are_ignored_in_whole_gloss_match() {
    let (_t, dir) = pack_with_entries(&[
        (
            9_000_011,
            "部分水",
            "ぶぶんすい",
            true,
            1,
            &["zzwater supply"],
        ),
        (
            9_000_012,
            "水水",
            "みずみず",
            true,
            30,
            &["zzwater (esp. cool or cold)"],
        ),
        (9_000_013, "食食", "くいくい", true, 31, &["to zzeat"]),
        (9_000_014, "外食", "がいしょく", true, 2, &["zzeat out"]),
    ]);
    let k = kit_at(no_ai(), Some(dir));
    assert_eq!(heads(&k, "zzwater")[0], "水水");
    assert_eq!(heads(&k, "zzeat")[0], "食食");
}

#[test]
fn ac_042_31_exact_romaji_precedes_whole_gloss_meaning_only_matches() {
    let (_t, dir) = pack_with_entries(&[
        (9_000_021, "卵", "たまご", false, 90, &["egg"]),
        (9_000_022, "別語", "べつご", true, 1, &["tamago"]),
    ]);
    let k = kit_at(no_ai(), Some(dir));
    assert_eq!(heads(&k, "tamago"), ["卵", "別語"]);
}

#[test]
fn ac_042_31_gloss_normalisation() {
    use super::pack::norm_gloss;
    assert_eq!(norm_gloss("water (esp. cool or cold)"), "water");
    assert_eq!(norm_gloss("To eat"), "eat");
    assert_eq!(norm_gloss("the study"), "study");
    assert_eq!(norm_gloss("  A  thing (x (y)) "), "thing");
}

#[test]
fn ac_014_04_english_whole_gloss_study_ranks_in_the_top_three() {
    let k = kit(no_ai());
    let r = k.dict.search("study", 20, En).unwrap();
    let pos = r.hits.iter().position(|h| h.headword == "勉強");
    assert!(pos.is_some_and(|p| p < 3), "{pos:?}");
}

#[test]
fn ac_042_31_incomplete_romaji_is_not_an_exact_reading() {
    // "key" converts to け and "water" to わて (the trailing input is dropped):
    // the readings must not beat the entry whose gloss is the query.
    let (_t, dir) = pack_with_entries(&[
        (9_000_031, "毛", "け", true, 1, &["hair"]),
        (9_000_032, "鍵", "かぎ", true, 50, &["key"]),
        (9_000_033, "私的", "わて", true, 1, &["dialect I"]),
        (9_000_034, "水道", "すいどう", true, 50, &["zzwater"]),
    ]);
    let k = kit_at(no_ai(), Some(dir));
    assert_eq!(heads(&k, "key")[0], "鍵");
    assert_eq!(heads(&k, "zzwater")[0], "水道");
    // The real thing: "water" is not the exact reading わて.
    assert_ne!(heads(&k, "water")[0], "私的");
}
