use std::{collections::HashSet, time::Duration};

use askama::Template;
use axum::{
    extract::{Form, Query, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;

use super::{
    Contexto, Estado,
    auth::{Sesion, comprobar_csrf},
    error::AppError,
    inicio::{Cartel, porcentaje, portada_segura, reloj},
    pagina,
};
use crate::{
    comprobador::{comprobar_anime, comprobar_si_toca_resultado},
    fuente::{Fuente, FuenteError, cache::Origen},
    metadatos,
    modelo::{
        animes,
        etiquetas::{self, Etiqueta},
        listas, nuevos, progreso, seguimiento,
    },
};

const EPISODIOS_POR_PAGINA: u32 = 100;
/// Sinopsis de hasta esta longitud se muestra entera, sin «Más».
const SINOPSIS_CORTA: usize = 220;

#[derive(Deserialize)]
pub struct Consulta {
    #[serde(default)]
    q: String,
}

#[derive(Deserialize)]
pub struct Titulo {
    #[serde(default)]
    t: String,
    p: Option<String>,
    aviso: Option<String>,
}

#[derive(Deserialize)]
pub struct Accion {
    #[serde(default)]
    t: String,
    #[serde(default)]
    csrf: String,
    valor: Option<u8>,
    ep: Option<String>,
    visto: Option<u8>,
    retorno: Option<String>,
}

struct FilaEp {
    numero: u32,
    estado: Option<String>,
    visto: bool,
    actual: bool,
    progreso: Option<u32>,
    ver_url: String,
}

struct PaginaEp {
    inicio: u32,
    fin: u32,
    actual: bool,
    url: String,
}

#[derive(Template)]
#[template(path = "buscar.html")]
struct PaginaBuscar<'a> {
    ctx: Contexto<'a>,
    consulta: &'a str,
    carteles: Vec<Cartel>,
}

#[derive(Template)]
#[template(path = "anime.html")]
struct PaginaAnime<'a> {
    ctx: Contexto<'a>,
    titulo: &'a str,
    estado: Option<String>,
    portada: Option<String>,
    sinopsis: Option<String>,
    generos: Vec<String>,
    estudio: Option<String>,
    temporada: Option<String>,
    sinopsis_larga: bool,
    viendo: bool,
    esperando: bool,
    luego: bool,
    visto_entero: bool,
    empezar: bool,
    ver_de_nuevo_url: Option<String>,
    continuar_url: Option<String>,
    continuar_ep: Option<u32>,
    relacionados: Vec<Cartel>,
    recomendados: Vec<Cartel>,
    episodios: Vec<FilaEp>,
    total_episodios: u32,
    url_anime: String,
    paginas: Vec<PaginaEp>,
    episodios_por_pagina: u32,
    hay_nuevos: bool,
    aviso_actualizacion: bool,
    etiquetas: Vec<(Etiqueta, bool)>,
    aviso_etiqueta: Option<&'static str>,
}

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorFuente<'a> {
    ctx: Contexto<'a>,
    mensaje: &'a str,
}

fn codificar(titulo: &str) -> String {
    utf8_percent_encode(titulo, NON_ALPHANUMERIC).to_string()
}

pub(crate) fn destino(titulo: &str, episodio: Option<u32>) -> String {
    let mut ruta = format!("/anime?t={}", codificar(titulo));
    if let Some(ep) = episodio {
        ruta.push_str(&format!(
            "&p={}#ep-{ep}",
            (ep - 1) / EPISODIOS_POR_PAGINA + 1
        ));
    }
    ruta
}

fn cartel_ficha(
    titulo: String,
    portada: Option<String>,
    tipo: Option<&str>,
    insignia: Option<String>,
) -> Cartel {
    Cartel {
        url: destino(&titulo, None),
        portada: portada_segura(portada),
        subtitulo: subtitulo_busqueda(tipo, None),
        titulo,
        progreso: None,
        insignia,
    }
}

fn enlace_ver(titulo: &str, episodio: u32) -> String {
    format!("/ver?t={}&ep={episodio}", codificar(titulo))
}

