use sqlx::{Row, SqlitePool};
use std::collections::HashMap;

use super::listas::terminado;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EstadoEp {
    pub segundo: f64,
    pub duracion: f64,
    pub visto: bool,
}

impl EstadoEp {
    /// Empezado y sin llegar al 90 %, aunque ya estuviera visto de antes:
    /// así se retoma una segunda vista.
    pub fn a_medias(&self) -> bool {
        self.segundo > 0.0 && !(self.duracion > 0.0 && self.segundo / self.duracion >= 0.9)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Continuar {
    pub episodio: u32,
    pub segundo: f64,
}

/// Si el anime acaba de pasar a terminado (ver `listas::terminado`), deja de
/// estar en Viendo/Esperando. Solo en la transición: si ya estaba terminado y
/// se marcó Viendo a propósito para volver a verlo, se respeta.
pub(crate) async fn quitar_seguimiento_si_termina(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    antes: bool,
) -> Result<(), sqlx::Error> {
    if !antes && terminado(pool, usuario_id, titulo).await? {
        sqlx::query("DELETE FROM seguimientos WHERE usuario_id = ? AND titulo = ?")
            .bind(usuario_id)
            .bind(titulo)
            .execute(pool)
            .await?;
    }
    Ok(())
}

pub async fn guardar(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    episodio: u32,
    segundo: f64,
    duracion: f64,
) -> Result<(), sqlx::Error> {
    let visto = duracion > 0.0 && segundo / duracion >= 0.9;
    let antes = terminado(pool, usuario_id, titulo).await?;
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM para_ver_luego WHERE usuario_id = ? AND titulo = ? AND NOT EXISTS (SELECT 1 FROM progreso WHERE usuario_id = ? AND titulo = ?)")
        .bind(usuario_id).bind(titulo).bind(usuario_id).bind(titulo).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO progreso(usuario_id, titulo, episodio, segundo, duracion, visto, actualizado) VALUES (?, ?, ?, ?, ?, ?, max(unixepoch(), coalesce((SELECT max(actualizado) + 1 FROM progreso WHERE usuario_id = ?), 0))) ON CONFLICT(usuario_id, titulo, episodio) DO UPDATE SET segundo = excluded.segundo, duracion = excluded.duracion, visto = max(progreso.visto, excluded.visto), actualizado = excluded.actualizado")
        .bind(usuario_id).bind(titulo).bind(i64::from(episodio)).bind(segundo).bind(duracion).bind(visto).bind(usuario_id).execute(&mut *tx).await?;
    tx.commit().await?;
    if visto {
        quitar_nuevo(pool, usuario_id, titulo, episodio).await?;
    }
    quitar_seguimiento_si_termina(pool, usuario_id, titulo, antes).await
}

async fn quitar_luego(pool: &SqlitePool, usuario_id: i64, titulo: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM para_ver_luego WHERE usuario_id = ? AND titulo = ?")
        .bind(usuario_id)
        .bind(titulo)
        .execute(pool)
        .await?;
    Ok(())
}

async fn quitar_nuevo(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    episodio: u32,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM episodios_nuevos WHERE usuario_id = ? AND titulo = ? AND episodio = ?",
    )
    .bind(usuario_id)
    .bind(titulo)
    .bind(i64::from(episodio))
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn marcar(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    episodio: u32,
    visto: bool,
) -> Result<(), sqlx::Error> {
    let antes = terminado(pool, usuario_id, titulo).await?;
    sqlx::query("INSERT INTO progreso(usuario_id, titulo, episodio, segundo, duracion, visto, actualizado) VALUES (?, ?, ?, 0, 0, ?, max(unixepoch(), coalesce((SELECT max(actualizado) + 1 FROM progreso WHERE usuario_id = ?), 0))) ON CONFLICT(usuario_id, titulo, episodio) DO UPDATE SET visto = excluded.visto, segundo = CASE WHEN excluded.visto THEN 0 ELSE progreso.segundo END, duracion = CASE WHEN excluded.visto THEN 0 ELSE progreso.duracion END, actualizado = excluded.actualizado")
        .bind(usuario_id).bind(titulo).bind(i64::from(episodio)).bind(visto).bind(usuario_id).execute(pool).await?;
    if visto {
        quitar_nuevo(pool, usuario_id, titulo, episodio).await?;
        quitar_luego(pool, usuario_id, titulo).await?;
    }
    quitar_seguimiento_si_termina(pool, usuario_id, titulo, antes).await
}

async fn marcar_rango(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    ultimo: u32,
) -> Result<(), sqlx::Error> {
    if ultimo == 0 {
        return Ok(());
    }
    sqlx::query("WITH RECURSIVE numeros(ep) AS (SELECT 1 UNION ALL SELECT ep + 1 FROM numeros WHERE ep < ?), base(valor) AS MATERIALIZED (SELECT max(unixepoch(), coalesce(max(actualizado) + 1, 0)) FROM progreso WHERE usuario_id = ?) INSERT INTO progreso(usuario_id, titulo, episodio, segundo, duracion, visto, actualizado) SELECT ?, ?, ep, 0, 0, 1, base.valor + ep - 1 FROM numeros CROSS JOIN base WHERE true ON CONFLICT(usuario_id, titulo, episodio) DO UPDATE SET visto = 1, segundo = 0, duracion = 0, actualizado = excluded.actualizado")
        .bind(i64::from(ultimo)).bind(usuario_id).bind(usuario_id).bind(titulo).execute(pool).await?;
    sqlx::query("DELETE FROM episodios_nuevos WHERE usuario_id = ? AND titulo = ? AND episodio BETWEEN 1 AND ?")
        .bind(usuario_id).bind(titulo).bind(i64::from(ultimo)).execute(pool).await?;
    quitar_luego(pool, usuario_id, titulo).await?;
    Ok(())
}

pub async fn marcar_hasta(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    episodio: u32,
) -> Result<(), sqlx::Error> {
    let antes = terminado(pool, usuario_id, titulo).await?;
    marcar_rango(pool, usuario_id, titulo, episodio).await?;
    // «Hasta aquí» deja este como el último visto: los posteriores dejan de
    // estarlo, pero conservan el segundo y su fecha para no alterar «Continuar».
    sqlx::query(
        "UPDATE progreso SET visto = 0 WHERE usuario_id = ? AND titulo = ? AND episodio > ?",
    )
    .bind(usuario_id)
    .bind(titulo)
    .bind(i64::from(episodio))
    .execute(pool)
    .await?;
    quitar_seguimiento_si_termina(pool, usuario_id, titulo, antes).await
}

pub async fn marcar_todo(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    total: u32,
) -> Result<(), sqlx::Error> {
    let antes = terminado(pool, usuario_id, titulo).await?;
    marcar_rango(pool, usuario_id, titulo, total).await?;
    quitar_seguimiento_si_termina(pool, usuario_id, titulo, antes).await
}

pub async fn desmarcar_todo(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM progreso WHERE usuario_id = ? AND titulo = ?")
        .bind(usuario_id)
        .bind(titulo)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn estados(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
) -> Result<HashMap<u32, EstadoEp>, sqlx::Error> {
    let filas = sqlx::query("SELECT episodio, segundo, duracion, visto FROM progreso WHERE usuario_id = ? AND titulo = ?")
        .bind(usuario_id).bind(titulo).fetch_all(pool).await?;
    Ok(filas
        .into_iter()
        .map(|f| {
            (
                f.get::<i64, _>("episodio") as u32,
                EstadoEp {
                    segundo: f.get("segundo"),
                    duracion: f.get("duracion"),
                    visto: f.get("visto"),
                },
            )
        })
        .collect())
}

pub async fn continuar(
    pool: &SqlitePool,
    usuario_id: i64,
    titulo: &str,
    total: u32,
) -> Result<Option<Continuar>, sqlx::Error> {
    let fila = sqlx::query("SELECT episodio, segundo, duracion, visto FROM progreso WHERE usuario_id = ? AND titulo = ? ORDER BY actualizado DESC, episodio DESC LIMIT 1")
        .bind(usuario_id).bind(titulo).fetch_optional(pool).await?;
    let Some(fila) = fila else {
        return Ok((total > 0).then_some(Continuar {
            episodio: 1,
            segundo: 0.0,
        }));
    };
    let episodio = fila.get::<i64, _>("episodio") as u32;
    let estado = EstadoEp {
        segundo: fila.get("segundo"),
        duracion: fila.get("duracion"),
        visto: fila.get("visto"),
    };
    if estado.visto && !estado.a_medias() {
        Ok((episodio < total).then_some(Continuar {
            episodio: episodio + 1,
            segundo: 0.0,
        }))
    } else {
        Ok(Some(Continuar {
            episodio,
            segundo: estado.segundo,
        }))
    }
}
