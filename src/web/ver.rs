use std::collections::HashSet;

use askama::Template;
use axum::{
    Json,
    body::Bytes,
    extract::{Query, State, rejection::BytesRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use serde_json::json;

use super::{
    Contexto, Estado, anime,
    auth::{Sesion, comprobar_csrf},
    error::AppError,
    inicio::portada_segura,
    pagina,
};
use crate::{
    comprobador::comprobar_anime,
    fuente::{Fuente, cache::Origen},
    modelo::{animes, progreso},
};

#[derive(Deserialize)]
pub struct ConsultaVideo {
    #[serde(default)]
    t: String,
    ep: Option<String>,
    nuevo: Option<String>,
}

#[derive(Deserialize)]
struct DatosProgreso {
    titulo: String,
    episodio: u32,
    segundo: f64,
    duracion: f64,
    #[serde(default)]
    csrf: String,
}

#[derive(Template)]
#[template(path = "ver.html")]
struct PaginaVer<'a> {
    ctx: Contexto<'a>,
    titulo: &'a str,
    episodio: u32,
    total: u32,
    inicio: f64,
    ficha_url: String,
    anterior_url: Option<String>,
    siguiente_url: Option<String>,
    portada: Option<String>,
    cercanos: Vec<Cercano>,
    todos_url: String,
}

struct Cercano {
    numero: u32,
    url: String,
    actual: bool,
    visto: bool,
}

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorVer<'a> {
    ctx: Contexto<'a>,
    mensaje: &'a str,
}

fn error(estado: StatusCode, mensaje: &'static str) -> Response {
    (estado, Json(json!({"error": mensaje}))).into_response()
}

fn error_pagina(sesion: &Sesion, fallo: AppError) -> Response {
    (
        fallo.0,
        pagina(ErrorVer {
            ctx: Contexto::sesion(sesion),
            mensaje: fallo.1,
        }),
    )
        .into_response()
}

fn enlace(titulo: &str, episodio: u32) -> String {
    format!(
        "/ver?t={}&ep={episodio}",
        utf8_percent_encode(titulo, NON_ALPHANUMERIC)
    )
}

/// Episodios alrededor del actual (N-20..=N+40) dentro de 1..=total, para
/// la fila deslizable bajo el vídeo; el resto, en la ficha.
fn cercanos(titulo: &str, episodio: u32, total: u32, vistos: &HashSet<u32>) -> Vec<Cercano> {
    (episodio.saturating_sub(20).max(1)..=episodio.saturating_add(40).min(total))
        .map(|numero| Cercano {
            numero,
            url: enlace(titulo, numero),
            actual: numero == episodio,
            visto: vistos.contains(&numero),
        })
        .collect()
}

async fn total(estado: &Estado, titulo: &str) -> Result<u32, AppError> {
    let anime = animes::obtener(&estado.pool, titulo)
        .await
        .map_err(AppError::from)?;
    if let Some(anime) = anime
        && anime.comprobado.is_some()
    {
        return Ok(anime.total);
    }
    comprobar_anime(
        &estado.pool,
        &estado.fuente,
        titulo,
        Origen::Usuario,
        chrono::Utc::now().timestamp(),
    )
    .await
    .map_err(|_| AppError(StatusCode::BAD_GATEWAY, "No se pudo obtener el anime"))?;
    animes::obtener(&estado.pool, titulo)
        .await
        .map_err(AppError::from)?
        .map(|anime| anime.total)
        .ok_or(AppError(
            StatusCode::BAD_GATEWAY,
            "No se pudo obtener el anime",
        ))
}

fn validar(titulo: &str, ep: Option<&str>, total: u32) -> Result<u32, Response> {
    anime::validar_titulo(titulo).map_err(|fallo| error(fallo.0, fallo.1))?;
    anime::validar_episodio(ep, total, StatusCode::NOT_FOUND)
        .map_err(|fallo| error(fallo.0, fallo.1))
}

