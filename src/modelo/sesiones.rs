use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::random;
use sha2::{Digest, Sha256};
use sqlx::{Row, SqlitePool};

use super::usuarios::Usuario;

const DURACION: i64 = 90 * 24 * 60 * 60;

fn resumen(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub async fn crear(pool: &SqlitePool, usuario_id: i64) -> Result<(String, String), sqlx::Error> {
    let token = URL_SAFE_NO_PAD.encode(random::<[u8; 32]>());
    let csrf = URL_SAFE_NO_PAD.encode(random::<[u8; 32]>());
    sqlx::query("DELETE FROM sesiones WHERE caduca <= unixepoch()")
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO sesiones(token_hash, usuario_id, csrf, caduca) VALUES (?, ?, ?, unixepoch() + ?)")
        .bind(resumen(&token)).bind(usuario_id).bind(&csrf).bind(DURACION)
        .execute(pool).await?;
    Ok((token, csrf))
}

pub async fn buscar(
    pool: &SqlitePool,
    token: &str,
) -> Result<Option<(Usuario, String)>, sqlx::Error> {
    let fila = sqlx::query("SELECT u.id, u.nombre, u.es_admin, s.csrf FROM sesiones s JOIN usuarios u ON u.id = s.usuario_id WHERE s.token_hash = ? AND s.caduca > unixepoch()")
        .bind(resumen(token)).fetch_optional(pool).await?;
    Ok(fila.map(|fila| {
        (
            Usuario {
                id: fila.get("id"),
                nombre: fila.get("nombre"),
                es_admin: fila.get("es_admin"),
            },
            fila.get("csrf"),
        )
    }))
}

pub async fn borrar(pool: &SqlitePool, token: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sesiones WHERE token_hash = ?")
        .bind(resumen(token))
        .execute(pool)
        .await?;
    Ok(())
}
