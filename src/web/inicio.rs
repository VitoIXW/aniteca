use std::collections::HashMap;

use askama::Template;
use axum::{
    extract::State,
    response::{IntoResponse, Response},
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

use super::{Contexto, Estado, auth::Sesion, error::AppError, pagina};
use crate::modelo::{animes, etiquetas, listas, nuevos};

struct Heroe {
    titulo: String,
    portada: Option<String>,
    ficha_url: String,
    accion_url: String,
    accion_texto: &'static str,
    episodio: Option<u32>,
    reloj: Option<String>,
    nuevos: Option<u32>,
    generos: Vec<String>,
}

pub(super) struct Cartel {
    pub titulo: String,
    pub portada: Option<String>,
    pub url: String,
    pub subtitulo: Option<String>,
    pub progreso: Option<u32>,
    pub insignia: Option<String>,
}

struct Seccion {
    titulo: &'static str,
    carteles: Vec<Cartel>,
}

#[derive(Template)]
#[template(path = "inicio.html")]
struct PaginaInicio<'a> {
    ctx: Contexto<'a>,
    heroe: Option<Heroe>,
    secciones: Vec<Seccion>,
}

pub(super) fn codificar(titulo: &str) -> String {
    utf8_percent_encode(titulo, NON_ALPHANUMERIC).to_string()
}

pub(super) fn portada_segura(portada: Option<String>) -> Option<String> {
    portada.filter(|url| url.starts_with("https://"))
}

pub(super) fn reloj(segundos: f64) -> String {
    let total = if segundos.is_finite() && segundos > 0.0 {
        segundos as u64
    } else {
        0
    };
    if total >= 3600 {
        format!("{}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
    } else {
        format!("{}:{:02}", total / 60, total % 60)
    }
}

pub(super) fn porcentaje(segundo: f64, duracion: f64) -> Option<u32> {
    (duracion.is_finite() && duracion > 0.0 && segundo.is_finite())
        .then(|| (segundo / duracion * 100.0).round().clamp(0.0, 100.0) as u32)
}

fn cartel(fila: &listas::FilaAnime, tipo: &str, primer_nuevo: Option<u32>) -> Cartel {
    let ficha_url = format!("/anime?t={}", codificar(&fila.titulo));
    let url = match tipo {
        "continuar" => format!(
            "/ver?t={}&ep={}",
            codificar(&fila.titulo),
            fila.episodio.unwrap_or(1)
        ),
        "nuevos" => primer_nuevo
            .map(|ep| format!("{ficha_url}#ep-{ep}"))
            .unwrap_or_else(|| ficha_url.clone()),
        _ => ficha_url,
    };
    Cartel {
        titulo: fila.titulo.clone(),
        portada: portada_segura(fila.portada.clone()),
        url,
        subtitulo: if matches!(tipo, "continuar" | "historial") {
            fila.episodio.map(|ep| format!("Ep. {ep}"))
        } else {
            None
        },
        progreso: (tipo == "continuar")
            .then(|| porcentaje(fila.segundo, fila.duracion))
            .flatten(),
        insignia: (tipo == "nuevos").then(|| texto_nuevos(fila.nuevos)),
    }
}

fn seccion(
    titulo: &'static str,
    filas: &[listas::FilaAnime],
    tipo: &str,
    primeros_nuevos: &HashMap<String, u32>,
) -> Option<Seccion> {
    (!filas.is_empty()).then(|| Seccion {
        titulo,
        carteles: filas
            .iter()
            .map(|fila| cartel(fila, tipo, primeros_nuevos.get(&fila.titulo).copied()))
            .collect(),
    })
}

pub async fn pagina_inicio(
    State(estado): State<Estado>,
    sesion: Sesion,
) -> Result<Response, AppError> {
    let pool = estado.pool.clone();
    let fuente = estado.fuente.clone();
    let comprobador = estado.comprobador.clone();
    tokio::spawn(async move {
        let _ = comprobador
            .comprobar_esperando_si_toca(pool, fuente, chrono::Utc::now().timestamp())
            .await;
    });

    let uid = sesion.usuario.id;
    let continuar = listas::continuar_viendo(&estado.pool, uid, 21).await?;
    let nuevos = listas::con_nuevos(&estado.pool, uid).await?;
    let esperando = listas::esperando(&estado.pool, uid).await?;
    let viendo = listas::viendo(&estado.pool, uid).await?;
    let favoritos = etiquetas::favoritos(&estado.pool, uid).await?;
    let luego = listas::para_ver_luego(&estado.pool, uid).await?;
    let historial = listas::historial(&estado.pool, uid, 20).await?;
    let primeros_nuevos: HashMap<String, u32> = nuevos::de_usuario(&estado.pool, uid)
        .await?
        .into_iter()
        .filter_map(|(titulo, episodios)| episodios.first().map(|ep| (titulo, *ep)))
        .collect();

    let elegido = continuar
        .first()
        .map(|fila| (fila, false))
        .or_else(|| nuevos.first().map(|fila| (fila, true)));
    let heroe = if let Some((fila, es_nuevo)) = elegido {
        let ficha_url = format!("/anime?t={}", codificar(&fila.titulo));
        let episodio = if es_nuevo {
            primeros_nuevos.get(&fila.titulo).copied()
        } else {
            fila.episodio
        };
        let accion_url = episodio
            .map(|ep| format!("/ver?t={}&ep={ep}", codificar(&fila.titulo)))
            .unwrap_or_else(|| ficha_url.clone());
        let generos = animes::obtener(&estado.pool, &fila.titulo)
            .await
            .ok()
            .flatten()
            .map(|anime| anime.generos.into_iter().take(3).collect())
            .unwrap_or_default();
        Some(Heroe {
            titulo: fila.titulo.clone(),
            portada: portada_segura(fila.portada.clone()),
            ficha_url,
            accion_url,
            accion_texto: if es_nuevo { "Ver" } else { "Continuar" },
            episodio,
            reloj: (!es_nuevo && fila.segundo > 0.0).then(|| reloj(fila.segundo)),
            nuevos: es_nuevo.then_some(fila.nuevos),
            generos,
        })
    } else {
        None
    };

    let mut secciones = Vec::new();
    let continuar_sin_heroe = if continuar.is_empty() {
        &continuar[..]
    } else {
        &continuar[1..]
    };
    for (titulo, filas, tipo) in [
        ("Continuar viendo", continuar_sin_heroe, "continuar"),
        ("Episodios nuevos", nuevos.as_slice(), "nuevos"),
        ("Esperando", esperando.as_slice(), "esperando"),
        ("Viendo", viendo.as_slice(), "viendo"),
        ("Favoritos", favoritos.as_slice(), "favoritos"),
        ("Para ver luego", luego.as_slice(), "luego"),
        ("Historial", historial.as_slice(), "historial"),
    ] {
        if let Some(seccion) = seccion(titulo, filas, tipo, &primeros_nuevos) {
            secciones.push(seccion);
        }
    }

    Ok(pagina(PaginaInicio {
        ctx: Contexto::sesion(&sesion).en("inicio"),
        heroe,
        secciones,
    })
    .into_response())
}

pub(super) fn texto_nuevos(cantidad: u32) -> String {
    if cantidad == 1 {
        "1 nuevo".to_owned()
    } else {
        format!("{cantidad} nuevos")
    }
}
