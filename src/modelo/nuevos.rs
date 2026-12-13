use sqlx::{Row, SqliteConnection, SqlitePool};

pub async fn registrar(
    pool: &SqlitePool,
    titulo: &str,
    desde: u32,
    hasta: u32,
) -> Result<(), sqlx::Error> {
    if desde == 0 || hasta < desde {
        return Ok(());
    }
    let mut conexion = pool.acquire().await?;
    registrar_en(&mut conexion, titulo, desde, hasta).await
}

pub async fn registrar_en(
    conexion: &mut SqliteConnection,
    titulo: &str,
    desde: u32,
    hasta: u32,
) -> Result<(), sqlx::Error> {
    if desde == 0 || hasta < desde {
        return Ok(());
    }
    sqlx::query("WITH RECURSIVE numeros(ep) AS (SELECT ? UNION ALL SELECT ep + 1 FROM numeros WHERE ep < ?) INSERT INTO episodios_nuevos(usuario_id, titulo, episodio, detectado, avisado) SELECT s.usuario_id, s.titulo, n.ep, unixepoch(), 0 FROM seguimientos s CROSS JOIN numeros n WHERE s.titulo = ? AND NOT EXISTS (SELECT 1 FROM progreso p WHERE p.usuario_id = s.usuario_id AND p.titulo = s.titulo AND p.episodio = n.ep AND p.visto = 1) ON CONFLICT(usuario_id, titulo, episodio) DO UPDATE SET avisado = 0")
        .bind(i64::from(desde)).bind(i64::from(hasta)).bind(titulo).execute(conexion).await?;
    Ok(())
}

pub async fn de_usuario(
    pool: &SqlitePool,
    usuario_id: i64,
) -> Result<Vec<(String, Vec<u32>)>, sqlx::Error> {
    let filas = sqlx::query("SELECT titulo, episodio FROM episodios_nuevos WHERE usuario_id = ? ORDER BY titulo COLLATE NOCASE, episodio")
        .bind(usuario_id).fetch_all(pool).await?;
    let mut resultado: Vec<(String, Vec<u32>)> = Vec::new();
    for fila in filas {
        let titulo: String = fila.get("titulo");
        let episodio = fila.get::<i64, _>("episodio") as u32;
        if let Some((ultimo, episodios)) = resultado.last_mut()
            && *ultimo == titulo
        {
            episodios.push(episodio);
            continue;
        }
        resultado.push((titulo, vec![episodio]));
    }
    Ok(resultado)
}

pub async fn descartar(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM episodios_nuevos WHERE usuario_id = ? AND titulo = ?")
        .bind(usuario_id)
        .bind(titulo)
        .execute(pool)
        .await?;
    Ok(())
}
