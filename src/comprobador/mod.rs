pub mod calendario;

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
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
const UMBRAL_PASADA_ESPERANDO: Duration = Duration::from_secs(30 * 60);
const UMBRAL_FICHA: i64 = 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cambio {
    Primera,
    SinCambios,
    Nuevos(u32, u32),
    Baja(u32, u32),
}

fn error_db(error: sqlx::Error) -> FuenteError {
    FuenteError::Fallo(format!("base de datos: {error}"))
}

pub async fn comprobar_anime(
    pool: &SqlitePool,
    cache: &ConCache,
    titulo: &str,
    origen: Origen,
    ahora: i64,
) -> Result<Cambio, FuenteError> {
    let previo = animes::obtener(pool, titulo).await.map_err(error_db)?;
    let episodios = cache.episodios_frescos(titulo, origen).await?;
    animes::actualizar_total(pool, titulo, episodios.total, Some(&episodios.tipo))
        .await
        .map_err(error_db)?;
    sqlx::query("UPDATE animes SET comprobado = ? WHERE titulo = ?")
        .bind(ahora)
        .bind(titulo)
        .execute(pool)
        .await
        .map_err(error_db)?;
    let Some(previo) = previo.filter(|anime| anime.comprobado.is_some()) else {
        return Ok(Cambio::Primera);
    };
    if episodios.total > previo.total {
        let desde = previo.total + 1;
        nuevos::registrar(pool, titulo, desde, episodios.total)
            .await
            .map_err(error_db)?;
        animes::marcar_nuevo_detectado(pool, titulo, previo.comprobado.unwrap(), ahora)
            .await
            .map_err(error_db)?;
        Ok(Cambio::Nuevos(desde, episodios.total))
    } else if episodios.total < previo.total {
        tracing::warn!(%titulo, anterior = previo.total, nuevo = episodios.total, "Bajó el total de episodios");
        Ok(Cambio::Baja(previo.total, episodios.total))
    } else {
        Ok(Cambio::SinCambios)
    }
}

pub async fn comprobar_si_toca(
    pool: &SqlitePool,
    cache: &ConCache,
    titulo: &str,
    ahora: i64,
) -> Option<Cambio> {
    let anime = match animes::obtener(pool, titulo).await {
        Ok(anime) => anime,
        Err(error) => {
            tracing::warn!(%titulo, %error, "No se pudo consultar el anime");
            return None;
        }
    };
    if anime
        .and_then(|anime| anime.comprobado)
        .is_some_and(|fecha| ahora.saturating_sub(fecha) <= UMBRAL_FICHA)
    {
        return None;
    }
    match comprobar_anime(pool, cache, titulo, Origen::Usuario, ahora).await {
        Ok(cambio) => Some(cambio),
        Err(error) => {
            tracing::warn!(%titulo, %error, "No se pudo comprobar el anime");
            None
        }
    }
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
    ultima_pasada_esperando: Arc<Mutex<Option<Instant>>>,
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
            Ok(titulos) => recorrer(pool, cache, titulos, min, max, ahora).await,
            Err(error) => tracing::warn!(%error, "No se pudo preparar la comprobación diaria"),
        }
    }

    async fn pasada_esperando(
        &self,
        pool: &SqlitePool,
        cache: &ConCache,
        min: Duration,
        max: Duration,
        ahora: i64,
        todos: bool,
    ) {
        let seleccion = if todos {
            seguimiento::esperando_por_alguien(pool).await
        } else {
            seleccion_esperando(pool, ahora).await
        };
        match seleccion {
            Ok(titulos) => recorrer(pool, cache, titulos, min, max, ahora).await,
            Err(error) => {
                tracing::warn!(%error, "No se pudo preparar la comprobación de Esperando")
            }
        }
    }

    /// La instancia puede clonarse y compartirse con el estado web.
    pub fn comprobar_esperando_si_toca(&self, pool: SqlitePool, cache: Arc<ConCache>, ahora: i64) {
        let mut ultima = self.ultima_pasada_esperando.lock().expect("mutex válido");
        let instante = Instant::now();
        if ultima.is_some_and(|fecha| instante.duration_since(fecha) <= UMBRAL_PASADA_ESPERANDO) {
            return;
        }
        *ultima = Some(instante);
        drop(ultima);
        let comprobador = self.clone();
        tokio::spawn(async move {
            comprobador
                .pasada_esperando(&pool, &cache, Duration::ZERO, Duration::ZERO, ahora, true)
                .await;
        });
    }

    pub fn lanzar(&self, pool: SqlitePool, cache: Arc<ConCache>, config: Config) -> JoinHandle<()> {
        self.lanzar_desde(pool, cache, config, Local::now())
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
        Tz::Offset: Send,
    {
        let diaria = self.clone();
        let espera = self.clone();
        let inicio_unix = inicio.timestamp();
        let instante_inicial = Instant::now();
        tokio::spawn(async move {
            let (min, max) = config.pausa;
            let mut proxima = siguiente_diaria(inicio.clone(), config.hora_diaria);
            let tarea_diaria = async {
                let mut actual = inicio;
                loop {
                    let demora = proxima
                        .clone()
                        .signed_duration_since(&actual)
                        .to_std()
                        .unwrap_or(Duration::ZERO);
                    tokio::time::sleep(demora).await;
                    diaria
                        .pasada_diaria(&pool, &cache, min, max, proxima.timestamp())
                        .await;
                    actual = proxima;
                    proxima = siguiente_diaria(actual.clone(), config.hora_diaria);
                }
            };
            let tarea_esperando = async {
                let mut reloj = tokio::time::interval_at(
                    Instant::now() + INTERVALO_ESPERANDO,
                    INTERVALO_ESPERANDO,
                );
                reloj.set_missed_tick_behavior(MissedTickBehavior::Skip);
                loop {
                    reloj.tick().await;
                    let transcurrido =
                        i64::try_from(instante_inicial.elapsed().as_secs()).unwrap_or(i64::MAX);
                    let ahora = inicio_unix.saturating_add(transcurrido);
                    *espera.ultima_pasada_esperando.lock().expect("mutex válido") =
                        Some(Instant::now());
                    espera
                        .pasada_esperando(&pool, &cache, min, max, ahora, false)
                        .await;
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
    ahora: i64,
) {
    let cantidad = titulos.len();
    for (indice, titulo) in titulos.into_iter().enumerate() {
        if let Err(error) = comprobar_anime(pool, cache, &titulo, Origen::Auto, ahora).await {
            tracing::warn!(%titulo, %error, "No se pudo comprobar el anime");
        }
        if indice + 1 < cantidad {
            let pausa = pausa_aleatoria(min, max, &mut rand::rng());
            tokio::time::sleep(pausa).await;
        }
    }
}
