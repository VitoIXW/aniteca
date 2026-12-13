use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::FromRequestParts,
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Redirect, Response},
};
use serde_json::json;

use super::{Estado, error::AppError};
use crate::modelo::{
    sesiones,
    usuarios::{self, Usuario},
};

#[derive(Clone)]
pub struct Sesion {
    pub usuario: Usuario,
    pub csrf: String,
    /// Clave del color de acento del usuario.
    pub acento: String,
}

pub struct Admin(pub Sesion);

#[derive(Default)]
pub struct Intentos(Mutex<HashMap<String, Registro>>);

struct Registro {
    fallos: u8,
    en_curso: u8,
    desde: Instant,
    bloqueado_hasta: Option<Instant>,
}

pub struct Intento<'a> {
    intentos: &'a Intentos,
    clave: String,
    resultado: Option<bool>,
}

impl Intento<'_> {
    pub fn fallo(mut self) {
        self.resultado = Some(false);
    }
    pub fn exito(mut self) {
        self.resultado = Some(true);
    }
}

impl Drop for Intento<'_> {
    fn drop(&mut self) {
        let mut mapa = self.intentos.0.lock().unwrap();
        let Some(registro) = mapa.get_mut(&self.clave) else {
            return;
        };
        registro.en_curso -= 1;
        match self.resultado {
            Some(false) => {
                registro.fallos += 1;
                if registro.fallos >= 5 {
                    registro.bloqueado_hasta = Some(Instant::now() + Duration::from_secs(15 * 60));
                }
            }
            Some(true) => {
                registro.fallos = 0;
                registro.desde = Instant::now();
                registro.bloqueado_hasta = None;
            }
            None => {}
        }
        if registro.en_curso == 0 && registro.fallos == 0 {
            mapa.remove(&self.clave);
        }
    }
}

impl Intentos {
    pub fn cantidad(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    pub fn iniciar(&self, nombre: &str) -> Option<Intento<'_>> {
        let mut mapa = self.0.lock().unwrap();
        let clave = nombre.to_lowercase();
        let ahora = Instant::now();
        if mapa.len() >= 1000 {
            mapa.retain(|_, registro| {
                registro.en_curso > 0
                    || registro.bloqueado_hasta.is_some_and(|hasta| ahora < hasta)
                    || ahora.duration_since(registro.desde) < Duration::from_secs(15 * 60)
            });
        }
        let registro = mapa.entry(clave.clone()).or_insert(Registro {
            fallos: 0,
            en_curso: 0,
            desde: ahora,
            bloqueado_hasta: None,
        });
        if registro.bloqueado_hasta.is_some_and(|hasta| ahora < hasta) {
            return None;
        }
        if registro.bloqueado_hasta.is_some()
            || (registro.en_curso == 0
                && ahora.duration_since(registro.desde) >= Duration::from_secs(15 * 60))
        {
            *registro = Registro {
                fallos: 0,
                en_curso: 0,
                desde: ahora,
                bloqueado_hasta: None,
            };
        }
        if registro.fallos + registro.en_curso >= 5 {
            return None;
        }
        registro.en_curso += 1;
        Some(Intento {
            intentos: self,
            clave,
            resultado: None,
        })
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
                Ok(Some((usuario, csrf))) => {
                    // El acento es solo estético: si falla, el de por defecto.
                    let acento = usuarios::acento(&estado.pool, usuario.id)
                        .await
                        .unwrap_or_else(|error| {
                            tracing::warn!(%error, "Error al leer el acento; se usa el de por defecto");
                            "carmesi".to_owned()
                        });
                    return Ok(Self {
                        usuario,
                        csrf,
                        acento,
                    });
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::error!(%error, "Error al consultar sesión");
                    if parts.uri.path().starts_with("/api/") {
                        return Err((
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(json!({"error": "Error de base de datos"})),
                        )
                            .into_response());
                    }
                    return Err(AppError(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "Error de base de datos",
                    )
                    .into_response());
                }
            }
        }
        if parts.uri.path().starts_with("/api/") {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": "Sesión necesaria"})),
            )
                .into_response());
        }
        let destino = match crate::modelo::usuarios::hay_usuarios(&estado.pool).await {
            Ok(true) => "/entrar",
            Ok(false) => "/configuracion-inicial",
            Err(error) => {
                tracing::error!(%error, "Error al consultar usuarios");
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
    let esperado = sesion.csrf.as_bytes();
    let recibido = recibido.as_bytes();
    if esperado.len() != recibido.len() || esperado.is_empty() {
        return Err(AppError(StatusCode::FORBIDDEN, "Token CSRF inválido"));
    }
    let diferencia = esperado
        .iter()
        .zip(recibido)
        .fold(0_u8, |acc, (a, b)| acc | (a ^ b));
    if diferencia == 0 {
        Ok(())
    } else {
        Err(AppError(StatusCode::FORBIDDEN, "Token CSRF inválido"))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn poda_intentos_antiguos_al_superar_mil_entradas() {
        let intentos = Intentos::default();
        let antiguo = Instant::now() - Duration::from_secs(16 * 60);
        {
            let mut mapa = intentos.0.lock().unwrap();
            for n in 0..1001 {
                mapa.insert(
                    format!("usuario{n}"),
                    Registro {
                        fallos: 1,
                        en_curso: 0,
                        desde: antiguo,
                        bloqueado_hasta: None,
                    },
                );
            }
        }
        let intento = intentos.iniciar("ana").unwrap();
        let cantidad = intentos.0.lock().unwrap().len();
        assert_eq!(cantidad, 1);
        intento.fallo();
    }
}
