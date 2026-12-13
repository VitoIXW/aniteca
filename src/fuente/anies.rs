use std::{path::PathBuf, process::Stdio, sync::Arc, time::Duration};

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use tokio::{
    io::AsyncReadExt,
    process::{Child, Command},
    sync::Semaphore,
};

use super::{Episodios, Fuente, FuenteError, Video};

fn registrar_fallo(
    argumentos: &[&str],
    codigo_salida: Option<i32>,
    detalle: &str,
    error: FuenteError,
) -> FuenteError {
    tracing::warn!(
        operacion = argumentos[0],
        texto = argumentos.get(1).copied().unwrap_or(""),
        codigo_salida = codigo_salida.unwrap_or(-1),
        stderr = detalle,
        %error,
        "Fallo de ani-es"
    );
    error
}

fn fallo_generico(argumentos: &[&str], error: impl ToString) -> FuenteError {
    let detalle = error.to_string();
    registrar_fallo(
        argumentos,
        None,
        &detalle,
        FuenteError::Fallo(detalle.clone()),
    )
}

struct GrupoProceso {
    pid: libc::pid_t,
    activo: bool,
    proceso: Option<Child>,
}

impl GrupoProceso {
    fn nuevo(proceso: Child) -> Self {
        Self {
            pid: proceso.id().expect("PID del proceso hijo") as libc::pid_t,
            activo: true,
            proceso: Some(proceso),
        }
    }

    fn proceso(&mut self) -> &mut Child {
        self.proceso.as_mut().expect("proceso hijo disponible")
    }

    fn dejar_proceso_recogido(&mut self) {
        self.proceso.take();
    }

    fn matar(&mut self) -> std::io::Result<()> {
        if !self.activo {
            return Ok(());
        }
        // SAFETY: el proceso hijo fue creado en un grupo nuevo cuyo identificador es su PID.
        let resultado = unsafe { libc::killpg(self.pid, libc::SIGKILL) };
        if resultado == 0 {
            self.activo = false;
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            self.activo = false;
            Ok(())
        } else {
            Err(error)
        }
    }
}

impl Drop for GrupoProceso {
    fn drop(&mut self) {
        let _ = self.matar();
        if let Some(mut proceso) = self.proceso.take() {
            tokio::spawn(async move {
                let _ = proceso.wait().await;
            });
        }
    }
}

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
    entorno: Vec<(String, String)>,
    total: Arc<Semaphore>,
    auto: Arc<Semaphore>,
}

#[derive(Clone)]
pub struct AniEsAuto(AniEs);

impl AniEs {
    pub fn new(script: PathBuf, limites: Limites) -> Self {
        Self {
            script,
            entorno: Vec::new(),
            total: Arc::new(Semaphore::new(limites.max_total)),
            auto: Arc::new(Semaphore::new(limites.max_auto)),
            limites,
        }
    }

    pub fn automatica(&self) -> AniEsAuto {
        AniEsAuto(self.clone())
    }

    /// Añade variables para scripts falsos en pruebas. HOME y TMPDIR siguen aislados por llamada.
    pub fn con_entorno(mut self, entorno: Vec<(String, String)>) -> Self {
        self.entorno = entorno;
        self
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
                    .map_err(|e| fallo_generico(argumentos, e))?,
            )
        } else {
            None
        };
        let _total = self
            .total
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| fallo_generico(argumentos, e))?;
        let home = tempfile::tempdir().map_err(|e| fallo_generico(argumentos, e))?;
        let tmp = tempfile::tempdir().map_err(|e| fallo_generico(argumentos, e))?;
        let mut comando = Command::new(&self.script);
        for (clave, valor) in &self.entorno {
            comando.env(clave, valor);
        }
        comando
            .arg("--json")
            .args(argumentos)
            .env("HOME", home.path())
            .env("TMPDIR", tmp.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        let tiempo = if automatica {
            self.limites.tiempo_auto
        } else {
            self.limites.tiempo
        };
        let proceso = comando.spawn().map_err(|e| fallo_generico(argumentos, e))?;
        let mut grupo = GrupoProceso::nuevo(proceso);
        let mut stdout = grupo.proceso().stdout.take().expect("stdout conectado");
        let mut stderr = grupo.proceso().stderr.take().expect("stderr conectado");
        let mut salida = Vec::new();
        let mut error = Vec::new();
        let ejecucion = async {
            tokio::join!(
                grupo.proceso().wait(),
                stdout.read_to_end(&mut salida),
                stderr.read_to_end(&mut error)
            )
        };
        let (estado, lectura_stdout, lectura_stderr) =
            match tokio::time::timeout(tiempo, ejecucion).await {
                Ok(resultado) => resultado,
                Err(_) => {
                    let estado_terminado = grupo
                        .proceso()
                        .try_wait()
                        .map_err(|e| fallo_generico(argumentos, e))?;
                    let termino_bien = estado_terminado
                        .as_ref()
                        .is_some_and(|estado| estado.success());
                    let codigo_salida = estado_terminado.and_then(|estado| estado.code());
                    grupo.matar().map_err(|e| fallo_generico(argumentos, e))?;
                    grupo
                        .proceso()
                        .wait()
                        .await
                        .map_err(|e| fallo_generico(argumentos, e))?;
                    grupo.dejar_proceso_recogido();
                    return if termino_bien {
                        Err(registrar_fallo(
                            argumentos,
                            codigo_salida,
                            "tiempo agotado",
                            FuenteError::Fallo(
                                "La salida de ani-es no se cerró dentro del plazo".into(),
                            ),
                        ))
                    } else {
                        Err(registrar_fallo(
                            argumentos,
                            codigo_salida,
                            "tiempo agotado",
                            FuenteError::TiempoAgotado,
                        ))
                    };
                }
            };
        let estado = estado.map_err(|e| fallo_generico(argumentos, e))?;
        grupo.dejar_proceso_recogido();
        lectura_stdout.map_err(|e| {
            registrar_fallo(
                argumentos,
                estado.code(),
                &e.to_string(),
                FuenteError::Fallo(e.to_string()),
            )
        })?;
        lectura_stderr.map_err(|e| {
            registrar_fallo(
                argumentos,
                estado.code(),
                &e.to_string(),
                FuenteError::Fallo(e.to_string()),
            )
        })?;
        if !estado.success() {
            let stderr = String::from_utf8_lossy(&error);
            let mensaje = stderr
                .lines()
                .filter_map(|linea| linea.strip_prefix("ani-es:").map(str::trim))
                .next_back()
                .unwrap_or("Sin detalles")
                .to_owned();
            let fallo = match estado.code() {
                Some(2) => FuenteError::Uso(mensaje),
                Some(3) => FuenteError::NoEncontrado(mensaje),
                _ => FuenteError::Fallo(mensaje),
            };
            return Err(registrar_fallo(argumentos, estado.code(), &stderr, fallo));
        }
        serde_json::from_slice(&salida).map_err(|e| {
            let detalle = if error.is_empty() {
                e.to_string()
            } else {
                String::from_utf8_lossy(&error).into_owned()
            };
            registrar_fallo(
                argumentos,
                estado.code(),
                &detalle,
                FuenteError::Fallo(format!("JSON inválido de ani-es: {e}")),
            )
        })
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
