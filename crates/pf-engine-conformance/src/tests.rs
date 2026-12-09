use super::*;
use pf_engine::mock::MockEngine;
use std::path::{Path, PathBuf};

fn hw() -> HardwareProfile {
    HardwareProfile { os: "linux".into(), arch: "x86_64".into(), cpu_threads: 2, ram_mb: 4096, cpu_features: vec!["avx2".into()], ..Default::default() }
}

fn fake_server() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lab/e2e/engines/fake-llama-server.py").canonicalize().unwrap()
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pf-conf-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[tokio::test]
async fn the_mock_engine_passes() {
    let r = run(&MockEngine::new("4"), &ModelSpec { name: "m".into(), ..Default::default() }, &hw(), &Opts { checks_files: false, ..Default::default() }).await;
    assert!(r.passed(), "{}", r.text());
}

/// llama.cpp's adapter with a stand-in llama-server (same flags and API): the whole contract,
/// its own process started and stopped.
#[tokio::test]
async fn llama_cpp_passes() {
    let d = temp("llama");
    let build = d.join("build");
    std::fs::create_dir_all(&build).unwrap();
    std::fs::write(build.join("llama-server"), format!("#!/bin/sh\nexec python3 -I {} \"$@\"\n", fake_server().display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(build.join("llama-server"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let model = d.join("m.gguf");
    std::fs::write(&model, b"GGUF\x03\x00\x00\x00pretend").unwrap();
    let sha = pf_engine_llamacpp::sha256_file(&model).unwrap();
    let a = pf_engine_llamacpp::LlamaCpp::with(d.join("run"), false, "fake");
    let spec = ModelSpec {
        name: "qwen3-0.6b".into(),
        path: model,
        sha256: sha,
        engine_dir: build,
        port: free_port(),
        key: "k-0123456789".into(),
        ctx: 1024,
        parallel: 1,
        threads: 1,
        ..Default::default()
    };
    let r = run(&a, &spec, &hw(), &Opts { start_within: Duration::from_secs(20), ..Default::default() }).await;
    assert!(r.passed(), "{}", r.text());
}

/// Every server flavor (LocalAI, vLLM, GPUStack, exo, distributed-llama) through the OpenAI
/// adapter, against a server that speaks the API: attach, health, answers, detach.
#[tokio::test]
async fn openai_servers_pass() {
    let d = temp("openai");
    std::fs::write(d.join("m.gguf"), b"GGUF").unwrap();
    std::fs::write(d.join("key"), "k-0123456789").unwrap();
    let port = free_port();
    let mut child = std::process::Command::new("python3")
        .arg("-I")
        .arg(fake_server())
        .args([
            "-m",
            &d.join("m.gguf").display().to_string(),
            "--port",
            &port.to_string(),
            "--api-key-file",
            &d.join("key").display().to_string(),
            "--alias",
            "served-model",
        ])
        .spawn()
        .unwrap();
    for _ in 0..50 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let base = format!("http://127.0.0.1:{port}/v1");
    let spec = ModelSpec { name: "served-model".into(), key: "k-0123456789".into(), ..Default::default() };
    let opts = Opts { owns_process: false, checks_files: false, start_within: Duration::from_secs(10) };
    for f in pf_engine_openai::FLAVORS {
        let a = pf_engine_openai::Endpoint::new(f.id, &base).unwrap();
        let r = run(&a, &spec, &hw(), &opts).await;
        assert!(r.passed(), "{}", r.text());
    }
    // A wrong key, or a model the server does not offer: it does not start.
    let a = pf_engine_openai::Endpoint::new("vllm", &base).unwrap();
    let bad = run(&a, &ModelSpec { key: "wrong".into(), ..spec.clone() }, &hw(), &opts).await;
    assert!(!bad.passed());
    let missing = run(&a, &ModelSpec { name: "not-here".into(), ..spec.clone() }, &hw(), &opts).await;
    assert!(!missing.passed());
    child.kill().ok();
    child.wait().ok();
    let _ = std::fs::remove_dir_all(&d);
}

/// The checks catch an engine that breaks the contract (here: nothing at the address).
#[tokio::test]
async fn a_broken_engine_fails() {
    let a = pf_engine_openai::Endpoint::new("localai", &format!("http://127.0.0.1:{}/v1", free_port())).unwrap();
    let r = run(&a, &ModelSpec::default(), &hw(), &Opts { owns_process: false, checks_files: false, start_within: Duration::from_secs(2) }).await;
    assert!(!r.passed());
}
