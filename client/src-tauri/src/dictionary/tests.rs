//! SPEC-014 integration tests on the fixture pack (no network, no real model).

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::json;

use super::analyze::PosClass;
use super::explain::fake::FakeLlm;
use super::testkit::{fixture_pack, kit, kit_at};
use super::{DictError, ExplainPhase, MeaningLang};

fn no_ai() -> std::sync::Arc<FakeLlm> {
    FakeLlm::new(None, vec![])
}

fn first(k: &super::testkit::Kit, q: &str) -> String {
    k.dict
        .search(q, 20, MeaningLang::Vi)
        .unwrap()
        .hits
        .first()
        .map(|h| h.headword.clone())
        .unwrap_or_default()
}

#[test]
fn ac_014_03_kanji_kana_romaji_and_macron_find_benkyou_first() {
    let k = kit(no_ai());
    for q in [
        "勉強",
        "べんきょう",
        "benkyou",
        "benkyō",
        "ベンキョウ",
        "ｂｅｎｋｙｏｕ",
    ] {
        assert_eq!(first(&k, q), "勉強", "query {q}");
    }
    let r = k.dict.search("benkyou", 20, MeaningLang::Vi).unwrap();
    assert_eq!(r.kana.as_deref(), Some("べんきょう"));
    // Prefix: related words follow (勉強会, 勉強家…).
    let r = k.dict.search("勉強", 20, MeaningLang::Vi).unwrap();
    assert!(r.hits.iter().any(|h| h.headword == "勉強会"));
}

#[test]
fn ac_014_04_vietnamese_with_or_without_accents_common_first() {
    let k = kit(no_ai());
    for q in ["học tập", "hoc tap", "HỌC TẬP"] {
        let r = k.dict.search(q, 20, MeaningLang::Vi).unwrap();
        let words: Vec<&str> = r.hits.iter().map(|h| h.headword.as_str()).collect();
        assert!(
            words.contains(&"勉強") && words.contains(&"学習"),
            "{q}: {words:?}"
        );
        assert!(r.hits.iter().all(|h| h.gloss_lang == "vi"));
        // Common words first.
        let first_uncommon = r
            .hits
            .iter()
            .position(|h| !h.common)
            .unwrap_or(r.hits.len());
        assert!(r.hits[..first_uncommon].iter().all(|h| h.common));
        assert!(r.hits[first_uncommon..].iter().all(|h| !h.common));
    }
    // A meaning the AI wrote earlier is searchable too.
    let id = k.dict.search("毎日", 5, MeaningLang::Vi).unwrap().hits[0].id;
    k.dict
        .user
        .save_ai_word(
            id,
            "qwen3-4b",
            r#"{"meaning_vi":"hằng ngày, mỗi ngày"}"#,
            "hằng ngày, mỗi ngày",
        )
        .unwrap();
    let r = k.dict.search("hang ngay", 20, MeaningLang::Vi).unwrap();
    assert_eq!(r.hits[0].headword, "毎日");
    // SPEC-042 AC-042-10: a saved AI meaning is Vietnamese, with its own source.
    assert_eq!((r.hits[0].gloss_lang, r.hits[0].gloss_src), ("vi", "ai"));
}

#[test]
fn ac_014_05_conjugated_forms_lead_to_dictionary_form() {
    let k = kit(no_ai());
    let r = k
        .dict
        .search("勉強しています", 20, MeaningLang::Vi)
        .unwrap();
    assert_eq!(r.base_form.as_deref(), Some("勉強する"));
    assert_eq!(r.hits[0].headword, "勉強");
    let r = k.dict.search("食べた", 20, MeaningLang::Vi).unwrap();
    assert_eq!(r.base_form.as_deref(), Some("食べる"));
    assert_eq!(r.hits[0].headword, "食べる");
    // A plain dictionary form has no "Dạng gốc".
    assert_eq!(
        k.dict
            .search("食べる", 20, MeaningLang::Vi)
            .unwrap()
            .base_form,
        None
    );
}

