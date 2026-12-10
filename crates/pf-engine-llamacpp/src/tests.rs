use super::*;
use futures_util::StreamExt;

fn prepared(dir: &Path) -> PreparedModel {
    PreparedModel {
        spec: ModelSpec {
            name: "qwen3-0.6b".into(),
            path: dir.join("m.gguf"),
            sha256: String::new(),
            engine_dir: dir.into(),
            port: 7710,
            key: "k".into(),
            ctx: 2048,
            parallel: 1,
            threads: 2,
            memory_max_mb: 1500,
            ..Default::default()
        },
        program: dir.join("llama-server"),
        backend: "cpu".into(),
    }
}

#[test]
fn hardened_unit() {
    let m = prepared(Path::new("/var/lib/pf-engine/llama.cpp/abc"));
    let u = unit_text(&m, Path::new("/var/lib/pf-agent/engine/engine.key"));
    for want in [
        "DynamicUser=yes",
        "ProtectSystem=strict",
        "PrivateTmp=yes",
        "NoNewPrivileges=yes",
        "MemoryMax=1500M",
        "TimeoutStopSec=8",
        "LoadCredential=key:/var/lib/pf-agent/engine/engine.key",
        "--api-key-file ${CREDENTIALS_DIRECTORY}/key",
        "--alias qwen3-0.6b",
        "-np 1",
    ] {
        assert!(u.contains(want), "{want} missing in\n{u}");
    }
    assert!(!u.contains(" k\n") && !u.contains("--api-key k"), "the key itself never goes in the unit");
}

#[test]
fn metrics() {
    let t = "# HELP x\nllamacpp:prompt_tokens_seconds 100.5\nllamacpp:predicted_tokens_seconds 12.25\nllamacpp:requests_processing 2\n";
    assert_eq!(parse_metrics(t), (12.25, 2));
    assert_eq!(parse_metrics(""), (0.0, 0));
}

