use aniteca::{
    config::Config,
    web::{Estado, router},
};
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let config = Config::from_env()?;
    let direccion = format!("0.0.0.0:{}", config.puerto);
    let listener = tokio::net::TcpListener::bind(&direccion).await?;
    let estado = Estado {
        config: Arc::new(config),
    };

    tracing::info!(%direccion, "Servidor iniciado");
    axum::serve(listener, router(estado))
        .with_graceful_shutdown(apagado())
        .await?;
    Ok(())
}

async fn apagado() {
    #[cfg(unix)]
    {
        let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("No se pudo escuchar SIGTERM");
        tokio::select! {
            _ = sigterm.recv() => {},
            _ = tokio::signal::ctrl_c() => {},
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c()
        .await
        .expect("No se pudo escuchar Ctrl+C");
    tracing::info!("Apagando servidor");
}