#[test]
fn ac_014_07_no_result_flags_multi_word_text() {
    let k = kit(no_ai());
    let r = k.dict.search("zzzz", 20, MeaningLang::Vi).unwrap();
    assert!(r.hits.is_empty() && !r.multi_word);
    let r = k.dict.search("私は学生です", 20, MeaningLang::Vi).unwrap();
    assert!(r.multi_word, "a sentence suggests Phân tích câu");
}

#[test]
fn ac_014_08_entry_data_shown_without_ai() {
    let k = kit(no_ai());
    let id = k.dict.search("勉強", 1, MeaningLang::Vi).unwrap().hits[0].id;
    let e = k.dict.entry(id).unwrap();
    assert_eq!(e.headword, "勉強");
    assert_eq!(e.reading, "べんきょう");
    assert_eq!(e.hanviet, "MIỄN CƯỜNG");
    assert!(e.common);
    assert!(e.senses[0].pos.contains(&"n".to_string()));
    assert_eq!(
        e.senses[0].glosses,
        vec!["study"],
        "non-English glosses dropped at build"
    );
    assert_eq!(e.furigana[0].ruby.as_deref(), Some("べんきょう"));
    assert_eq!(k.llm.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn ac_014_12_examples_up_to_five_vi_first_with_ids() {
    let k = kit(no_ai());
    let id = k.dict.search("勉強", 1, MeaningLang::Vi).unwrap().hits[0].id;
    let e = k.dict.entry(id).unwrap();
    assert_eq!(
        e.examples.len(),
        5,
        "capped at 5 (fixture has 9 sentences with 勉強)"
    );
    assert!(e.examples.iter().all(|x| x.ja.contains("勉強")));
    // Sentences with a Vietnamese translation come first.
    let first_en = e.examples.iter().position(|x| x.vi.is_none()).unwrap_or(5);
    assert!(e.examples[..first_en].iter().all(|x| x.vi.is_some()));
    assert!(first_en > 0);
    for x in &e.examples {
        let t = x.vi.as_ref().or(x.en.as_ref()).unwrap();
        assert!(x.id > 0 && t.id > 0 && !t.text.is_empty());
        // Furigana on the kanji words.
        assert!(x.furigana.iter().flatten().any(|s| s.ruby.is_some()));
    }
}

#[test]
fn ac_014_13_kanji_details() {
    let k = kit(no_ai());
    let d = k.dict.kanji("強", MeaningLang::Vi).unwrap();
    assert_eq!(
        d.hanviet, "CƯỜNG",
        "override wins over Unihan's Nôm reading"
    );
    assert!(d.on.contains(&"キョウ".to_string()));
    assert!(d.kun.iter().any(|r| r.starts_with("つよ")), "{:?}", d.kun);
    assert!(
        d.kun
            .iter()
            .all(|r| !r.chars().any(flashtrans_jptext::is_katakana))
    );
    assert_eq!(d.strokes, Some(11));
    assert_eq!(d.grade, Some(2));
    assert_eq!(d.jlpt_old, Some(3), "KANJIDIC2 old scale, not N-levels");
    assert!(d.meanings.contains(&"strong".to_string()));
    assert!(d.radical.is_some());
    assert!(!d.words.is_empty() && d.words.len() <= 20);
    assert!(
        d.words
            .iter()
            .all(|w| w.common && w.headword.contains('強'))
    );
    assert_eq!(d.stroke_paths.len(), 11);
    // Kanji without KanjiVG data still opens.
    assert!(
        k.dict
            .kanji("飲", MeaningLang::Vi)
            .unwrap()
            .stroke_paths
            .is_empty()
    );
    assert_eq!(
        k.dict.kanji("龘", MeaningLang::Vi).unwrap_err(),
        DictError::NotFound
    );
}

#[test]
fn ac_014_16_sentence_split_furigana_hanviet_base_pos_instantly() {
    let k = kit(no_ai());
    k.dict.analyze("温め", MeaningLang::Vi).unwrap(); // load the pack first
    let t0 = Instant::now();
    let a = k
        .dict
        .analyze("毎日日本語を勉強しています。", MeaningLang::Vi)
        .unwrap();
    let ms = t0.elapsed().as_millis();
    let surfaces: Vec<&str> = a.tokens.iter().map(|t| t.surface.as_str()).collect();
    assert_eq!(
        surfaces,
        ["毎日", "日本語", "を", "勉強", "し", "て", "います", "。"]
    );
    let t = |s: &str| a.tokens.iter().find(|t| t.surface == s).unwrap();
    // Furigana on kanji words only.
    assert_eq!(t("毎日").furigana[0].ruby.as_deref(), Some("まいにち"));
    assert_eq!(t("日本語").furigana[0].ruby.as_deref(), Some("にほんご"));
    assert_eq!(t("勉強").furigana[0].ruby.as_deref(), Some("べんきょう"));
    for s in ["を", "し", "て", "います", "。"] {
        assert!(t(s).furigana.iter().all(|f| f.ruby.is_none()), "{s}");
    }
    // Hán Việt, base form, part of speech.
    assert_eq!(t("日本語").hanviet, "NHẬT BẢN NGỮ");
    assert_eq!(t("勉強").hanviet, "MIỄN CƯỜNG");
    assert_eq!(t("し").base, "する");
    assert_eq!(t("います").base, "いる");
    assert_eq!(t("毎日").pos, PosClass::Noun);
    assert_eq!(t("を").pos, PosClass::Particle);
    assert_eq!(t("し").pos, PosClass::Verb);
    assert_eq!(t("。").pos, PosClass::Symbol);
    assert_eq!(t("勉強").romaji, "benkyou");
    assert!(t("勉強").entry_id.is_some());
    // English meaning (M = en): JMdict's gloss (AC-042-35).
    let en = k
        .dict
        .analyze("毎日日本語を勉強しています。", MeaningLang::En)
        .unwrap();
    let w = en.tokens.iter().find(|x| x.surface == "勉強").unwrap();
    assert!(w.gloss.as_deref().unwrap().contains("study"));
    assert_eq!((w.gloss_lang, w.gloss_src), (Some("en"), Some("jmdict")));
    assert!(ms <= 30 || cfg!(debug_assertions), "analysis took {ms}ms");
    assert!(a.ai.is_none());
    // Conjugated verb keeps okurigana outside the ruby: 食べた → 食[た]べた.
    let a = k.dict.analyze("食べた", MeaningLang::Vi).unwrap();
    assert_eq!(a.tokens[0].surface, "食べた");
    assert_eq!(a.tokens[0].base, "食べる");
    assert_eq!(a.tokens[0].furigana[0].ruby.as_deref(), Some("た"));
    assert_eq!(a.tokens[0].hanviet, "THỰC");
}

#[test]
fn ac_014_21_analysis_capped_at_2000_chars() {
    let k = kit(no_ai());
    let a = k
        .dict
        .analyze(&"毎日".repeat(1500), MeaningLang::Vi)
        .unwrap();
    assert!(a.truncated);
    assert_eq!(a.text.chars().count(), 2000);
}

const WORD_JSON: &str = r#"{"meaning_vi": "hằng ngày, mỗi ngày", "example_ja": "毎日走ります。", "example_vi": "Tôi chạy mỗi ngày."}"#;

#[tokio::test]
async fn ac_014_10_ai_meaning_streams_is_saved_and_reopens_instantly() {
    let pieces: Vec<&str> = vec![
        r#"{"meaning_vi": "hằng "#,
        r#"ngày, mỗi ngày", "#,
        r#""example_ja": "毎日走ります。", "example_vi": "Tôi chạy mỗi ngày."}"#,
    ];
    let k = kit(FakeLlm::new(Some("qwen3-4b"), vec![pieces]));
    let id = k.dict.search("毎日", 1, MeaningLang::Vi).unwrap().hits[0].id;
    assert!(k.dict.entry(id).unwrap().ai.is_none());
    let req = k.dict.explain_word(id).await.unwrap();
    let ev = k.events.all();
    assert!(
        ev.iter()
            .any(|e| e.phase == ExplainPhase::Streaming && e.data["meaning_vi"] == "hằng ")
    );
    let done = ev.last().unwrap();
    assert_eq!(
        (done.req, &done.phase, done.target),
        (req, &ExplainPhase::Done, "word")
    );
    assert_eq!(done.data["meaning_vi"], "hằng ngày, mỗi ngày");
    // The prompt carried the JMdict data.
    let p = k.llm.payloads.lock().unwrap()[0].clone();
    let all: String = p.messages.iter().map(|m| m.content.clone()).collect();
    assert!(all.contains("毎日") && all.contains("まいにち") && all.contains("every day"));
    // Saved: the entry shows it right away and a second request does not call the model.
    assert_eq!(
        k.dict.entry(id).unwrap().ai.unwrap().meaning_vi,
        "hằng ngày, mỗi ngày"
    );
    k.dict.explain_word(id).await.unwrap();
    assert_eq!(k.llm.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        k.events.all().last().unwrap().data["meaning_vi"],
        "hằng ngày, mỗi ngày"
    );
}

#[tokio::test]
async fn ac_014_10_broken_answer_reports_error_and_saves_nothing() {
    let k = kit(FakeLlm::new(
        Some("qwen3-4b"),
        vec![vec!["không phải JSON"]],
    ));
    let id = k.dict.search("毎日", 1, MeaningLang::Vi).unwrap().hits[0].id;
    k.dict.explain_word(id).await.unwrap();
    let last = k.events.all().last().unwrap().clone();
    assert_eq!(last.phase, ExplainPhase::Error);
    assert_eq!(last.message.as_deref(), Some("AI chưa trả lời được"));
    assert!(k.dict.entry(id).unwrap().ai.is_none());
    let _ = WORD_JSON;
}

#[tokio::test]
async fn ac_014_11_no_model_no_ai_call() {
    let k = kit(no_ai());
    assert!(!k.dict.ai_status().available);
    let id = k.dict.search("毎日", 1, MeaningLang::Vi).unwrap().hits[0].id;
    k.dict.explain_word(id).await.unwrap();
    assert_eq!(k.events.all().last().unwrap().phase, ExplainPhase::Error);
    assert_eq!(k.llm.calls.load(Ordering::SeqCst), 0);
}

const SENTENCE_JSON: &str = r#"{"translation": "Ngày nào tôi cũng học tiếng Nhật.", "words": [{"i": 0, "meaning": "mỗi ngày"}, {"i": 3, "meaning": "học"}], "grammar": [{"pattern": "〜ています", "explanation": "hành động lặp lại thành thói quen"}]}"#;

#[tokio::test]
async fn ac_014_17_sentence_ai_streams_translation_words_grammar() {
    let (a, b) = SENTENCE_JSON.split_at(40);
    let k = kit(FakeLlm::new(Some("qwen3-4b"), vec![vec![a, b]]));
    let s = "毎日日本語を勉強しています。";
    k.dict.explain_sentence(s).await.unwrap();
    let ev = k.events.all();
    assert!(
        ev.iter()
            .any(|e| e.phase == ExplainPhase::Streaming && e.data["translation"].is_string())
    );
    let done = ev.last().unwrap();
    assert_eq!(done.phase, ExplainPhase::Done);
    assert_eq!(
        done.data["translation"],
        "Ngày nào tôi cũng học tiếng Nhật."
    );
    assert_eq!(done.data["words"][1], json!({"i": 3, "meaning": "học"}));
    assert_eq!(done.data["grammar"][0]["pattern"], "〜ています");
    assert_eq!(done.data["failed"], json!([]));
    // Saved: analysing the same sentence again shows it at once.
    assert_eq!(
        k.dict
            .analyze(s, MeaningLang::Vi)
            .unwrap()
            .ai
            .unwrap()
            .translation
            .as_deref(),
        Some("Ngày nào tôi cũng học tiếng Nhật.")
    );
}

#[tokio::test]
async fn ac_014_18_bad_json_marks_parts_failed_data_untouched() {
    let k = kit(FakeLlm::new(
        Some("qwen3-4b"),
        vec![vec![
            r#"{"translation": "Tôi học.", "words": "oops", "grammar": [{"pattern": 1}]}"#,
        ]],
    ));
    let s = "毎日日本語を勉強しています。";
    k.dict.explain_sentence(s).await.unwrap();
    let done = k.events.all().last().unwrap().clone();
    assert_eq!(done.phase, ExplainPhase::Done);
    assert_eq!(done.data["translation"], "Tôi học.");
    assert_eq!(done.data["failed"], json!(["words"]));
    // Data from the pack is unchanged and a partial answer is not cached.
    let a = k.dict.analyze(s, MeaningLang::Vi).unwrap();
    assert_eq!(a.tokens.len(), 8);
    assert!(a.ai.is_none());
}

#[tokio::test]
async fn translategemma_translates_but_does_not_explain() {
    let k = kit(FakeLlm::translate_only(
        "translategemma-4b-it",
        vec![vec!["Ngày nào tôi ", "cũng học."]],
    ));
    assert!(!k.dict.ai_status().explainer);
    k.dict
        .explain_sentence("毎日日本語を勉強しています。")
        .await
        .unwrap();
    let done = k.events.all().last().unwrap().clone();
    assert_eq!(done.data["translation"], "Ngày nào tôi cũng học.");
    assert_eq!(done.data["explainer_missing"], true);
    let p = k.llm.payloads.lock().unwrap()[0].clone();
    assert!(
        p.response_format.is_none(),
        "TranslateGemma uses its own template"
    );
}

#[tokio::test]
async fn ac_014_17_hy_mt_sentence_translation_asks_for_vietnamese() {
    // Hy-MT2 has no language parameters in its template: without the
    // instruction it only rewrote the Japanese sentence.
    let k = kit(FakeLlm::translate_only(
        "hy-mt2-1.8b-q4km",
        vec![vec!["Ngày nào tôi cũng học."]],
    ));
    assert!(!k.dict.ai_status().explainer);
    k.dict
        .explain_sentence("毎日日本語を勉強しています。")
        .await
        .unwrap();
    let done = k.events.all().last().unwrap().clone();
    assert_eq!(done.data["translation"], "Ngày nào tôi cũng học.");
    let p = k.llm.payloads.lock().unwrap()[0].clone();
    assert!(p.chat_template_kwargs.is_none(), "no TranslateGemma kwargs");
    let user = &p.messages.last().unwrap().content;
    assert!(user.contains("into Vietnamese"), "{user}");
    assert!(user.contains("毎日日本語を勉強しています。"), "{user}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac_014_22_new_sentence_or_leaving_cancels_running_ai() {
    let k = kit(FakeLlm::new(Some("qwen3-4b"), vec![vec![SENTENCE_JSON]]));
    k.llm.hang.store(true, Ordering::SeqCst);
    let d = k.dict.clone();
    let first = tokio::spawn(async move {
        d.explain_sentence("毎日日本語を勉強しています。").await
    });
    while k.llm.calls.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Changing the sentence cancels the first request.
    k.llm.hang.store(false, Ordering::SeqCst);
    k.dict.explain_sentence("私は学生です。").await.unwrap();
    let first_req = tokio::time::timeout(Duration::from_secs(5), first)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(k.llm.cancelled.load(Ordering::SeqCst), 1);
    // The old request ends with `cancelled` so the UI stops its caret.
    assert!(
        k.events
            .all()
            .iter()
            .any(|e| e.req == first_req && e.phase == ExplainPhase::Cancelled)
    );
    let ev = k.events.all();
    assert!(
        !ev.iter()
            .any(|e| e.req == first_req && e.phase == ExplainPhase::Done),
        "no result for the old sentence"
    );
    assert!(
        ev.iter()
            .any(|e| e.req != first_req && e.phase == ExplainPhase::Done)
    );

    // Leaving the page (dict_cancel) cancels too.
    k.llm.hang.store(true, Ordering::SeqCst);
    let d = k.dict.clone();
    let job = tokio::spawn(async move { d.explain_sentence("食べた").await });
    while k.llm.calls.load(Ordering::SeqCst) < 3 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    k.dict.cancel();
    tokio::time::timeout(Duration::from_secs(5), job)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(k.llm.cancelled.load(Ordering::SeqCst), 2);
}

#[test]
fn ac_014_24_word_jlpt_hidden_unless_verified() {
    let k = kit(no_ai());
    let id = k.dict.search("勉強", 1, MeaningLang::Vi).unwrap().hits[0].id;
    assert_eq!(k.dict.entry(id).unwrap().jlpt, None);
    // Same pack with a verified list → shown.
    let tmp = tempfile::tempdir().unwrap();
    let copy = tmp.path().join("pack");
    copy_dir(&fixture_pack(), &copy);
    let db = rusqlite::Connection::open(copy.join("dict.sqlite")).unwrap();
    db.execute("INSERT INTO jlpt_words VALUES (?1, 4)", [id])
        .unwrap();
    db.execute(
        "UPDATE meta SET value = 'false' WHERE key = 'jlpt_words_verified'",
        [],
    )
    .unwrap();
    drop(db);
    let k2 = kit_at(no_ai(), Some(copy.clone()));
    assert_eq!(
        k2.dict.entry(id).unwrap().jlpt,
        None,
        "row present but flag off"
    );
    let db = rusqlite::Connection::open(copy.join("dict.sqlite")).unwrap();
    db.execute(
        "UPDATE meta SET value = 'true' WHERE key = 'jlpt_words_verified'",
        [],
    )
    .unwrap();
    drop(db);
    let k3 = kit_at(no_ai(), Some(copy));
    assert_eq!(k3.dict.entry(id).unwrap().jlpt, Some(4));
}

#[test]
fn ac_014_25_sources_and_license_texts_from_pack() {
    let k = kit(no_ai());
    let s = k.dict.sources().unwrap();
    let names: Vec<&str> = s.iter().map(|x| x.name.as_str()).collect();
    for n in [
        "JMdict",
        "KANJIDIC2",
        "KanjiVG",
        "Unicode Unihan",
        "Tatoeba",
        "Wiktionary tiếng Việt",
        "UniDic",
        "Lindera",
    ] {
        assert!(names.contains(&n), "{n}");
    }
    for x in &s {
        let text = k.dict.license(&x.license_file).unwrap();
        assert!(text.len() > 500, "{} license text", x.name);
    }
    assert!(
        k.dict
            .license("NOTICE.txt")
            .unwrap()
            .contains("Dữ liệu đã được chuyển đổi và bổ sung bởi FlashTransAI")
    );
    assert_eq!(
        k.dict.license("../dict.sqlite").unwrap_err(),
        DictError::NotFound
    );
}

#[test]
fn ac_014_27_star_word_and_kanji() {
    let k = kit(no_ai());
    let id = k.dict.search("勉強", 1, MeaningLang::Vi).unwrap().hits[0].id;
    k.dict.star_word(id, true).unwrap();
    k.dict.star_kanji("強", true).unwrap();
    assert!(k.dict.entry(id).unwrap().starred);
    assert!(k.dict.kanji("強", MeaningLang::Vi).unwrap().starred);
    let stars = k.dict.user.stars().unwrap();
    assert_eq!(stars.len(), 2);
    assert_eq!(stars[1].meaning, "Học, học tập");
    k.dict.star_word(id, false).unwrap();
    assert!(!k.dict.entry(id).unwrap().starred);
}

#[test]
fn ac_014_28_user_data_lives_apart_from_pack_and_survives_its_removal() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = tmp.path().join("models").join("ja-dict");
    copy_dir(&fixture_pack(), &pack);
    let k = kit_at(no_ai(), Some(pack.clone()));
    let id = k.dict.search("勉強", 1, MeaningLang::Vi).unwrap().hits[0].id;
    k.dict.star_word(id, true).unwrap();
    k.dict.user.history_add("勉強").unwrap();
    let user_file = k.dict.user.path().to_path_buf();
    assert_eq!(user_file.file_name().unwrap(), "user.sqlite");
    assert_eq!(
        user_file.parent().unwrap().file_name().unwrap(),
        "dictionary"
    );
    assert!(!user_file.starts_with(&pack));
    // Deleting the pack (model store closes it first) keeps the notebook.
    k.dict.release();
    std::fs::remove_dir_all(&pack).unwrap();
    let reopened = super::user_data::UserData::open(user_file.parent().unwrap()).unwrap();
    assert_eq!(reopened.stars().unwrap().len(), 1);
    assert_eq!(reopened.history().unwrap(), vec!["勉強"]);
}

#[test]
fn ac_014_01_status_without_pack_points_to_catalog() {
    let k = kit_at(no_ai(), None);
    let s = k.dict.status();
    assert!(!s.installed);
    assert_eq!(s.pack_model_id.as_deref(), Some("ja-dict"));
    assert_eq!(s.pack_size_bytes, Some(98_000_000));
    assert_eq!(
        k.dict.search("勉強", 5, MeaningLang::Vi).unwrap_err(),
        DictError::NotInstalled
    );
    let s = kit(no_ai()).dict.status();
    assert!(s.installed);
    assert_eq!(s.meta.unwrap().license, "CC-BY-SA-4.0");
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

#[test]
fn ac_014_02_removed_pack_is_released_and_reinstall_is_picked_up() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("ja-dict");
    copy_dir(&fixture_pack(), &dir);
    let k = kit_at(no_ai(), Some(dir.clone()));
    assert!(k.dict.status().installed);
    // Model store deleted it: the open files are dropped.
    *k.locator.dir.lock().unwrap() = None;
    assert!(!k.dict.status().installed);
    k.dict.release();
    std::fs::remove_dir_all(&dir).unwrap();
    // Reinstalled into the same folder: opened again.
    copy_dir(&fixture_pack(), &dir);
    *k.locator.dir.lock().unwrap() = Some(dir);
    assert_eq!(first(&k, "勉強"), "勉強");
}

#[tokio::test]
async fn ac_014_17_long_text_sends_only_the_first_part_to_ai() {
    let k = kit(FakeLlm::new(Some("qwen3-4b"), vec![vec![SENTENCE_JSON]]));
    let long = "毎日日本語を勉強しています。".repeat(60);
    k.dict.explain_sentence(&long).await.unwrap();
    let p = k.llm.payloads.lock().unwrap()[0].clone();
    let user = &p.messages[1].content;
    let sentence = user.lines().next().unwrap();
    assert!(
        sentence.chars().count() <= super::MAX_AI_CHARS + 12,
        "{}",
        sentence.chars().count()
    );
    assert_eq!(k.events.all().last().unwrap().phase, ExplainPhase::Done);
}

// ---------------------------------------------------------------- SPEC-045

#[tokio::test]
async fn ac_045_12_nothing_explains_word_never_calls_the_model() {
    // `explain = none`: no explainer, no translation model either.
    let k = kit(no_ai());
    let id = k.dict.search("毎日", 1, MeaningLang::Vi).unwrap().hits[0].id;
    k.dict.explain_word(id).await.unwrap();
    let last = k.events.all().last().unwrap().clone();
    assert_eq!(last.phase, ExplainPhase::Error);
    assert_eq!(k.llm.calls.load(Ordering::SeqCst), 0);
    // With a translate-only model, a sentence is still translated by it.
    let k = kit(FakeLlm::translate_only(
        "hy-mt2-1.8b-q4km",
        vec![vec!["Ngày nào tôi cũng học."]],
    ));
    k.dict.explain_word(id).await.unwrap();
    assert_eq!(k.llm.calls.load(Ordering::SeqCst), 0, "no word explanation");
}

#[tokio::test]
async fn ac_045_36_translate_only_sentence_has_a_translation_and_no_schema() {
    let k = kit(FakeLlm::translate_only(
        "hy-mt2-1.8b-q4km",
        vec![vec!["Ngày nào tôi cũng học."]],
    ));
    k.dict
        .explain_sentence("毎日日本語を勉強しています。")
        .await
        .unwrap();
    let done = k.events.all().last().unwrap().clone();
    assert_eq!(done.phase, ExplainPhase::Done);
    assert_eq!(done.data["translation"], "Ngày nào tôi cũng học.");
    assert!(done.data["words"].is_null() && done.data["grammar"].is_null());
    assert_eq!(k.llm.explain_calls(), 0);
    assert!(k.llm.calls.load(Ordering::SeqCst) <= 1);
    let p = k.llm.payloads.lock().unwrap()[0].clone();
    assert!(p.response_format.is_none());
    // Nothing is saved for next time: the explanation is still missing.
    assert!(
        k.dict
            .analyze("毎日日本語を勉強しています。", MeaningLang::Vi)
            .unwrap()
            .ai
            .is_none()
    );
}

#[tokio::test]
async fn ac_045_23_needs_pause_is_reported_with_its_code() {
    let k = kit(FakeLlm::new(
        Some("qwen3-1.7b-q4km"),
        vec![vec![SENTENCE_JSON]],
    ));
    *k.llm.fail_with.lock().unwrap() = Some("explainer_needs_pause".into());
    k.dict
        .explain_sentence("毎日日本語を勉強しています。")
        .await
        .unwrap();
    let last = k.events.all().last().unwrap().clone();
    assert_eq!(last.phase, ExplainPhase::Error);
    assert_eq!(last.code.as_deref(), Some("explainer_needs_pause"));
}

#[tokio::test]
async fn ac_045_24_preempted_explanation_is_cancelled_and_not_saved() {
    let k = kit(FakeLlm::new(
        Some("qwen3-1.7b-q4km"),
        vec![vec![SENTENCE_JSON]],
    ));
    *k.llm.fail_with.lock().unwrap() = Some("preempted_by_translation".into());
    let s = "毎日日本語を勉強しています。";
    k.dict.explain_sentence(s).await.unwrap();
    let last = k.events.all().last().unwrap().clone();
    assert_eq!(last.phase, ExplainPhase::Cancelled);
    assert_eq!(last.code.as_deref(), Some("preempted_by_translation"));
    assert!(k.dict.analyze(s, MeaningLang::Vi).unwrap().ai.is_none());
    let id = k.dict.search("毎日", 1, MeaningLang::Vi).unwrap().hits[0].id;
    k.dict.explain_word(id).await.unwrap();
    assert!(k.dict.entry(id).unwrap().ai.is_none());
}

#[tokio::test(start_paused = true)]
async fn ac_045_35_looking_up_a_word_with_a_meaning_never_loads_the_explainer() {
    let k = kit(FakeLlm::new(Some("qwen3-1.7b-q4km"), vec![vec![WORD_JSON]]));
    let hit = k.dict.search("毎日", 1, MeaningLang::Vi).unwrap().hits[0].id;
    k.dict.entry(hit).unwrap();
    k.dict
        .analyze("毎日日本語を勉強しています。", MeaningLang::Vi)
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    assert_eq!(k.llm.calls.load(Ordering::SeqCst), 0);
}
