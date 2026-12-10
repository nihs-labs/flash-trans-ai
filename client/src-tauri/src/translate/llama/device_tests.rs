//! SPEC-044 §4.3..4.9: the device choice at the process level, with the fake
//! `llama-server` (no model, no GPU needed).

use std::sync::atomic::AtomicUsize;

use super::fake::*;
use super::*;
use crate::compute::detect::ComputeService;
use crate::compute::gguf::testutil::{V, header};

const M1: &str = include_str!("../../../tests/fixtures/compute/list-devices-macos-m1.txt");

#[derive(Default)]
struct Rec {
    states: Mutex<Vec<ModelState>>,
    ready: Mutex<Vec<DeviceInfo>>,
    fallbacks: Mutex<Vec<(FallbackReason, DeviceKind)>>,
    no_gpu: AtomicUsize,
}

impl ModelEvents for Rec {
    fn state(&self, s: ModelState) {
        self.states.lock().unwrap().push(s);
    }
    fn ready(&self, d: &DeviceInfo) {
        self.ready.lock().unwrap().push(d.clone());
        self.states.lock().unwrap().push(ModelState::Ready);
    }
    fn fallback(&self, r: FallbackReason, from: DeviceKind) {
        self.fallbacks.lock().unwrap().push((r, from));
    }
    fn no_gpu(&self) {
        self.no_gpu.fetch_add(1, Ordering::SeqCst);
    }
}

fn behaviour() -> Behaviour {
    Behaviour {
        list_devices_output: Some(M1.to_string()),
        ..Behaviour::default()
    }
}

struct Rig {
    host: Arc<FakeHost>,
    sidecar: Arc<Sidecar>,
    rec: Arc<Rec>,
    dir: tempfile::TempDir,
}

fn rig(b: Behaviour) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::create_dir_all(root.join("cache")).unwrap();
    let host = FakeHost::new(b);
    let svc = ComputeService::new(
        host.clone(),
        PathBuf::from("llama-server"),
        root.join("probe"),
    )
    .with_supported(true)
    .with_data_dir(&root)
    .with_user_cache_dir(Some(root.join("cache")))
    .with_versions("1.0.0", "1");
    let sidecar = Sidecar::new(
        host.clone(),
        PathBuf::from("llama-server"),
        root.join("p.pid"),
    )
    .with_health_timeout(Duration::from_secs(5))
    .with_scratch_dir(root.join("scratch"))
    .with_user_cache_dir(Some(root.join("cache")))
    .with_compute(Arc::new(svc));
    let rec = Arc::new(Rec::default());
    sidecar.set_events(rec.clone());
    Rig {
        host,
        sidecar: Arc::new(sidecar),
        rec,
        dir,
    }
}

fn config(dir: &Path, compute: ComputeDevice) -> SidecarConfig {
    let path = dir.join("m.gguf");
    if !path.exists() {
        std::fs::write(&path, b"gguf").unwrap();
    }
    SidecarConfig {
        model_id: "m".into(),
        prompt_family: None,
        model_path: path,
        threads: 2,
        threads_setting: 2,
        ctx_size: 2048,
        compute,
    }
}

fn args_of(host: &FakeHost, i: usize) -> Vec<String> {
    host.spawns.lock().unwrap()[i].clone()
}

fn val(args: &[String], flag: &str) -> String {
    let i = args.iter().position(|a| a == flag).unwrap();
    args[i + 1].clone()
}

fn payload() -> ChatPayload {
    ChatPayload {
        messages: vec![crate::translate::prompt::Message {
            role: "user",
            content: "hi".into(),
        }],
        chat_template_kwargs: None,
        response_format: None,
        temperature: None,
    }
}

#[tokio::test]
async fn ac_044_20_cpu_has_ngl_0_and_device_none_and_keeps_the_other_flags() {
    let r = rig(behaviour());
    let cfg = config(r.dir.path(), ComputeDevice::Cpu);
    r.sidecar.endpoint(&cfg).await.unwrap();
    let a = args_of(&r.host, 0);
    assert_eq!(val(&a, "-ngl"), "0");
    assert_eq!(val(&a, "--device"), "none");
    assert_eq!(val(&a, "-t"), "2");
    assert_eq!(val(&a, "-c"), "2048");
    assert_eq!(val(&a, "-ctk"), "q8_0");
    assert_eq!(val(&a, "-ctv"), "q8_0");
    assert_eq!(val(&a, "-fa"), "on");
    assert_eq!(val(&a, "-np"), "1");
    // The CPU setting never even looks for a GPU.
    assert_eq!(r.host.spawn_count(), 1);
}

#[tokio::test]
async fn ac_044_60_cpu_hides_metal_and_gpu_does_not() {
    let r = rig(behaviour());
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Cpu))
        .await
        .unwrap();
    let p = r.host.policies.lock().unwrap()[0].clone();
    assert!(p.hide_metal);
    let env = crate::sandbox::clean_env(&p);
    let has = env
        .iter()
        .any(|(k, v)| k == "GGML_METAL_DEVICES" && v == "0");
    assert_eq!(has, cfg!(target_os = "macos"));
    for (k, _) in &env {
        assert!(crate::sandbox::ALLOWED_ENV.contains(&k.to_str().unwrap()));
    }
    // A GPU process keeps Metal visible.
    r.sidecar
        .apply_device_change(
            &config(r.dir.path(), ComputeDevice::Gpu),
            Duration::from_secs(1),
        )
        .await;
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    let p = r.host.policies.lock().unwrap().last().unwrap().clone();
    assert!(!p.hide_metal);
    assert!(
        !crate::sandbox::clean_env(&p)
            .iter()
            .any(|(k, _)| k == "GGML_METAL_DEVICES")
    );
}

