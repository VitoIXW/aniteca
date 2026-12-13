use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    extract::FromRequestParts,
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Redirect, Response},
};

use super::{Estado, error::AppError};
use crate::modelo::{sesiones, usuarios::Usuario};

#[derive(Clone)]
pub struct Sesion {
    pub usuario: Usuario,
    pub csrf: String,
}

pub struct Admin(pub Sesion);

#[derive(Default)]
pub struct Intentos(Mutex<HashMap<String, Registro>>);

struct Registro {
    fallos: u8,
    desde: Instant,
    bloqueado_hasta: Option<Instant>,
}

impl Intentos {
    pub fn bloqueado(&self, nombre: &str) -> bool {
        let mut mapa = self.0.lock().unwrap();
        let clave = nombre.to_lowercase();
        let ahora = Instant::now();
        let Some(registro) = mapa.get_mut(&clave) else {
            return false;
        };
        if registro.bloqueado_hasta.is_some_and(|hasta| ahora < hasta) {
            return true;
        }
        if ahora.duration_since(registro.desde) >= Duration::from_secs(15 * 60)
            || registro.bloqueado_hasta.is_some()
        {
            mapa.remove(&clave);
        }
        false
    }

    pub fn fallo(&self, nombre: &str) {
        let mut mapa = self.0.lock().unwrap();
        let ahora = Instant::now();
        let registro = mapa.entry(nombre.to_lowercase()).or_insert(Registro {
            fallos: 0,
            desde: ahora,
            bloqueado_hasta: None,
        });
        if ahora.duration_since(registro.desde) >= Duration::from_secs(15 * 60) {
            *registro = Registro {
                fallos: 0,
                desde: ahora,
                bloqueado_hasta: None,
            };
        }
        registro.fallos += 1;
        if registro.fallos >= 5 {
            registro.bloqueado_hasta = Some(ahora + Duration::from_secs(15 * 60));
        }
    }

    pub fn limpiar(&self, nombre: &str) {
        self.0.lock().unwrap().remove(&nombre.to_lowercase());
    }
}

pub fn token_cookie(parts: &Parts) -> Option<String> {
    let cabecera = parts
        .headers
        .get(axum::http::header::COOKIE)?
        .to_str()
        .ok()?;
    cabecera
        .split(';')
        .filter_map(|par| par.trim().split_once('='))
        .find(|(nombre, _)| *nombre == "aniteca_sesion")
        .map(|(_, valor)| valor.to_owned())
}

impl FromRequestParts<Estado> for Sesion {
    type Rejection = Response;
    async fn from_request_parts(
        parts: &mut Parts,
        estado: &Estado,
    ) -> Result<Self, Self::Rejection> {
        if let Some(token) = token_cookie(parts) {
            match sesiones::buscar(&estado.pool, &token).await {
                Ok(Some((usuario, csrf))) => return Ok(Self { usuario, csrf }),
                Ok(None) => {}
                Err(_) => {
                    return Err(AppError(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "Error de base de datos",
                    )
                    .into_response());
                }
            }
        }
        if parts.uri.path().starts_with("/api/") {
            return Err(AppError(StatusCode::UNAUTHORIZED, "Sesión necesaria").into_response());
        }
        let destino = match crate::modelo::usuarios::hay_usuarios(&estado.pool).await {
            Ok(true) => "/entrar",
            Ok(false) => "/configuracion-inicial",
            Err(_) => {
                return Err(
                    AppError(StatusCode::INTERNAL_SERVER_ERROR, "Error de base de datos")
                        .into_response(),
                );
            }
        };
        Err(Redirect::to(destino).into_response())
    }
}

impl FromRequestParts<Estado> for Admin {
    type Rejection = Response;
    async fn from_request_parts(
        parts: &mut Parts,
        estado: &Estado,
    ) -> Result<Self, Self::Rejection> {
        let sesion = Sesion::from_request_parts(parts, estado).await?;
        if sesion.usuario.es_admin {
            Ok(Self(sesion))
        } else {
            Err(
                AppError(StatusCode::FORBIDDEN, "Acceso reservado a administradores")
                    .into_response(),
            )
        }
    }
}

pub fn comprobar_csrf(sesion: &Sesion, recibido: &str) -> Result<(), AppError> {
    if !recibido.is_empty() && recibido == sesion.csrf {
        Ok(())
    } else {
        Err(AppError(StatusCode::FORBIDDEN, "Token CSRF inválido"))
    }
}
