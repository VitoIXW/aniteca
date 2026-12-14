//! Etiquetas de cada cuenta. «Favoritos» (`fija`) existe siempre y no se
//! renombra ni se borra; un anime puede estar en varias etiquetas.

use sqlx::{Row, SqlitePool};
use thiserror::Error;

use super::listas::FilaAnime;

/// Longitud máxima del nombre, en caracteres.
pub const MAX_NOMBRE: usize = 40;
/// Portadas que se muestran en el mosaico de una etiqueta.
const PORTADAS_MOSAICO: i64 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Etiqueta {
    pub id: i64,
    pub nombre: String,
    pub fija: bool,
    pub total: u32,
    /// Hasta 4 portadas `https://` de sus animes, por orden alfabético.
    pub portadas: Vec<String>,
}

#[derive(Debug, Error)]
pub enum ErrorEtiqueta {
    #[error("El nombre debe tener entre 1 y {MAX_NOMBRE} caracteres")]
    NombreInvalido,
    #[error("Ya tienes una etiqueta con ese nombre")]
    Repetida,
    #[error("La etiqueta no existe")]
    NoExiste,
    #[error("Favoritos no se puede renombrar ni borrar")]
    Fija,
    #[error("Error de base de datos: {0}")]
    Db(#[from] sqlx::Error),
}

pub fn validar_nombre(nombre: &str) -> Result<String, ErrorEtiqueta> {
    let nombre = nombre.trim();
    let largo = nombre.chars().count();
    if largo == 0 || largo > MAX_NOMBRE {
        Err(ErrorEtiqueta::NombreInvalido)
    } else {
        Ok(nombre.to_owned())
    }
}

fn repetida(error: sqlx::Error) -> ErrorEtiqueta {
    if error
        .as_database_error()
        .is_some_and(|db| db.is_unique_violation())
    {
        ErrorEtiqueta::Repetida
    } else {
        ErrorEtiqueta::Db(error)
    }
}

/// `COLLATE NOCASE` solo ignora mayúsculas en ASCII («Épico» ≠ «épico»), así
/// que se comprueba también aquí; el índice único queda como red de seguridad.
async fn comprobar_repetida(
    pool: &SqlitePool,
    usuario_id: i64,
    nombre: &str,
    excepto: Option<i64>,
) -> Result<(), ErrorEtiqueta> {
    let nombre = nombre.to_lowercase();
    let existentes = sqlx::query("SELECT id, nombre FROM etiquetas WHERE usuario_id = ?")
        .bind(usuario_id)
        .fetch_all(pool)
        .await?;
    let repetida = existentes.iter().any(|fila| {
        Some(fila.get::<i64, _>("id")) != excepto
            && fila.get::<String, _>("nombre").to_lowercase() == nombre
    });
    if repetida {
        Err(ErrorEtiqueta::Repetida)
    } else {
        Ok(())
    }
}

async fn portadas(pool: &SqlitePool, id: i64) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT a.portada FROM anime_etiquetas x JOIN animes a ON a.titulo = x.titulo \
         WHERE x.etiqueta_id = ? AND a.portada LIKE 'https://%' \
         ORDER BY x.titulo COLLATE NOCASE LIMIT ?",
    )
    .bind(id)
    .bind(PORTADAS_MOSAICO)
    .fetch_all(pool)
    .await
}

const CAMPOS: &str = "SELECT e.id, e.nombre, e.fija, \
     (SELECT count(*) FROM anime_etiquetas x WHERE x.etiqueta_id = e.id) AS total \
     FROM etiquetas e";

async fn completar(
    pool: &SqlitePool,
    filas: Vec<sqlx::sqlite::SqliteRow>,
) -> Result<Vec<Etiqueta>, sqlx::Error> {
    let mut etiquetas = Vec::with_capacity(filas.len());
    for fila in filas {
        let id: i64 = fila.get("id");
        etiquetas.push(Etiqueta {
            id,
            nombre: fila.get("nombre"),
            fija: fila.get("fija"),
            total: fila.get::<i64, _>("total") as u32,
            portadas: portadas(pool, id).await?,
        });
    }
    Ok(etiquetas)
}

/// Etiquetas del usuario: primero la fija y después por nombre.
pub async fn listar(pool: &SqlitePool, usuario_id: i64) -> Result<Vec<Etiqueta>, sqlx::Error> {
    let consulta = sqlx::AssertSqlSafe(format!(
        "{CAMPOS} WHERE e.usuario_id = ? ORDER BY e.fija DESC, e.nombre COLLATE NOCASE"
    ));
    let filas = sqlx::query(consulta)
        .bind(usuario_id)
        .fetch_all(pool)
        .await?;
    completar(pool, filas).await
}

/// La etiqueta si es del usuario; `None` si no existe o es de otro.
pub async fn obtener(
    pool: &SqlitePool,
    usuario_id: i64,
    id: i64,
) -> Result<Option<Etiqueta>, sqlx::Error> {
    let consulta = sqlx::AssertSqlSafe(format!("{CAMPOS} WHERE e.id = ? AND e.usuario_id = ?"));
    let filas = sqlx::query(consulta)
        .bind(id)
        .bind(usuario_id)
        .fetch_all(pool)
        .await?;
    Ok(completar(pool, filas).await?.into_iter().next())
}

