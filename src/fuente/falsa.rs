use std::{
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering},
};

use async_trait::async_trait;

use super::{Episodios, Fuente, FuenteError, Video};

#[derive(Default)]
pub struct FuenteFalsa {
    animes: HashMap<String, Episodios>,
    videos: HashMap<(String, u32), Video>,
    error: Option<FuenteError>,
    buscar: AtomicUsize,
    episodios: AtomicUsize,
    video: AtomicUsize,
}

impl FuenteFalsa {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn con_anime(
        mut self,
        titulo: impl Into<String>,
        total: u32,
        tipo: impl Into<String>,
    ) -> Self {
        self.animes.insert(
            titulo.into(),
            Episodios {
                total,
                tipo: tipo.into(),
            },
        );
        self
    }

    pub fn con_video(
        mut self,
        titulo: impl Into<String>,
        episodio: u32,
        url: impl Into<String>,
    ) -> Self {
        self.videos.insert(
            (titulo.into(), episodio),
            Video {
                url: url.into(),
                tipo: "mp4".into(),
            },
        );
        self
    }

    pub fn fallar_con(mut self, error: FuenteError) -> Self {
        self.error = Some(error);
        self
    }
    pub fn llamadas_buscar(&self) -> usize {
        self.buscar.load(Ordering::Relaxed)
    }
    pub fn llamadas_episodios(&self) -> usize {
        self.episodios.load(Ordering::Relaxed)
    }
    pub fn llamadas_video(&self) -> usize {
        self.video.load(Ordering::Relaxed)
    }

    fn error(&self) -> Result<(), FuenteError> {
        self.error.clone().map_or(Ok(()), Err)
    }
}

#[async_trait]
impl Fuente for FuenteFalsa {
    async fn buscar(&self, texto: &str) -> Result<Vec<String>, FuenteError> {
        self.buscar.fetch_add(1, Ordering::Relaxed);
        self.error()?;
        let mut titulos: Vec<_> = self
            .animes
            .keys()
            .filter(|titulo| titulo.contains(texto))
            .cloned()
            .collect();
        titulos.sort();
        Ok(titulos)
    }

    async fn episodios(&self, titulo: &str) -> Result<Episodios, FuenteError> {
        self.episodios.fetch_add(1, Ordering::Relaxed);
        self.error()?;
        self.animes
            .get(titulo)
            .cloned()
            .ok_or_else(|| FuenteError::NoEncontrado(titulo.into()))
    }

    async fn video(&self, titulo: &str, episodio: u32) -> Result<Video, FuenteError> {
        self.video.fetch_add(1, Ordering::Relaxed);
        self.error()?;
        self.videos
            .get(&(titulo.into(), episodio))
            .cloned()
            .ok_or_else(|| FuenteError::NoEncontrado(titulo.into()))
    }
}
