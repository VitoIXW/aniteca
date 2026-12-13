use aniteca::{
    config::Config,
    web::{Estado, router},
};
use std::sync::Arc;

fn filtro_logs() -> tracing_subscriber::EnvFilter {
    tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(filtro_logs())
        .init();

    let config = Config::from_env()?;
    let pool = aniteca::db::abrir(&config.db).await?;
    let direccion = format!("0.0.0.0:{}", config.puerto);
    let listener = tokio::net::TcpListener::bind(&direccion).await?;
    let estado = Estado {
        config: Arc::new(config),
        pool,
        intentos: Arc::new(aniteca::web::Intentos::default()),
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

#[cfg(test)]
mod pruebas {
    #[test]
    fn filtro_por_defecto_sin_rust_log() {
        if std::env::var_os("ANITECA_TEST_FILTRO").is_some() {
            assert_eq!(super::filtro_logs().to_string(), "info");
            return;
        }
        let salida = std::process::Command::new(std::env::current_exe().unwrap())
            .env_remove("RUST_LOG")
            .env("ANITECA_TEST_FILTRO", "1")
            .args(["--exact", "pruebas::filtro_por_defecto_sin_rust_log"])
            .output()
            .unwrap();
        assert!(
            salida.status.success(),
            "{}",
            String::from_utf8_lossy(&salida.stderr)
        );
    }
}