/// Todas las etiquetas del usuario, cada una con si contiene el anime.
pub async fn de_anime(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
) -> Result<Vec<(Etiqueta, bool)>, sqlx::Error> {
    let dentro: Vec<i64> = sqlx::query_scalar(
        "SELECT x.etiqueta_id FROM anime_etiquetas x JOIN etiquetas e ON e.id = x.etiqueta_id \
         WHERE e.usuario_id = ? AND x.titulo = ?",
    )
    .bind(usuario_id)
    .bind(titulo)
    .fetch_all(pool)
    .await?;
    Ok(listar(pool, usuario_id)
        .await?
        .into_iter()
        .map(|etiqueta| {
            let esta = dentro.contains(&etiqueta.id);
            (etiqueta, esta)
        })
        .collect())
}

async fn propia(pool: &SqlitePool, usuario_id: i64, id: i64) -> Result<bool, ErrorEtiqueta> {
    let fija: Option<bool> =
        sqlx::query_scalar("SELECT fija FROM etiquetas WHERE id = ? AND usuario_id = ?")
            .bind(id)
            .bind(usuario_id)
            .fetch_optional(pool)
            .await?;
    fija.ok_or(ErrorEtiqueta::NoExiste)
}

pub async fn crear(pool: &SqlitePool, usuario_id: i64, nombre: &str) -> Result<i64, ErrorEtiqueta> {
    let nombre = validar_nombre(nombre)?;
    comprobar_repetida(pool, usuario_id, &nombre, None).await?;
    sqlx::query(
        "INSERT INTO etiquetas(usuario_id, nombre, fija, creada) VALUES (?, ?, 0, unixepoch())",
    )
    .bind(usuario_id)
    .bind(&nombre)
    .execute(pool)
    .await
    .map(|resultado| resultado.last_insert_rowid())
    .map_err(repetida)
}

pub async fn renombrar(
    pool: &SqlitePool,
    usuario_id: i64,
    id: i64,
    nombre: &str,
) -> Result<(), ErrorEtiqueta> {
    if propia(pool, usuario_id, id).await? {
        return Err(ErrorEtiqueta::Fija);
    }
    let nombre = validar_nombre(nombre)?;
    comprobar_repetida(pool, usuario_id, &nombre, Some(id)).await?;
    sqlx::query("UPDATE etiquetas SET nombre = ? WHERE id = ? AND usuario_id = ?")
        .bind(&nombre)
        .bind(id)
        .bind(usuario_id)
        .execute(pool)
        .await
        .map_err(repetida)?;
    Ok(())
}

/// Borra la etiqueta; los animes y su progreso no se tocan.
pub async fn borrar(pool: &SqlitePool, usuario_id: i64, id: i64) -> Result<(), ErrorEtiqueta> {
    if propia(pool, usuario_id, id).await? {
        return Err(ErrorEtiqueta::Fija);
    }
    sqlx::query("DELETE FROM etiquetas WHERE id = ? AND usuario_id = ?")
        .bind(id)
        .bind(usuario_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Pone (`activo`) o quita el anime de la etiqueta.
pub async fn poner(
    pool: &SqlitePool,
    usuario_id: i64,
    id: i64,
    titulo: &str,
    activo: bool,
) -> Result<(), ErrorEtiqueta> {
    propia(pool, usuario_id, id).await?;
    if activo {
        super::animes::asegurar(pool, titulo).await?;
        sqlx::query("INSERT INTO anime_etiquetas(etiqueta_id, titulo, desde) VALUES (?, ?, unixepoch()) ON CONFLICT DO NOTHING")
            .bind(id).bind(titulo).execute(pool).await?;
    } else {
        sqlx::query("DELETE FROM anime_etiquetas WHERE etiqueta_id = ? AND titulo = ?")
            .bind(id)
            .bind(titulo)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Animes de la etiqueta, por título. Una etiqueta ajena sale vacía.
pub async fn animes(
    pool: &SqlitePool,
    usuario_id: i64,
    id: i64,
) -> Result<Vec<FilaAnime>, sqlx::Error> {
    let filas = sqlx::query(
        "SELECT x.titulo, a.portada, a.total, x.desde FROM anime_etiquetas x \
         JOIN etiquetas e ON e.id = x.etiqueta_id LEFT JOIN animes a ON a.titulo = x.titulo \
         WHERE x.etiqueta_id = ? AND e.usuario_id = ? ORDER BY x.titulo COLLATE NOCASE",
    )
    .bind(id)
    .bind(usuario_id)
    .fetch_all(pool)
    .await?;
    Ok(filas
        .into_iter()
        .map(|f| FilaAnime {
            titulo: f.get("titulo"),
            portada: f.get("portada"),
            total: f.get::<Option<i64>, _>("total").map(|n| n as u32),
            episodio: None,
            segundo: 0.0,
            duracion: 0.0,
            nuevos: 0,
            actualizado: f.get("desde"),
        })
        .collect())
}

/// Animes en «Favoritos» del usuario, por título.
pub async fn favoritos(pool: &SqlitePool, usuario_id: i64) -> Result<Vec<FilaAnime>, sqlx::Error> {
    let id: Option<i64> =
        sqlx::query_scalar("SELECT id FROM etiquetas WHERE usuario_id = ? AND fija = 1")
            .bind(usuario_id)
            .fetch_optional(pool)
            .await?;
    match id {
        Some(id) => animes(pool, usuario_id, id).await,
        None => Ok(Vec::new()),
    }
}
