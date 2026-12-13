pub mod calendario;

use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use chrono::{DateTime, Local, TimeZone};
use sqlx::SqlitePool;
use tokio::{
    task::JoinHandle,
    time::{Instant, MissedTickBehavior},
};

use crate::{
    config::Config,
    fuente::{
        FuenteError,
        cache::{ConCache, Origen},
    },
    modelo::{animes, nuevos, seguimiento},
};
use calendario::{esperando_toca, pausa_aleatoria, siguiente_diaria};

const INTERVALO_ESPERANDO: Duration = Duration::from_secs(10 * 60);
const UMBRAL_FICHA: i64 = 30 * 60;
const UMBRAL_INICIO: i64 = 30 * 60;
const PAUSA_INICIO: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cambio {
    Primera,
    SinCambios,
    Nuevos(u32, u32),
    Baja(u32, u32),
}

fn error_db(error: sqlx::Error) -> FuenteError {
    tracing::error!(%error, "Error de base de datos al comprobar anime");
    FuenteError::Fallo(format!("base de datos: {error}"))
}

pub async fn comprobar_anime(
    pool: &SqlitePool,
    cache: &ConCache,
    titulo: &str,
    origen: Origen,
    ahora: i64,
) -> Result<Cambio, FuenteError> {
    let episodios = cache.episodios_frescos(titulo, origen).await?;
    let mut transaccion = pool.begin().await.map_err(error_db)?;
    let previo = animes::actualizar_total_en(
        &mut transaccion,
        titulo,
        episodios.total,
        Some(&episodios.tipo),
        ahora,
    )
    .await
    .map_err(error_db)?;
    let cambio = if let Some((anterior, comprobado)) = previo {
        if episodios.total > anterior {
            let desde = anterior + 1;
            nuevos::registrar_en(&mut transaccion, titulo, desde, episodios.total)
                .await
                .map_err(error_db)?;
            animes::marcar_nuevo_detectado_en(&mut transaccion, titulo, comprobado, ahora)
                .await
                .map_err(error_db)?;
            Cambio::Nuevos(desde, episodios.total)
        } else if episodios.total < anterior {
            Cambio::Baja(anterior, episodios.total)
        } else {
            Cambio::SinCambios
        }
    } else {
        Cambio::Primera
    };
    transaccion.commit().await.map_err(error_db)?;
    if let Cambio::Baja(anterior, nuevo) = cambio {
        tracing::warn!(%titulo, anterior, nuevo, "Bajó el total de episodios");
    }
    Ok(cambio)
}

pub async fn comprobar_si_toca(
    pool: &SqlitePool,
    cache: &ConCache,
    titulo: &str,
    ahora: i64,
) -> Option<Cambio> {
    match comprobar_si_toca_resultado(pool, cache, titulo, ahora).await {
        Ok(cambio) => cambio,
        Err(error) => {
            tracing::warn!(%titulo, %error, "No se pudo comprobar el anime");
            None
        }
    }
}

pub async fn comprobar_si_toca_resultado(
    pool: &SqlitePool,
    cache: &ConCache,
    titulo: &str,
    ahora: i64,
) -> Result<Option<Cambio>, FuenteError> {
    let anime = animes::obtener(pool, titulo).await.map_err(error_db)?;
    if anime
        .and_then(|anime| anime.comprobado)
        .is_some_and(|fecha| ahora.saturating_sub(fecha) <= UMBRAL_FICHA)
    {
        return Ok(None);
    }
    comprobar_anime(pool, cache, titulo, Origen::Usuario, ahora)
        .await
        .map(Some)
}

pub async fn seleccion_diaria(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    let esperando: HashSet<_> = seguimiento::esperando_por_alguien(pool)
        .await?
        .into_iter()
        .collect();
    let mut seleccion = Vec::new();
    for titulo in seguimiento::viendo_por_alguien(pool).await? {
        if esperando.contains(&titulo)
            || animes::obtener(pool, &titulo)
                .await?
                .is_none_or(|anime| anime.estado.as_deref() != Some("Concluido"))
        {
            seleccion.push(titulo);
        }
    }
    seleccion.sort_by_key(|titulo| titulo.to_lowercase());
    Ok(seleccion)
}

