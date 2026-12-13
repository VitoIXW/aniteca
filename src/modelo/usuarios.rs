use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use sqlx::{Row, SqlitePool};
use thiserror::Error;
use tokio::sync::Semaphore;

static ARGON: Semaphore = Semaphore::const_new(2);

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
    #[error("Acento inválido")]
    AcentoInvalido,
    #[error("Error de base de datos: {0}")]
    Db(#[from] sqlx::Error),
}

/// Colores de acento disponibles: (clave, color, texto sobre el color).
/// El texto sobre el color es el que da contraste ≥ 4.5:1 (WCAG AA).
pub const ACENTOS: [(&str, &str, &str); 6] = [
    ("carmesi", "#e11d48", "#ffffff"),
    ("violeta", "#8b5cf6", "#0b0b0f"),
    ("ambar", "#f59e0b", "#0b0b0f"),
    ("azul", "#3b82f6", "#0b0b0f"),
    ("verde", "#10b981", "#0b0b0f"),
    ("rosa", "#ec4899", "#0b0b0f"),
];

/// Color y color de texto de un acento; una clave desconocida da carmesí.
pub fn colores_acento(clave: &str) -> (&'static str, &'static str) {
    ACENTOS
        .iter()
        .find(|(k, _, _)| *k == clave)
        .map_or((ACENTOS[0].1, ACENTOS[0].2), |(_, color, sobre)| {
            (*color, *sobre)
        })
}

pub async fn acento(pool: &SqlitePool, id: i64) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("SELECT acento FROM usuarios WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
}

pub async fn cambiar_acento(pool: &SqlitePool, id: i64, clave: &str) -> Result<(), ErrorUsuario> {
    if !ACENTOS.iter().any(|(k, _, _)| *k == clave) {
        return Err(ErrorUsuario::AcentoInvalido);
    }
    sqlx::query("UPDATE usuarios SET acento = ? WHERE id = ?")
        .bind(clave)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

fn validar_contrasena(contrasena: &str) -> Result<(), ErrorUsuario> {
    if contrasena.chars().count() < 8 {
        return Err(ErrorUsuario::ContrasenaCorta);
    }
    Ok(())
}

fn hash_sincrono(contrasena: &str) -> String {
    #[cfg(test)]
    let _observacion = pruebas_argon::Observacion::nueva();
    Argon2::default()
        .hash_password(contrasena.as_bytes())
        .expect("Argon2id puede generar hash")
        .to_string()
}

async fn hash(contrasena: &str) -> String {
    let contrasena = contrasena.to_owned();
    let permiso = ARGON.acquire().await.expect("semáforo Argon2 disponible");
    tokio::task::spawn_blocking(move || {
        let _permiso = permiso;
        hash_sincrono(&contrasena)
    })
    .await
    .expect("tarea Argon2 disponible")
}

fn validar_nombre(nombre: &str) -> Result<(), ErrorUsuario> {
    if nombre.is_empty()
        || nombre.chars().count() > 32
        || !nombre
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    {
        return Err(ErrorUsuario::NombreInvalido);
    }
    Ok(())
}

pub async fn crear(
    pool: &SqlitePool,
    nombre: &str,
    contrasena: &str,
    es_admin: bool,
) -> Result<i64, ErrorUsuario> {
    validar_nombre(nombre)?;
    validar_contrasena(contrasena)?;
    let resultado = sqlx::query(
        "INSERT INTO usuarios(nombre, hash, es_admin, creado) VALUES (?, ?, ?, unixepoch())",
    )
    .bind(nombre)
    .bind(hash(contrasena).await)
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

pub async fn crear_admin_inicial(
    pool: &SqlitePool,
    nombre: &str,
    contrasena: &str,
) -> Result<Option<i64>, ErrorUsuario> {
    validar_nombre(nombre)?;
    validar_contrasena(contrasena)?;
    let resultado = sqlx::query(
        "INSERT INTO usuarios(nombre, hash, es_admin, creado) SELECT ?, ?, 1, unixepoch() WHERE NOT EXISTS (SELECT 1 FROM usuarios)",
    )
    .bind(nombre)
    .bind(hash(contrasena).await)
    .execute(pool)
    .await?;
    Ok((resultado.rows_affected() == 1).then_some(resultado.last_insert_rowid()))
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
        let _ = hash(contrasena).await;
        return Ok(None);
    };
    let hash_guardado: String = fila.get("hash");
    let contrasena = contrasena.to_owned();
    let permiso = ARGON.acquire().await.expect("semáforo Argon2 disponible");
    let valido = tokio::task::spawn_blocking(move || {
        let _permiso = permiso;
        #[cfg(test)]
        let _observacion = pruebas_argon::Observacion::nueva();
        PasswordHash::new(&hash_guardado)
            .map(|hash| {
                Argon2::default()
                    .verify_password(contrasena.as_bytes(), &hash)
                    .is_ok()
            })
            .unwrap_or(false)
    })
    .await
    .expect("tarea Argon2 disponible");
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
        .bind(hash(nueva).await)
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

#[cfg(test)]
mod pruebas_argon {
    use super::*;
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };

    static ACTIVOS: AtomicUsize = AtomicUsize::new(0);
    static MAXIMO: AtomicUsize = AtomicUsize::new(0);

    pub struct Observacion;

    impl Observacion {
        pub fn nueva() -> Self {
            let activos = ACTIVOS.fetch_add(1, Ordering::SeqCst) + 1;
            MAXIMO.fetch_max(activos, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(75));
            Self
        }
    }

    impl Drop for Observacion {
        fn drop(&mut self) {
            ACTIVOS.fetch_sub(1, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn argon2_no_supera_dos_operaciones_simultaneas() {
        MAXIMO.store(0, Ordering::SeqCst);
        let mut tareas = Vec::new();
        for _ in 0..6 {
            tareas.push(tokio::spawn(hash("clave-segura")));
        }
        for tarea in tareas {
            tarea.await.unwrap();
        }
        assert!(MAXIMO.load(Ordering::SeqCst) <= 2);
    }
}