#[tokio::test]
async fn ac_044_21_gpu_has_ngl_999_and_the_device_id() {
    let r = rig(behaviour());
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    // 1: --list-devices, 2: the server.
    let a = args_of(&r.host, 1);
    assert_eq!(val(&a, "-ngl"), "999");
    assert_eq!(val(&a, "--device"), "MTL0");
    assert_eq!(val(&a, "-c"), "2048");
    assert_eq!(val(&a, "-np"), "1");
}

#[cfg(target_arch = "aarch64")]
#[tokio::test]
async fn ac_044_21_auto_on_apple_silicon_is_the_whole_model_on_metal() {
    let r = rig(behaviour());
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Auto))
        .await
        .unwrap();
    let a = args_of(&r.host, 1);
    assert_eq!(val(&a, "-ngl"), "999");
    assert_eq!(val(&a, "--device"), "MTL0");
}

#[tokio::test]
async fn ac_044_22_hybrid_gives_the_layers_that_fit_with_the_output_layer_counted() {
    // 1 GPU with 1800 MiB free (B = 1108); a 1100 MiB model with 28 blocks
    // (29 layers, 38 MiB each), KV unknown (256 MiB) + 150 MiB buffer:
    // floor((1108 - 256 - 150) / 38) = 18.
    let b = Behaviour {
        list_devices_output: Some(
            "Available devices:\n  MTL0: Apple M1 (12124 MiB, 1800 MiB free)\n".to_string(),
        ),
        ..Behaviour::default()
    };
    let r = rig(b);
    let path = r.dir.path().join("big.gguf");
    let f = std::fs::File::create(&path).unwrap();
    std::io::Write::write_all(&mut &f, &header("qwen3", &[("block_count", V::U32(28))])).unwrap();
    f.set_len(1100 * 1024 * 1024).unwrap();
    let mut cfg = config(r.dir.path(), ComputeDevice::Hybrid);
    cfg.model_path = path;
    r.sidecar.endpoint(&cfg).await.unwrap();
    let a = args_of(&r.host, 1);
    assert_eq!(val(&a, "-ngl"), "18");
    assert_eq!(val(&a, "--device"), "MTL0");
    let info = r.rec.ready.lock().unwrap()[0].clone();
    assert_eq!(
        (info.kind, info.gpu_layers, info.total_layers),
        (DeviceKind::Hybrid, 18, 29)
    );
}

#[tokio::test]
async fn ac_044_27_no_device_gives_a_forbidden_flag_and_host_stays_loopback() {
    for setting in [
        ComputeDevice::Cpu,
        ComputeDevice::Gpu,
        ComputeDevice::Hybrid,
    ] {
        let r = rig(behaviour());
        r.sidecar
            .endpoint(&config(r.dir.path(), setting))
            .await
            .unwrap();
        let a = r.host.spawns.lock().unwrap().last().unwrap().clone();
        for flag in FORBIDDEN_FLAGS {
            assert!(!a.contains(&flag.to_string()), "{setting:?} {flag}");
        }
        assert_eq!(val(&a, "--host"), "127.0.0.1");
    }
}

#[tokio::test]
async fn ac_044_28_changing_to_cpu_stops_the_old_process_and_loads_the_new_one() {
    let r = rig(behaviour());
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    let cpu = config(r.dir.path(), ComputeDevice::Cpu);
    assert!(
        r.sidecar
            .apply_device_change(&cpu, Duration::from_secs(5))
            .await
    );
    assert!(r.sidecar.running_device().is_none());
    r.sidecar.endpoint(&cpu).await.unwrap();
    let a = args_of(&r.host, 2);
    assert_eq!(val(&a, "-ngl"), "0");
    let states = r.rec.states.lock().unwrap().clone();
    assert_eq!(
        states,
        [
            ModelState::Loading,
            ModelState::Ready,
            ModelState::Unloaded,
            ModelState::Loading,
            ModelState::Ready
        ]
    );
    assert_eq!(
        r.sidecar.running_device_info().map(|d| d.kind),
        Some(DeviceKind::Cpu)
    );
}

#[tokio::test]
async fn ac_044_29_a_running_request_finishes_before_the_process_is_replaced() {
    let r = rig(behaviour());
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    let busy_guard = r.sidecar.busy();
    let cpu = config(r.dir.path(), ComputeDevice::Cpu);
    let s = r.sidecar.clone();
    let c = cpu.clone();
    let apply =
        tokio::spawn(async move { s.apply_device_change(&c, Duration::from_secs(10)).await });
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(!apply.is_finished(), "waits for the request");
    assert_eq!(
        r.sidecar.running_device().map(|d| d.kind),
        Some(DeviceKind::Gpu),
        "the old process still serves it"
    );
    drop(busy_guard);
    assert!(apply.await.unwrap());
    assert!(r.sidecar.running_device().is_none());
}

#[tokio::test]
async fn ac_044_29_a_request_that_takes_too_long_is_cut_and_can_run_again() {
    let r = rig(behaviour());
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    let _busy = r.sidecar.busy();
    let cpu = config(r.dir.path(), ComputeDevice::Cpu);
    let t = Instant::now();
    assert!(
        r.sidecar
            .apply_device_change(&cpu, Duration::from_millis(200))
            .await
    );
    assert!(t.elapsed() >= Duration::from_millis(200));
    // The cut request finds no process (`is_alive` false) and asks again: one
    // new process, no error, not counted as a crash.
    assert!(!r.sidecar.is_alive());
    r.sidecar.endpoint(&cpu).await.unwrap();
    assert_eq!(val(&args_of(&r.host, 2), "-ngl"), "0");
    assert!(r.sidecar.last_exit().is_none());
}

