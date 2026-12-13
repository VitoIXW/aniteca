use sqlx::{Row, SqlitePool};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marca {
    pub viendo: bool,
    pub esperando: bool,
    pub luego: bool,
}

pub async fn marcar_luego(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    activo: bool,
) -> Result<(), sqlx::Error> {
    if activo {
        let mut tx = pool.begin().await?;
        sqlx::query("DELETE FROM seguimientos WHERE usuario_id = ? AND titulo = ?")
            .bind(usuario_id)
            .bind(titulo)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO para_ver_luego(usuario_id, titulo, desde) VALUES (?, ?, unixepoch()) ON CONFLICT(usuario_id, titulo) DO NOTHING")
            .bind(usuario_id).bind(titulo).execute(&mut *tx).await?;
        tx.commit().await?;
    } else {
        sqlx::query("DELETE FROM para_ver_luego WHERE usuario_id = ? AND titulo = ?")
            .bind(usuario_id)
            .bind(titulo)
            .execute(pool)
            .await?;
    }
    Ok(())
}

pub async fn marcar_viendo(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    activo: bool,
) -> Result<(), sqlx::Error> {
    if activo {
        let mut tx = pool.begin().await?;
        sqlx::query("INSERT INTO seguimientos(usuario_id, titulo, desde, esperando) VALUES (?, ?, unixepoch(), 0) ON CONFLICT(usuario_id, titulo) DO NOTHING")
            .bind(usuario_id).bind(titulo).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM para_ver_luego WHERE usuario_id = ? AND titulo = ?")
            .bind(usuario_id)
            .bind(titulo)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    } else {
        sqlx::query("DELETE FROM seguimientos WHERE usuario_id = ? AND titulo = ?")
            .bind(usuario_id)
            .bind(titulo)
            .execute(pool)
            .await?;
    }
    Ok(())
}

pub async fn marcar_esperando(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    activo: bool,
) -> Result<(), sqlx::Error> {
    if activo {
        let mut tx = pool.begin().await?;
        sqlx::query("INSERT INTO seguimientos(usuario_id, titulo, desde, esperando) VALUES (?, ?, unixepoch(), 1) ON CONFLICT(usuario_id, titulo) DO UPDATE SET esperando = 1")
            .bind(usuario_id).bind(titulo).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM para_ver_luego WHERE usuario_id = ? AND titulo = ?")
            .bind(usuario_id)
            .bind(titulo)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    } else {
        sqlx::query("UPDATE seguimientos SET esperando = 0 WHERE usuario_id = ? AND titulo = ?")
            .bind(usuario_id)
            .bind(titulo)
            .execute(pool)
            .await?;
    }
    Ok(())
}

pub async fn marca(pool: &SqlitePool, usuario_id: i64, titulo: &str) -> Result<Marca, sqlx::Error> {
    let fila = sqlx::query("SELECT s.esperando, EXISTS(SELECT 1 FROM para_ver_luego l WHERE l.usuario_id = ? AND l.titulo = ?) AS luego FROM (SELECT 1) AS base LEFT JOIN seguimientos s ON s.usuario_id = ? AND s.titulo = ?")
        .bind(usuario_id).bind(titulo).bind(usuario_id).bind(titulo).fetch_one(pool).await?;
    Ok(Marca {
        viendo: fila.get::<Option<bool>, _>("esperando").is_some(),
        esperando: fila.get::<Option<bool>, _>("esperando").unwrap_or(false),
        luego: fila.get("luego"),
    })
}

pub async fn viendo(pool: &SqlitePool, usuario_id: i64) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT titulo FROM seguimientos WHERE usuario_id = ? ORDER BY titulo COLLATE NOCASE",
    )
    .bind(usuario_id)
    .fetch_all(pool)
    .await
}

pub async fn viendo_por_alguien(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT DISTINCT titulo FROM seguimientos ORDER BY titulo COLLATE NOCASE")
        .fetch_all(pool)
        .await
}

pub async fn esperando_por_alguien(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT DISTINCT titulo FROM seguimientos WHERE esperando = 1 ORDER BY titulo COLLATE NOCASE")
        .fetch_all(pool).await
}
