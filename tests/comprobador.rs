use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use aniteca::{
    comprobador::{
        Cambio, Comprobador, comprobar_anime, comprobar_si_toca, seleccion_diaria,
        seleccion_esperando,
    },
    config::Config,
    db,
    fuente::{
        Episodios, Fuente, FuenteError, Video,
        cache::{ConCache, Origen},
        falsa::FuenteFalsa,
    },
    modelo::{animes, nuevos, progreso, seguimiento},
};
use async_trait::async_trait;
use chrono::{FixedOffset, TimeZone};
use sqlx::SqlitePool;

struct FuenteLenta(AtomicUsize);

#[async_trait]
impl Fuente for FuenteLenta {
    async fn buscar(&self, _: &str) -> Result<Vec<String>, FuenteError> {
        Ok(vec![])
    }
    async fn episodios(&self, _: &str) -> Result<Episodios, FuenteError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(50)).await;
        Ok(Episodios {
            total: 11,
            tipo: "serie".into(),
        })
    }
    async fn video(&self, _: &str, _: u32) -> Result<Video, FuenteError> {
        unreachable!()
    }
}

async fn usuario(pool: &SqlitePool) -> i64 {
    sqlx::query("INSERT INTO usuarios(nombre, hash, es_admin, creado) VALUES ('ana', 'hash', 0, 0)")
        .execute(pool)
        .await
        .unwrap()
        .last_insert_rowid()
}

async fn anime(
    pool: &SqlitePool,
    titulo: &str,
    total: Option<i64>,
    comprobado: Option<i64>,
    estado: Option<&str>,
) {
    animes::asegurar(pool, titulo).await.unwrap();
    sqlx::query("UPDATE animes SET total = ?, comprobado = ?, estado = ? WHERE titulo = ?")
        .bind(total)
        .bind(comprobado)
        .bind(estado)
        .bind(titulo)
        .execute(pool)
        .await
        .unwrap();
}

fn cache(auto: Arc<FuenteFalsa>) -> ConCache {
    ConCache::new(auto.clone(), auto)
}

#[tokio::test]
async fn nuevos_actualizan_total_avisos_e_intervalo() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool).await;
    seguimiento::marcar_viendo(&pool, ana, "Serie", true)
        .await
        .unwrap();
    anime(&pool, "Serie", Some(1153), Some(1000), None).await;
    let cache = cache(Arc::new(
        FuenteFalsa::new().con_anime("Serie", 1155, "serie"),
    ));
    assert_eq!(
        comprobar_anime(&pool, &cache, "Serie", Origen::Auto, 2000)
            .await
            .unwrap(),
        Cambio::Nuevos(1154, 1155)
    );
    let actual = animes::obtener(&pool, "Serie").await.unwrap().unwrap();
    assert_eq!(
        (
            actual.total,
            actual.tipo.as_deref(),
            actual.comprobado,
            actual.nuevo_desde,
            actual.nuevo_hasta
        ),
        (1155, Some("serie"), Some(2000), Some(1000), Some(2000))
    );
    assert_eq!(
        nuevos::de_usuario(&pool, ana).await.unwrap(),
        vec![("Serie".into(), vec![1154, 1155])]
    );
}

#[tokio::test]
async fn primera_comprobacion_no_avisa_y_estreno_si() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool).await;
    seguimiento::marcar_viendo(&pool, ana, "Estreno", true)
        .await
        .unwrap();
    let primera = cache(Arc::new(
        FuenteFalsa::new().con_anime("Estreno", 0, "serie"),
    ));
    assert_eq!(
        comprobar_anime(&pool, &primera, "Estreno", Origen::Auto, 1000)
            .await
            .unwrap(),
        Cambio::Primera
    );
    assert!(nuevos::de_usuario(&pool, ana).await.unwrap().is_empty());
    let segunda = cache(Arc::new(
        FuenteFalsa::new().con_anime("Estreno", 1, "serie"),
    ));
    assert_eq!(
        comprobar_anime(&pool, &segunda, "Estreno", Origen::Auto, 2000)
            .await
            .unwrap(),
        Cambio::Nuevos(1, 1)
    );
}

#[tokio::test]
async fn baja_no_borra_progreso() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool).await;
    anime(&pool, "Serie", Some(220), Some(1000), None).await;
    progreso::guardar(&pool, ana, "Serie", 219, 80.0, 100.0)
        .await
        .unwrap();
    let cache = cache(Arc::new(
        FuenteFalsa::new().con_anime("Serie", 218, "serie"),
    ));
    assert_eq!(
        comprobar_anime(&pool, &cache, "Serie", Origen::Auto, 2000)
            .await
            .unwrap(),
        Cambio::Baja(220, 218)
    );
    assert!(
        progreso::estados(&pool, ana, "Serie")
            .await
            .unwrap()
            .contains_key(&219)
    );
}

