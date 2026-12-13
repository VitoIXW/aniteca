use askama::Template;
use axum::{
    extract::{Form, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use super::{
    Contexto, Estado,
    auth::{Admin, Sesion, comprobar_csrf},
    error::AppError,
    pagina,
};
use crate::modelo::usuarios::{self, Usuario};

#[derive(Template)]
#[template(path = "admin_usuarios.html")]
struct Usuarios<'a> {
    ctx: Contexto<'a>,
    usuarios: Vec<Usuario>,
    mensaje: &'a str,
}

async fn mostrar(estado: &Estado, sesion: &Sesion, mensaje: &str) -> Result<Response, AppError> {
    let usuarios = usuarios::listar(&estado.pool).await?;
    Ok(pagina(Usuarios {
        ctx: Contexto::sesion(sesion).en("cuenta"),
        usuarios,
        mensaje,
    })
    .into_response())
}

pub async fn pagina_usuarios(
    State(estado): State<Estado>,
    Admin(sesion): Admin,
) -> Result<Response, AppError> {
    mostrar(&estado, &sesion, "").await
}

fn validar_csrf(sesion: &Sesion, cabeceras: &HeaderMap, formulario: &str) -> Result<(), AppError> {
    let recibido = cabeceras
        .get("X-CSRF-Token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(formulario);
    comprobar_csrf(sesion, recibido)
}

#[derive(Deserialize)]
pub struct Alta {
    #[serde(default)]
    csrf: String,
    nombre: String,
    contrasena: String,
    es_admin: Option<String>,
}

pub async fn crear(
    State(estado): State<Estado>,
    Admin(sesion): Admin,
    cabeceras: HeaderMap,
    Form(datos): Form<Alta>,
) -> Result<Response, AppError> {
    validar_csrf(&sesion, &cabeceras, &datos.csrf)?;
    let es_admin = datos.es_admin.is_some();
    match usuarios::crear(&estado.pool, &datos.nombre, &datos.contrasena, es_admin).await {
        Ok(_) => Ok(Redirect::to("/admin/usuarios").into_response()),
        Err(usuarios::ErrorUsuario::NombreInvalido) => {
            mostrar(&estado, &sesion, "Nombre de usuario inválido").await
        }
        Err(usuarios::ErrorUsuario::NombreRepetido) => {
            mostrar(&estado, &sesion, "El nombre de usuario ya existe").await
        }
        Err(usuarios::ErrorUsuario::ContrasenaCorta) => {
            mostrar(&estado, &sesion, "La contraseña es demasiado corta").await
        }
        Err(usuarios::ErrorUsuario::AcentoInvalido) => {
            mostrar(&estado, &sesion, "Acento inválido").await
        }
        Err(usuarios::ErrorUsuario::Db(error)) => {
            tracing::error!(%error, "Error al crear usuario");
            Err(AppError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Error al crear el usuario",
            ))
        }
    }
}

#[derive(Deserialize)]
pub struct Borrado {
    #[serde(default)]
    csrf: String,
    id: i64,
}

pub async fn borrar(
    State(estado): State<Estado>,
    Admin(sesion): Admin,
    cabeceras: HeaderMap,
    Form(datos): Form<Borrado>,
) -> Result<Response, AppError> {
    validar_csrf(&sesion, &cabeceras, &datos.csrf)?;
    if datos.id == sesion.usuario.id {
        return mostrar(&estado, &sesion, "No puedes borrar tu propia cuenta").await;
    }
    usuarios::borrar(&estado.pool, datos.id).await?;
    Ok(Redirect::to("/admin/usuarios").into_response())
}

#[derive(Deserialize)]
pub struct Restablecimiento {
    #[serde(default)]
    csrf: String,
    id: i64,
    contrasena: String,
}

pub async fn restablecer(
    State(estado): State<Estado>,
    Admin(sesion): Admin,
    cabeceras: HeaderMap,
    Form(datos): Form<Restablecimiento>,
) -> Result<Response, AppError> {
    validar_csrf(&sesion, &cabeceras, &datos.csrf)?;
    let existe: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM usuarios WHERE id = ?)")
        .bind(datos.id)
        .fetch_one(&estado.pool)
        .await?;
    if !existe {
        return mostrar(&estado, &sesion, "Usuario inexistente").await;
    }
    match usuarios::cambiar_contrasena(&estado.pool, datos.id, &datos.contrasena).await {
        Ok(()) => {}
        Err(usuarios::ErrorUsuario::ContrasenaCorta) => {
            return mostrar(&estado, &sesion, "La contraseña es demasiado corta").await;
        }
        Err(error) => {
            tracing::error!(%error, "Error al restablecer contraseña");
            return Err(AppError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Error al restablecer la contraseña",
            ));
        }
    }
    sqlx::query("DELETE FROM sesiones WHERE usuario_id = ?")
        .bind(datos.id)
        .execute(&estado.pool)
        .await?;
    Ok(Redirect::to("/admin/usuarios").into_response())
}
