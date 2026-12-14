use sqlx::{Row, SqlitePool, sqlite::SqliteRow};

#[derive(Debug, Clone, PartialEq)]
pub struct FilaAnime {
    pub titulo: String,
    pub portada: Option<String>,
    pub total: Option<u32>,
    pub episodio: Option<u32>,
    pub segundo: f64,
    pub duracion: f64,
    pub nuevos: u32,
    pub actualizado: Option<i64>,
}

fn fila(f: SqliteRow) -> FilaAnime {
    FilaAnime {
        titulo: f.get("titulo"),
        portada: f.get("portada"),
        total: f.get::<Option<i64>, _>("total").map(|n| n as u32),
        episodio: f.get::<Option<i64>, _>("episodio").map(|n| n as u32),
        segundo: f.get("segundo"),
        duracion: f.get("duracion"),
        nuevos: f.get::<i64, _>("nuevos") as u32,
        actualizado: f.get("actualizado"),
    }
}

pub async fn continuar_viendo(
    pool: &SqlitePool,
    usuario_id: i64,
    limite: u32,
) -> Result<Vec<FilaAnime>, sqlx::Error> {
    let filas = sqlx::query(
        "WITH ultimo AS (SELECT p.*, ROW_NUMBER() OVER (PARTITION BY titulo ORDER BY actualizado DESC, episodio DESC) AS posicion FROM progreso p WHERE usuario_id = ?) \
         , marcado AS (SELECT *, (visto = 1 AND NOT (segundo > 0 AND NOT (duracion > 0 AND segundo >= 0.9 * duracion))) AS acabado FROM ultimo WHERE posicion = 1) \
         SELECT u.titulo, a.portada, a.total, CASE WHEN u.acabado THEN u.episodio + 1 ELSE u.episodio END AS episodio, \
         CASE WHEN u.acabado THEN 0.0 ELSE u.segundo END AS segundo, CASE WHEN u.acabado THEN 0.0 ELSE u.duracion END AS duracion, \
         0 AS nuevos, u.actualizado FROM marcado u LEFT JOIN animes a ON a.titulo = u.titulo \
         WHERE (NOT u.acabado AND u.segundo > 0) OR (u.acabado AND u.episodio < a.total) \
         ORDER BY u.actualizado DESC, u.titulo COLLATE NOCASE LIMIT ?",
    )
    .bind(usuario_id)
    .bind(i64::from(limite))
    .fetch_all(pool)
    .await?;
    Ok(filas.into_iter().map(fila).collect())
}

pub async fn historial(
    pool: &SqlitePool,
    usuario_id: i64,
    limite: u32,
) -> Result<Vec<FilaAnime>, sqlx::Error> {
    let filas = sqlx::query(
        "WITH ultimo AS (SELECT p.*, ROW_NUMBER() OVER (PARTITION BY titulo ORDER BY actualizado DESC, episodio DESC) AS posicion FROM progreso p WHERE usuario_id = ?) \
         SELECT u.titulo, a.portada, a.total, u.episodio, u.segundo, u.duracion, 0 AS nuevos, u.actualizado \
         FROM ultimo u LEFT JOIN animes a ON a.titulo = u.titulo WHERE u.posicion = 1 \
         ORDER BY u.actualizado DESC, u.titulo COLLATE NOCASE LIMIT ?",
    )
    .bind(usuario_id)
    .bind(i64::from(limite))
    .fetch_all(pool)
    .await?;
    Ok(filas.into_iter().map(fila).collect())
}

pub async fn para_ver_luego(
    pool: &SqlitePool,
    usuario_id: i64,
) -> Result<Vec<FilaAnime>, sqlx::Error> {
    let filas = sqlx::query(
        "SELECT l.titulo, a.portada, a.total, NULL AS episodio, 0.0 AS segundo, 0.0 AS duracion, 0 AS nuevos, l.desde AS actualizado \
         FROM para_ver_luego l LEFT JOIN animes a ON a.titulo = l.titulo WHERE l.usuario_id = ? ORDER BY l.desde DESC, l.titulo COLLATE NOCASE",
    )
    .bind(usuario_id)
    .fetch_all(pool)
    .await?;
    Ok(filas.into_iter().map(fila).collect())
}

