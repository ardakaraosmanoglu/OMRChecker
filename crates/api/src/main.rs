use omr_api::{App, Config};
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

fn main() -> std::io::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let colours = std::io::IsTerminal::is_terminal(&std::io::stdout());
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(colours)
        .init();
    // `omr-api health` lets a container check itself without any other program in the image
    let port = std::env::var("OMR_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    if std::env::args().nth(1).as_deref() == Some("health") {
        return check(port);
    }
    let config = Config::from_env();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        // sheets are read on blocking threads; these only move bytes
        .worker_threads(config.workers.clamp(1, 4))
        .enable_all()
        .build()?;
    runtime.block_on(serve(config, port))
}

async fn serve(config: Config, port: u16) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    tracing::info!(
        port,
        workers = config.workers,
        max_requests = config.max_requests,
        "listening"
    );
    let app = App::new(config);
    let router = app.router();
    let mut terminate = signal(SignalKind::terminate())?;
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            tracing::info!("finishing open requests");
            app.stop();
        })
        .await
}

fn check(port: u16) -> std::io::Result<()> {
    use std::io::{Error, Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;
    stream.write_all(b"GET /api/health HTTP/1.0\r\n\r\n")?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    match answer.contains(" 200 ") {
        true => Ok(()),
        false => Err(Error::other("not healthy")),
    }
}