pub async fn seleccion_esperando(
    pool: &SqlitePool,
    ahora: i64,
) -> Result<Vec<String>, sqlx::Error> {
    let mut seleccion = Vec::new();
    for titulo in seguimiento::esperando_por_alguien(pool).await? {
        if let Some(anime) = animes::obtener(pool, &titulo).await?
            && esperando_toca(
                anime.nuevo_desde.zip(anime.nuevo_hasta),
                anime.comprobado,
                ahora,
            )
        {
            seleccion.push(titulo);
        }
    }
    Ok(seleccion)
}

#[derive(Clone, Default)]
pub struct Comprobador {
    inicio_en_curso: Arc<AtomicBool>,
}

struct GuardiaInicio(Arc<AtomicBool>);

impl Drop for GuardiaInicio {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

async fn seleccion_inicio(pool: &SqlitePool, ahora: i64) -> Result<Vec<String>, sqlx::Error> {
    let mut seleccion = Vec::new();
    for titulo in seguimiento::esperando_por_alguien(pool).await? {
        if animes::obtener(pool, &titulo)
            .await?
            .and_then(|anime| anime.comprobado)
            .is_none_or(|fecha| ahora.saturating_sub(fecha) > UMBRAL_INICIO)
        {
            seleccion.push(titulo);
        }
    }
    Ok(seleccion)
}

impl Comprobador {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn pasada_diaria(
        &self,
        pool: &SqlitePool,
        cache: &ConCache,
        min: Duration,
        max: Duration,
        ahora: i64,
    ) {
        match seleccion_diaria(pool).await {
            Ok(titulos) => recorrer(pool, cache, titulos, min, max, || ahora).await,
            Err(error) => tracing::warn!(%error, "No se pudo preparar la comprobación diaria"),
        }
    }

    async fn pasada_diaria_con_reloj<F>(
        &self,
        pool: &SqlitePool,
        cache: &ConCache,
        min: Duration,
        max: Duration,
        ahora: F,
    ) where
        F: Fn() -> i64,
    {
        match seleccion_diaria(pool).await {
            Ok(titulos) => recorrer(pool, cache, titulos, min, max, ahora).await,
            Err(error) => tracing::warn!(%error, "No se pudo preparar la comprobación diaria"),
        }
    }

    async fn pasada_esperando<F>(
        &self,
        pool: &SqlitePool,
        cache: &ConCache,
        min: Duration,
        max: Duration,
        ahora: F,
    ) where
        F: Fn() -> i64,
    {
        match seleccion_esperando(pool, ahora()).await {
            Ok(titulos) => recorrer(pool, cache, titulos, min, max, ahora).await,
            Err(error) => {
                tracing::warn!(%error, "No se pudo preparar la comprobación de Esperando")
            }
        }
    }

    /// La instancia puede clonarse y compartirse con el estado web.
    pub async fn comprobar_esperando_si_toca(
        &self,
        pool: SqlitePool,
        cache: Arc<ConCache>,
        ahora: i64,
    ) -> Option<JoinHandle<()>> {
        if self
            .inicio_en_curso
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return None;
        }
        let guardia = GuardiaInicio(self.inicio_en_curso.clone());
        let titulos = match seleccion_inicio(&pool, ahora).await {
            Ok(titulos) if !titulos.is_empty() => titulos,
            Ok(_) => return None,
            Err(error) => {
                tracing::warn!(%error, "No se pudo preparar la comprobación de Inicio");
                return None;
            }
        };
        Some(tokio::spawn(async move {
            let _guardia = guardia;
            recorrer(&pool, &cache, titulos, PAUSA_INICIO, PAUSA_INICIO, || ahora).await;
        }))
    }

