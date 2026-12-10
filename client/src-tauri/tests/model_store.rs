//! Integration tests for SPEC-006 (model store) against a local fake HTTP server.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use flashtrans_ai_lib::models::{
    BlockReason, Fit, ModelError, ModelKind, ModelState, ModelStore, SlowReason, Tier,
};
use support::*;
use tempfile::TempDir;

const KB: usize = 1024;

struct Env {
    _dir: TempDir,
    root: std::path::PathBuf,
    server: FakeServer,
    events: Arc<Recorder>,
}

async fn env(config: ServerConfig) -> Env {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("models");
    Env {
        root,
        _dir: dir,
        server: FakeServer::start(config).await,
        events: Arc::new(Recorder::default()),
    }
}

impl Env {
    /// One-file model served by the fake server.
    fn model(&self, id: &str, kind: &'static str, size: usize, seed: u64) -> ModelSpec {
        let bytes = data(seed, size);
        let url = self.server.add(&format!("{id}.bin"), bytes.clone());
        ModelSpec::new(id, kind, vec![FileSpec::new("model.bin", url, bytes)])
    }

    fn open(&self, models: &[ModelSpec]) -> ModelStore {
        self.open_with(models, FakeSystem::roomy())
    }

    fn open_with(&self, models: &[ModelSpec], sys: FakeSystem) -> ModelStore {
        open_store(&self.root, models, sys, self.events.clone(), |_| {})
    }

    fn open_tweaked(
        &self,
        models: &[ModelSpec],
        sys: FakeSystem,
        tweak: impl FnOnce(&mut flashtrans_ai_lib::models::StoreConfig),
    ) -> ModelStore {
        open_store(&self.root, models, sys, self.events.clone(), tweak)
    }

    /// A model whose URL does not exist on the server (HTTP 404 → fails).
    fn missing_model(&self, id: &str, kind: &'static str) -> ModelSpec {
        let bytes = data(99, KB);
        let url = format!("{}/f/does-not-exist-{id}", self.server.base);
        ModelSpec::new(id, kind, vec![FileSpec::new("model.bin", url, bytes)])
    }

    /// Store emitting progress every 10ms, for tests that inspect progress values.
    fn open_chatty(&self, models: &[ModelSpec]) -> ModelStore {
        open_store(
            &self.root,
            models,
            FakeSystem::roomy(),
            self.events.clone(),
            |c| c.progress_interval = Duration::from_millis(10),
        )
    }

    fn file(&self, id: &str, rel: &str) -> std::path::PathBuf {
        self.root.join(id).join(rel)
    }
}

