use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection, SqlitePool};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relacionado {
    pub titulo: String,
    pub tipo: Option<String>,
    pub relacion: String,
    pub portada: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recomendado {
    pub titulo: String,
    pub tipo: Option<String>,
    pub portada: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anime {
    pub titulo: String,
    pub total: u32,
    pub tipo: Option<String>,
    pub estado: Option<String>,
    pub portada: Option<String>,
    pub sinopsis: Option<String>,
    pub comprobado: Option<i64>,
    pub metadatos: Option<i64>,
    pub nuevo_desde: Option<i64>,
    pub nuevo_hasta: Option<i64>,
    pub generos: Vec<String>,
    pub estudio: Option<String>,
    pub temporada: Option<String>,
    pub relacionados: Vec<Relacionado>,
    pub recomendados: Vec<Recomendado>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadatos {
    pub estado: Option<String>,
    pub portada: Option<String>,
    pub sinopsis: Option<String>,
    pub generos: Vec<String>,
    pub estudio: Option<String>,
    pub temporada: Option<String>,
    pub relacionados: Vec<Relacionado>,
    pub recomendados: Vec<Recomendado>,
}

fn leer_json<T: serde::de::DeserializeOwned>(valor: Option<String>) -> Vec<T> {
    valor
        .and_then(|texto| serde_json::from_str(&texto).ok())
        .unwrap_or_default()
}

pub async fn asegurar(pool: &SqlitePool, titulo: &str) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT OR IGNORE INTO animes(titulo) VALUES (?)")
        .bind(titulo)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn obtener(pool: &SqlitePool, titulo: &str) -> Result<Option<Anime>, sqlx::Error> {
    let fila = sqlx::query("SELECT titulo, total, tipo, estado, portada, sinopsis, comprobado, metadatos, nuevo_desde, nuevo_hasta, generos, estudio, temporada, relacionados, recomendados FROM animes WHERE titulo = ?")
        .bind(titulo).fetch_optional(pool).await?;
    Ok(fila.map(|f| Anime {
        titulo: f.get("titulo"),
        total: f.get::<Option<i64>, _>("total").unwrap_or(0) as u32,
        tipo: f.get("tipo"),
        estado: f.get("estado"),
        portada: f.get("portada"),
        sinopsis: f.get("sinopsis"),
        comprobado: f.get("comprobado"),
        metadatos: f.get("metadatos"),
        nuevo_desde: f.get("nuevo_desde"),
        nuevo_hasta: f.get("nuevo_hasta"),
        generos: leer_json(f.get("generos")),
        estudio: f.get("estudio"),
        temporada: f.get("temporada"),
        relacionados: leer_json(f.get("relacionados")),
        recomendados: leer_json(f.get("recomendados")),
    }))
}

pub async fn actualizar_total(
    pool: &SqlitePool,
    titulo: &str,
    total: u32,
    tipo: Option<&str>,
) -> Result<Option<u32>, sqlx::Error> {
    asegurar(pool, titulo).await?;
    let anterior = sqlx::query("SELECT total, comprobado FROM animes WHERE titulo = ?")
        .bind(titulo)
        .fetch_one(pool)
        .await?;
    let previo = anterior
        .get::<Option<i64>, _>("comprobado")
        .and_then(|_| anterior.get::<Option<i64>, _>("total").map(|n| n as u32));
    sqlx::query("UPDATE animes SET total = ?, tipo = ?, comprobado = unixepoch() WHERE titulo = ?")
        .bind(i64::from(total))
        .bind(tipo)
        .bind(titulo)
        .execute(pool)
        .await?;
    Ok(previo)
}

pub async fn actualizar_total_en(
    conexion: &mut SqliteConnection,
    titulo: &str,
    total: u32,
    tipo: Option<&str>,
    ahora: i64,
) -> Result<Option<(u32, i64)>, sqlx::Error> {
    sqlx::query("INSERT OR IGNORE INTO animes(titulo) VALUES (?)")
        .bind(titulo)
        .execute(&mut *conexion)
        .await?;
    let anterior = sqlx::query("SELECT total, comprobado FROM animes WHERE titulo = ?")
        .bind(titulo)
        .fetch_one(&mut *conexion)
        .await?;
    let previo = anterior
        .get::<Option<i64>, _>("comprobado")
        .zip(anterior.get::<Option<i64>, _>("total"))
        .map(|(fecha, cantidad)| (cantidad as u32, fecha));
    sqlx::query("UPDATE animes SET total = ?, tipo = ?, comprobado = ? WHERE titulo = ?")
        .bind(i64::from(total))
        .bind(tipo)
        .bind(ahora)
        .bind(titulo)
        .execute(&mut *conexion)
        .await?;
    Ok(previo)
}

pub async fn guardar_metadatos(
    pool: &SqlitePool,
    titulo: &str,
    datos: Metadatos,
) -> Result<(), sqlx::Error> {
    asegurar(pool, titulo).await?;
    // El anime puede pasar a terminado solo porque deja de emitirse: quien lo
    // seguía y ya lo tenía todo visto deja de tenerlo en Viendo/Esperando.
    let mut sin_terminar = Vec::new();
    let seguidores: Vec<i64> =
        sqlx::query_scalar("SELECT usuario_id FROM seguimientos WHERE titulo = ?")
            .bind(titulo)
            .fetch_all(pool)
            .await?;
    for usuario_id in seguidores {
        if !super::listas::terminado(pool, usuario_id, titulo).await? {
            sin_terminar.push(usuario_id);
        }
    }
    sqlx::query("UPDATE animes SET estado = ?, portada = ?, sinopsis = ?, generos = ?, estudio = ?, temporada = ?, relacionados = ?, recomendados = ?, metadatos = unixepoch() WHERE titulo = ?")
        .bind(datos.estado).bind(datos.portada).bind(datos.sinopsis)
        .bind(serde_json::to_string(&datos.generos).expect("géneros serializables"))
        .bind(datos.estudio).bind(datos.temporada)
        .bind(serde_json::to_string(&datos.relacionados).expect("relaciones serializables"))
        .bind(serde_json::to_string(&datos.recomendados).expect("recomendaciones serializables"))
        .bind(titulo).execute(pool).await?;
    for usuario_id in sin_terminar {
        super::progreso::quitar_seguimiento_si_termina(pool, usuario_id, titulo, false).await?;
    }
    Ok(())
}

pub async fn marcar_nuevo_detectado(
    pool: &SqlitePool,
    titulo: &str,
    desde: i64,
    hasta: i64,
) -> Result<(), sqlx::Error> {
    asegurar(pool, titulo).await?;
    let mut conexion = pool.acquire().await?;
    marcar_nuevo_detectado_en(&mut conexion, titulo, desde, hasta).await
}

pub async fn marcar_nuevo_detectado_en(
    conexion: &mut SqliteConnection,
    titulo: &str,
    desde: i64,
    hasta: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE animes SET nuevo_desde = ?, nuevo_hasta = ? WHERE titulo = ?")
        .bind(desde)
        .bind(hasta)
        .bind(titulo)
        .execute(conexion)
        .await?;
    Ok(())
}