#[tokio::test]
async fn seleccion_diaria_incluye_activos_y_todos_los_esperando() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool).await;
    for (titulo, esperando, estado) in [
        ("Emision", false, Some("En emisión")),
        ("Desconocido", false, None),
        ("Concluido", false, Some("Concluido")),
        ("Esperando", true, Some("Concluido")),
        ("Estreno", true, None),
    ] {
        if esperando {
            seguimiento::marcar_esperando(&pool, ana, titulo, true)
                .await
                .unwrap();
        } else {
            seguimiento::marcar_viendo(&pool, ana, titulo, true)
                .await
                .unwrap();
        }
        anime(&pool, titulo, Some(0), None, estado).await;
    }
    anime(&pool, "Huerfano", Some(10), None, None).await;
    assert_eq!(
        seleccion_diaria(&pool).await.unwrap(),
        vec!["Desconocido", "Emision", "Esperando", "Estreno"]
    );
}

#[tokio::test]
async fn seleccion_esperando_usa_ventana() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool).await;
    seguimiento::marcar_esperando(&pool, ana, "Serie", true)
        .await
        .unwrap();
    anime(&pool, "Serie", Some(10), Some(1000), None).await;
    sqlx::query("UPDATE animes SET nuevo_desde = 2000, nuevo_hasta = 9200 WHERE titulo = 'Serie'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        seleccion_esperando(&pool, 2000 + 7 * 86400 - 6 * 3600)
            .await
            .unwrap(),
        vec!["Serie"]
    );
}

#[tokio::test]
async fn comprobar_si_toca_respeta_media_hora() {
    let pool = db::en_memoria().await;
    anime(&pool, "Serie", Some(1), Some(1000), None).await;
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Serie", 2, "serie"));
    let cache = cache(fuente.clone());
    assert_eq!(comprobar_si_toca(&pool, &cache, "Serie", 1600).await, None);
    assert_eq!(fuente.llamadas_episodios(), 0);
    assert_eq!(
        comprobar_si_toca(&pool, &cache, "Serie", 3400).await,
        Some(Cambio::Nuevos(2, 2))
    );
    assert_eq!(fuente.llamadas_episodios(), 1);
}

#[tokio::test]
async fn error_de_un_anime_no_detiene_la_pasada() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool).await;
    for titulo in ["A", "B"] {
        seguimiento::marcar_viendo(&pool, ana, titulo, true)
            .await
            .unwrap();
    }
    let fuente = Arc::new(FuenteFalsa::new().con_anime("B", 1, "serie"));
    let cache = Arc::new(cache(fuente.clone()));
    let comprobador = Comprobador::new();
    comprobador
        .pasada_diaria(&pool, &cache, Duration::ZERO, Duration::ZERO, 2000)
        .await;
    assert_eq!(fuente.llamadas_episodios(), 2);
    assert_eq!(animes::obtener(&pool, "B").await.unwrap().unwrap().total, 1);
}

