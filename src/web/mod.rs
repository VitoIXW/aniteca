pub mod admin;
pub mod anime;
pub mod auth;
pub mod cuenta;
pub mod error;
pub mod etiquetas;
pub mod inicio;
pub mod lista;
pub mod ver;

use std::sync::Arc;

use askama::Template;
use axum::{
    Router,
    extract::{DefaultBodyLimit, Form, State},
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::{
    comprobador::Comprobador,
    config::Config,
    fuente::cache::ConCache,
    metadatos::CachePortadas,
    modelo::{sesiones, usuarios},
};
use auth::{Sesion, comprobar_csrf};
use error::AppError;

pub use auth::Intentos;

#[derive(Clone)]
pub struct Estado {
    pub config: Arc<Config>,
    pub pool: SqlitePool,
    pub intentos: Arc<Intentos>,
    pub fuente: Arc<ConCache>,
    pub cliente: reqwest::Client,
    pub portadas: Arc<CachePortadas>,
    pub comprobador: Comprobador,
}

pub fn router(estado: Estado) -> Router {
    Router::new()
        .route("/salud", get(|| async { "ok" }))
        .route("/", get(inicio::pagina_inicio))
        .route("/lista", get(lista::pagina_lista))
        .route("/lista/etiqueta", get(lista::pagina_etiqueta))
        .route(
            "/configuracion-inicial",
            get(configuracion_inicial).post(crear_admin),
        )
        .route("/entrar", get(pagina_entrar).post(entrar))
        .route("/salir", post(salir))
        .route("/cuenta", get(cuenta::pagina_cuenta))
        .route("/cuenta/acento", post(cuenta::cambiar_acento))
        .route("/cuenta/contrasena", post(cuenta::cambiar))
        .route("/buscar", get(anime::buscar))
        .route("/anime", get(anime::ficha))
        .route("/ver", get(ver::pagina_ver))
        .route("/api/video", get(ver::api_video))
        .route(
            "/api/progreso",
            post(ver::api_progreso).layer(DefaultBodyLimit::max(4096)),
        )
        .route("/anime/viendo", post(anime::viendo))
        .route("/anime/esperando", post(anime::esperando))
        .route("/anime/luego", post(anime::luego))
        .route("/anime/visto", post(anime::visto))
        .route("/anime/hasta", post(anime::hasta))
        .route("/anime/todo", post(anime::todo))
        .route("/anime/desmarcar-todo", post(anime::desmarcar_todo))
        .route("/anime/descartar-nuevos", post(anime::descartar_nuevos))
        .route("/etiquetas/poner", post(etiquetas::poner))
        .route("/etiquetas/crear", post(etiquetas::crear))
        .route("/etiquetas/renombrar", post(etiquetas::renombrar))
        .route("/etiquetas/borrar", post(etiquetas::borrar))
        .route(
            "/static/app.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_bytes!("../../static/app.css").as_slice(),
                )
            }),
        )
        .route(
            "/static/anime.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_bytes!("../../static/anime.js").as_slice(),
                )
            }),
        )
        .route(
            "/static/player.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_bytes!("../../static/player.js").as_slice(),
                )
            }),
        )
        .route(
            "/static/hls.min.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_bytes!("../../static/hls.min.js").as_slice(),
                )
            }),
        )
        .route(
            "/static/fuentes/sofia-sans-extra-condensed-latin.woff2",
            get(|| async {
                (
                    [
                        (header::CONTENT_TYPE, "font/woff2"),
                        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
                    ],
                    include_bytes!("../../static/fuentes/sofia-sans-extra-condensed-latin.woff2")
                        .as_slice(),
                )
            }),
        )
        .route(
            "/static/fuentes/sofia-sans-extra-condensed-latin-ext.woff2",
            get(|| async {
                (
                    [
                        (header::CONTENT_TYPE, "font/woff2"),
                        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
                    ],
                    include_bytes!(
                        "../../static/fuentes/sofia-sans-extra-condensed-latin-ext.woff2"
                    )
                    .as_slice(),
                )
            }),
        )
        .route(
            "/static/fuentes/OFL-sofia-sans.txt",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                    include_bytes!("../../static/fuentes/OFL-sofia-sans.txt").as_slice(),
                )
            }),
        )
        .route(
            "/static/LICENSE-hls.js.txt",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                    include_bytes!("../../static/LICENSE-hls.js.txt").as_slice(),
                )
            }),
        )
        .route(
            "/admin/usuarios",
            get(admin::pagina_usuarios).post(admin::crear),
        )
        .route("/admin/usuarios/borrar", post(admin::borrar))
        .route("/admin/usuarios/restablecer", post(admin::restablecer))
        .with_state(estado)
}

#[derive(Clone, Copy)]
pub(crate) struct Contexto<'a> {
    pub autenticado: bool,
    pub es_admin: bool,
    pub csrf: &'a str,
    /// Color de acento (hex) y color del texto sobre él.
    pub acento: &'static str,
    pub sobre_acento: &'static str,
    /// Sección activa de la navegación: inicio, buscar, lista, cuenta o vacío.
    pub seccion: &'static str,
}

impl<'a> Contexto<'a> {
    pub fn anonimo() -> Self {
        Self {
            autenticado: false,
            es_admin: false,
            csrf: "",
            acento: usuarios::ACENTOS[0].1,
            sobre_acento: usuarios::ACENTOS[0].2,
            seccion: "",
        }
    }

    pub fn sesion(sesion: &'a Sesion) -> Self {
        Self {
            autenticado: true,
            es_admin: sesion.usuario.es_admin,
            csrf: &sesion.csrf,
            acento: usuarios::colores_acento(&sesion.acento).0,
            sobre_acento: usuarios::colores_acento(&sesion.acento).1,
            seccion: "",
        }
    }

