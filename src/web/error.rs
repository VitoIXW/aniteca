use askama::Template;
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};

use super::{Contexto, pagina};

pub struct AppError(pub StatusCode, pub &'static str);

#[derive(Template)]
#[template(path = "error.html")]
struct PaginaError<'a> {
    ctx: Contexto<'a>,
    mensaje: &'a str,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (
            self.0,
            pagina(PaginaError {
                ctx: Contexto::anonimo(),
                mensaje: self.1,
            }),
        )
            .into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(_: sqlx::Error) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, "Error de base de datos")
    }
}
