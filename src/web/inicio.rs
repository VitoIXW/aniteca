use std::collections::HashMap;

use askama::Template;
use axum::{
    extract::State,
    response::{IntoResponse, Response},
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use sqlx::Row;

use super::{Contexto, Estado, auth::Sesion, error::AppError, pagina};
use crate::modelo::nuevos;

struct Nuevo {
    titulo: String,
    portada: Option<String>,
    url: String,
    cantidad: usize,
}

struct Continuacion {
    titulo: String,
    portada: Option<String>,
    ficha_url: String,
    ver_url: String,
    episodio: u32,
    reloj: String,
}

struct Estreno {
    titulo: String,
    portada: Option<String>,
    url: String,
}

#[derive(Template)]
#[template(path = "inicio.html")]
struct PaginaInicio<'a> {
    ctx: Contexto<'a>,
    nombre: &'a str,
    nuevos: Vec<Nuevo>,
    continuar: Vec<Continuacion>,
    estrenos: Vec<Estreno>,
}

fn codificar(titulo: &str) -> String {
    utf8_percent_encode(titulo, NON_ALPHANUMERIC).to_string()
}

fn portada_segura(portada: Option<String>) -> Option<String> {
    portada.filter(|url| url.starts_with("https://"))
}

fn reloj(segundos: f64) -> String {
    let total = if segundos.is_finite() && segundos > 0.0 {
        segundos as u64
    } else {
        0
    };
    format!("{}:{:02}", total / 60, total % 60)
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

    // Una consulta para toda la lista: el último progreso de cada anime se calcula en SQLite.
    let filas = sqlx::query(
        "WITH ultimo AS (SELECT titulo, episodio, segundo, visto, actualizado, ROW_NUMBER() OVER (PARTITION BY titulo ORDER BY actualizado DESC, episodio DESC) AS posicion FROM progreso WHERE usuario_id = ?) SELECT s.titulo, s.desde, a.total, a.portada, u.episodio, u.segundo, u.visto, u.actualizado FROM seguimientos s LEFT JOIN animes a ON a.titulo = s.titulo LEFT JOIN ultimo u ON u.titulo = s.titulo AND u.posicion = 1 WHERE s.usuario_id = ? ORDER BY COALESCE(u.actualizado, s.desde) DESC, s.titulo COLLATE NOCASE",
    )
    .bind(sesion.usuario.id)
    .bind(sesion.usuario.id)
    .fetch_all(&estado.pool)
    .await?;

    let mut continuar = Vec::new();
    let mut estrenos = Vec::new();
    let mut portadas = HashMap::new();
    for fila in filas {
        let titulo: String = fila.get("titulo");
        let portada = portada_segura(fila.get("portada"));
        portadas.insert(titulo.clone(), portada.clone());
        let total = fila.get::<Option<i64>, _>("total").unwrap_or(0) as u32;
        let ficha_url = format!("/anime?t={}", codificar(&titulo));
        if total == 0 {
            estrenos.push(Estreno {
                titulo,
                portada,
                url: ficha_url,
            });
            continue;
        }
        let ultimo = fila.get::<Option<i64>, _>("episodio");
        let (episodio, segundo) = match ultimo {
            None => (1, 0.0),
            Some(ep) if fila.get::<bool, _>("visto") => {
                let ep = ep as u32;
                if ep >= total {
                    continue;
                }
                (ep + 1, 0.0)
            }
            Some(ep) => (ep as u32, fila.get("segundo")),
        };
        continuar.push(Continuacion {
            ver_url: format!("/ver?t={}&ep={episodio}", codificar(&titulo)),
            titulo,
            portada,
            ficha_url,
            episodio,
            reloj: reloj(segundo),
        });
    }

    let nuevos = nuevos::de_usuario(&estado.pool, sesion.usuario.id)
        .await?
        .into_iter()
        .filter_map(|(titulo, episodios)| {
            let primero = episodios.first()?;
            Some(Nuevo {
                url: format!("/anime?t={}#ep-{primero}", codificar(&titulo)),
                portada: portadas.get(&titulo).cloned().flatten(),
                titulo,
                cantidad: episodios.len(),
            })
        })
        .collect();

    Ok(pagina(PaginaInicio {
        ctx: Contexto::sesion(&sesion).en("inicio"),
        nombre: &sesion.usuario.nombre,
        nuevos,
        continuar,
        estrenos,
    })
    .into_response())
}
