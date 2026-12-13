use axum::{
    http::StatusCode,
    response::{Html, IntoResponse, Response},
};

pub struct AppError(pub StatusCode, pub &'static str);

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, Html(format!("<!doctype html><html lang=\"es\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Error</title><h1>Error</h1><p>{}</p></html>", self.1))).into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(_: sqlx::Error) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, "Error de base de datos")
    }
}
