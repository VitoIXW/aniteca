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
    fn from(error: sqlx::Error) -> Self {
        tracing::error!(%error, "Error de base de datos");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "Error de base de datos")
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::{
        io::Write,
        sync::{Arc, Mutex},
    };

    #[test]
    fn conversion_sqlx_registra_detalle_interno() {
        struct Escritor(Arc<Mutex<Vec<u8>>>);
        impl Write for Escritor {
            fn write(&mut self, datos: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(datos);
                Ok(datos.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let salida = Arc::new(Mutex::new(Vec::new()));
        let copia = salida.clone();
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(move || Escritor(copia.clone()))
            .finish();
        let _guardia = tracing::subscriber::set_default(subscriber);
        let error = AppError::from(sqlx::Error::RowNotFound);
        assert_eq!(error.0, StatusCode::INTERNAL_SERVER_ERROR);
        let registro = String::from_utf8(salida.lock().unwrap().clone()).unwrap();
        assert!(registro.contains("no rows returned"), "{registro}");
    }
}