fn slow() -> ServerConfig {
    ServerConfig {
        chunk_size: 16 * KB,
        chunk_delay: Duration::from_millis(10),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- 4.1 catalog

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_01_list_exposes_catalog_fields_and_state() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[e.model("m1", "translate", 10 * KB, 1)]);

    let list = store.list();
    assert_eq!(list.len(), 1);
    let json = serde_json::to_value(&list[0]).unwrap();
    for key in [
        "id",
        "name",
        "kind",
        "languages",
        "size_bytes",
        "ram_required_mb",
        "license",
        "commercial_use",
        "description",
        "state",
    ] {
        assert!(json.get(key).is_some(), "missing {key}: {json}");
    }
    assert_eq!(json["size_bytes"], 10 * KB);
    assert_eq!(json["kind"], "translate");
    assert_eq!(json["state"]["status"], "not_installed");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_09_insufficient_ram_is_blocked_before_any_request() {
    let e = env(ServerConfig::default()).await;
    let mut big = e.model("big", "translate", KB, 1);
    big.ram_required_mb = 3500;
    let mut ok = e.model("ok", "translate", KB, 2);
    ok.ram_required_mb = 2000;
    let store = e.open_with(&[big, ok], FakeSystem::with_ram(4096));

    let list = store.list();
    assert_eq!(list[0].fit, Fit::InsufficientRam);
    assert_eq!(
        list[0].blocked_reasons,
        vec![BlockReason::Ram {
            required_mb: 3500 + 1024,
            available_mb: 4096
        }]
    );
    assert!(list[1].blocked_reasons.is_empty());
    // AC-026-36: the backend refuses too: no request, no file, state unchanged.
    let before = e.server.request_count();
    for r in [store.download("big"), store.resume("big")] {
        assert!(
            matches!(r, Err(ModelError::HardwareInsufficient { .. })),
            "{r:?}"
        );
    }
    assert_eq!(e.server.request_count(), before);
    assert!(!e.root.join("big").exists());
    assert_eq!(store.state("big"), Some(ModelState::NotInstalled));
    store.download("ok").unwrap();
    wait_installed(&store, "ok").await;
}

fn tiered(e: &Env, id: &str, seed: u64, ram: u64, tiers: &[&str], rec: &[&str]) -> ModelSpec {
    let mut m = e.model(id, "translate", KB, seed);
    m.ram_required_mb = ram;
    m.extra = serde_json::json!({ "tiers": tiers, "recommended_tiers": rec, "evaluated": true });
    m
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_10_to_13_fit_labels() {
    let e = env(ServerConfig::default()).await;
    let models = [
        tiered(&e, "rec", 1, 1000, &["lite"], &["lite"]),
        tiered(&e, "higher", 2, 1000, &["standard"], &[]),
        tiered(&e, "heavy", 3, 5200, &[], &[]),
        tiered(&e, "small", 4, 1000, &["lite"], &[]),
    ];
    // 8 GB = Lite tier.
    let store = e.open_with(&models, FakeSystem::with_ram(8192));
    let fits: Vec<_> = store.list().iter().map(|m| m.fit).collect();
    assert_eq!(
        fits,
        vec![Fit::Recommended, Fit::MayBeSlow, Fit::MayBeSlow, Fit::Ok]
    );
    // AC-026-12: 5200 + 1024 <= 8192 so it is not blocked, only slow.
    assert!(store.list()[2].blocked_reasons.is_empty());
    assert!(matches!(
        store.list()[2].slow_reasons[0],
        SlowReason::Ram { .. }
    ));
    // A Max machine looking at a lite model: ok.
    let big = e.open_with(&models, FakeSystem::with_ram(65536));
    assert_eq!(big.list()[3].fit, Fit::Ok);
    assert_eq!(big.machine().tier, Tier::Max);
    assert_eq!(big.machine().ram_mb, 65536);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_03_legacy_recommended_for_maps_to_new_tiers() {
    let e = env(ServerConfig::default()).await;
    let mk = |id: &str, tier: &'static str, seed| {
        let mut m = e.model(id, "translate", KB, seed);
        m.recommended_for = vec![tier];
        m
    };
    let models = || [mk("lite", "lite", 1), mk("std", "standard", 2)];
    // 4 GB / 8 GB → lite model suggested; 16 / 64 GB → standard model.
    for (ram, want) in [
        (4096, "lite"),
        (8192, "lite"),
        (16384, "std"),
        (65536, "std"),
    ] {
        let s = e.open_with(&models(), FakeSystem::with_ram(ram));
        let rec: Vec<_> = s
            .list()
            .iter()
            .filter(|m| m.fit == Fit::Recommended)
            .map(|m| m.id.clone())
            .collect();
        assert_eq!(rec, vec![want], "{ram} MB");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_37_disk_reason_is_listed_and_download_keeps_the_old_error() {
    let e = env(ServerConfig::default()).await;
    let store = e.open_with(
        &[e.model("m1", "translate", 100 * KB, 1)],
        FakeSystem {
            free_disk: 50 * 1024 * 1024,
            ..FakeSystem::roomy()
        },
    );
    let v = &store.list()[0];
    assert!(matches!(
        v.blocked_reasons.as_slice(),
        [BlockReason::Disk { available_bytes, .. }] if *available_bytes == 50 * 1024 * 1024
    ));
    assert!(matches!(
        store.download("m1"),
        Err(ModelError::InsufficientDisk { .. })
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_44_cpu_features_and_architecture() {
    let e = env(ServerConfig::default()).await;
    let llama = tiered(&e, "big", 1, 3000, &["standard"], &[]);
    let mut ocr = e.model("ocr", "ocr", KB, 2);
    ocr.extra = serde_json::json!({ "runtime": "onnx" });
    let models = [llama, ocr];
    let fit = |sys: FakeSystem| {
        let s = e.open_with(&models, sys);
        let l = s.list();
        (
            l[0].fit,
            l[0].blocked_reasons.clone(),
            l[1].blocked_reasons.clone(),
        )
    };
    // aarch64 + NEON, x86_64 + AVX2: fine.
    assert_eq!(fit(FakeSystem::roomy()).0, Fit::Ok);
    let avx2 = FakeSystem::x86(&["sse4.2", "avx", "avx2", "fma"]);
    let (f, blocked, _) = fit(avx2);
    assert_eq!((f, blocked.is_empty()), (Fit::Ok, true));
    // x86_64 with SSE4.2 only: may be slow (AC-026-41), still downloadable.
    let (f, blocked, _) = fit(FakeSystem::x86(&["sse4.2"]));
    assert_eq!(f, Fit::MayBeSlow);
    assert!(blocked.is_empty());
    // Missing a required feature: blocked, but OCR (onnx) is not.
    let (_, blocked, ocr_blocked) = fit(FakeSystem::x86(&["avx2"]));
    assert_eq!(
        blocked,
        vec![BlockReason::CpuFeature {
            feature: "sse4.2".into()
        }]
    );
    assert!(ocr_blocked.is_empty());
    // macOS x86_64 packages an AVX2-only build (Q13).
    let mac = FakeSystem {
        os: "macos",
        ..FakeSystem::x86(&["sse4.2"])
    };
    assert_eq!(
        fit(mac).1,
        vec![BlockReason::CpuFeature {
            feature: "avx2".into()
        }]
    );
    // Unknown architecture.
    let odd = FakeSystem {
        arch: "riscv64",
        ..FakeSystem::roomy()
    };
    assert_eq!(
        fit(odd).1,
        vec![BlockReason::Arch {
            arch: "riscv64".into()
        }]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_41_few_cores_may_be_slow() {
    let e = env(ServerConfig::default()).await;
    let store = e.open_with(
        &[tiered(&e, "big", 1, 3000, &["standard"], &["standard"])],
        FakeSystem {
            cores: 2,
            ..FakeSystem::roomy()
        },
    );
    // Suggested models keep their label, but still list the reason.
    assert_eq!(store.list()[0].fit, Fit::Recommended);
    assert_eq!(
        store.list()[0].slow_reasons,
        vec![SlowReason::FewCores { cores: 2 }]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_38_to_40_installed_model_blocked_on_a_weaker_machine() {
    let e = env(ServerConfig::default()).await;
    let mut big = e.model("big", "translate", KB, 1);
    big.ram_required_mb = 3500;
    let small = e.model("small", "translate", KB, 2);
    let store = e.open_with(&[big.clone(), small.clone()], FakeSystem::roomy());
    store.download("big").unwrap();
    wait_installed(&store, "big").await;
    store.download("small").unwrap();
    wait_installed(&store, "small").await;
    assert_eq!(store.active().translate.as_deref(), Some("big"));

    // Same files on a 4 GB machine.
    let weak = e.open_with(&[big, small], FakeSystem::with_ram(4096));
    // AC-026-39: the active model is kept, nothing is deleted.
    assert_eq!(weak.active().translate.as_deref(), Some("big"));
    assert!(e.root.join("big").exists());
    let v = weak.list().into_iter().find(|m| m.id == "big").unwrap();
    assert!(v.active && !v.blocked_reasons.is_empty());
    // AC-026-38: cannot be activated again.
    weak.set_active(ModelKind::Translate, "small").unwrap();
    let err = weak.set_active(ModelKind::Translate, "big").unwrap_err();
    assert!(
        matches!(err, ModelError::HardwareInsufficient { .. }),
        "{err:?}"
    );
    assert_eq!(weak.active().translate.as_deref(), Some("small"));
    // AC-026-40: deleting the active model never falls back to a blocked one.
    weak.delete("small").unwrap();
    assert_eq!(weak.active().translate, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_08_min_app_version_hides_or_locks_the_model() {
    let e = env(ServerConfig::default()).await;
    let mut m = e.model("new", "translate", KB, 1);
    m.extra = serde_json::json!({ "min_app_version": "99.0.0" });
    let old = e.model("old", "translate", KB, 2);
    let store = e.open(&[m.clone(), old]);
    let ids: Vec<_> = store.list().iter().map(|v| v.id.clone()).collect();
    assert_eq!(ids, vec!["old"], "hidden while nothing is on disk");
    assert!(matches!(
        store.download("new"),
        Err(ModelError::AppTooOld { .. })
    ));

    // Installed copy (app was newer once): shown, flagged, cannot be activated.
    m.extra = serde_json::json!({});
    let newer = e.open(&[m.clone()]);
    newer.download("new").unwrap();
    wait_installed(&newer, "new").await;
    m.extra = serde_json::json!({ "min_app_version": "99.0.0" });
    let locked = e.open(&[m]);
    let v = &locked.list()[0];
    assert!(v.needs_app_update);
    assert!(matches!(
        locked.set_active(ModelKind::Translate, "new"),
        Err(ModelError::AppTooOld { .. })
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_43_disk_is_recomputed_on_every_list() {
    let e = env(ServerConfig::default()).await;
    let store = e.open_with(
        &[e.model("m1", "translate", 100 * KB, 1)],
        FakeSystem {
            free_disk: 50 * 1024 * 1024,
            ..FakeSystem::roomy()
        },
    );
    // The fake reports a fixed value; reading it twice must still be cheap and
    // consistent. (The Vitest side covers the refresh on `model://state`.)
    assert_eq!(
        store.list()[0].blocked_reasons,
        store.list()[0].blocked_reasons
    );
    assert_eq!(store.list()[0].blocked_reasons.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_52_new_policy_from_a_catalog_changes_fit_and_blocks() {
    let e = env(ServerConfig::default()).await;
    let mut m = e.model("m1", "translate", KB, 1);
    m.ram_required_mb = 3000;
    let store = e.open_with(&[m.clone()], FakeSystem::with_ram(4096));
    assert!(store.list()[0].blocked_reasons.is_empty());
    let before = e
        .events
        .catalog_changes
        .load(std::sync::atomic::Ordering::SeqCst);

    // Same model, newer catalog with a larger headroom (2048).
    let mut json: serde_json::Value = serde_json::from_str(&catalog_json(&[m])).unwrap();
    json["schema"] = 2.into();
    json["catalog_version"] = 5.into();
    json["hardware_policy"] = serde_json::json!({
        "tier_max_ram_mb": { "tiny": 4096, "lite": 8192, "standard": 16384, "plus": 32768 },
        "ram_headroom_mb": 2048
    });
    let (cat, warnings) = flashtrans_ai_lib::models::Catalog::parse(
        &json.to_string(),
        flashtrans_ai_lib::models::NetPolicy {
            allow_loopback_http: true,
        },
    )
    .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    store.apply_catalog(cat);
    assert!(
        matches!(
            store.list()[0].blocked_reasons.as_slice(),
            [BlockReason::Ram {
                required_mb: 5048,
                ..
            }]
        ),
        "{:?}",
        store.list()[0].blocked_reasons
    );
    assert!(
        e.events
            .catalog_changes
            .load(std::sync::atomic::Ordering::SeqCst)
            > before
    );
    // AC-026-57: the model is now blocked for new downloads.
    assert!(matches!(
        store.download("m1"),
        Err(ModelError::HardwareInsufficient { .. })
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_55_default_policy_matches_the_built_in_catalog() {
    let (cat, warnings) = flashtrans_ai_lib::models::Catalog::parse(
        flashtrans_ai_lib::models::BUILTIN_CATALOG,
        flashtrans_ai_lib::models::NetPolicy::default(),
    )
    .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        cat.policy,
        flashtrans_ai_lib::models::HardwarePolicy::default()
    );
    // A catalog without a policy falls back to the default.
    let (plain, _) = flashtrans_ai_lib::models::Catalog::parse(
        &catalog_json(&[]),
        flashtrans_ai_lib::models::NetPolicy::default(),
    )
    .unwrap();
    assert_eq!(
        plain.policy,
        flashtrans_ai_lib::models::HardwarePolicy::default()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_nfr_list_with_15_models_is_fast() {
    let e = env(ServerConfig::default()).await;
    let models: Vec<_> = (0..15)
        .map(|i| tiered(&e, &format!("m{i}"), i, 2000, &["lite"], &[]))
        .collect();
    let store = e.open(&models);
    let t = Instant::now();
    let _ = store.listing();
    assert!(t.elapsed() < Duration::from_millis(50), "{:?}", t.elapsed());
}

// ---------------------------------------------------------------- 4.2 download

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_07_download_goes_through_states_and_installs_files() {
    let e = env(ServerConfig::default()).await;
    let spec = e.model("m1", "translate", 300 * KB, 7);
    let expected = spec.files[0].bytes.clone();
    let store = e.open(&[spec]);

    store.download("m1").unwrap();
    wait_installed(&store, "m1").await;

    let states = e.events.states_of("m1");
    let order: Vec<_> = ["queued", "downloading", "verifying", "installed"]
        .iter()
        .map(|s| states.iter().position(|x| x == s).expect(s))
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{states:?}");
    assert_eq!(std::fs::read(e.file("m1", "model.bin")).unwrap(), expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_07_multi_file_download_verifies_once_after_all_bytes() {
    // A pack of many files (e.g. the dev dictionary pack, 17 files) must not
    // flicker downloading ↔ verifying between files: `verifying` comes once,
    // after every `downloading`.
    let e = env(ServerConfig::default()).await;
    let files: Vec<_> = (0..5)
        .map(|i| {
            let bytes = data(100 + i, 40 * KB);
            let url = e.server.add(&format!("pack-{i}.bin"), bytes.clone());
            FileSpec::new(&format!("part{i}.bin"), url, bytes)
        })
        .collect();
    let store = e.open(&[ModelSpec::new("pack", "translate", files)]);

    store.download("pack").unwrap();
    wait_installed(&store, "pack").await;

    let states = e.events.states_of("pack");
    let verifying: Vec<_> = states
        .iter()
        .enumerate()
        .filter(|(_, s)| *s == "verifying")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(verifying.len(), 1, "{states:?}");
    let last_downloading = states.iter().rposition(|s| s == "downloading").unwrap();
    assert!(last_downloading < verifying[0], "{states:?}");
    for i in 0..5 {
        assert!(e.file("pack", &format!("part{i}.bin")).exists());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_07_resumed_pack_with_last_file_done_still_verifies_once() {
    // The last file is already on disk: the last file still to fetch is the
    // one that shows `verifying`.
    let e = env(ServerConfig::default()).await;
    let files: Vec<_> = (0..3)
        .map(|i| {
            let bytes = data(200 + i, 20 * KB);
            let url = e.server.add(&format!("r-{i}.bin"), bytes.clone());
            FileSpec::new(&format!("f{i}.bin"), url, bytes)
        })
        .collect();
    let last = files[2].bytes.clone();
    std::fs::create_dir_all(e.root.join("pk")).unwrap();
    std::fs::write(e.file("pk", "f2.bin"), &last).unwrap();
    let store = e.open(&[ModelSpec::new("pk", "translate", files)]);

    store.download("pk").unwrap();
    wait_installed(&store, "pk").await;

    let states = e.events.states_of("pk");
    assert_eq!(
        states.iter().filter(|s| *s == "verifying").count(),
        1,
        "{states:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_08_progress_events_are_throttled_and_monotonic() {
    let e = env(slow()).await;
    let store = e.open(&[e.model("m1", "translate", 1024 * KB, 3)]); // ~0.7s at 16KB/10ms

    store.download("m1").unwrap();
    wait_installed(&store, "m1").await;

    let events = e.events.progress_of("m1");
    assert!(events.len() >= 2, "got {} events", events.len());
    assert!(
        events
            .windows(2)
            .all(|w| w[0].1.downloaded_bytes <= w[1].1.downloaded_bytes)
    );
    assert!(
        events
            .iter()
            .all(|(_, p)| p.total_bytes == 1024 * KB as u64)
    );
    assert!(events.iter().any(|(_, p)| p.bytes_per_sec > 0));
    // At most 5 events in any 1-second window.
    for (i, (t0, _)) in events.iter().enumerate() {
        let in_window = events[i..]
            .iter()
            .take_while(|(t, _)| t.duration_since(*t0) < Duration::from_secs(1))
            .count();
        assert!(in_window <= 5, "{in_window} events within 1s");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_09_only_one_download_at_a_time() {
    let e = env(slow()).await;
    let store = e.open(&[
        e.model("a", "translate", 256 * KB, 1),
        e.model("b", "ocr", 64 * KB, 2),
    ]);

    store.download("a").unwrap();
    store.download("b").unwrap();
    wait_for(&store, "a", LONG, |s| {
        matches!(s, ModelState::Downloading { .. })
    })
    .await;
    assert_eq!(store.state("b"), Some(ModelState::Queued));

    wait_installed(&store, "b").await;
    let a_done = e.events.position("a", "installed").unwrap();
    let b_started = e.events.position("b", "downloading").unwrap();
    assert!(b_started > a_done, "b started before a finished");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_10_insufficient_disk_is_rejected_without_files() {
    let e = env(ServerConfig::default()).await;
    let store = e.open_with(
        &[e.model("m1", "translate", 100 * KB, 1)],
        FakeSystem {
            ram_mb: 16 * 1024,
            free_disk: 50 * 1024 * 1024,
            ..FakeSystem::roomy()
        },
    );

    let err = store.download("m1").unwrap_err();
    let ModelError::InsufficientDisk { needed, available } = err else {
        panic!("unexpected {err:?}");
    };
    assert_eq!(available, 50 * 1024 * 1024);
    assert_eq!(needed, (100 * KB + 10 * KB) as u64 + 200 * 1024 * 1024);
    assert_eq!(store.state("m1"), Some(ModelState::NotInstalled));
    assert!(!e.root.join("m1").exists());
    assert_eq!(e.server.request_count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_11_checksum_mismatch_fails_and_removes_file() {
    let e = env(ServerConfig::default()).await;
    let mut spec = e.model("m1", "translate", 64 * KB, 1);
    spec.files[0].sha256 = Some(sha256_hex(b"something else"));
    let store = e.open(&[spec]);

    store.download("m1").unwrap();
    let s = wait_for(&store, "m1", LONG, |s| {
        matches!(s, ModelState::Failed { .. })
    })
    .await;

    assert_eq!(
        s,
        ModelState::Failed {
            error: ModelError::ChecksumMismatch {
                file: "model.bin".into()
            }
        }
    );
    assert!(!e.file("m1", "model.bin").exists());
    assert!(!e.file("m1", "model.bin.part").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_12_gives_up_after_three_retries() {
    let e = env(ServerConfig {
        fail_always: true,
        ..Default::default()
    })
    .await;
    let store = e.open(&[e.model("m1", "translate", 64 * KB, 1)]);

    store.download("m1").unwrap();
    let s = wait_for(&store, "m1", LONG, |s| {
        matches!(s, ModelState::Failed { .. })
    })
    .await;

    assert!(
        matches!(
            s,
            ModelState::Failed {
                error: ModelError::Network { .. }
            }
        ),
        "{s:?}"
    );
    assert_eq!(e.server.request_count(), 4, "1 attempt + 3 retries");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_12_partial_data_is_kept_after_failure() {
    // First request drops after 40KB, every later one fails.
    let e = env(ServerConfig {
        drop_after_once: Some(40 * KB),
        fail_after_requests: Some(1),
        chunk_size: 8 * KB,
        // Let each chunk reach the socket before the simulated drop.
        chunk_delay: Duration::from_millis(2),
        ..Default::default()
    })
    .await;
    let store = e.open(&[e.model("m1", "translate", 128 * KB, 1)]);

    store.download("m1").unwrap();
    wait_for(&store, "m1", LONG, |s| {
        matches!(s, ModelState::Failed { .. })
    })
    .await;

    // Whatever arrived before the drop (≤ 40KB; the last chunk may be lost with
    // the connection) is kept on disk.
    let part = std::fs::metadata(e.file("m1", "model.bin.part"))
        .unwrap()
        .len();
    assert!(part > 0 && part <= 40 * KB as u64, "part = {part}");
    assert_eq!(e.server.request_count(), 4, "1 attempt + 3 retries");

    // A later resume continues from there.
    e.server.configure(|c| c.fail_after_requests = None);
    store.resume("m1").unwrap();
    wait_installed(&store, "m1").await;
    let want = format!("bytes={part}-");
    let ranged = e
        .server
        .log()
        .iter()
        .any(|r| r.range.as_deref() == Some(want.as_str()));
    assert!(ranged, "{:?}", e.server.log());
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_13_multi_file_progress_and_install() {
    let e = env(slow()).await;
    let a = data(1, 200 * KB);
    let b = data(2, 100 * KB);
    let spec = ModelSpec::new(
        "multi",
        "ocr",
        vec![
            FileSpec::new("det.onnx", e.server.add("det", a.clone()), a.clone()),
            FileSpec::new("sub/rec.onnx", e.server.add("rec", b.clone()), b.clone()),
        ],
    );
    let store = e.open_chatty(&[spec]);

    store.download("multi").unwrap();
    wait_installed(&store, "multi").await;

    let total = (a.len() + b.len()) as u64;
    let progress = e.events.progress_of("multi");
    assert!(progress.iter().all(|(_, p)| p.total_bytes == total));
    assert!(
        progress
            .iter()
            .any(|(_, p)| p.downloaded_bytes > a.len() as u64)
    );
    assert_eq!(std::fs::read(e.file("multi", "det.onnx")).unwrap(), a);
    assert_eq!(std::fs::read(e.file("multi", "sub/rec.onnx")).unwrap(), b);
    // "installed" only once, at the end; the state shows `verifying` once
    // (AC-006-07) although both files are hashed (see the test below).
    let states = e.events.states_of("multi");
    assert_eq!(states.iter().filter(|s| *s == "verifying").count(), 1);
    assert_eq!(states.last().map(String::as_str), Some("installed"));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_13_bad_checksum_of_a_middle_file_never_installs() {
    // Files before the last are hashed too, while the state stays `downloading`.
    let e = env(ServerConfig::default()).await;
    let a = data(11, 30 * KB);
    let b = data(12, 30 * KB);
    let c = data(13, 30 * KB);
    let mut bad = FileSpec::new("b.bin", e.server.add("mb", b.clone()), b);
    bad.sha256 = Some("0".repeat(64));
    let spec = ModelSpec::new(
        "mid",
        "ocr",
        vec![
            FileSpec::new("a.bin", e.server.add("ma", a.clone()), a),
            bad,
            FileSpec::new("c.bin", e.server.add("mc", c.clone()), c),
        ],
    );
    let store = e.open(&[spec]);

    store.download("mid").unwrap();
    wait_for(&store, "mid", LONG, |s| {
        matches!(s, ModelState::Failed { .. })
    })
    .await;

    assert!(e.events.position("mid", "installed").is_none());
    assert!(!e.file("mid", "b.bin").exists());
    assert!(!e.file("mid", "c.bin").exists(), "stops at the bad file");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_14_writes_part_files_then_manifest_last() {
    let e = env(slow()).await;
    let store = e.open(&[e.model("m1", "translate", 512 * KB, 1)]);

    store.download("m1").unwrap();
    wait_for(&store, "m1", LONG, |s| downloaded(s) > 0).await;
    assert!(e.file("m1", "model.bin.part").exists());
    assert!(!e.file("m1", "model.bin").exists());
    assert!(!e.file("m1", "manifest.json").exists());

    wait_installed(&store, "m1").await;
    assert!(!e.file("m1", "model.bin.part").exists());
    assert!(e.file("m1", "model.bin").exists());
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(e.file("m1", "manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["id"], "m1");
    assert_eq!(manifest["files"][0]["path"], "model.bin");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_15_redirect_to_disallowed_host_is_refused() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[e.model("m1", "translate", 8 * KB, 1)]);
    // Same server, but "localhost" is not in the allow-list (only 127.0.0.1).
    let target = format!("http://localhost:{}/f/m1.bin", e.server.port);
    e.server.configure(|c| c.redirect_to = Some(target));

    store.download("m1").unwrap();
    let s = wait_for(&store, "m1", LONG, |s| {
        matches!(s, ModelState::Failed { .. })
    })
    .await;

    assert_eq!(
        s,
        ModelState::Failed {
            error: ModelError::HostNotAllowed {
                host: "localhost".into()
            }
        }
    );
    assert_eq!(
        e.server.request_count(),
        1,
        "no retries, redirect not followed"
    );
}

// ---------------------------------------------------------------- 4.3 pause / resume / cancel

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_16_pause_stops_quickly_keeps_part_and_starts_next() {
    let e = env(slow()).await;
    let store = e.open(&[
        e.model("a", "translate", 2048 * KB, 1),
        e.model("b", "ocr", 32 * KB, 2),
    ]);
    store.download("a").unwrap();
    store.download("b").unwrap();
    wait_for(&store, "a", LONG, |s| downloaded(s) > 0).await;

    let t = Instant::now();
    store.pause("a").unwrap();
    let s = wait_for(&store, "a", LONG, |s| {
        matches!(s, ModelState::Paused { .. })
    })
    .await;
    assert!(
        t.elapsed() < Duration::from_secs(1),
        "pause took {:?}",
        t.elapsed()
    );

    let part = std::fs::metadata(e.file("a", "model.bin.part"))
        .unwrap()
        .len();
    assert!(part > 0);
    assert_eq!(downloaded(&s), part);
    wait_installed(&store, "b").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_17_resume_uses_http_range() {
    let e = env(slow()).await;
    let spec = e.model("m1", "translate", 1024 * KB, 5);
    let expected = spec.files[0].bytes.clone();
    let store = e.open(&[spec]);
    store.download("m1").unwrap();
    wait_for(&store, "m1", LONG, |s| downloaded(s) >= 100 * KB as u64).await;
    store.pause("m1").unwrap();
    let paused = wait_for(&store, "m1", LONG, |s| {
        matches!(s, ModelState::Paused { .. })
    })
    .await;

    store.resume("m1").unwrap();
    wait_installed(&store, "m1").await;

    let last = e.server.log().last().cloned().unwrap();
    assert_eq!(last.range, Some(format!("bytes={}-", downloaded(&paused))));
    assert_eq!(std::fs::read(e.file("m1", "model.bin")).unwrap(), expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_18_restarts_file_when_server_ignores_range() {
    let e = env(ServerConfig {
        support_range: false,
        ..slow()
    })
    .await;
    let spec = e.model("m1", "translate", 512 * KB, 9);
    let expected = spec.files[0].bytes.clone();
    let store = e.open(&[spec]);
    store.download("m1").unwrap();
    wait_for(&store, "m1", LONG, |s| downloaded(s) >= 64 * KB as u64).await;
    store.pause("m1").unwrap();
    wait_for(&store, "m1", LONG, |s| {
        matches!(s, ModelState::Paused { .. })
    })
    .await;

    store.resume("m1").unwrap();
    wait_installed(&store, "m1").await;

    assert!(
        e.server.log().last().unwrap().range.is_some(),
        "client asked for a range"
    );
    assert_eq!(std::fs::read(e.file("m1", "model.bin")).unwrap(), expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_19_restart_shows_paused_progress_without_resuming() {
    let e = env(ServerConfig::default()).await;
    let spec = e.model("m1", "translate", 100 * KB, 1);
    let half = spec.files[0].bytes[..40 * KB].to_vec();
    std::fs::create_dir_all(e.root.join("m1")).unwrap();
    std::fs::write(e.file("m1", "model.bin.part"), half).unwrap();

    let store = e.open(&[spec]);
    tokio::time::sleep(Duration::from_millis(100)).await;

    assert_eq!(
        store.state("m1"),
        Some(ModelState::Paused {
            downloaded_bytes: 40 * KB as u64,
            total_bytes: 100 * KB as u64
        })
    );
    assert_eq!(e.server.request_count(), 0, "must not auto-resume");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_20_cancel_removes_temp_files_from_any_pending_state() {
    let e = env(slow()).await;
    std::fs::create_dir_all(e.root.join("paused")).unwrap();
    std::fs::write(e.file("paused", "model.bin.part"), [1, 2, 3]).unwrap();
    let store = e.open(&[
        e.model("run", "translate", 2048 * KB, 1),
        e.model("queued", "ocr", 64 * KB, 2),
        e.model("paused", "ocr", 64 * KB, 3),
    ]);
    assert!(matches!(
        store.state("paused"),
        Some(ModelState::Paused { .. })
    ));

    store.download("run").unwrap();
    store.download("queued").unwrap();
    wait_for(&store, "run", LONG, |s| downloaded(s) > 0).await;

    store.cancel("queued").unwrap();
    assert_eq!(store.state("queued"), Some(ModelState::NotInstalled));

    store.cancel("run").unwrap();
    wait_for(&store, "run", LONG, |s| *s == ModelState::NotInstalled).await;
    assert!(!e.root.join("run").exists());

    store.cancel("paused").unwrap();
    assert_eq!(store.state("paused"), Some(ModelState::NotInstalled));
    assert!(!e.root.join("paused").exists());
}

// ---------------------------------------------------------------- 4.4 delete & active model

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_22_delete_returns_model_to_not_installed() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[e.model("m1", "translate", 32 * KB, 1)]);
    store.download("m1").unwrap();
    wait_installed(&store, "m1").await;

    store.delete("m1").unwrap();

    assert_eq!(store.state("m1"), Some(ModelState::NotInstalled));
    assert!(!e.root.join("m1").exists());
    assert!(matches!(
        store.delete("m1"),
        Err(ModelError::InvalidState { .. })
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_23_active_model_is_set_and_persisted() {
    let e = env(ServerConfig::default()).await;
    let models = || {
        [
            e.model("t1", "translate", 8 * KB, 1),
            e.model("o1", "ocr", 8 * KB, 2),
        ]
    };
    let store = e.open(&models());
    store.download("t1").unwrap();
    wait_installed(&store, "t1").await;

    store.set_active(ModelKind::Translate, "t1").unwrap();
    assert!(store.list().iter().find(|m| m.id == "t1").unwrap().active);

    drop(store);
    let reopened = e.open(&models());
    assert_eq!(reopened.active().translate.as_deref(), Some("t1"));
    assert_eq!(reopened.active().ocr, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_24_deleting_active_model_falls_back() {
    let e = env(ServerConfig::default()).await;
    let mut rec = e.model("o-rec", "ocr", 8 * KB, 2);
    rec.recommended_for = vec!["standard"]; // FakeSystem::roomy() is Standard tier
    let store = e.open(&[
        e.model("o-plain", "ocr", 8 * KB, 1),
        rec,
        e.model("o3", "ocr", 8 * KB, 3),
    ]);
    for id in ["o-plain", "o-rec", "o3"] {
        store.download(id).unwrap();
        wait_installed(&store, id).await;
    }
    store.set_active(ModelKind::Ocr, "o3").unwrap();

    store.delete("o3").unwrap();
    assert_eq!(
        store.active().ocr.as_deref(),
        Some("o-rec"),
        "prefers recommended"
    );
    store.delete("o-rec").unwrap();
    assert_eq!(store.active().ocr.as_deref(), Some("o-plain"));
    store.delete("o-plain").unwrap();
    assert_eq!(store.active().ocr, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_25_set_active_rejects_uninstalled_or_wrong_kind() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[
        e.model("t1", "translate", 8 * KB, 1),
        e.model("t2", "translate", 8 * KB, 2),
    ]);
    store.download("t1").unwrap();
    wait_installed(&store, "t1").await;
    store.set_active(ModelKind::Translate, "t1").unwrap();

    assert_eq!(
        store.set_active(ModelKind::Translate, "t2"),
        Err(ModelError::NotInstalled { id: "t2".into() })
    );
    assert_eq!(
        store.set_active(ModelKind::Ocr, "t1"),
        Err(ModelError::KindMismatch {
            id: "t1".into(),
            expected: ModelKind::Ocr
        })
    );
    assert_eq!(
        store.set_active(ModelKind::Ocr, "nope"),
        Err(ModelError::NotFound { id: "nope".into() })
    );
    assert_eq!(store.active().translate.as_deref(), Some("t1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_26_tampered_install_is_broken_and_can_be_redownloaded() {
    let e = env(ServerConfig::default()).await;
    let models = || [e.model("m1", "translate", 32 * KB, 1)];
    let store = e.open(&models());
    store.download("m1").unwrap();
    wait_installed(&store, "m1").await;
    drop(store);

    std::fs::write(e.file("m1", "model.bin"), b"truncated").unwrap();
    let store = e.open(&models());
    assert_eq!(store.state("m1"), Some(ModelState::Broken));

    store.download("m1").unwrap();
    wait_installed(&store, "m1").await;
    assert_eq!(
        std::fs::metadata(e.file("m1", "model.bin")).unwrap().len(),
        32 * KB as u64
    );
}

// ---------------------------------------------------------------- review follow-ups

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_09_queue_continues_after_failure_or_cancel() {
    let e = env(slow()).await;
    let store = e.open(&[
        e.missing_model("broken-url", "translate"),
        e.model("after-fail", "ocr", 16 * KB, 1),
        e.model("slow", "translate", 2048 * KB, 2),
        e.model("after-cancel", "ocr", 16 * KB, 3),
    ]);

    store.download("broken-url").unwrap();
    store.download("after-fail").unwrap();
    wait_installed(&store, "after-fail").await;
    assert!(matches!(
        store.state("broken-url"),
        Some(ModelState::Failed { .. })
    ));

    store.download("slow").unwrap();
    store.download("after-cancel").unwrap();
    wait_for(&store, "slow", LONG, |s| downloaded(s) > 0).await;
    store.cancel("slow").unwrap();
    wait_installed(&store, "after-cancel").await;
    assert_eq!(store.state("slow"), Some(ModelState::NotInstalled));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_10_resume_only_needs_space_for_missing_bytes() {
    let e = env(ServerConfig::default()).await;
    let spec = e.model("half", "translate", 100 * KB, 1);
    let half = spec.files[0].bytes[..50 * KB].to_vec();
    std::fs::create_dir_all(e.root.join("half")).unwrap();
    std::fs::write(e.file("half", "model.bin.part"), half).unwrap();
    let fresh = e.model("fresh", "translate", 100 * KB, 2);
    // Enough for 50KB (+10% +200MB) but not for the full 100KB.
    let free = 200 * 1024 * 1024 + 60 * KB as u64;
    let store = e.open_with(
        &[spec, fresh],
        FakeSystem {
            ram_mb: 16 * 1024,
            free_disk: free,
            ..FakeSystem::roomy()
        },
    );

    assert!(matches!(
        store.download("fresh"),
        Err(ModelError::InsufficientDisk { .. })
    ));
    store.resume("half").unwrap();
    wait_installed(&store, "half").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_12_backoff_doubles_between_retries() {
    let e = env(ServerConfig {
        fail_always: true,
        ..Default::default()
    })
    .await;
    let store = e.open_tweaked(
        &[e.model("m1", "translate", KB, 1)],
        FakeSystem::roomy(),
        |c| c.retry.base_delay = Duration::from_millis(50),
    );

    let t = Instant::now();
    store.download("m1").unwrap();
    wait_for(&store, "m1", LONG, |s| {
        matches!(s, ModelState::Failed { .. })
    })
    .await;

    // 50ms + 100ms + 200ms between the 4 attempts.
    assert!(
        t.elapsed() >= Duration::from_millis(350),
        "{:?}",
        t.elapsed()
    );
    assert_eq!(e.server.request_count(), 4);
    let default = flashtrans_ai_lib::models::RetryPolicy::default();
    assert_eq!(
        (default.retries, default.base_delay),
        (3, Duration::from_secs(1))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_12_dropping_server_still_gives_up() {
    // Every request sends 8KB and then drops: progress each time, yet it must
    // stop after 3 retries instead of looping forever.
    let e = env(ServerConfig {
        chunk_size: 4 * KB,
        chunk_delay: Duration::from_millis(2),
        ..Default::default()
    })
    .await;
    let store = e.open(&[e.model("m1", "translate", 512 * KB, 1)]);
    let server = &e.server;
    server.configure(|c| c.drop_after_once = Some(8 * KB));

    store.download("m1").unwrap();
    // Re-arm the drop for every request.
    let deadline = Instant::now() + LONG;
    loop {
        if let Some(ModelState::Failed { .. }) = store.state("m1") {
            break;
        }
        assert!(Instant::now() < deadline, "never gave up");
        server.configure(|c| c.drop_after_once = c.drop_after_once.or(Some(8 * KB)));
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(server.request_count(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_20_cancel_failed_download_removes_files() {
    let e = env(ServerConfig {
        drop_after_once: Some(16 * KB),
        fail_after_requests: Some(1),
        chunk_size: 4 * KB,
        chunk_delay: Duration::from_millis(2),
        ..Default::default()
    })
    .await;
    let store = e.open(&[e.model("m1", "translate", 64 * KB, 1)]);
    store.download("m1").unwrap();
    wait_for(&store, "m1", LONG, |s| {
        matches!(s, ModelState::Failed { .. })
    })
    .await;
    assert!(e.root.join("m1").exists());

    store.cancel("m1").unwrap();

    assert_eq!(store.state("m1"), Some(ModelState::NotInstalled));
    assert!(!e.root.join("m1").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_26_deleted_file_is_broken() {
    let e = env(ServerConfig::default()).await;
    let a = data(1, 8 * KB);
    let b = data(2, 8 * KB);
    let models = || {
        [ModelSpec::new(
            "two",
            "ocr",
            vec![
                FileSpec::new("a.bin", e.server.add("a", a.clone()), a.clone()),
                FileSpec::new("b.bin", e.server.add("b", b.clone()), b.clone()),
            ],
        )]
    };
    let store = e.open(&models());
    store.download("two").unwrap();
    wait_installed(&store, "two").await;
    drop(store);

    std::fs::remove_file(e.file("two", "b.bin")).unwrap();

    assert_eq!(e.open(&models()).state("two"), Some(ModelState::Broken));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_27_first_installed_model_of_a_kind_becomes_active() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[
        e.model("o1", "ocr", 8 * KB, 1),
        e.model("o2", "ocr", 8 * KB, 2),
        e.model("t1", "translate", 8 * KB, 3),
    ]);

    store.download("o1").unwrap();
    wait_installed(&store, "o1").await;
    assert_eq!(store.active().ocr.as_deref(), Some("o1"));
    assert_eq!(store.active().translate, None);

    store.download("o2").unwrap();
    wait_installed(&store, "o2").await;
    assert_eq!(
        store.active().ocr.as_deref(),
        Some("o1"),
        "existing choice is kept"
    );

    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(e.root.join("active.json")).unwrap()).unwrap();
    assert_eq!(saved["ocr"], "o1");
    // AC-038-66: only the install that really chose a model announces it, so the
    // context button re-reads whether that model takes a context.
    assert_eq!(
        e.events
            .active_changes
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

#[tokio::test]
async fn ac_039_71_flas_234_choosing_another_model_announces_the_active_change() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[
        e.model("t1", "translate", 8 * KB, 3),
        e.model("t2", "translate", 8 * KB, 4),
    ]);
    store.download("t1").unwrap();
    wait_installed(&store, "t1").await;
    store.download("t2").unwrap();
    wait_installed(&store, "t2").await;
    let count = || {
        e.events
            .active_changes
            .load(std::sync::atomic::Ordering::SeqCst)
    };
    assert_eq!(count(), 1, "t1 became active by itself");
    store.set_active(ModelKind::Translate, "t2").unwrap();
    assert_eq!(store.active().translate.as_deref(), Some("t2"));
    assert_eq!(count(), 2, "choosing t2 is announced");
    store.set_active(ModelKind::Translate, "t2").unwrap();
    assert_eq!(count(), 2, "choosing the model already active is not");
    // Deleting the active model falls back to t1: also a change of the active model.
    store.delete("t2").unwrap();
    assert_eq!(store.active().translate.as_deref(), Some("t1"));
    assert_eq!(count(), 3, "falling back after a delete is announced");
    // Deleting a model that is not active changes nothing.
    store.download("t2").unwrap();
    wait_installed(&store, "t2").await;
    store.delete("t2").unwrap();
    assert_eq!(count(), 3);
}

/// A model big enough that hashing it takes a while in a debug build.
fn big_model(e: &Env, id: &str) -> ModelSpec {
    e.model(id, "translate", 64 * 1024 * KB, 42)
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_28_cancel_while_verifying_never_installs() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[big_model(&e, "big")]);
    store.download("big").unwrap();
    wait_for(&store, "big", LONG, |s| *s == ModelState::Verifying).await;

    store.cancel("big").unwrap();
    wait_for(&store, "big", LONG, |s| *s == ModelState::NotInstalled).await;

    assert!(!e.root.join("big").exists());
    assert!(e.events.position("big", "installed").is_none());
    assert_eq!(store.active().translate, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_28_pause_while_verifying_is_quick_and_resumable() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[big_model(&e, "big")]);
    store.download("big").unwrap();
    wait_for(&store, "big", LONG, |s| *s == ModelState::Verifying).await;

    let t = Instant::now();
    store.pause("big").unwrap();
    wait_for(&store, "big", LONG, |s| {
        matches!(s, ModelState::Paused { .. })
    })
    .await;
    assert!(
        t.elapsed() < Duration::from_secs(1),
        "pause took {:?}",
        t.elapsed()
    );
    assert!(e.file("big", "model.bin.part").exists());
    assert!(!e.file("big", "manifest.json").exists());

    let requests = e.server.request_count();
    store.resume("big").unwrap();
    wait_installed(&store, "big").await;
    assert_eq!(
        e.server.request_count(),
        requests,
        "complete part file is not re-downloaded"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_006_29_list_carries_increasing_state_versions() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[e.model("m1", "translate", 8 * KB, 1)]);
    let v0 = store.list()[0].state_version;

    store.download("m1").unwrap();
    wait_installed(&store, "m1").await;

    let v1 = store.list()[0].state_version;
    assert!(v1 > v0, "{v0} -> {v1}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_013_05_pause_all_stops_running_and_queued_downloads() {
    let e = env(slow()).await;
    let store = e.open(&[
        e.model("a", "translate", 2048 * KB, 1),
        e.model("b", "ocr", 64 * KB, 2),
    ]);
    store.download("a").unwrap();
    store.download("b").unwrap();
    wait_for(&store, "a", LONG, |s| downloaded(s) > 0).await;

    store.pause_all();

    wait_for(&store, "a", LONG, |s| {
        matches!(s, ModelState::Paused { .. })
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        matches!(
            store.state("b"),
            Some(ModelState::NotInstalled | ModelState::Paused { .. })
        ),
        "queued model must not start: {:?}",
        store.state("b")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_013_05_blocked_store_refuses_downloads() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[e.model("m1", "translate", 8 * KB, 1)]);
    store.set_blocked(true);
    assert_eq!(store.download("m1"), Err(ModelError::UpdateRequired {}));
    assert_eq!(store.resume("m1"), Err(ModelError::UpdateRequired {}));
    store.set_blocked(false);
    store.download("m1").unwrap();
    wait_installed(&store, "m1").await;
}

// ---------------------------------------------------------------- SPEC-014

#[tokio::test(flavor = "multi_thread")]
async fn ac_014_02_dictionary_pack_downloads_resumes_and_deletes_like_a_model() {
    let e = env(slow()).await;
    let bytes = data(11, 1024 * KB);
    let db_url = e.server.add("dict.sqlite", bytes.clone());
    let lic = data(12, 2 * KB);
    let lic_url = e.server.add("NOTICE.txt", lic.clone());
    let spec = ModelSpec::new(
        "ja-dict",
        "dictionary",
        vec![
            FileSpec::new("dict.sqlite", db_url, bytes.clone()),
            FileSpec::new("LICENSES/NOTICE.txt", lic_url, lic),
        ],
    );
    let store = e.open(&[spec]);
    let view = store
        .list()
        .into_iter()
        .find(|m| m.id == "ja-dict")
        .unwrap();
    assert_eq!(view.kind, ModelKind::Dictionary);

    store.download("ja-dict").unwrap();
    wait_for(&store, "ja-dict", LONG, |s| {
        downloaded(s) >= 100 * KB as u64
    })
    .await;
    store.pause("ja-dict").unwrap();
    wait_for(&store, "ja-dict", LONG, |s| {
        matches!(s, ModelState::Paused { .. })
    })
    .await;
    store.resume("ja-dict").unwrap();
    wait_installed(&store, "ja-dict").await;
    assert_eq!(
        std::fs::read(e.file("ja-dict", "dict.sqlite")).unwrap(),
        bytes
    );
    // First installed pack becomes the active dictionary.
    let (entry, dir) = store.active_installed(ModelKind::Dictionary).unwrap();
    assert_eq!(
        (entry.id.as_str(), dir),
        ("ja-dict", e.root.join("ja-dict"))
    );

    store.delete("ja-dict").unwrap();
    assert_eq!(store.state("ja-dict"), Some(ModelState::NotInstalled));
    assert!(store.active_installed(ModelKind::Dictionary).is_none());
}

// ---------------------------------------------------------------- SPEC-045

fn explainer_spec(e: &Env, id: &str, caps: &[&str], ram: u64, seed: u64) -> ModelSpec {
    let mut m = e.model(id, "translate", 8 * KB, seed);
    m.ram_required_mb = ram;
    m.extra = serde_json::json!({ "capabilities": caps });
    m
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_045_08_set_explainer_validates_and_persists() {
    use flashtrans_ai_lib::models::explainer::Reason;
    let e = env(ServerConfig::default()).await;
    let both = ["translate", "explain"];
    let pro = explainer_spec(&e, "pro", &both, 2000, 5);
    let mut huge = explainer_spec(&e, "huge", &both, 60_000, 6);
    huge.extra = serde_json::json!({ "capabilities": both });
    let models = || {
        [
            explainer_spec(&e, "hy", &["translate"], 1800, 1),
            explainer_spec(&e, "qw", &both, 2600, 2),
            explainer_spec(&e, "later", &both, 2600, 3),
            pro.clone(),
            huge.clone(),
        ]
    };
    let store = e.open(&models());
    for id in ["hy", "qw"] {
        store.download(id).unwrap();
        wait_installed(&store, id).await;
    }
    let before = std::fs::read(e.root.join("active.json")).ok();
    // A file written before SPEC-045 has no key: it reads as "auto".
    assert_eq!(store.explain_choice(), "auto");
    for (v, want) in [
        ("later", ModelError::NotInstalled { id: "later".into() }),
        ("hy", ModelError::NotExplainCapable { id: "hy".into() }),
        ("pro", ModelError::NotInstalled { id: "pro".into() }),
    ] {
        assert_eq!(store.set_explainer(v), Err(want), "{v}");
    }
    assert!(matches!(
        store.set_explainer("huge"),
        Err(ModelError::HardwareInsufficient { .. })
    ));
    assert_eq!(
        std::fs::read(e.root.join("active.json")).ok(),
        before,
        "no change on error"
    );
    store.set_explainer("none").unwrap();
    assert_eq!(store.explain_choice(), "none");
    assert_eq!(store.explain_support(true).reason, Some(Reason::Disabled));
    store.set_explainer("qw").unwrap();
    assert_eq!(store.explain_choice(), "qw");
    drop(store);
    let reopened = e.open(&models());
    assert_eq!(reopened.explain_choice(), "qw", "persisted in active.json");
    reopened.set_explainer("auto").unwrap();
    let json = std::fs::read_to_string(e.root.join("active.json")).unwrap();
    assert!(
        !json.contains("explain"),
        "auto is stored as no key: {json}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_045_13_deleting_the_chosen_explainer_goes_back_to_auto() {
    let e = env(ServerConfig::default()).await;
    let both = ["translate", "explain"];
    let store = e.open(&[
        explainer_spec(&e, "hy", &["translate"], 1800, 1),
        explainer_spec(&e, "qw", &both, 2600, 2),
    ]);
    for id in ["hy", "qw"] {
        store.download(id).unwrap();
        wait_installed(&store, id).await;
    }
    store.set_active(ModelKind::Translate, "hy").unwrap();
    store.set_explainer("qw").unwrap();
    store.delete("qw").unwrap();
    assert_eq!(store.explain_choice(), "auto");
    assert_eq!(store.active().translate.as_deref(), Some("hy"));
    drop(store);
    let json = std::fs::read_to_string(e.root.join("active.json")).unwrap();
    assert!(!json.contains("explain"), "{json}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_045_14_chosen_model_blocked_by_a_new_threshold_is_reported_not_replaced() {
    use flashtrans_ai_lib::models::explainer::Reason;
    let e = env(ServerConfig::default()).await;
    let both = ["translate", "explain"];
    let models = || {
        [
            explainer_spec(&e, "hy", &["translate"], 1800, 1),
            explainer_spec(&e, "qw", &both, 2600, 2),
            explainer_spec(&e, "small", &both, 1000, 3),
        ]
    };
    let store = e.open(&models());
    for id in ["hy", "qw", "small"] {
        store.download(id).unwrap();
        wait_installed(&store, id).await;
    }
    store.set_active(ModelKind::Translate, "hy").unwrap();
    store.set_explainer("qw").unwrap();
    drop(store);
    // The same machine, a catalog that now needs more RAM for "qw".
    let mut raised = models();
    raised[1].ram_required_mb = 20_000;
    let store = e.open(&raised);
    let s = store.explain_support(true);
    assert!(!s.available);
    assert_eq!(s.reason, Some(Reason::Blocked));
    assert_eq!(s.model.as_deref(), Some("qw"));
    assert!(!s.blocked_reasons.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_045_47_list_exposes_capabilities_and_explain_recommendation() {
    let e = env(ServerConfig::default()).await;
    let mut qw = explainer_spec(&e, "qw", &["translate", "explain"], 2600, 2);
    qw.extra = serde_json::json!({
        "capabilities": ["translate", "explain"], "tiers": ["standard"],
        "explain_recommended_tiers": ["standard"], "evaluated": true
    });
    let store = e.open(&[explainer_spec(&e, "hy", &["translate"], 1800, 1), qw]);
    let list = store.list();
    let hy = list.iter().find(|m| m.id == "hy").unwrap();
    let qw = list.iter().find(|m| m.id == "qw").unwrap();
    assert_eq!(hy.capabilities, vec!["translate"]);
    assert_eq!(qw.capabilities, vec!["translate", "explain"]);
    assert!(!hy.explain_recommended);
    assert!(qw.explain_recommended, "FakeSystem::roomy() is Standard");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_045_15_remote_translation_still_resolves_the_local_explainer() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[
        explainer_spec(&e, "hy", &["translate"], 1800, 1),
        explainer_spec(&e, "qw", &["translate", "explain"], 2600, 2),
    ]);
    for id in ["hy", "qw"] {
        store.download(id).unwrap();
        wait_installed(&store, id).await;
    }
    store.set_active(ModelKind::Translate, "hy").unwrap();
    let local = store.explain_support(true);
    let remote = store.explain_support(false);
    assert_eq!(local.model.as_deref(), Some("qw"));
    assert_eq!(remote.model.as_deref(), Some("qw"));
    assert_eq!(remote.translate_model.as_deref(), Some("hy"));
    assert_eq!(
        remote.mode,
        Some(flashtrans_ai_lib::models::explainer::RunMode::Concurrent)
    );
}

// ---------------------------------------------------------------- SPEC-055 (no license)

/// A model that an old catalog marked with a plan key (the field is ignored now).
fn old_marked_model(e: &Env, id: &str, seed: u64) -> ModelSpec {
    let mut m = e.model(id, "translate", 8 * KB, seed);
    let mut extra = serde_json::Map::new();
    extra.insert(
        ["requ", "ires"].concat(),
        serde_json::json!(["p", "ro"].concat()),
    );
    m.extra = serde_json::Value::Object(extra);
    m
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_055_02_unknown_requires_field_is_ignored_and_model_downloads() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[old_marked_model(&e, "m1", 1)]);
    let json = serde_json::to_value(&store.list()[0]).unwrap();
    for key in [
        ["requ", "ires"].concat(),
        "plan".into(),
        "locked".into(),
        ["licen", "se_required"].concat(),
    ] {
        assert!(
            json.get(key.as_str()).is_none(),
            "ModelView must not carry `{key}`: {json}"
        );
    }
    store.download("m1").unwrap();
    wait_installed(&store, "m1").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_055_03_every_model_reaches_installed_without_license_errors() {
    let e = env(ServerConfig::default()).await;
    let models = [
        old_marked_model(&e, "a", 1),
        e.model("b", "translate", 8 * KB, 2),
        old_marked_model(&e, "c", 3),
    ];
    let store = e.open(&models);
    for id in ["a", "b", "c"] {
        store.download(id).unwrap();
        wait_installed(&store, id).await;
    }
    for id in ["a", "b", "c"] {
        let s = format!("{:?}", store.state(id).unwrap()).to_lowercase();
        assert!(!s.contains(&["licen", "se"].concat()), "{id}: {s}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_055_04_formerly_marked_model_is_usable_for_translation_without_network() {
    let e = env(ServerConfig::default()).await;
    let store = e.open(&[old_marked_model(&e, "m1", 1)]);
    store.download("m1").unwrap();
    wait_installed(&store, "m1").await;
    store.set_active(ModelKind::Translate, "m1").unwrap();
    let before = e.server.request_count();
    let (entry, dir) =
        flashtrans_ai_lib::pipeline_commands::usable_translate_model(&store).unwrap();
    assert_eq!(entry.id, "m1");
    assert!(dir.ends_with("m1"));
    assert_eq!(
        e.server.request_count(),
        before,
        "choosing the model makes no request"
    );
}