pub async fn pagina_ver(
    State(estado): State<Estado>,
    sesion: Sesion,
    Query(datos): Query<ConsultaVideo>,
) -> Response {
    if let Err(fallo) = anime::validar_titulo(&datos.t) {
        return fallo.into_response();
    }
    let total = match total(&estado, &datos.t).await {
        Ok(total) => total,
        Err(fallo) => return error_pagina(&sesion, fallo),
    };
    let episodio = match anime::validar_episodio(datos.ep.as_deref(), total, StatusCode::NOT_FOUND)
    {
        Ok(episodio) => episodio,
        Err(fallo) => return fallo.into_response(),
    };
    let estados = match progreso::estados(&estado.pool, sesion.usuario.id, &datos.t).await {
        Ok(estados) => estados,
        Err(fallo) => return error_pagina(&sesion, AppError::from(fallo)),
    };
    let vistos: HashSet<u32> = estados
        .iter()
        .filter(|(_, estado)| estado.visto)
        .map(|(numero, _)| *numero)
        .collect();
    let inicio = estados
        .get(&episodio)
        .filter(|estado| !estado.visto || estado.a_medias())
        .map_or(0.0, |estado| estado.segundo);
    let portada = animes::obtener(&estado.pool, &datos.t)
        .await
        .ok()
        .flatten()
        .and_then(|anime| portada_segura(anime.portada));
    pagina(PaginaVer {
        ctx: Contexto::sesion(&sesion),
        titulo: &datos.t,
        episodio,
        total,
        inicio,
        ficha_url: format!(
            "/anime?t={}",
            utf8_percent_encode(&datos.t, NON_ALPHANUMERIC)
        ),
        anterior_url: (episodio > 1).then(|| enlace(&datos.t, episodio - 1)),
        siguiente_url: (episodio < total).then(|| enlace(&datos.t, episodio + 1)),
        portada,
        cercanos: cercanos(&datos.t, episodio, total, &vistos),
        todos_url: anime::destino(&datos.t, Some(episodio)),
    })
    .into_response()
}

pub async fn api_video(
    State(estado): State<Estado>,
    _sesion: Sesion,
    Query(datos): Query<ConsultaVideo>,
) -> Response {
    if let Err(fallo) = anime::validar_titulo(&datos.t) {
        return error(fallo.0, fallo.1);
    }
    let total = match total(&estado, &datos.t).await {
        Ok(total) => total,
        Err(fallo) => return error(fallo.0, fallo.1),
    };
    let episodio = match validar(&datos.t, datos.ep.as_deref(), total) {
        Ok(episodio) => episodio,
        Err(fallo) => return fallo,
    };
    let video = if datos.nuevo.as_deref() == Some("1") {
        estado.fuente.video_nuevo(&datos.t, episodio).await
    } else {
        estado.fuente.video(&datos.t, episodio).await
    };
    match video {
        Ok(video) => Json(json!({"url": video.url, "tipo": video.tipo})).into_response(),
        Err(_) => error(StatusCode::BAD_GATEWAY, "No se pudo obtener el vídeo"),
    }
}

pub async fn api_progreso(
    State(estado): State<Estado>,
    sesion: Sesion,
    cabeceras: HeaderMap,
    cuerpo: Result<Bytes, BytesRejection>,
) -> Response {
    let cuerpo = match cuerpo {
        Ok(cuerpo) => cuerpo,
        Err(fallo) => return error(fallo.status(), "Cuerpo demasiado grande o inválido"),
    };
    let tipo = cabeceras
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !tipo.starts_with("application/json") {
        return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Se requiere JSON");
    }
    let datos: DatosProgreso = match serde_json::from_slice(&cuerpo) {
        Ok(datos) => datos,
        Err(_) => return error(StatusCode::BAD_REQUEST, "JSON inválido"),
    };
    let csrf = cabeceras
        .get("X-CSRF-Token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(&datos.csrf);
    if let Err(fallo) = comprobar_csrf(&sesion, csrf) {
        return error(fallo.0, fallo.1);
    }
    if let Err(fallo) = anime::validar_titulo(&datos.titulo) {
        return error(fallo.0, fallo.1);
    }
    let total = match total(&estado, &datos.titulo).await {
        Ok(total) => total,
        Err(fallo) => return error(fallo.0, fallo.1),
    };
    if datos.episodio == 0
        || datos.episodio > total
        || !datos.segundo.is_finite()
        || datos.segundo < 0.0
        || !datos.duracion.is_finite()
        || datos.duracion <= 0.0
        || datos.segundo > datos.duracion + 5.0
    {
        return error(StatusCode::BAD_REQUEST, "Progreso inválido");
    }
    match progreso::guardar(
        &estado.pool,
        sesion.usuario.id,
        &datos.titulo,
        datos.episodio,
        datos.segundo,
        datos.duracion,
    )
    .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(fallo) => {
            let _ = AppError::from(fallo);
            error(StatusCode::INTERNAL_SERVER_ERROR, "Error de base de datos")
        }
    }
}
