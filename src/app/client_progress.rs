use super::*;
use crate::{http, library::Task};
use axum::{Router, routing::get_service};
use clap::Parser;
use serde_json::{Value, json};
use tokio::{net::TcpListener, process::Command, time::timeout};

fn status_app() -> Result<Arc<App>> {
    let config = Config::try_parse_from([
        "api",
        "--data-dir",
        ".",
        "--engine",
        "unused",
        "--converter",
        "unused",
        "--wordlists",
        "unused",
    ])?;
    Ok(Arc::new(App {
        shutdown: config.shutdown.clone(),
        config,
        store: Store::open(Path::new(":memory:"))?,
        mutation: Mutex::new(()),
        uploads: Semaphore::new(0),
        changed: Notify::new(),
        resources: RwLock::new(Resources::default()),
        capabilities: Value::Null,
        converter_version: String::new(),
        library_gate: Arc::new(Semaphore::new(0)),
        library_cancel: Mutex::new(None),
        _ownership: tempfile::tempfile()?,
    }))
}

#[tokio::test]
#[ignore = "Requires WIFI_TEST_CLIENT pointing to the client executable"]
async fn client_reads_stored_progress() -> Result<()> {
    let client = std::env::var_os("WIFI_TEST_CLIENT").context("Missing WIFI_TEST_CLIENT")?;
    let payload = json!({
        "id": "00000000-0000-4000-8000-000000000001",
        "operation": {"action": "download", "catalog_id": "fixture"},
        "state": "completed", "created_at_ms": "1000", "updated_at_ms": "2000",
        "progress": {"schema_version": 2, "type": "progress", "phase": "Verifying archive",
                     "done": 24, "total": 24, "unit": "bytes", "total_estimated": false},
        "result": null, "error": null
    });
    let app = status_app()?;
    app.store
        .save_task(&serde_json::from_value::<Task>(payload.clone())?)?;
    let routes = Router::new().route("/v2/library/task", get_service(http::router(app)));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(listener, routes).await });
    for flags in [&[][..], &["--details"], &["--watch"], &["--json"]] {
        let mut command = Command::new(&client);
        command
            .args(["--server", &url, "wordlists", "task"])
            .args(flags)
            .kill_on_drop(true);
        let output = timeout(Duration::from_secs(10), command.output()).await??;
        anyhow::ensure!(
            output.status.success(),
            "Client {flags:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        if flags == ["--json"] {
            assert_eq!(serde_json::from_slice::<Value>(&output.stdout)?, payload);
        } else {
            let text = String::from_utf8(output.stdout)?;
            assert!(
                text.contains("Verifying archive: 24 / 24 bytes"),
                "{flags:?}: {text}"
            );
        }
    }
    server.abort();
    Ok(())
}