#[tokio::test]
async fn ac_044_30_the_same_effective_device_does_not_restart() {
    let r = rig(behaviour());
    let gpu = config(r.dir.path(), ComputeDevice::Gpu);
    r.sidecar.endpoint(&gpu).await.unwrap();
    let spawns = r.host.spawn_count();
    // `hybrid` on a model that fits is the same command line as `gpu`.
    let hybrid = config(r.dir.path(), ComputeDevice::Hybrid);
    assert!(
        !r.sidecar
            .apply_device_change(&hybrid, Duration::from_secs(1))
            .await
    );
    r.sidecar.endpoint(&hybrid).await.unwrap();
    assert_eq!(r.host.spawn_count(), spawns);
}

#[tokio::test]
async fn ac_044_31_battery_saver_never_changes_the_device() {
    let r = rig(behaviour());
    let mut cfg = config(r.dir.path(), ComputeDevice::Gpu);
    r.sidecar.endpoint(&cfg).await.unwrap();
    let spawns = r.host.spawn_count();
    // Saver on: fewer threads for the next process, same `threads_setting`.
    cfg.threads = 1;
    r.sidecar.endpoint(&cfg).await.unwrap();
    assert_eq!(r.host.spawn_count(), spawns);
    assert_eq!(
        r.sidecar.running_device().map(|d| d.kind),
        Some(DeviceKind::Gpu)
    );
}

#[tokio::test]
async fn ac_044_32_changing_the_device_many_times_does_not_use_up_the_budget() {
    let r = rig(behaviour());
    for setting in [
        ComputeDevice::Gpu,
        ComputeDevice::Cpu,
        ComputeDevice::Gpu,
        ComputeDevice::Cpu,
        ComputeDevice::Gpu,
    ] {
        let cfg = config(r.dir.path(), setting);
        r.sidecar
            .apply_device_change(&cfg, Duration::from_secs(1))
            .await;
        r.sidecar.endpoint(&cfg).await.unwrap();
    }
    // 5 starts within a minute, the 6th is still allowed.
    r.sidecar
        .apply_device_change(
            &config(r.dir.path(), ComputeDevice::Cpu),
            Duration::from_secs(1),
        )
        .await;
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Cpu))
        .await
        .unwrap();
}

#[tokio::test]
async fn ac_044_33_a_gpu_that_runs_out_of_memory_falls_back_in_the_same_call() {
    let r = rig(Behaviour {
        gpu_fail_stderr: Some("ggml_metal: failed to allocate buffer of size 3.2 GiB".into()),
        ..behaviour()
    });
    let cfg = config(r.dir.path(), ComputeDevice::Gpu);
    let ep = r.sidecar.endpoint(&cfg).await.unwrap();
    assert!(ep.base_url.starts_with("http://127.0.0.1:"));
    // list-devices, the GPU try, the CPU start.
    assert_eq!(r.host.spawn_count(), 3);
    assert_eq!(val(&args_of(&r.host, 1), "-ngl"), "999");
    assert_eq!(val(&args_of(&r.host, 2), "-ngl"), "0");
    assert_eq!(
        *r.rec.fallbacks.lock().unwrap(),
        [(FallbackReason::GpuOom, DeviceKind::Gpu)]
    );
    // The job runs on the CPU process: no error anywhere.
    let mut got = String::new();
    let end = stream_chat(
        r.sidecar.http(),
        &ep,
        &payload(),
        64,
        &CancellationToken::new(),
        |t| got = t.to_string(),
    )
    .await
    .unwrap();
    assert_eq!(end, StreamEnd::Done("Xin chào".into()));
    assert!(!r.rec.states.lock().unwrap().contains(&ModelState::Unloaded));
}

#[tokio::test]
async fn ac_044_34_driver_errors_and_unknown_ones_get_their_own_code() {
    for (stderr, want) in [
        (
            "failed to initialize the Vulkan instance",
            FallbackReason::GpuDriver,
        ),
        (
            "MTLCreateSystemDefaultDevice failed",
            FallbackReason::GpuDriver,
        ),
        ("something nobody knows", FallbackReason::GpuUnknown),
        ("", FallbackReason::GpuUnknown),
    ] {
        let r = rig(Behaviour {
            gpu_fail_stderr: Some(stderr.into()),
            ..behaviour()
        });
        r.sidecar
            .endpoint(&config(r.dir.path(), ComputeDevice::Gpu))
            .await
            .unwrap();
        assert_eq!(
            *r.rec.fallbacks.lock().unwrap(),
            [(want, DeviceKind::Gpu)],
            "{stderr}"
        );
    }
}

#[tokio::test]
async fn ac_044_35_after_a_fallback_every_load_is_on_the_cpu_until_the_user_retries() {
    let r = rig(Behaviour {
        gpu_fail_stderr: Some("out of memory".into()),
        ..behaviour()
    });
    let cfg = config(r.dir.path(), ComputeDevice::Gpu);
    r.sidecar.endpoint(&cfg).await.unwrap();
    assert_eq!(r.host.gpu_spawns(), 1);
    for _ in 0..5 {
        r.sidecar.unload_now();
        r.sidecar.endpoint(&cfg).await.unwrap();
    }
    assert_eq!(r.host.gpu_spawns(), 1, "the GPU is not tried again");
    assert!(r.sidecar.gpu_disabled());
    // "Thử lại GPU" (or a changed setting) clears it.
    r.sidecar.clear_gpu_fallback();
    r.sidecar.unload_now();
    r.sidecar.endpoint(&cfg).await.unwrap();
    assert_eq!(r.host.gpu_spawns(), 2);
}

