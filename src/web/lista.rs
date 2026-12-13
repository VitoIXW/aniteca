use std::collections::HashSet;

use askama::Template;
use axum::{
    extract::{Query, State},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use super::{
    Contexto, Estado,
    auth::Sesion,
    error::AppError,
    inicio::{Cartel, codificar, portada_segura, texto_nuevos},
    pagina,
};
use crate::modelo::listas::{self, FilaAnime};

#[derive(Deserialize)]
pub struct Parametros {
    #[serde(default)]
    f: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filtro {
    Todo,
    Viendo,
    Esperando,
    Luego,
    Nuevos,
    Vistos,
}

const FILTROS: [(Filtro, &str, &str); 6] = [
    (Filtro::Todo, "todo", "Todo"),
    (Filtro::Viendo, "viendo", "Viendo"),
    (Filtro::Esperando, "esperando", "Esperando"),
    (Filtro::Luego, "luego", "Para ver luego"),
    (Filtro::Nuevos, "nuevos", "Con nuevos"),
    (Filtro::Vistos, "vistos", "Vistos"),
];

impl Filtro {
    fn desde(valor: &str) -> Self {
        FILTROS
            .iter()
            .find(|(_, clave, _)| *clave == valor)
            .map_or(Filtro::Todo, |(filtro, _, _)| *filtro)
    }

    fn vacio(self) -> &'static str {
        match self {
            Filtro::Todo => "Tu lista está vacía. Busca un anime para empezar.",
            Filtro::Viendo => "No estás viendo ningún anime ahora mismo.",
            Filtro::Esperando => "No estás esperando ningún anime.",
            Filtro::Luego => "No tienes nada guardado para ver luego.",
            Filtro::Nuevos => "No hay episodios nuevos por ahora.",
            Filtro::Vistos => "Aún no has terminado ningún anime.",
        }
    }
}

struct Chip {
    url: String,
    texto: &'static str,
    activo: bool,
}

#[derive(Template)]
#[template(path = "lista.html")]
struct PaginaLista<'a> {
    ctx: Contexto<'a>,
    chips: Vec<Chip>,
    carteles: Vec<Cartel>,
    vacio: &'static str,
}

fn cartel(fila: &FilaAnime, subtitulo: Option<&'static str>) -> Cartel {
    Cartel {
        titulo: fila.titulo.clone(),
        portada: portada_segura(fila.portada.clone()),
        url: format!("/anime?t={}", codificar(&fila.titulo)),
        subtitulo: subtitulo.map(str::to_owned),
        progreso: None,
        insignia: (fila.nuevos > 0).then(|| texto_nuevos(fila.nuevos)),
    }
}

pub async fn pagina_lista(
    State(estado): State<Estado>,
    sesion: Sesion,
    Query(parametros): Query<Parametros>,
) -> Result<Response, AppError> {
    let uid = sesion.usuario.id;
    let filtro = Filtro::desde(&parametros.f);
    let mut carteles = Vec::new();
    match filtro {
        Filtro::Nuevos => {
            let viendo = listas::viendo(&estado.pool, uid).await?;
            let esperando = listas::esperando(&estado.pool, uid).await?;
            let tipo = |titulo: &str| {
                if viendo.iter().any(|fila| fila.titulo == titulo) {
                    Some("Viendo")
                } else if esperando.iter().any(|fila| fila.titulo == titulo) {
                    Some("Esperando")
                } else {
                    None
                }
            };
            for fila in listas::con_nuevos(&estado.pool, uid).await? {
                carteles.push(cartel(&fila, tipo(&fila.titulo)));
            }
        }
        _ => {
            let mut vistos = HashSet::new();
            let grupos = [
                (Filtro::Viendo, "Viendo"),
                (Filtro::Esperando, "Esperando"),
                (Filtro::Luego, "Para ver luego"),
                (Filtro::Vistos, "Visto"),
            ];
            for (grupo, subtitulo) in grupos {
                if filtro != Filtro::Todo && filtro != grupo {
                    continue;
                }
                let filas = match grupo {
                    Filtro::Viendo => listas::viendo(&estado.pool, uid).await?,
                    Filtro::Esperando => listas::esperando(&estado.pool, uid).await?,
                    Filtro::Vistos => listas::vistos(&estado.pool, uid).await?,
                    _ => listas::para_ver_luego(&estado.pool, uid).await?,
                };
                for fila in filas {
                    if vistos.insert(fila.titulo.clone()) {
                        carteles.push(cartel(&fila, Some(subtitulo)));
                    }
                }
            }
        }
    }
    let chips = FILTROS
        .iter()
        .map(|(f, clave, texto)| Chip {
            url: format!("/lista?f={clave}"),
            texto,
            activo: *f == filtro,
        })
        .collect();
    Ok(pagina(PaginaLista {
        ctx: Contexto::sesion(&sesion).en("lista"),
        chips,
        carteles,
        vacio: filtro.vacio(),
    })
    .into_response())
}
