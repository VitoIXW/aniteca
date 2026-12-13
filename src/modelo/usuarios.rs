use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use sqlx::{Row, SqlitePool};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usuario {
    pub id: i64,
    pub nombre: String,
    pub es_admin: bool,
}

#[derive(Debug, Error)]
pub enum ErrorUsuario {
    #[error("Nombre de usuario inválido")]
    NombreInvalido,
    #[error("El nombre de usuario ya existe")]
    NombreRepetido,
    #[error("La contraseña es demasiado corta")]
    ContrasenaCorta,
    #[error("Error de base de datos: {0}")]
    Db(#[from] sqlx::Error),
}

fn validar_contrasena(contrasena: &str) -> Result<(), ErrorUsuario> {
    if contrasena.chars().count() < 8 {
        return Err(ErrorUsuario::ContrasenaCorta);
    }
    Ok(())
}

fn hash(contrasena: &str) -> String {
    Argon2::default()
        .hash_password(contrasena.as_bytes())
        .expect("Argon2id puede generar hash")
        .to_string()
}

pub async fn crear(
    pool: &SqlitePool,
    nombre: &str,
    contrasena: &str,
    es_admin: bool,
) -> Result<i64, ErrorUsuario> {
    if nombre.is_empty()
        || nombre.chars().count() > 32
        || !nombre
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    {
        return Err(ErrorUsuario::NombreInvalido);
    }
    validar_contrasena(contrasena)?;
    let resultado = sqlx::query(
        "INSERT INTO usuarios(nombre, hash, es_admin, creado) VALUES (?, ?, ?, unixepoch())",
    )
    .bind(nombre)
    .bind(hash(contrasena))
    .bind(es_admin)
    .execute(pool)
    .await;
    match resultado {
        Ok(resultado) => Ok(resultado.last_insert_rowid()),
        Err(error)
            if error
                .as_database_error()
                .is_some_and(|db| db.is_unique_violation()) =>
        {
            Err(ErrorUsuario::NombreRepetido)
        }
        Err(error) => Err(ErrorUsuario::Db(error)),
    }
}

pub async fn verificar(
    pool: &SqlitePool,
    nombre: &str,
    contrasena: &str,
) -> Result<Option<Usuario>, sqlx::Error> {
    let fila = sqlx::query(
        "SELECT id, nombre, es_admin, hash FROM usuarios WHERE nombre = ? COLLATE NOCASE",
    )
    .bind(nombre)
    .fetch_optional(pool)
    .await?;
    let Some(fila) = fila else {
        let _ = hash(contrasena);
        return Ok(None);
    };
    let hash_guardado: String = fila.get("hash");
    let valido = PasswordHash::new(&hash_guardado)
        .map(|hash| {
            Argon2::default()
                .verify_password(contrasena.as_bytes(), &hash)
                .is_ok()
        })
        .unwrap_or(false);
    if !valido {
        return Ok(None);
    }
    Ok(Some(Usuario {
        id: fila.get("id"),
        nombre: fila.get("nombre"),
        es_admin: fila.get("es_admin"),
    }))
}

pub async fn cambiar_contrasena(
    pool: &SqlitePool,
    id: i64,
    nueva: &str,
) -> Result<(), ErrorUsuario> {
    validar_contrasena(nueva)?;
    sqlx::query("UPDATE usuarios SET hash = ? WHERE id = ?")
        .bind(hash(nueva))
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn borrar(pool: &SqlitePool, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM usuarios WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn listar(pool: &SqlitePool) -> Result<Vec<Usuario>, sqlx::Error> {
    let filas =
        sqlx::query("SELECT id, nombre, es_admin FROM usuarios ORDER BY nombre COLLATE NOCASE")
            .fetch_all(pool)
            .await?;
    Ok(filas
        .into_iter()
        .map(|fila| Usuario {
            id: fila.get("id"),
            nombre: fila.get("nombre"),
            es_admin: fila.get("es_admin"),
        })
        .collect())
}

pub async fn hay_usuarios(pool: &SqlitePool) -> Result<bool, sqlx::Error> {
    let cuenta: i64 = sqlx::query_scalar("SELECT count(*) FROM usuarios")
        .fetch_one(pool)
        .await?;
    Ok(cuenta > 0)
}