pub(crate) fn validar_titulo(titulo: &str) -> Result<(), AppError> {
    if titulo.trim().is_empty() {
        Err(AppError(
            StatusCode::BAD_REQUEST,
            "Falta el título del anime",
        ))
    } else if titulo.starts_with('-') {
        Err(AppError(
            StatusCode::BAD_REQUEST,
            "Título de anime inválido",
        ))
    } else {
        Ok(())
    }
}

fn error_fuente(sesion: &Sesion) -> Response {
    (
        StatusCode::BAD_GATEWAY,
        pagina(ErrorFuente {
            ctx: Contexto::sesion(sesion),
            mensaje: "No se pudo obtener el anime. Puede que JKAnime haya cambiado. Inténtalo más tarde.",
        }),
    ).into_response()
}

/// Subtítulo del cartel de búsqueda: tipo si se conoce y «· N eps» solo si el total está guardado.
fn subtitulo_busqueda(tipo: Option<&str>, total: Option<u32>) -> Option<String> {
    let tipo = tipo
        .map(str::trim)
        .filter(|tipo| !tipo.is_empty())
        .map(|tipo| match tipo.to_lowercase().as_str() {
            "tv" | "serie" => "TV".to_owned(),
            "ova" => "OVA".to_owned(),
            "ona" => "ONA".to_owned(),
            "pelicula" | "película" | "movie" => "Película".to_owned(),
            otro => {
                let mut letras = otro.chars();
                letras
                    .next()
                    .map(|primera| primera.to_uppercase().chain(letras).collect())
                    .unwrap_or_default()
            }
        });
    match (tipo, total) {
        (Some(tipo), Some(total)) => Some(format!("{tipo} · {total} eps")),
        (Some(tipo), None) => Some(tipo),
        (None, Some(total)) => Some(format!("{total} eps")),
        (None, None) => None,
    }
}

pub async fn buscar(
    State(estado): State<Estado>,
    sesion: Sesion,
    Query(datos): Query<Consulta>,
) -> Result<Response, AppError> {
    let consulta = datos
        .q
        .trim()
        .trim_start_matches(|c: char| c == '-' || c.is_whitespace());
    let inicio = tokio::time::Instant::now();
    if !consulta.is_empty() && estado.config.metadatos {
        estado.portadas.iniciar(estado.cliente.clone(), consulta);
    }
    let titulos = if consulta.is_empty() {
        Vec::new()
    } else {
        match estado.fuente.buscar(consulta).await {
            Ok(titulos) => titulos,
            Err(_) => return Ok(error_fuente(&sesion)),
        }
    };
    let portadas = if consulta.is_empty() || !estado.config.metadatos {
        None
    } else {
        let margen = Duration::from_secs(5)
            .saturating_sub(inicio.elapsed())
            .min(Duration::from_millis(500));
        estado.portadas.esperar(consulta, margen).await
    };
    let mut carteles = Vec::with_capacity(titulos.len());
    for titulo in titulos {
        let guardado = animes::obtener(&estado.pool, &titulo).await?;
        let subtitulo = guardado.as_ref().and_then(|anime| {
            subtitulo_busqueda(
                anime.tipo.as_deref(),
                (anime.total > 0).then_some(anime.total),
            )
        });
        let portada = guardado
            .and_then(|anime| anime.portada)
            .filter(|url| url.starts_with("https://"))
            .or_else(|| {
                portadas.as_ref().and_then(|portadas| {
                    portadas
                        .iter()
                        .find(|(nombre, _, _)| nombre == &titulo)
                        .or_else(|| {
                            portadas.iter().find(|(nombre, _, _)| {
                                nombre.to_lowercase() == titulo.to_lowercase()
                            })
                        })
                        .map(|(_, url, _)| url.clone())
                })
            });
        carteles.push(Cartel {
            url: destino(&titulo, None),
            titulo,
            portada,
            subtitulo,
            progreso: None,
            insignia: None,
        });
    }
    Ok(pagina(PaginaBuscar {
        ctx: Contexto::sesion(&sesion).en("buscar"),
        consulta,
        carteles,
    })
    .into_response())
}

