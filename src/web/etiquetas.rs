//! Acciones sobre etiquetas: formularios POST con CSRF que redirigen.

use axum::{
    extract::{Form, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use super::{
    Estado,
    anime::{destino, validar_titulo},
    auth::{Sesion, comprobar_csrf},
    error::AppError,
};
use crate::modelo::etiquetas::{self, ErrorEtiqueta};

#[derive(Deserialize)]
pub struct Accion {
    #[serde(default)]
    csrf: String,
    t: Option<String>,
    id: Option<String>,
    valor: Option<u8>,
    #[serde(default)]
    nombre: String,
}

impl From<ErrorEtiqueta> for AppError {
    fn from(error: ErrorEtiqueta) -> Self {
        match error {
            ErrorEtiqueta::NoExiste => AppError(StatusCode::NOT_FOUND, "Etiqueta no encontrada"),
            ErrorEtiqueta::Fija => AppError(
                StatusCode::BAD_REQUEST,
                "Favoritos no se puede renombrar ni borrar",
            ),
            ErrorEtiqueta::NombreInvalido => {
                AppError(StatusCode::BAD_REQUEST, "Nombre de etiqueta inválido")
            }
            ErrorEtiqueta::Repetida => AppError(
                StatusCode::BAD_REQUEST,
                "Ya tienes una etiqueta con ese nombre",
            ),
            ErrorEtiqueta::Db(error) => AppError::from(error),
        }
    }
}

/// Clave del aviso que se muestra al volver, si el error es del nombre.
pub(crate) fn clave_aviso(error: &ErrorEtiqueta) -> Option<&'static str> {
    match error {
        ErrorEtiqueta::Repetida => Some("repetida"),
        ErrorEtiqueta::NombreInvalido => Some("nombre"),
        _ => None,
    }
}

/// Texto del aviso para la clave recibida en la URL.
pub(crate) fn texto_aviso(clave: Option<&str>) -> Option<&'static str> {
    match clave? {
        "repetida" => Some("Ya tienes una etiqueta con ese nombre"),
        "nombre" => Some("El nombre debe tener entre 1 y 40 caracteres"),
        _ => None,
    }
}

pub(crate) fn id_etiqueta(id: Option<&str>) -> Result<i64, AppError> {
    id.and_then(|id| id.parse().ok())
        .ok_or(AppError(StatusCode::BAD_REQUEST, "Etiqueta inválida"))
}

fn titulo(datos: &Accion) -> Result<&str, AppError> {
    let titulo = datos.t.as_deref().unwrap_or_default();
    validar_titulo(titulo)?;
    Ok(titulo)
}

pub async fn poner(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    comprobar_csrf(&sesion, &datos.csrf)?;
    let titulo = titulo(&datos)?;
    let id = id_etiqueta(datos.id.as_deref())?;
    let activo = match datos.valor {
        Some(0) => false,
        Some(1) => true,
        _ => return Err(AppError(StatusCode::BAD_REQUEST, "Valor inválido")),
    };
    etiquetas::poner(&estado.pool, sesion.usuario.id, id, titulo, activo).await?;
    Ok(Redirect::to(&destino(titulo, None)).into_response())
}

/// Crea la etiqueta; con `t`, mete el anime y vuelve a su ficha.
pub async fn crear(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    comprobar_csrf(&sesion, &datos.csrf)?;
    let titulo = match datos.t.as_deref() {
        Some(_) => Some(titulo(&datos)?),
        None => None,
    };
    let volver = titulo.map_or_else(|| "/lista?f=etiquetas".to_owned(), |t| destino(t, None));
    let uid = sesion.usuario.id;
    match etiquetas::crear(&estado.pool, uid, &datos.nombre).await {
        Ok(id) => {
            if let Some(titulo) = titulo {
                etiquetas::poner(&estado.pool, uid, id, titulo, true).await?;
            }
            Ok(Redirect::to(&volver).into_response())
        }
        Err(error) => match clave_aviso(&error) {
            Some(clave) => Ok(Redirect::to(&format!("{volver}&aviso={clave}")).into_response()),
            None => Err(error.into()),
        },
    }
}

pub async fn renombrar(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    comprobar_csrf(&sesion, &datos.csrf)?;
    let id = id_etiqueta(datos.id.as_deref())?;
    let volver = format!("/lista/etiqueta?id={id}");
    match etiquetas::renombrar(&estado.pool, sesion.usuario.id, id, &datos.nombre).await {
        Ok(()) => Ok(Redirect::to(&volver).into_response()),
        Err(error) => match clave_aviso(&error) {
            Some(clave) => Ok(Redirect::to(&format!("{volver}&aviso={clave}")).into_response()),
            None => Err(error.into()),
        },
    }
}

pub async fn borrar(
    State(estado): State<Estado>,
    sesion: Sesion,
    Form(datos): Form<Accion>,
) -> Result<Response, AppError> {
    comprobar_csrf(&sesion, &datos.csrf)?;
    let id = id_etiqueta(datos.id.as_deref())?;
    etiquetas::borrar(&estado.pool, sesion.usuario.id, id).await?;
    Ok(Redirect::to("/lista?f=etiquetas").into_response())
}
