use std::{path::PathBuf, process::Stdio, sync::Arc, time::Duration};

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use tokio::{io::AsyncReadExt, process::Command, sync::Semaphore};

use super::{Episodios, Fuente, FuenteError, Video};

#[derive(Debug, Clone, Copy)]
pub struct Limites {
    pub max_total: usize,
    pub max_auto: usize,
    pub tiempo: Duration,
    pub tiempo_auto: Duration,
}

impl From<&crate::config::Config> for Limites {
    fn from(config: &crate::config::Config) -> Self {
        Self {
            max_total: config.max_anies,
            max_auto: config.max_anies_auto,
            tiempo: config.timeout,
            tiempo_auto: config.timeout_auto,
        }
    }
}

#[derive(Clone)]
pub struct AniEs {
    script: PathBuf,
    limites: Limites,
    total: Arc<Semaphore>,
    auto: Arc<Semaphore>,
}

#[derive(Clone)]
pub struct AniEsAuto(AniEs);

impl AniEs {
    pub fn new(script: PathBuf, limites: Limites) -> Self {
        Self {
            script,
            total: Arc::new(Semaphore::new(limites.max_total)),
            auto: Arc::new(Semaphore::new(limites.max_auto)),
            limites,
        }
    }

    pub fn automatica(&self) -> AniEsAuto {
        AniEsAuto(self.clone())
    }

    async fn ejecutar<T: DeserializeOwned>(
        &self,
        argumentos: &[&str],
        automatica: bool,
    ) -> Result<T, FuenteError> {
        let _auto = if automatica {
            Some(
                self.auto
                    .clone()
                    .acquire_owned()
                    .await
                    .map_err(|e| FuenteError::Fallo(e.to_string()))?,
            )
        } else {
            None
        };
        let _total = self
            .total
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| FuenteError::Fallo(e.to_string()))?;
        let home = tempfile::tempdir().map_err(|e| FuenteError::Fallo(e.to_string()))?;
        let tmp = tempfile::tempdir().map_err(|e| FuenteError::Fallo(e.to_string()))?;
        let mut comando = Command::new(&self.script);
        comando
            .arg("--json")
            .args(argumentos)
            .env("HOME", home.path())
            .env("TMPDIR", tmp.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let tiempo = if automatica {
            self.limites.tiempo_auto
        } else {
            self.limites.tiempo
        };
        let mut proceso = comando
            .spawn()
            .map_err(|e| FuenteError::Fallo(e.to_string()))?;
        let mut stdout = proceso.stdout.take().expect("stdout conectado");
        let mut stderr = proceso.stderr.take().expect("stderr conectado");
        let lectura_stdout = tokio::spawn(async move {
            let mut datos = Vec::new();
            stdout.read_to_end(&mut datos).await.map(|_| datos)
        });
        let lectura_stderr = tokio::spawn(async move {
            let mut datos = Vec::new();
            stderr.read_to_end(&mut datos).await.map(|_| datos)
        });
        let estado = match tokio::time::timeout(tiempo, proceso.wait()).await {
            Ok(resultado) => resultado.map_err(|e| FuenteError::Fallo(e.to_string()))?,
            Err(_) => {
                proceso
                    .kill()
                    .await
                    .map_err(|e| FuenteError::Fallo(e.to_string()))?;
                lectura_stdout.abort();
                lectura_stderr.abort();
                return Err(FuenteError::TiempoAgotado);
            }
        };
        let salida = lectura_stdout
            .await
            .map_err(|e| FuenteError::Fallo(e.to_string()))?
            .map_err(|e| FuenteError::Fallo(e.to_string()))?;
        let error = lectura_stderr
            .await
            .map_err(|e| FuenteError::Fallo(e.to_string()))?
            .map_err(|e| FuenteError::Fallo(e.to_string()))?;
        if !estado.success() {
            let stderr = String::from_utf8_lossy(&error);
            let mensaje = stderr
                .lines()
                .filter_map(|linea| linea.strip_prefix("ani-es:").map(str::trim))
                .next_back()
                .unwrap_or("Sin detalles")
                .to_owned();
            return Err(match estado.code() {
                Some(2) => FuenteError::Uso(mensaje),
                Some(3) => FuenteError::NoEncontrado(mensaje),
                _ => FuenteError::Fallo(mensaje),
            });
        }
        serde_json::from_slice(&salida)
            .map_err(|e| FuenteError::Fallo(format!("JSON inválido de ani-es: {e}")))
    }
}

#[async_trait]
impl Fuente for AniEs {
    async fn buscar(&self, texto: &str) -> Result<Vec<String>, FuenteError> {
        self.ejecutar(&["buscar", texto], false).await
    }
    async fn episodios(&self, titulo: &str) -> Result<Episodios, FuenteError> {
        self.ejecutar(&["episodios", titulo], false).await
    }
    async fn video(&self, titulo: &str, episodio: u32) -> Result<Video, FuenteError> {
        self.ejecutar(&["video", titulo, &episodio.to_string()], false)
            .await
    }
}

#[async_trait]
impl Fuente for AniEsAuto {
    async fn buscar(&self, texto: &str) -> Result<Vec<String>, FuenteError> {
        self.0.ejecutar(&["buscar", texto], true).await
    }
    async fn episodios(&self, titulo: &str) -> Result<Episodios, FuenteError> {
        self.0.ejecutar(&["episodios", titulo], true).await
    }
    async fn video(&self, titulo: &str, episodio: u32) -> Result<Video, FuenteError> {
        self.0
            .ejecutar(&["video", titulo, &episodio.to_string()], true)
            .await
    }
}