/// Condición SQL de «anime terminado» para el usuario `?`: total conocido,
/// ya no está en emisión y todos sus episodios están marcados como vistos.
/// Espera el anime con el alias `a` y el usuario como primer parámetro.
macro_rules! terminado {
    () => {
        "(a.total > 0 AND COALESCE(a.estado, '') NOT LIKE '%emisi%' AND \
     (SELECT count(DISTINCT p.episodio) FROM progreso p WHERE p.usuario_id = ? AND p.titulo = a.titulo \
     AND p.visto = 1 AND p.episodio BETWEEN 1 AND a.total) >= a.total)"
    };
}

/// Animes que el usuario ha terminado (ver `terminado!`), el último primero.
pub async fn vistos(pool: &SqlitePool, usuario_id: i64) -> Result<Vec<FilaAnime>, sqlx::Error> {
    let consulta = concat!(
        "SELECT a.titulo, a.portada, a.total, NULL AS episodio, 0.0 AS segundo, 0.0 AS duracion, 0 AS nuevos, \
         (SELECT max(p.actualizado) FROM progreso p WHERE p.usuario_id = ? AND p.titulo = a.titulo) AS actualizado \
         FROM animes a WHERE ",
        terminado!(),
        " ORDER BY actualizado DESC, a.titulo COLLATE NOCASE"
    );
    let filas = sqlx::query(consulta)
        .bind(usuario_id)
        .bind(usuario_id)
        .fetch_all(pool)
        .await?;
    Ok(filas.into_iter().map(fila).collect())
}

/// Si el usuario ha terminado este anime (ver `terminado!`).
pub async fn terminado(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(concat!(
        "SELECT EXISTS(SELECT 1 FROM animes a WHERE a.titulo = ? AND ",
        terminado!(),
        ")"
    ))
    .bind(titulo)
    .bind(usuario_id)
    .fetch_one(pool)
    .await
}

async fn seguidos(
    pool: &SqlitePool,
    usuario_id: i64,
    esperando: bool,
) -> Result<Vec<FilaAnime>, sqlx::Error> {
    // Al terminar un anime se quita su seguimiento (ver `progreso`); si sigue
    // aquí estando terminado es porque se marcó a propósito para volver a verlo.
    let filas = sqlx::query(
        "SELECT s.titulo, a.portada, a.total, NULL AS episodio, 0.0 AS segundo, 0.0 AS duracion, \
         (SELECT count(*) FROM episodios_nuevos n WHERE n.usuario_id = s.usuario_id AND n.titulo = s.titulo) AS nuevos, \
         s.desde AS actualizado FROM seguimientos s LEFT JOIN animes a ON a.titulo = s.titulo \
         WHERE s.usuario_id = ? AND s.esperando = ? ORDER BY s.desde DESC, s.titulo COLLATE NOCASE",
    )
        .bind(usuario_id)
        .bind(esperando)
        .fetch_all(pool)
        .await?;
    Ok(filas.into_iter().map(fila).collect())
}

pub async fn viendo(pool: &SqlitePool, usuario_id: i64) -> Result<Vec<FilaAnime>, sqlx::Error> {
    seguidos(pool, usuario_id, false).await
}

pub async fn esperando(pool: &SqlitePool, usuario_id: i64) -> Result<Vec<FilaAnime>, sqlx::Error> {
    seguidos(pool, usuario_id, true).await
}

pub async fn con_nuevos(pool: &SqlitePool, usuario_id: i64) -> Result<Vec<FilaAnime>, sqlx::Error> {
    let filas = sqlx::query(
        "SELECT n.titulo, a.portada, a.total, NULL AS episodio, 0.0 AS segundo, 0.0 AS duracion, \
         count(*) AS nuevos, max(n.detectado) AS actualizado FROM episodios_nuevos n \
         LEFT JOIN animes a ON a.titulo = n.titulo WHERE n.usuario_id = ? \
         GROUP BY n.titulo ORDER BY actualizado DESC, n.titulo COLLATE NOCASE",
    )
    .bind(usuario_id)
    .fetch_all(pool)
    .await?;
    Ok(filas.into_iter().map(fila).collect())
}