pub async fn ficha(
    State(estado): State<Estado>,
    sesion: Sesion,
    Query(datos): Query<Titulo>,
) -> Result<Response, AppError> {
    validar_titulo(&datos.t)?;
    let titulo = datos.t;
    animes::asegurar(&estado.pool, &titulo).await?;
    if estado.config.metadatos {
        let pool = estado.pool.clone();
        let cliente = estado.cliente.clone();
        let titulo_metadatos = titulo.clone();
        tokio::spawn(async move {
            metadatos::actualizar_si_toca(&pool, &cliente, &titulo_metadatos).await;
        });
    }
    let ahora = chrono::Utc::now().timestamp();
    let fallo = comprobar_si_toca_resultado(&estado.pool, &estado.fuente, &titulo, ahora)
        .await
        .err();
    let anime = animes::obtener(&estado.pool, &titulo)
        .await?
        .ok_or(AppError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Anime no disponible",
        ))?;
    if anime.comprobado.is_none()
        && let Some(fallo) = &fallo
    {
        return Ok(if matches!(fallo, FuenteError::NoEncontrado(_)) {
            Redirect::to(&format!("/buscar?q={}", codificar(&titulo))).into_response()
        } else {
            error_fuente(&sesion)
        });
    }
    let marca = seguimiento::marca(&estado.pool, sesion.usuario.id, &titulo).await?;
    let visto_entero = listas::terminado(&estado.pool, sesion.usuario.id, &titulo).await?;
    let estados = progreso::estados(&estado.pool, sesion.usuario.id, &titulo).await?;
    let nuevos: HashSet<u32> = nuevos::de_usuario(&estado.pool, sesion.usuario.id)
        .await?
        .into_iter()
        .find(|(nombre, _)| nombre == &titulo)
        .map(|(_, episodios)| episodios.into_iter().collect())
        .unwrap_or_default();
    let continuar =
        progreso::continuar(&estado.pool, sesion.usuario.id, &titulo, anime.total).await?;
    let empezar =
        continuar.is_some_and(|c| c.episodio == 1 && c.segundo == 0.0) && estados.is_empty();
    let (continuar_url, continuar_ep) = match continuar {
        Some(c) => (Some(enlace_ver(&titulo, c.episodio)), Some(c.episodio)),
        None => (None, None),
    };
    let numero_paginas = anime.total.saturating_sub(1) / EPISODIOS_POR_PAGINA + 1;
    let pagina_por_defecto = if estados.is_empty() {
        numero_paginas
    } else {
        continuar_ep
            .map(|ep| (ep - 1) / EPISODIOS_POR_PAGINA + 1)
            .unwrap_or(numero_paginas)
    };
    let pagina_actual = datos
        .p
        .as_deref()
        .and_then(|p| p.parse::<u32>().ok())
        .filter(|&p| p >= 1 && p <= numero_paginas)
        .unwrap_or(pagina_por_defecto);
    let inicio = (pagina_actual - 1) * EPISODIOS_POR_PAGINA + 1;
    let fin = pagina_actual
        .saturating_mul(EPISODIOS_POR_PAGINA)
        .min(anime.total);
    let url_anime = destino(&titulo, None);
    let paginas = if anime.total > EPISODIOS_POR_PAGINA {
        (1..=numero_paginas)
            .map(|numero| PaginaEp {
                inicio: (numero - 1) * EPISODIOS_POR_PAGINA + 1,
                fin: numero.saturating_mul(EPISODIOS_POR_PAGINA).min(anime.total),
                actual: numero == pagina_actual,
                url: format!("{url_anime}&p={numero}"),
            })
            .collect()
    } else {
        Vec::new()
    };
    let episodios = (inicio..=fin)
        .rev()
        .map(|numero| {
            let estado = estados.get(&numero);
            let visto = estado.is_some_and(|estado| estado.visto);
            // Una segunda vista empezada cuenta como «a medias» aunque esté visto.
            let a_medias = estado
                .filter(|estado| estado.a_medias() || (!estado.visto && estado.segundo > 0.0));
            let etiqueta = if let Some(estado) = a_medias {
                Some(format!("Te quedaste en {}", reloj(estado.segundo)))
            } else if visto {
                Some("Visto".to_owned())
            } else if nuevos.contains(&numero) {
                Some("Nuevo".to_owned())
            } else {
                None
            };
            FilaEp {
                numero,
                estado: etiqueta,
                visto,
                actual: continuar_ep == Some(numero),
                progreso: a_medias.and_then(|estado| porcentaje(estado.segundo, estado.duracion)),
                ver_url: enlace_ver(&titulo, numero),
            }
        })
        .collect();
    let relacionados = anime
        .relacionados
        .into_iter()
        .filter(|rel| !rel.titulo.trim().is_empty() && rel.titulo != titulo)
        .map(|rel| {
            cartel_ficha(
                rel.titulo,
                rel.portada,
                rel.tipo.as_deref(),
                Some(rel.relacion).filter(|relacion| !relacion.trim().is_empty()),
            )
        })
        .collect();
    let recomendados = anime
        .recomendados
        .into_iter()
        .filter(|rec| !rec.titulo.trim().is_empty() && rec.titulo != titulo)
        .map(|rec| cartel_ficha(rec.titulo, rec.portada, rec.tipo.as_deref(), None))
        .collect();
    let sinopsis = anime
        .sinopsis
        .map(|texto| texto.trim().to_owned())
        .filter(|texto| !texto.is_empty());
    let pagina = PaginaAnime {
        ctx: Contexto::sesion(&sesion),
        titulo: &titulo,
        estado: anime.estado,
        portada: portada_segura(anime.portada),
        sinopsis_larga: sinopsis
            .as_ref()
            .is_some_and(|texto| texto.chars().count() > SINOPSIS_CORTA),
        sinopsis,
        generos: anime.generos.into_iter().take(4).collect(),
        estudio: anime.estudio,
        temporada: anime.temporada,
        viendo: marca.viendo,
        esperando: marca.esperando,
        luego: marca.luego,
        ver_de_nuevo_url: (continuar_url.is_none() && visto_entero && anime.total > 0)
            .then(|| enlace_ver(&titulo, 1)),
        visto_entero,
        empezar,
        continuar_url,
        continuar_ep,
        relacionados,
        recomendados,
        episodios,
        total_episodios: anime.total,
        url_anime,
        paginas,
        episodios_por_pagina: EPISODIOS_POR_PAGINA,
        hay_nuevos: !nuevos.is_empty(),
        aviso_actualizacion: fallo.is_some(),
        etiquetas: etiquetas::de_anime(&estado.pool, sesion.usuario.id, &titulo).await?,
        aviso_etiqueta: super::etiquetas::texto_aviso(datos.aviso.as_deref()),
    };
    Ok(super::pagina(pagina).into_response())
}