    pub fn lanzar(&self, pool: SqlitePool, cache: Arc<ConCache>, config: Config) -> JoinHandle<()> {
        self.lanzar_con_reloj(pool, cache, config, Local::now)
    }

    /// Inicio explícito para ejecutar el calendario con tiempo virtual en pruebas.
    pub fn lanzar_desde<Tz>(
        &self,
        pool: SqlitePool,
        cache: Arc<ConCache>,
        config: Config,
        inicio: DateTime<Tz>,
    ) -> JoinHandle<()>
    where
        Tz: TimeZone + Send + Sync + 'static,
        Tz::Offset: Send + Sync,
    {
        let instante_inicial = Instant::now();
        self.lanzar_con_reloj(pool, cache, config, move || {
            let transcurrido = chrono::Duration::seconds(
                i64::try_from(instante_inicial.elapsed().as_secs()).unwrap_or(i64::MAX),
            );
            inicio.clone() + transcurrido
        })
    }

    fn lanzar_con_reloj<Tz, F>(
        &self,
        pool: SqlitePool,
        cache: Arc<ConCache>,
        config: Config,
        reloj: F,
    ) -> JoinHandle<()>
    where
        Tz: TimeZone + Send + Sync + 'static,
        Tz::Offset: Send + Sync,
        F: Fn() -> DateTime<Tz> + Send + Sync + 'static,
    {
        let diaria = self.clone();
        let espera = self.clone();
        let reloj = Arc::new(reloj);
        tokio::spawn(async move {
            let (min, max) = config.pausa;
            let tarea_diaria = async {
                loop {
                    let ahora = reloj();
                    let demora = siguiente_diaria(ahora.clone(), config.hora_diaria)
                        .signed_duration_since(ahora)
                        .to_std()
                        .unwrap_or(Duration::ZERO);
                    tokio::time::sleep(demora).await;
                    let (pasada, pool, cache, reloj) =
                        (diaria.clone(), pool.clone(), cache.clone(), reloj.clone());
                    if let Err(error) = tokio::spawn(async move {
                        pasada
                            .pasada_diaria_con_reloj(&pool, &cache, min, max, || {
                                reloj().timestamp()
                            })
                            .await;
                    })
                    .await
                    {
                        tracing::error!(%error, "Terminó con pánico la comprobación diaria");
                    }
                }
            };
            let tarea_esperando = async {
                let mut reloj_intervalo = tokio::time::interval_at(
                    Instant::now() + INTERVALO_ESPERANDO,
                    INTERVALO_ESPERANDO,
                );
                reloj_intervalo.set_missed_tick_behavior(MissedTickBehavior::Skip);
                loop {
                    reloj_intervalo.tick().await;
                    let (pasada, pool, cache, reloj_actual) =
                        (espera.clone(), pool.clone(), cache.clone(), reloj.clone());
                    if let Err(error) = tokio::spawn(async move {
                        pasada
                            .pasada_esperando(&pool, &cache, min, max, || {
                                reloj_actual().timestamp()
                            })
                            .await;
                    })
                    .await
                    {
                        tracing::error!(%error, "Terminó con pánico la comprobación de Esperando");
                    }
                }
            };
            tokio::join!(tarea_diaria, tarea_esperando);
        })
    }
}

async fn recorrer(
    pool: &SqlitePool,
    cache: &ConCache,
    titulos: Vec<String>,
    min: Duration,
    max: Duration,
    ahora: impl Fn() -> i64,
) {
    let cantidad = titulos.len();
    for (indice, titulo) in titulos.into_iter().enumerate() {
        if let Err(error) = comprobar_anime(pool, cache, &titulo, Origen::Auto, ahora()).await {
            tracing::warn!(%titulo, %error, "No se pudo comprobar el anime");
        }
        if indice + 1 < cantidad {
            let pausa = pausa_aleatoria(min, max, &mut rand::rng());
            tokio::time::sleep(pausa).await;
        }
    }
}