#[test]
fn program_choice() {
    let d = std::env::temp_dir().join(format!("pf-llama-pick-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    assert!(pick_program(&d, true).is_err());
    std::fs::write(d.join("llama-server"), "").unwrap();
    assert_eq!(pick_program(&d, true).unwrap().1, "cpu");
    std::fs::write(d.join("llama-server-avx2"), "").unwrap();
    assert_eq!(pick_program(&d, true).unwrap().1, "cpu-avx2");
    assert_eq!(pick_program(&d, false).unwrap().1, "cpu", "no AVX2: the build for any x86-64");
    std::fs::remove_dir_all(&d).unwrap();
}

#[tokio::test]
async fn prepare_checks_the_model() {
    let d = std::env::temp_dir().join(format!("pf-llama-prep-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("llama-server"), "").unwrap();
    std::fs::write(d.join("m.gguf"), "GGUF").unwrap();
    let e = LlamaCpp::with(d.clone(), false, "test");
    let mut spec = prepared(&d).spec;
    spec.sha256 = sha256_file(&d.join("m.gguf")).unwrap();
    assert!(e.prepare(&spec).await.is_ok());
    spec.sha256 = "00".repeat(32);
    assert!(e.prepare(&spec).await.unwrap_err().to_string().contains("SHA-256"));
    std::fs::remove_dir_all(&d).unwrap();
}

/// A program that ignores SIGTERM: stop() still frees it within 10 seconds.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn stop_kills_within_ten_seconds() {
    let d = std::env::temp_dir().join(format!("pf-llama-stop-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let prog = d.join("llama-server");
    std::fs::write(&prog, "#!/bin/sh\ntrap '' TERM\nwhile :; do sleep 1; done\n").unwrap();
    std::fs::set_permissions(&prog, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let e = LlamaCpp::with(d.clone(), false, "test");
    let h = e.start(&prepared(&d), ShardRole::Single).await.unwrap();
    let pid = h.pid.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(alive(pid));
    let t = std::time::Instant::now();
    e.stop(h).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!alive(pid), "the engine is gone");
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    let key = std::fs::metadata(d.join("engine.key")).unwrap();
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&key.permissions()) & 0o777, 0o600);
    std::fs::remove_dir_all(&d).unwrap();
}

/// The gateway's side: health, metrics and a streamed answer from a pretend llama-server,
/// which turns away a wrong key.
#[tokio::test]
async fn infer_and_health_over_http() {
    use axum::{http::HeaderMap, routing::get, routing::post, Router};
    fn ok(h: &HeaderMap) -> bool {
        h.get("authorization").and_then(|v| v.to_str().ok()) == Some("Bearer secret")
    }
    let app = Router::new()
        .route("/health", get(|| async { "{\"status\":\"ok\"}" }))
        .route(
            "/metrics",
            get(|h: HeaderMap| async move {
                if ok(&h) {
                    "llamacpp:predicted_tokens_seconds 9.5\nllamacpp:requests_processing 1\n".to_string()
                } else {
                    String::new()
                }
            }),
        )
        .route(
            "/v1/chat/completions",
            post(|h: HeaderMap, body: String| async move {
                if !ok(&h) {
                    return (axum::http::StatusCode::UNAUTHORIZED, "no".to_string());
                }
                let v: serde_json::Value = serde_json::from_str(&body).unwrap();
                let parts = pf_engine::mock::openai_answer("m", "two plus two is four", v["stream"].as_bool().unwrap_or(false));
                (axum::http::StatusCode::OK, parts.iter().map(|b| String::from_utf8_lossy(b).to_string()).collect())
            }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let e = LlamaCpp::remote();
    let h = EngineHandle { url: format!("http://{addr}"), key: "secret".into(), pid: None, unit: None };
    let hl = e.health(&h).await.unwrap();
    assert!(hl.loaded && hl.busy == 1 && hl.tokens_per_sec == 9.5);
    let mut s = e.infer(&h, serde_json::json!({"model": "m", "stream": true, "messages": []})).await.unwrap();
    let mut all = String::new();
    while let Some(b) = s.next().await {
        all.push_str(&String::from_utf8_lossy(&b.unwrap()));
    }
    assert!(all.contains("four") && all.contains("[DONE]"));
    let bad = EngineHandle { key: "wrong".into(), ..h };
    match e.infer(&bad, serde_json::json!({})).await {
        Err(x) => assert!(x.to_string().contains("401"), "{x}"),
        Ok(_) => panic!("a wrong key gets in"),
    }
}

#[test]
fn shard_flags_and_worker_unit() {
    let mut m = prepared(Path::new("/var/lib/pf-engine/llama.cpp/abc"));
    assert_eq!(head_args(&["10.42.1.0:50052".into(), "10.42.2.0:50052".into()]), ["--rpc", "10.42.1.0:50052,10.42.2.0:50052", "-ngl", "999"]);
    assert!(head_args(&[]).is_empty());
    m.spec.bind = "10.42.1.0".into();
    m.spec.port = 50052;
    m.program = "/x/rpc-server".into();
    let u = rpc_unit_text(&m);
    assert!(u.contains("ExecStart=/x/rpc-server -H 10.42.1.0 -p 50052") && u.contains("DynamicUser=yes") && u.contains("MemoryMax=1500M"), "{u}");
    assert!(!u.contains("0.0.0.0"), "a worker never listens on every address");
    let k = unit_text_with(&prepared(Path::new("/d")), Path::new("/k"), &["10.42.1.0:50052".into()]);
    assert!(k.contains("--rpc 10.42.1.0:50052 -ngl 999"), "{k}");
}

#[tokio::test]
async fn listening_ports_from_the_kernel() {
    // A socket bound but not listening holds its port: no other test running at the same
    // time can take it between the two checks (dropping a listener freed it for them).
    let sock = tokio::net::TcpSocket::new_v4().unwrap();
    sock.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = sock.local_addr().unwrap().port();
    assert!(!listening(port));
    let l = sock.listen(8).unwrap();
    assert!(listening(port));
    drop(l);
}

#[test]
fn pipe_lines_and_unit() {
    let mut m = prepared(Path::new("/var/lib/pf-engine/llama.cpp/abc"));
    m.program = PathBuf::from("/var/lib/pf-engine/llama.cpp/abc/pf-pipe-avx2");
    m.spec.layers = "part:1:4000,2000".into();
    m.spec.bind = "10.42.1.0".into();
    m.spec.group_key = "0123456789abcdef0123".into();
    assert!(is_pipe(&m.program) && !is_pipe(Path::new("/x/llama-server")));
    let w = pipe_worker_args(&m, "${CREDENTIALS_DIRECTORY}/group").join(" ");
    assert_eq!(w, "worker --model /var/lib/pf-engine/llama.cpp/abc/m.gguf --layers part:1:4000,2000 --host 10.42.1.0 --port 7710 --key-file ${CREDENTIALS_DIRECTORY}/group --threads 2");
    let h = pipe_head_args(&m, &["10.42.1.0:50052".into()], "G", "K").join(" ");
    assert!(h.starts_with("head ") && h.contains("--workers 10.42.1.0:50052") && h.contains("--api-key-file K") && h.contains("--key-file G"), "{h}");
    let u = pipe_unit_text(&m, &pipe_worker_args(&m, "${CREDENTIALS_DIRECTORY}/group"), &[("group", Path::new("/run/g.key"))]);
    assert!(u.contains("LoadCredential=group:/run/g.key") && u.contains("DynamicUser=yes") && u.contains("MemoryMax=1500M"), "{u}");
    assert!(!u.contains(&m.spec.group_key), "the key never in the unit");
}
