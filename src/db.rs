use std::{path::Path, str::FromStr};

use anyhow::Result;
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};

pub async fn abrir(ruta: &Path) -> Result<SqlitePool> {
    let opciones = SqliteConnectOptions::from_str(&format!("sqlite://{}", ruta.display()))?
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal);
    let pool = SqlitePoolOptions::new().connect_with(opciones).await?;
    sqlx::migrate!().run(&pool).await?;
    Ok(pool)
}

pub async fn en_memoria() -> SqlitePool {
    let opciones = SqliteConnectOptions::from_str("sqlite::memory:")
        .expect("URL SQLite válida")
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opciones)
        .await
        .expect("SQLite en memoria disponible");
    sqlx::migrate!()
        .run(&pool)
        .await
        .expect("migraciones válidas");
    pool
}
