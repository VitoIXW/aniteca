use askama::Template;
use axum::{
    extract::{Form, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use super::{
    Contexto, Estado,
    auth::{Sesion, comprobar_csrf},
    error::AppError,
    pagina,
};
use crate::modelo::usuarios;

#[derive(Template)]
#[template(path = "cuenta.html")]
struct Cuenta<'a> {
    ctx: Contexto<'a>,
    nombre: &'a str,
    mensaje: &'a str,
    acento_actual: &'a str,
    muestras: &'static [Muestra; 6],
}

struct Muestra {
    clave: &'static str,
    color: &'static str,
    nombre: &'static str,
}

const MUESTRAS: [Muestra; 6] = [
    Muestra {
        clave: "carmesi",
        color: "#e11d48",
        nombre: "Carmesí",
    },
    Muestra {
        clave: "violeta",
        color: "#8b5cf6",
        nombre: "Violeta",
    },
    Muestra {
        clave: "ambar",
        color: "#f59e0b",
        nombre: "Ámbar",
    },
    Muestra {
        clave: "azul",
        color: "#3b82f6",
        nombre: "Azul",
    },
    Muestra {
        clave: "verde",
        color: "#10b981",
        nombre: "Verde",
    },
    Muestra {
        clave: "rosa",
        color: "#ec4899",
        nombre: "Rosa",
    },
];

pub async fn pagina_cuenta(sesion: Sesion) -> Response {
    mostrar(&sesion, "")
}

fn mostrar(sesion: &Sesion, mensaje: &str) -> Response {
    pagina(Cuenta {
        ctx: Contexto::sesion(sesion).en("cuenta"),
        nombre: &sesion.usuario.nombre,
        mensaje,
        acento_actual: &sesion.acento,
        muestras: &MUESTRAS,
    })
    .into_response()
}

#[derive(Deserialize)]
pub struct CambioAcento {
    #[serde(default)]
    csrf: String,
    acento: String,
}

pub async fn cambiar_acento(
    State(estado): State<Estado>,
    sesion: Sesion,
    cabeceras: HeaderMap,
    Form(datos): Form<CambioAcento>,
) -> Result<Response, AppError> {
    let csrf = cabeceras
        .get("X-CSRF-Token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(&datos.csrf);
    comprobar_csrf(&sesion, csrf)?;
    match usuarios::cambiar_acento(&estado.pool, sesion.usuario.id, &datos.acento).await {
        Ok(()) => Ok(Redirect::to("/cuenta").into_response()),
        Err(usuarios::ErrorUsuario::AcentoInvalido) => {
            Err(AppError(StatusCode::BAD_REQUEST, "Color no válido"))
        }
        Err(error) => {
            tracing::error!(%error, "Error al cambiar el color");
            Err(AppError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Error al cambiar el color",
            ))
        }
    }
}

#[derive(Deserialize)]
pub struct Cambio {
    #[serde(default)]
    csrf: String,
    actual: String,
    nueva: String,
    repetir: String,
}

pub async fn cambiar(
    State(estado): State<Estado>,
    sesion: Sesion,
    cabeceras: HeaderMap,
    Form(datos): Form<Cambio>,
) -> Result<Response, AppError> {
    let csrf = cabeceras
        .get("X-CSRF-Token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(&datos.csrf);
    comprobar_csrf(&sesion, csrf)?;
    if usuarios::verificar(&estado.pool, &sesion.usuario.nombre, &datos.actual)
        .await?
        .is_none()
    {
        return Ok(mostrar(&sesion, "La contraseña actual es incorrecta"));
    }
    if datos.nueva != datos.repetir {
        return Ok(mostrar(&sesion, "Las contraseñas nuevas no coinciden"));
    }
    if let Err(error) =
        usuarios::cambiar_contrasena(&estado.pool, sesion.usuario.id, &datos.nueva).await
    {
        return match error {
            usuarios::ErrorUsuario::ContrasenaCorta => {
                Ok(mostrar(&sesion, "La contraseña es demasiado corta"))
            }
            otro => {
                tracing::error!(%otro, "Error al cambiar contraseña");
                Err(AppError(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Error al cambiar la contraseña",
                ))
            }
        };
    }
    sqlx::query("DELETE FROM sesiones WHERE usuario_id = ?")
        .bind(sesion.usuario.id)
        .execute(&estado.pool)
        .await?;
    Ok(Redirect::to("/entrar").into_response())
}
