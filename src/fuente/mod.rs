use async_trait::async_trait;
use serde::Deserialize;
use thiserror::Error;

pub mod anies;
pub mod cache;
pub mod falsa;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Episodios {
    pub total: u32,
    pub tipo: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Video {
    pub url: String,
    pub tipo: String,
}

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum FuenteError {
    #[error("Uso incorrecto de ani-es: {0}")]
    Uso(String),
    #[error("Anime no encontrado: {0}")]
    NoEncontrado(String),
    #[error("Fallo de ani-es: {0}")]
    Fallo(String),
    #[error("Se agotó el tiempo de espera de ani-es")]
    TiempoAgotado,
}

#[async_trait]
pub trait Fuente: Send + Sync {
    async fn buscar(&self, texto: &str) -> Result<Vec<String>, FuenteError>;
    async fn episodios(&self, titulo: &str) -> Result<Episodios, FuenteError>;
    async fn video(&self, titulo: &str, episodio: u32) -> Result<Video, FuenteError>;
}