fn validar_accion(sesion: &Sesion, datos: &Accion) -> Result<(), AppError> {
    comprobar_csrf(sesion, &datos.csrf)?;
    validar_titulo(&datos.t)
}

async fn total(estado: &Estado, sesion: &Sesion, titulo: &str) -> Result<u32, Response> {
    let anime = animes::obtener(&estado.pool, titulo)
        .await
        .map_err(|e| AppError::from(e).into_response())?;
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
    .map_err(|_| error_fuente(sesion))?;
    animes::obtener(&estado.pool, titulo)
        .await
        .map_err(|e| AppError::from(e).into_response())?
        .map(|anime| anime.total)
        .ok_or_else(|| {
            AppError(StatusCode::INTERNAL_SERVER_ERROR, "Anime no disponible").into_response()
        })
}

pub(crate) fn validar_episodio(
    ep: Option<&str>,
    total: u32,
    fuera_rango: StatusCode,
) -> Result<u32, AppError> {
    let ep = ep
        .ok_or(AppError(StatusCode::BAD_REQUEST, "Falta el episodio"))?
        .parse::<u32>()
        .map_err(|_| AppError(StatusCode::BAD_REQUEST, "Episodio inválido"))?;
    if ep == 0 || ep > total {
        Err(AppError(fuera_rango, "Episodio fuera de rango"))
    } else {
        Ok(ep)
    }
}