#[tokio::test]
async fn ac_044_36_a_gpu_that_dies_twice_in_a_minute_is_given_up() {
    let r = rig(behaviour());
    let cfg = config(r.dir.path(), ComputeDevice::Gpu);
    r.sidecar.endpoint(&cfg).await.unwrap();
    // First death: restarted on the GPU (AC-004-03).
    r.host.crash();
    r.sidecar.endpoint(&cfg).await.unwrap();
    assert_eq!(r.host.gpu_spawns(), 2);
    assert!(r.rec.fallbacks.lock().unwrap().is_empty());
    // Second death: the next start is on the CPU.
    r.host.crash();
    r.sidecar.endpoint(&cfg).await.unwrap();
    assert_eq!(r.host.gpu_spawns(), 2);
    assert_eq!(
        *r.rec.fallbacks.lock().unwrap(),
        [(FallbackReason::GpuUnstable, DeviceKind::Gpu)]
    );
    let last = r.host.spawns.lock().unwrap().last().unwrap().clone();
    assert_eq!(val(&last, "-ngl"), "0");
}

#[tokio::test]
async fn ac_044_38_the_cpu_start_after_a_gpu_failure_is_allowed_whatever_the_budget() {
    let r = rig(Behaviour {
        gpu_fail_stderr: Some("failed to allocate".into()),
        ..behaviour()
    });
    // Two crashes already in this minute: the GPU failure is the third.
    r.sidecar.note_failure();
    r.sidecar.note_failure();
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    assert_eq!(r.host.gpu_spawns(), 1);
    assert!(r.sidecar.is_alive());
    assert_eq!(
        r.sidecar.running_device().map(|d| d.kind),
        Some(DeviceKind::Cpu)
    );
}

#[tokio::test]
async fn ac_044_43_ready_carries_the_device_and_unloaded_does_not() {
    let r = rig(behaviour());
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    let d = r.rec.ready.lock().unwrap()[0].clone();
    assert_eq!(d.kind, DeviceKind::Gpu);
    assert_eq!(d.backend, Some(crate::compute::GpuBackend::Metal));
    assert_eq!(d.name, "Apple M1");
    assert_eq!(d.threads, 2);
    // The wire form has the fields of AC-044-43.
    let v = serde_json::to_value(&d).unwrap();
    for k in [
        "kind",
        "backend",
        "name",
        "gpu_layers",
        "total_layers",
        "threads",
    ] {
        assert!(v.get(k).is_some(), "{k}");
    }
    assert_eq!(v["kind"], "gpu");
    assert_eq!(v["backend"], "metal");
    // The CPU says so, with no backend.
    r.sidecar
        .apply_device_change(
            &config(r.dir.path(), ComputeDevice::Cpu),
            Duration::from_secs(1),
        )
        .await;
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Cpu))
        .await
        .unwrap();
    let d = r.rec.ready.lock().unwrap()[1].clone();
    assert_eq!(
        (d.kind, d.backend, d.gpu_layers),
        (DeviceKind::Cpu, None, 0)
    );
}

#[tokio::test]
async fn ac_044_46_the_speed_of_the_last_answer_is_kept_in_ram_with_its_device() {
    let r = rig(Behaviour {
        timings_tps: Some(42.7),
        ..behaviour()
    });
    assert!(r.sidecar.last_speed().is_none());
    let ep = r
        .sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    stream_chat(
        r.sidecar.http(),
        &ep,
        &payload(),
        64,
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .unwrap();
    let (tps, kind) = r.sidecar.last_speed().unwrap();
    assert!((tps - 42.7).abs() < 1e-9);
    assert_eq!(kind, DeviceKind::Gpu);
}

#[tokio::test]
async fn ac_044_47_cpu_and_list_devices_use_the_policy_of_before_this_spec() {
    let r = rig(behaviour());
    let cfg = config(r.dir.path(), ComputeDevice::Gpu);
    r.sidecar.endpoint(&cfg).await.unwrap();
    r.sidecar
        .apply_device_change(
            &config(r.dir.path(), ComputeDevice::Cpu),
            Duration::from_secs(1),
        )
        .await;
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Cpu))
        .await
        .unwrap();
    let policies = r.host.policies.lock().unwrap().clone();
    // 0: --list-devices, 1: gpu server, 2: cpu server.
    assert!(!policies[0].gpu_access, "--list-devices");
    assert!(policies[1].gpu_access);
    assert!(!policies[2].gpu_access, "cpu");
    for p in [&policies[0], &policies[2]] {
        assert!(p.read_paths.len() <= 1);
        assert_eq!(p.program, PathBuf::from("llama-server"));
        assert!(p.listen_port.is_some());
    }
    // Same fields as the policy of a server of before SPEC-044 (only the
    // flags SPEC-044 adds differ).
    let base = SandboxPolicy::for_llama(
        &policies[2].program,
        &cfg.model_path,
        &policies[2].scratch_dir,
        policies[2].listen_port.unwrap(),
        policies[2].metal_cache_dir.clone(),
    );
    assert_eq!(policies[2].read_paths, base.read_paths);
    assert_eq!(policies[2].scratch_dir, base.scratch_dir);
    assert_eq!(policies[2].metal_cache_dir, base.metal_cache_dir);
    assert!(!base.gpu_access && !base.hide_metal && !base.capture_output);
}

