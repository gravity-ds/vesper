use std::net::SocketAddr;
use std::time::Duration;

use vesper_relay::{RelayState, Verifier};

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "vesper_relay=info,tower_http=info".into()),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    let host = arg_value(&args, "--host").unwrap_or_else(|| "127.0.0.1".to_string());
    let port: u16 = arg_value(&args, "--port")
        .and_then(|v| v.parse().ok())
        .unwrap_or(8787);
    let allow_unverified = args.iter().any(|a| a == "--allow-unverified");

    let verifier = if allow_unverified {
        tracing::warn!("ticket verification disabled (--allow-unverified): do not expose publicly");
        Verifier::AllowAll
    } else {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .expect("failed to build HTTP client");
        Verifier::Jellyfin(http)
    };

    let app = RelayState::new(verifier).router();
    let addr: SocketAddr = format!("{host}:{port}").parse().expect("invalid host/port");
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("cannot bind relay address");
    tracing::info!("vesper-relay listening on ws://{addr}/ws (health: http://{addr}/health)");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("relay server failed");
}