    /// Marca la sección activa de la navegación.
    pub fn en(mut self, seccion: &'static str) -> Self {
        self.seccion = seccion;
        self
    }
}

#[derive(Template)]
#[template(path = "entrar.html")]
struct Entrada<'a> {
    ctx: Contexto<'a>,
    mensaje: &'a str,
}

#[derive(Template)]
#[template(path = "configuracion_inicial.html")]
struct ConfiguracionInicial<'a> {
    ctx: Contexto<'a>,
    mensaje: &'a str,
}

pub(crate) fn pagina<T: Template>(plantilla: T) -> Html<String> {
    Html(plantilla.render().expect("plantilla válida"))
}

async fn configuracion_inicial(State(estado): State<Estado>) -> Result<Response, AppError> {
    if usuarios::hay_usuarios(&estado.pool).await? {
        return Ok(Redirect::to("/entrar").into_response());
    }
    Ok(pagina(ConfiguracionInicial {
        ctx: Contexto::anonimo(),
        mensaje: "",
    })
    .into_response())
}

#[derive(Deserialize)]
struct Alta {
    nombre: String,
    contrasena: String,
    repetir: String,
}

async fn crear_admin(
    State(estado): State<Estado>,
    Form(datos): Form<Alta>,
) -> Result<Response, AppError> {
    if usuarios::hay_usuarios(&estado.pool).await? {
        return Err(AppError(
            StatusCode::FORBIDDEN,
            "La configuración inicial ya terminó",
        ));
    }
    if datos.contrasena != datos.repetir {
        return Ok(pagina(ConfiguracionInicial {
            ctx: Contexto::anonimo(),
            mensaje: "Las contraseñas no coinciden",
        })
        .into_response());
    }
    let id = usuarios::crear_admin_inicial(&estado.pool, &datos.nombre, &datos.contrasena)
        .await
        .map_err(|error| {
            if let usuarios::ErrorUsuario::Db(ref detalle) = error {
                tracing::error!(%detalle, "Error al crear admin inicial");
                AppError(StatusCode::INTERNAL_SERVER_ERROR, "Error de base de datos")
            } else {
                AppError(StatusCode::BAD_REQUEST, "Datos de usuario inválidos")
            }
        })?
        .ok_or(AppError(
            StatusCode::FORBIDDEN,
            "La configuración inicial ya terminó",
        ))?;
    let (token, _) = sesiones::crear(&estado.pool, id).await?;
    Ok(respuesta_con_cookie(
        Redirect::to("/").into_response(),
        &token,
        estado.config.cookie_segura,
    ))
}

async fn pagina_entrar(State(estado): State<Estado>) -> Result<Response, AppError> {
    if !usuarios::hay_usuarios(&estado.pool).await? {
        return Ok(Redirect::to("/configuracion-inicial").into_response());
    }
    Ok(pagina(Entrada {
        ctx: Contexto::anonimo(),
        mensaje: "",
    })
    .into_response())
}

#[derive(Deserialize)]
struct Credenciales {
    nombre: String,
    contrasena: String,
}

async fn entrar(
    State(estado): State<Estado>,
    Form(datos): Form<Credenciales>,
) -> Result<Response, AppError> {
    if datos.nombre.chars().count() > 32 {
        return Ok(pagina(Entrada {
            ctx: Contexto::anonimo(),
            mensaje: "Usuario o contraseña incorrectos",
        })
        .into_response());
    }
    let Some(intento) = estado.intentos.iniciar(&datos.nombre) else {
        return Err(AppError(
            StatusCode::TOO_MANY_REQUESTS,
            "Demasiados intentos. Espera 15 minutos.",
        ));
    };
    let usuario = usuarios::verificar(&estado.pool, &datos.nombre, &datos.contrasena).await?;
    let Some(usuario) = usuario else {
        intento.fallo();
        return Ok(pagina(Entrada {
            ctx: Contexto::anonimo(),
            mensaje: "Usuario o contraseña incorrectos",
        })
        .into_response());
    };
    intento.exito();
    let (token, _) = sesiones::crear(&estado.pool, usuario.id).await?;
    Ok(respuesta_con_cookie(
        Redirect::to("/").into_response(),
        &token,
        estado.config.cookie_segura,
    ))
}

#[derive(Deserialize)]
struct Salida {
    #[serde(default)]
    csrf: String,
}

async fn salir(
    State(estado): State<Estado>,
    sesion: Sesion,
    cabeceras: axum::http::HeaderMap,
    Form(datos): Form<Salida>,
) -> Result<Response, AppError> {
    let recibido = cabeceras
        .get("X-CSRF-Token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(&datos.csrf);
    comprobar_csrf(&sesion, recibido)?;
    if let Some(cookie) = cabeceras.get(header::COOKIE).and_then(|v| v.to_str().ok())
        && let Some(token) = cookie
            .split(';')
            .filter_map(|p| p.trim().split_once('='))
            .find(|(n, _)| *n == "aniteca_sesion")
            .map(|(_, v)| v)
    {
        sesiones::borrar(&estado.pool, token).await?;
    }
    let mut respuesta = Redirect::to("/entrar").into_response();
    respuesta.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static("aniteca_sesion=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"),
    );
    Ok(respuesta)
}

fn respuesta_con_cookie(mut respuesta: Response, token: &str, segura: bool) -> Response {
    let sufijo = if segura { "; Secure" } else { "" };
    let valor =
        format!("aniteca_sesion={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age=7776000{sufijo}");
    respuesta.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&valor).expect("cookie ASCII"),
    );
    respuesta
}
