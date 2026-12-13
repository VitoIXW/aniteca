use aniteca::{
    comprobador::Comprobador,
    config::Config,
    fuente::{
        anies::{AniEs, Limites},
        cache::ConCache,
    },
    metadatos,
    web::{Estado, router},
};
use std::{
    io::{self, BufRead, IsTerminal, Write},
    sync::Arc,
};

fn filtro_logs() -> tracing_subscriber::EnvFilter {
    tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(filtro_logs())
        .init();

    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    if !argumentos.is_empty() {
        let resultado = ejecutar_comando(&argumentos).await;
        if let Err(error) = resultado {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }

    let config = Config::from_env()?;
    let pool = aniteca::db::abrir(&config.db).await?;
    let anies = AniEs::new(config.anies.clone(), Limites::from(&config));
    let fuente = Arc::new(ConCache::new(
        Arc::new(anies.clone()),
        Arc::new(anies.automatica()),
    ));
    let direccion = format!("0.0.0.0:{}", config.puerto);
    let listener = tokio::net::TcpListener::bind(&direccion).await?;
    let comprobador = Comprobador::new();
    let _tarea = comprobador.lanzar(pool.clone(), fuente.clone(), config.clone());
    let estado = Estado {
        config: Arc::new(config),
        pool,
        intentos: Arc::new(aniteca::web::Intentos::default()),
        fuente,
        cliente: metadatos::cliente(),
        portadas: Arc::new(metadatos::CachePortadas::default()),
        comprobador,
    };

    tracing::info!(%direccion, "Servidor iniciado");
    axum::serve(listener, router(estado))
        .with_graceful_shutdown(apagado())
        .await?;
    Ok(())
}

async fn ejecutar_comando(argumentos: &[String]) -> anyhow::Result<()> {
    let [comando, nombre] = argumentos else {
        anyhow::bail!("Uso: aniteca restablecer <usuario>");
    };
    if comando != "restablecer" {
        anyhow::bail!("Uso: aniteca restablecer <usuario>");
    }
    let terminal = io::stdin().is_terminal();
    let contrasena = leer_contrasena("Contraseña nueva: ", terminal)?;
    if terminal {
        let repetida = leer_contrasena("Repetir contraseña: ", true)?;
        if contrasena != repetida {
            anyhow::bail!("Las contraseñas no coinciden");
        }
    }
    let config = Config::from_env()?;
    let pool = aniteca::db::abrir(&config.db).await?;
    aniteca::cli::restablecer(&pool, nombre, &contrasena).await?;
    println!("Contraseña restablecida");
    Ok(())
}

fn leer_contrasena(indicacion: &str, terminal: bool) -> anyhow::Result<String> {
    if terminal {
        eprint!("{indicacion}");
        io::stderr().flush()?;
    }
    let mut linea = String::new();
    if io::stdin().lock().read_line(&mut linea)? == 0 {
        anyhow::bail!("No se recibió una contraseña");
    }
    Ok(linea.trim_end_matches(['\r', '\n']).to_owned())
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
