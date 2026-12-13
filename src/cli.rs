use sqlx::SqlitePool;
use thiserror::Error;

use crate::modelo::usuarios;

#[derive(Debug, Error)]
pub enum ErrorCli {
    #[error("Usuario inexistente")]
    UsuarioInexistente,
    #[error(transparent)]
    Usuario(#[from] usuarios::ErrorUsuario),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

pub async fn restablecer(
    pool: &SqlitePool,
    nombre: &str,
    contrasena: &str,
) -> Result<(), ErrorCli> {
    let id: i64 = sqlx::query_scalar("SELECT id FROM usuarios WHERE nombre = ? COLLATE NOCASE")
        .bind(nombre)
        .fetch_optional(pool)
        .await?
        .ok_or(ErrorCli::UsuarioInexistente)?;
    usuarios::cambiar_contrasena(pool, id, contrasena).await?;
    sqlx::query("DELETE FROM sesiones WHERE usuario_id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    sqlx::query("UPDATE usuarios SET es_admin = 1 WHERE id = ? AND NOT EXISTS (SELECT 1 FROM usuarios WHERE es_admin = 1)")
        .bind(id).execute(pool).await?;
    Ok(())
}