fn episodio(datos: &Accion, total: u32) -> Result<u32, AppError> {
    validar_episodio(datos.ep.as_deref(), total, StatusCode::BAD_REQUEST)
}

fn bandera(valor: Option<u8>) -> Result<bool, AppError> {
    match valor {
        Some(0) => Ok(false),
        Some(1) => Ok(true),
        _ => Err(AppError(StatusCode::BAD_REQUEST, "Valor inválido")),
    }
}

pub async fn viendo(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    validar_accion(&sesion, &datos)?;
    let activo = bandera(datos.valor)?;
    if activo {
        animes::asegurar(&estado.pool, &datos.t).await?;
        if comprobar_anime(
            &estado.pool,
            &estado.fuente,
            &datos.t,
            Origen::Usuario,
            chrono::Utc::now().timestamp(),
        )
        .await
        .is_err()
        {
            return Ok(error_fuente(&sesion));
        }
    }
    seguimiento::marcar_viendo(&estado.pool, sesion.usuario.id, &datos.t, activo).await?;
    Ok(Redirect::to(&destino(&datos.t, None)).into_response())
}

pub async fn esperando(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    validar_accion(&sesion, &datos)?;
    let activo = bandera(datos.valor)?;
    if activo {
        animes::asegurar(&estado.pool, &datos.t).await?;
        if comprobar_anime(
            &estado.pool,
            &estado.fuente,
            &datos.t,
            Origen::Usuario,
            chrono::Utc::now().timestamp(),
        )
        .await
        .is_err()
        {
            return Ok(error_fuente(&sesion));
        }
    }
    seguimiento::marcar_esperando(&estado.pool, sesion.usuario.id, &datos.t, activo).await?;
    Ok(Redirect::to(&destino(&datos.t, None)).into_response())
}

pub async fn luego(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    validar_accion(&sesion, &datos)?;
    let activo = bandera(datos.valor)?;
    animes::asegurar(&estado.pool, &datos.t).await?;
    seguimiento::marcar_luego(&estado.pool, sesion.usuario.id, &datos.t, activo).await?;
    Ok(Redirect::to(&destino(&datos.t, None)).into_response())
}

pub async fn visto(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    validar_accion(&sesion, &datos)?;
    let total = match total(&estado, &sesion, &datos.t).await {
        Ok(total) => total,
        Err(error) => return Ok(error),
    };
    let ep = episodio(&datos, total)?;
    let visto = bandera(datos.visto)?;
    progreso::marcar(&estado.pool, sesion.usuario.id, &datos.t, ep, visto).await?;
    Ok(Redirect::to(&destino(&datos.t, Some(ep))).into_response())
}

pub async fn hasta(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    validar_accion(&sesion, &datos)?;
    let total = match total(&estado, &sesion, &datos.t).await {
        Ok(total) => total,
        Err(error) => return Ok(error),
    };
    let ep = episodio(&datos, total)?;
    progreso::marcar_hasta(&estado.pool, sesion.usuario.id, &datos.t, ep).await?;
    Ok(Redirect::to(&destino(&datos.t, Some(ep))).into_response())
}

pub async fn todo(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    validar_accion(&sesion, &datos)?;
    let total = match total(&estado, &sesion, &datos.t).await {
        Ok(total) => total,
        Err(error) => return Ok(error),
    };
    progreso::marcar_todo(&estado.pool, sesion.usuario.id, &datos.t, total).await?;
    Ok(Redirect::to(&destino(&datos.t, None)).into_response())
}

pub async fn desmarcar_todo(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    validar_accion(&sesion, &datos)?;
    progreso::desmarcar_todo(&estado.pool, sesion.usuario.id, &datos.t).await?;
    Ok(Redirect::to(&destino(&datos.t, None)).into_response())
}

pub async fn descartar_nuevos(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    validar_accion(&sesion, &datos)?;
    nuevos::descartar(&estado.pool, sesion.usuario.id, &datos.t).await?;
    let ruta = if datos.retorno.as_deref() == Some("inicio") {
        "/".to_owned()
    } else {
        destino(&datos.t, None)
    };
    Ok(Redirect::to(&ruta).into_response())
}