#[tokio::test]
async fn ac_044_56_a_saved_gpu_choice_without_a_gpu_says_so_once_per_session() {
    let none = Behaviour {
        list_devices_output: Some(
            "Available devices:\n  BLAS: Accelerate (0 MiB, 0 MiB free)\n".to_string(),
        ),
        ..Behaviour::default()
    };
    let r = rig(none.clone());
    let gpu = config(r.dir.path(), ComputeDevice::Gpu);
    r.sidecar.endpoint(&gpu).await.unwrap();
    assert_eq!(val(&args_of(&r.host, 1), "-ngl"), "0", "runs on the CPU");
    assert_eq!(r.rec.no_gpu.load(Ordering::SeqCst), 1);
    for _ in 0..3 {
        r.sidecar.unload_now();
        r.sidecar.endpoint(&gpu).await.unwrap();
    }
    // Changing the setting does not reset it (Q19); nor does the GPU coming
    // and going.
    for setting in [
        ComputeDevice::Cpu,
        ComputeDevice::Hybrid,
        ComputeDevice::Gpu,
    ] {
        let c = config(r.dir.path(), setting);
        r.sidecar
            .apply_device_change(&c, Duration::from_secs(1))
            .await;
        r.sidecar.unload_now();
        r.sidecar.endpoint(&c).await.unwrap();
    }
    assert_eq!(r.rec.no_gpu.load(Ordering::SeqCst), 1, "once per session");
    // `auto` and `cpu` say nothing.
    for setting in [ComputeDevice::Auto, ComputeDevice::Cpu] {
        let r = rig(none.clone());
        r.sidecar
            .endpoint(&config(r.dir.path(), setting))
            .await
            .unwrap();
        assert_eq!(r.rec.no_gpu.load(Ordering::SeqCst), 0, "{setting:?}");
    }
}

#[tokio::test]
async fn ac_044_16_the_saved_choice_is_kept_and_comes_back_with_the_gpu() {
    // No GPU: the effective device is the CPU, and the setting value is not
    // touched by anything here (it lives in `cfg.compute`).
    let b = Behaviour {
        list_devices_output: Some("Available devices:\n".to_string()),
        ..Behaviour::default()
    };
    let r = rig(b);
    let cfg = config(r.dir.path(), ComputeDevice::Hybrid);
    assert_eq!(r.sidecar.effective_device(&cfg).await.kind, DeviceKind::Cpu);
    assert_eq!(cfg.compute, ComputeDevice::Hybrid);
    // AC-044-57: the GPU is back (new detection) and the same choice uses it.
    *r.host.behaviour.lock().unwrap() = behaviour();
    let svc = r.sidecar.compute().unwrap().clone();
    svc.redetect().await;
    assert_eq!(r.sidecar.effective_device(&cfg).await.kind, DeviceKind::Gpu);
}

#[test]
fn ac_044_53_the_compute_code_has_no_network_client() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for f in [
        "compute/mod.rs",
        "compute/detect.rs",
        "compute/gguf.rs",
        "compute_commands.rs",
    ] {
        let text = std::fs::read_to_string(root.join(f)).unwrap();
        // Joined at run time so this file does not trip the scan of AC-027-30.
        for bad in [
            "reqwest".to_string(),
            "hyper".to_string(),
            ["Tcp", "Stream"].concat(),
            ["Udp", "Socket"].concat(),
            ["tokio::", "net"].concat(),
        ] {
            assert!(!text.contains(&bad), "{f} mentions {bad}");
        }
    }
}

#[test]
fn ac_044_40_the_ram_check_knows_nothing_about_the_device() {
    // Unified memory: running on the GPU does not lower what the model needs
    // (SPEC-044 Q8). The check takes the model store only, so no device can
    // change its answer.
    let _check: fn(&crate::models::ModelStore) -> Option<(u64, u64)> =
        crate::pipeline_commands::ram_shortfall;
}

/// The engine's way of asking: the setting is read at every call, like the app does.
struct LiveCfg(Mutex<SidecarConfig>);
impl crate::translate::engine::ConfigSource for LiveCfg {
    fn sidecar_config(&self) -> Result<SidecarConfig> {
        Ok(self.0.lock().unwrap().clone())
    }
}

fn engine_rig(
    b: Behaviour,
) -> (
    Arc<FakeHost>,
    Arc<LiveCfg>,
    Arc<crate::translate::engine::Engine>,
    tempfile::TempDir,
) {
    use crate::translate::context::ContextStore;
    use crate::translate::glossary::GlossaryStore;
    let r = rig(b);
    let cfg = Arc::new(LiveCfg(Mutex::new(config(
        r.dir.path(),
        ComputeDevice::Gpu,
    ))));
    let sidecar = Arc::try_unwrap(r.sidecar).ok().expect("sole owner");
    let engine = Arc::new(crate::translate::engine::Engine::new(
        sidecar,
        cfg.clone(),
        Arc::new(ContextStore::open(r.dir.path().join("ctx.json"))),
        Arc::new(GlossaryStore::open(r.dir.path().join("glossary.json"))),
    ));
    (r.host, cfg, engine, r.dir)
}

struct NoSink;
impl crate::translate::engine::ChunkSink for NoSink {
    fn chunk(&self, _: u64, _: &str) {}
}