#[tokio::test]
async fn lanzar_usa_pausas_configuradas() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool).await;
    for titulo in ["A", "B", "C"] {
        seguimiento::marcar_viendo(&pool, ana, titulo, true)
            .await
            .unwrap();
    }
    let fuente = Arc::new(
        FuenteFalsa::new()
            .con_anime("A", 1, "serie")
            .con_anime("B", 1, "serie")
            .con_anime("C", 1, "serie"),
    );
    let cache = Arc::new(cache(fuente.clone()));
    let mut config = Config::desde(|_| None).unwrap();
    config.pausa = (Duration::from_secs(60), Duration::from_secs(360));
    let tz = FixedOffset::east_opt(3600).unwrap();
    let inicio = tz.with_ymd_and_hms(2026, 12, 8, 3, 59, 0).unwrap();
    let comprobador = Comprobador::new();
    tokio::time::pause();
    let tarea = comprobador.lanzar_desde(pool, cache, config, inicio);
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(61)).await;
    for _ in 0..10000 {
        if fuente.llamadas_episodios() == 1 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(fuente.llamadas_episodios(), 1);
    for _ in 0..10000 {
        tokio::task::yield_now().await;
    }
    tokio::time::advance(Duration::from_secs(59)).await;
    assert_eq!(fuente.llamadas_episodios(), 1);
    tokio::time::advance(Duration::from_secs(302)).await;
    for _ in 0..10000 {
        if fuente.llamadas_episodios() == 2 {
            break;
        }
        tokio::task::yield_now().await;
    }
    for _ in 0..10000 {
        tokio::task::yield_now().await;
    }
    assert_eq!(fuente.llamadas_episodios(), 2);
    tokio::time::advance(Duration::from_secs(59)).await;
    assert_eq!(fuente.llamadas_episodios(), 2);
    tokio::time::advance(Duration::from_secs(302)).await;
    for _ in 0..10000 {
        if fuente.llamadas_episodios() == 3 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(fuente.llamadas_episodios(), 3);
    tarea.abort();
}

#[tokio::test]
async fn inicio_solo_lanza_una_pasada_cada_media_hora() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool).await;
    seguimiento::marcar_esperando(&pool, ana, "A", true)
        .await
        .unwrap();
    let fuente = Arc::new(FuenteFalsa::new().con_anime("A", 1, "serie"));
    let cache = Arc::new(cache(fuente.clone()));
    let comprobador = Comprobador::new();
    tokio::time::pause();
    comprobador.comprobar_esperando_si_toca(pool.clone(), cache.clone(), 1000);
    comprobador.comprobar_esperando_si_toca(pool.clone(), cache.clone(), 1000);
    for _ in 0..10000 {
        if fuente.llamadas_episodios() == 1 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(fuente.llamadas_episodios(), 1);
    comprobador.comprobar_esperando_si_toca(pool.clone(), cache.clone(), 1000);
    tokio::task::yield_now().await;
    assert_eq!(fuente.llamadas_episodios(), 1);
    for _ in 0..10000 {
        tokio::task::yield_now().await;
    }
    tokio::time::advance(Duration::from_secs(31 * 60)).await;
    comprobador.comprobar_esperando_si_toca(pool, cache, 2860);
    for _ in 0..10000 {
        if fuente.llamadas_episodios() == 2 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(fuente.llamadas_episodios(), 2);
}

#[tokio::test]
async fn comprobaciones_simultaneas_comparten_peticion() {
    let pool = db::en_memoria().await;
    anime(&pool, "Serie", Some(10), Some(1000), None).await;
    let fuente = Arc::new(FuenteLenta(AtomicUsize::new(0)));
    let cache = ConCache::new(fuente.clone(), fuente.clone());
    let (a, b) = tokio::join!(
        comprobar_anime(&pool, &cache, "Serie", Origen::Auto, 2000),
        comprobar_anime(&pool, &cache, "Serie", Origen::Auto, 2000),
    );
    assert!(a.is_ok() && b.is_ok());
    assert_eq!(fuente.0.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn lanzar_revisa_esperando_cada_diez_minutos_con_reloj_virtual() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool).await;
    seguimiento::marcar_esperando(&pool, ana, "Serie", true)
        .await
        .unwrap();
    let tz = FixedOffset::east_opt(3600).unwrap();
    let ts = |d, h| {
        tz.with_ymd_and_hms(2026, 12, d, h, 0, 0)
            .unwrap()
            .timestamp()
    };
    anime(&pool, "Serie", Some(10), Some(ts(15, 7)), None).await;
    sqlx::query("UPDATE animes SET nuevo_desde = ?, nuevo_hasta = ? WHERE titulo = 'Serie'")
        .bind(ts(8, 16))
        .bind(ts(8, 18))
        .execute(&pool)
        .await
        .unwrap();
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Serie", 11, "serie"));
    let cache = Arc::new(cache(fuente.clone()));
    let inicio = tz.with_ymd_and_hms(2026, 12, 15, 10, 0, 0).unwrap();
    let comprobador = Comprobador::new();
    tokio::time::pause();
    let tarea = comprobador.lanzar_desde(
        pool.clone(),
        cache.clone(),
        Config::desde(|_| None).unwrap(),
        inicio,
    );
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(9 * 60)).await;
    assert_eq!(fuente.llamadas_episodios(), 0);
    tokio::time::advance(Duration::from_secs(61)).await;
    for _ in 0..10000 {
        if fuente.llamadas_episodios() == 1 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(fuente.llamadas_episodios(), 1);
    for _ in 0..10000 {
        tokio::task::yield_now().await;
    }
    comprobador.comprobar_esperando_si_toca(pool, cache, ts(15, 10));
    for _ in 0..10000 {
        tokio::task::yield_now().await;
    }
    assert_eq!(fuente.llamadas_episodios(), 1);
    tarea.abort();
}