fn job(id: u64, text: &str) -> crate::translate::engine::Job {
    crate::translate::engine::Job {
        id,
        text: text.into(),
        source: crate::lang::Lang::Ja,
        target: crate::lang::Lang::Vi,
        previous: vec![],
    }
}

#[tokio::test]
async fn ac_044_29_a_long_stream_survives_a_device_change_and_a_second_job_does_not_reload() {
    let (host, cfg, engine, _dir) = engine_rig(Behaviour {
        pieces: (0..20).map(|i| format!("p{i} ")).collect(),
        delay: Duration::from_millis(40),
        ..behaviour()
    });
    let long = {
        let e = engine.clone();
        tokio::spawn(async move {
            e.translate(&job(1, "一つ目"), &CancellationToken::new(), &NoSink)
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(host.gpu_spawns(), 1);
    // The user picks the CPU while the stream runs.
    cfg.0.lock().unwrap().compute = ComputeDevice::Cpu;
    let apply_cfg = cfg.0.lock().unwrap().clone();
    let e = engine.clone();
    let apply = tokio::spawn(async move {
        e.sidecar()
            .apply_device_change(&apply_cfg, Duration::from_secs(20))
            .await
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    // A second job asks for the process now: it is served by the GPU process,
    // which is not reloaded half way.
    let second = engine
        .translate(&job(2, "二つ目"), &CancellationToken::new(), &NoSink)
        .await;
    assert!(second.is_ok());
    assert_eq!(host.spawn_count(), 2, "list-devices + the one GPU process");
    // The long stream ends with one `done` and no error.
    let done = long.await.unwrap().unwrap().unwrap();
    assert!(done.text.contains("p19"));
    assert!(
        apply.await.unwrap(),
        "the process was replaced after the stream"
    );
    // The next job runs on the CPU.
    engine
        .translate(&job(3, "三つ目"), &CancellationToken::new(), &NoSink)
        .await
        .unwrap();
    let last = host.spawns.lock().unwrap().last().unwrap().clone();
    assert_eq!(val(&last, "-ngl"), "0");
    assert_eq!(host.spawn_count(), 3);
}

#[tokio::test]
async fn ac_044_29_a_job_cut_after_the_grace_runs_again_on_the_new_device() {
    let (host, cfg, engine, _dir) = engine_rig(Behaviour {
        pieces: (0..30).map(|i| format!("q{i} ")).collect(),
        delay: Duration::from_millis(50),
        ..behaviour()
    });
    let long = {
        let e = engine.clone();
        tokio::spawn(async move {
            e.translate(&job(1, "長い"), &CancellationToken::new(), &NoSink)
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    cfg.0.lock().unwrap().compute = ComputeDevice::Cpu;
    let apply_cfg = cfg.0.lock().unwrap().clone();
    // Grace shorter than the stream: it is cut and runs again.
    assert!(
        engine
            .sidecar()
            .apply_device_change(&apply_cfg, Duration::from_millis(300))
            .await
    );
    let done = long.await.unwrap().unwrap().unwrap();
    assert!(done.text.contains("q29"), "one complete answer");
    // list-devices, the GPU process, the CPU process the retry started.
    assert_eq!(host.spawn_count(), 3);
    assert_eq!(host.gpu_spawns(), 1);
    let last = host.spawns.lock().unwrap().last().unwrap().clone();
    assert_eq!(val(&last, "-ngl"), "0");
}

#[tokio::test]
async fn ac_044_05_a_process_of_the_right_configuration_never_looks_for_a_gpu_again() {
    // The probe fails: the first start is on the CPU. Asking again and again
    // must not probe again (no detection in the hot path).
    let r = rig(Behaviour {
        list_devices_exit: Some(1),
        ..Behaviour::default()
    });
    let cfg = config(r.dir.path(), ComputeDevice::Gpu);
    for _ in 0..5 {
        r.sidecar.endpoint(&cfg).await.unwrap();
    }
    assert_eq!(r.host.spawn_count(), 2, "one probe, one server");
    // Another start (the process was freed) does not probe again in this
    // session (AC-044-08, AC-044-68).
    r.sidecar.unload_now();
    r.sidecar.endpoint(&cfg).await.unwrap();
    assert_eq!(r.host.spawn_count(), 3);
}

#[tokio::test]
async fn ac_044_29_a_setting_set_while_nothing_runs_is_used_by_the_next_start() {
    let r = rig(behaviour());
    let gpu = config(r.dir.path(), ComputeDevice::Gpu);
    r.sidecar.endpoint(&gpu).await.unwrap();
    r.sidecar.unload_now();
    // No process, no usable config (no model yet): only the setting is recorded.
    r.sidecar.set_applied(ComputeDevice::Cpu).await;
    r.sidecar.endpoint(&gpu).await.unwrap();
    let last = r.host.spawns.lock().unwrap().last().unwrap().clone();
    assert_eq!(val(&last, "-ngl"), "0");
}

#[tokio::test]
async fn ac_044_29_a_request_that_slips_in_while_the_change_waits_for_the_lock_is_not_cut() {
    let r = rig(behaviour());
    r.sidecar
        .endpoint(&config(r.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    let cpu = config(r.dir.path(), ComputeDevice::Cpu);
    // Hold the start lock: the change reaches the lock with no request, then a
    // request becomes busy before the lock is released.
    let guard = r.sidecar.start.lock().await;
    let s = r.sidecar.clone();
    let c = cpu.clone();
    let apply =
        tokio::spawn(async move { s.apply_device_change(&c, Duration::from_secs(10)).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let busy = r.sidecar.busy();
    drop(guard);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !apply.is_finished(),
        "waits for the request that slipped in"
    );
    assert_eq!(
        r.sidecar.running_device().map(|d| d.kind),
        Some(DeviceKind::Gpu)
    );
    drop(busy);
    assert!(apply.await.unwrap());
}

// ---- SPEC-044 §4.10: the translation (T) and the explanation (E) process ----

struct Pair {
    t: Rig,
    e: Arc<Sidecar>,
    e_host: Arc<FakeHost>,
    e_rec: Arc<Rec>,
}

/// T from `rig(b_t)`; E on its own fake host (`b_e`) but the same `ComputeService`.
fn pair(b_t: Behaviour, b_e: Behaviour) -> Pair {
    let t = rig(b_t);
    let root = std::fs::canonicalize(t.dir.path()).unwrap();
    let e_host = FakeHost::new(b_e);
    let e = Sidecar::new(
        e_host.clone(),
        PathBuf::from("llama-server"),
        root.join("e.pid"),
    )
    .with_health_timeout(Duration::from_secs(5))
    .with_scratch_dir(root.join("e-scratch"))
    .with_user_cache_dir(Some(root.join("cache")))
    .with_compute(t.sidecar.compute().unwrap().clone());
    let e_rec = Arc::new(Rec::default());
    e.set_events(e_rec.clone());
    Pair {
        t,
        e: Arc::new(e),
        e_host,
        e_rec,
    }
}

fn e_config(dir: &Path, compute: ComputeDevice) -> SidecarConfig {
    let path = dir.join("e.gguf");
    std::fs::write(&path, b"gguf").unwrap();
    SidecarConfig {
        model_id: "e".into(),
        model_path: path,
        ..config(dir, compute)
    }
}

fn probes(h: &FakeHost) -> usize {
    h.spawns
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.as_slice() == ["--list-devices"])
        .count()
}

#[tokio::test]
async fn ac_044_61_each_process_has_the_whole_gpu_budget_in_concurrent_mode() {
    let p = pair(behaviour(), behaviour());
    p.t.sidecar
        .endpoint(&config(p.t.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    let cfg = e_config(p.t.dir.path(), ComputeDevice::Gpu);
    // B is worked out from the same `free_mib` for E (12123 -> B = 10398),
    // without taking T's model off it.
    let d = p.e.effective_device(&cfg).await;
    assert_eq!(d.kind, DeviceKind::Gpu);
    assert_eq!(crate::compute::budget_mib(12123), 10398);
    p.e.endpoint(&cfg).await.unwrap();
    let a = args_of(&p.e_host, p.e_host.spawn_count() - 1);
    assert_eq!(val(&a, "-ngl"), "999");
    assert_eq!(val(&a, "--device"), "MTL0");
}

#[tokio::test]
async fn ac_044_62_one_detection_serves_both_processes() {
    let p = pair(behaviour(), behaviour());
    p.t.sidecar
        .endpoint(&config(p.t.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    p.e.endpoint(&e_config(p.t.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    assert_eq!(probes(&p.t.host) + probes(&p.e_host), 1);
}

#[tokio::test]
async fn ac_044_63_e_starts_on_the_cpu_after_t_fell_back() {
    let p = pair(
        Behaviour {
            gpu_fail_stderr: Some("failed to allocate".into()),
            ..behaviour()
        },
        behaviour(),
    );
    p.t.sidecar
        .endpoint(&config(p.t.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    assert_eq!(p.t.rec.fallbacks.lock().unwrap().len(), 1);
    p.e.endpoint(&e_config(p.t.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    assert_eq!(p.e_host.gpu_spawns(), 0, "E never tries the GPU");
    assert_eq!(val(&args_of(&p.e_host, 0), "-ngl"), "0");
    assert!(p.e_rec.fallbacks.lock().unwrap().is_empty(), "no new event");
    assert!(p.e.gpu_disabled() && p.t.sidecar.gpu_disabled());
}

#[tokio::test]
async fn ac_044_64_e_falling_back_does_not_restart_t_and_turns_the_gpu_off_for_both() {
    let p = pair(
        Behaviour {
            pieces: (0..12).map(|i| format!("w{i} ")).collect(),
            delay: Duration::from_millis(40),
            ..behaviour()
        },
        Behaviour {
            gpu_fail_stderr: Some("out of memory".into()),
            ..behaviour()
        },
    );
    let t_cfg = config(p.t.dir.path(), ComputeDevice::Gpu);
    let t_ep = p.t.sidecar.endpoint(&t_cfg).await.unwrap();
    let t_spawns = p.t.host.spawn_count();
    // A translation is streaming on T while E falls back.
    let stream = {
        let http = p.t.sidecar.http().clone();
        let ep = t_ep.clone();
        tokio::spawn(async move {
            stream_chat(
                &http,
                &ep,
                &payload(),
                64,
                &CancellationToken::new(),
                |_| {},
            )
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(120)).await;
    p.e.endpoint(&e_config(p.t.dir.path(), ComputeDevice::Gpu))
        .await
        .unwrap();
    assert_eq!(
        *p.e_rec.fallbacks.lock().unwrap(),
        [(FallbackReason::GpuOom, DeviceKind::Gpu)]
    );
    // The running stream ends with exactly one `done` (the whole answer).
    match stream.await.unwrap().unwrap() {
        StreamEnd::Done(text) => assert!(text.contains("w11"), "{text}"),
        other => panic!("expected one done, got {other:?}"),
    }
    // T is untouched and still serves.
    assert_eq!(p.t.host.spawn_count(), t_spawns);
    assert_eq!(
        p.t.sidecar.endpoint(&t_cfg).await.unwrap().base_url,
        t_ep.base_url
    );
    assert!(p.t.sidecar.gpu_disabled(), "the same flag for both");
    // The next start of T (after it was freed) is on the CPU.
    p.t.sidecar.unload_now();
    p.t.sidecar.endpoint(&t_cfg).await.unwrap();
    let last = p.t.host.spawns.lock().unwrap().last().unwrap().clone();
    assert_eq!(val(&last, "-ngl"), "0");
    assert!(p.t.rec.fallbacks.lock().unwrap().is_empty());
}

#[tokio::test]
async fn ac_044_65_a_death_of_each_process_gives_up_the_gpu_for_both() {
    let p = pair(behaviour(), behaviour());
    let t_cfg = config(p.t.dir.path(), ComputeDevice::Gpu);
    let e_cfg = e_config(p.t.dir.path(), ComputeDevice::Gpu);
    p.t.sidecar.endpoint(&t_cfg).await.unwrap();
    p.e.endpoint(&e_cfg).await.unwrap();
    // T dies once: restarted on the GPU.
    p.t.host.crash();
    p.t.sidecar.endpoint(&t_cfg).await.unwrap();
    assert_eq!(p.t.host.gpu_spawns(), 2);
    assert!(!p.t.sidecar.gpu_disabled());
    // E dies: the second death in the minute (counted together) turns it off.
    p.e_host.crash();
    p.e.endpoint(&e_cfg).await.unwrap();
    assert_eq!(
        *p.e_rec.fallbacks.lock().unwrap(),
        [(FallbackReason::GpuUnstable, DeviceKind::Gpu)]
    );
    assert!(p.t.sidecar.gpu_disabled());
    assert_eq!(
        val(&args_of(&p.e_host, p.e_host.spawn_count() - 1), "-ngl"),
        "0"
    );
}

#[tokio::test]
async fn ac_044_66_retrying_the_gpu_or_changing_the_setting_clears_the_flag_for_both() {
    for by_setting in [false, true] {
        let p = pair(behaviour(), behaviour());
        let t_cfg = config(p.t.dir.path(), ComputeDevice::Gpu);
        let e_cfg = e_config(p.t.dir.path(), ComputeDevice::Gpu);
        p.t.sidecar.endpoint(&t_cfg).await.unwrap();
        p.e.endpoint(&e_cfg).await.unwrap();
        p.t.sidecar.compute().unwrap().disable_gpu();
        assert!(p.t.sidecar.gpu_disabled() && p.e.gpu_disabled());
        if by_setting {
            // Changing the setting (here to `hybrid`, same launch on this model).
            let h = config(p.t.dir.path(), ComputeDevice::Hybrid);
            p.t.sidecar
                .apply_device_change(&h, Duration::from_secs(1))
                .await;
        } else {
            p.t.sidecar.clear_gpu_fallback();
        }
        assert!(!p.t.sidecar.gpu_disabled() && !p.e.gpu_disabled());
        // Each process tries the GPU at its next start.
        p.e.unload_now();
        p.e.endpoint(&e_cfg).await.unwrap();
        assert_eq!(p.e_host.gpu_spawns(), 2, "by_setting = {by_setting}");
    }
}

#[tokio::test]
async fn ac_044_68_after_a_failed_detection_the_starts_run_on_the_cpu_without_probing() {
    let p = pair(
        Behaviour {
            list_devices_hang: true,
            ..behaviour()
        },
        behaviour(),
    );
    let cfg = config(p.t.dir.path(), ComputeDevice::Gpu);
    // The probe hangs; shorten the wait for the test.
    let svc = Arc::new(
        ComputeService::new(
            p.t.host.clone(),
            PathBuf::from("llama-server"),
            p.t.dir.path().join("probe2"),
        )
        .with_supported(true)
        .with_data_dir(p.t.dir.path())
        .with_user_cache_dir(Some(p.t.dir.path().join("cache")))
        .with_timeout(Duration::from_millis(100)),
    );
    let s = Sidecar::new(
        p.t.host.clone(),
        PathBuf::from("llama-server"),
        p.t.dir.path().join("s2.pid"),
    )
    .with_health_timeout(Duration::from_secs(5))
    .with_scratch_dir(p.t.dir.path().join("s2-scratch"))
    .with_user_cache_dir(Some(p.t.dir.path().join("cache")))
    .with_compute(svc.clone());
    for _ in 0..3 {
        s.endpoint(&cfg).await.unwrap();
        s.unload_now();
    }
    assert_eq!(probes(&p.t.host), 1, "only the first start probed");
    assert_eq!(p.t.host.gpu_spawns(), 0, "all loads on the CPU");
    assert!(
        !p.t.dir
            .path()
            .join(["compute-", "devices.json"].concat())
            .exists()
    );
    // Opening Settings looks again, once.
    svc.detect_for_settings().await;
    assert_eq!(probes(&p.t.host), 2);
    // A new service (the app opened again) probes at its first start.
    let svc2 = ComputeService::new(
        p.t.host.clone(),
        PathBuf::from("llama-server"),
        p.t.dir.path().join("probe3"),
    )
    .with_supported(true)
    .with_data_dir(p.t.dir.path())
    .with_user_cache_dir(Some(p.t.dir.path().join("cache")))
    .with_timeout(Duration::from_millis(100));
    svc2.detect().await;
    assert_eq!(probes(&p.t.host), 3);
}
