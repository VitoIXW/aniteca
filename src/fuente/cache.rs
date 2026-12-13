use std::{
    collections::HashMap,
    future::Future,
    hash::Hash,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use tokio::{sync::Mutex as MutexAsync, time::Instant};

use super::{Episodios, Fuente, FuenteError, Video};

const HORA: Duration = Duration::from_secs(3600);
const SEIS_HORAS: Duration = Duration::from_secs(6 * 3600);
const DOS_HORAS: Duration = Duration::from_secs(2 * 3600);
const MARGEN_VIDEO: i64 = 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origen {
    Usuario,
    Auto,
}

struct Entrada<T> {
    valor: T,
    hasta: Instant,
}

type Casilla<T> = Arc<MutexAsync<Option<Entrada<T>>>>;

struct Almacen<K, T> {
    casillas: Mutex<HashMap<K, Casilla<T>>>,
}

impl<K, T> Default for Almacen<K, T> {
    fn default() -> Self {
        Self {
            casillas: Mutex::new(HashMap::new()),
        }
    }
}

impl<K: Eq + Hash, T: Clone> Almacen<K, T> {
    async fn consultar<F, Fut, C>(
        &self,
        clave: K,
        forzar: bool,
        fuente: F,
        caducidad: C,
    ) -> Result<T, FuenteError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, FuenteError>>,
        C: FnOnce(&T) -> Option<Instant>,
    {
        let casilla = self
            .casillas
            .lock()
            .unwrap()
            .entry(clave)
            .or_insert_with(|| Arc::new(MutexAsync::new(None)))
            .clone();
        let mut entrada = casilla.lock().await;
        if !forzar
            && let Some(actual) = entrada
                .as_ref()
                .filter(|actual| Instant::now() < actual.hasta)
        {
            return Ok(actual.valor.clone());
        }
        *entrada = None;
        let valor = fuente().await?;
        if let Some(hasta) = caducidad(&valor) {
            *entrada = Some(Entrada {
                valor: valor.clone(),
                hasta,
            });
        }
        Ok(valor)
    }
}

pub struct ConCache {
    usuario: Arc<dyn Fuente>,
    auto: Arc<dyn Fuente>,
    busquedas: Almacen<String, Vec<String>>,
    episodios: Almacen<String, Episodios>,
    videos: Almacen<(String, u32), Video>,
}

impl ConCache {
    pub fn new(usuario: Arc<dyn Fuente>, auto: Arc<dyn Fuente>) -> Self {
        Self {
            usuario,
            auto,
            busquedas: Almacen::default(),
            episodios: Almacen::default(),
            videos: Almacen::default(),
        }
    }

    pub async fn video_nuevo(&self, titulo: &str, episodio: u32) -> Result<Video, FuenteError> {
        self.videos
            .consultar(
                (titulo.to_owned(), episodio),
                true,
                || self.usuario.video(titulo, episodio),
                caducidad_video,
            )
            .await
    }

    pub async fn episodios_frescos(
        &self,
        titulo: &str,
        origen: Origen,
    ) -> Result<Episodios, FuenteError> {
        let fuente = match origen {
            Origen::Usuario => &self.usuario,
            Origen::Auto => &self.auto,
        };
        self.episodios
            .consultar(
                titulo.to_owned(),
                true,
                || fuente.episodios(titulo),
                |_| Some(Instant::now() + SEIS_HORAS),
            )
            .await
    }
}

#[async_trait]
impl Fuente for ConCache {
    async fn buscar(&self, texto: &str) -> Result<Vec<String>, FuenteError> {
        self.busquedas
            .consultar(
                texto.to_owned(),
                false,
                || self.usuario.buscar(texto),
                |_| Some(Instant::now() + HORA),
            )
            .await
    }

    async fn episodios(&self, titulo: &str) -> Result<Episodios, FuenteError> {
        self.episodios
            .consultar(
                titulo.to_owned(),
                false,
                || self.usuario.episodios(titulo),
                |_| Some(Instant::now() + SEIS_HORAS),
            )
            .await
    }

    async fn video(&self, titulo: &str, episodio: u32) -> Result<Video, FuenteError> {
        self.videos
            .consultar(
                (titulo.to_owned(), episodio),
                false,
                || self.usuario.video(titulo, episodio),
                caducidad_video,
            )
            .await
    }
}

pub fn caducidad_de_url(url: &str) -> Option<i64> {
    url.split_once('?')?
        .1
        .split('#')
        .next()?
        .split('&')
        .find_map(|parametro| parametro.strip_prefix("e=")?.parse().ok())
}

fn caducidad_video(video: &Video) -> Option<Instant> {
    let ahora = Instant::now();
    let Some(caducidad) = caducidad_de_url(&video.url) else {
        return Some(ahora + DOS_HORAS);
    };
    let unix = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let segundos = u64::try_from(caducidad - unix - MARGEN_VIDEO).ok()?;
    (segundos > 0).then(|| ahora + Duration::from_secs(segundos))
}

#[cfg(test)]
mod pruebas {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use async_trait::async_trait;
    use tokio::sync::Notify;

    use super::{ConCache, Origen, caducidad_de_url};
    use crate::fuente::{Episodios, Fuente, FuenteError, Video, falsa::FuenteFalsa};

    fn fuentes(usuario: Arc<dyn Fuente>, auto: Arc<dyn Fuente>) -> ConCache {
        ConCache::new(usuario, auto)
    }

    #[tokio::test]
    async fn cache_busquedas_caduca_tras_una_hora() {
        tokio::time::pause();
        let usuario = Arc::new(FuenteFalsa::new().con_anime("naruto", 10, "serie"));
        let cache = fuentes(usuario.clone(), Arc::new(FuenteFalsa::new()));
        assert_eq!(cache.buscar("naruto").await.unwrap(), vec!["naruto"]);
        assert_eq!(cache.buscar("naruto").await.unwrap(), vec!["naruto"]);
        assert_eq!(usuario.llamadas_buscar(), 1);
        tokio::time::advance(Duration::from_secs(61 * 60)).await;
        cache.buscar("naruto").await.unwrap();
        assert_eq!(usuario.llamadas_buscar(), 2);
    }

    #[tokio::test]
    async fn cache_video_respeta_margen_de_caducidad() {
        tokio::time::pause();
        let ahora = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let url = format!("https://h/a.m3u8?st=x&e={}", ahora + 3 * 3600);
        let usuario = Arc::new(FuenteFalsa::new().con_video("Naruto", 1, url));
        let cache = fuentes(usuario.clone(), Arc::new(FuenteFalsa::new()));
        cache.video("Naruto", 1).await.unwrap();
        tokio::time::advance(Duration::from_secs(2 * 3600)).await;
        cache.video("Naruto", 1).await.unwrap();
        assert_eq!(usuario.llamadas_video(), 1);
        tokio::time::advance(Duration::from_secs(31 * 60)).await;
        cache.video("Naruto", 1).await.unwrap();
        assert_eq!(usuario.llamadas_video(), 2);
    }

    #[tokio::test]
    async fn video_nuevo_siempre_consulta_la_fuente() {
        let usuario = Arc::new(FuenteFalsa::new().con_video("Naruto", 1, "https://h/a.m3u8"));
        let cache = fuentes(usuario.clone(), Arc::new(FuenteFalsa::new()));
        cache.video("Naruto", 1).await.unwrap();
        cache.video_nuevo("Naruto", 1).await.unwrap();
        cache.video_nuevo("Naruto", 1).await.unwrap();
        assert_eq!(usuario.llamadas_video(), 3);
    }

    struct Lenta {
        llamadas: AtomicUsize,
        inicio: Notify,
    }

    impl Lenta {
        fn new() -> Self {
            Self {
                llamadas: AtomicUsize::new(0),
                inicio: Notify::new(),
            }
        }
    }

    #[async_trait]
    impl Fuente for Lenta {
        async fn buscar(&self, _: &str) -> Result<Vec<String>, FuenteError> {
            Ok(vec![])
        }
        async fn episodios(&self, _: &str) -> Result<Episodios, FuenteError> {
            self.llamadas.fetch_add(1, Ordering::SeqCst);
            self.inicio.notify_one();
            tokio::time::sleep(Duration::from_millis(200)).await;
            Ok(Episodios {
                total: 10,
                tipo: "serie".into(),
            })
        }
        async fn video(&self, _: &str, _: u32) -> Result<Video, FuenteError> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn episodios_simultaneos_comparten_consulta() {
        tokio::time::pause();
        let usuario = Arc::new(Lenta::new());
        let cache = Arc::new(fuentes(usuario.clone(), Arc::new(FuenteFalsa::new())));
        let a = tokio::spawn({
            let cache = cache.clone();
            async move { cache.episodios("Naruto").await }
        });
        let b = tokio::spawn({
            let cache = cache.clone();
            async move { cache.episodios("Naruto").await }
        });
        tokio::time::advance(Duration::from_millis(200)).await;
        assert_eq!(a.await.unwrap().unwrap(), b.await.unwrap().unwrap());
        assert_eq!(usuario.llamadas.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn cancelar_primera_consulta_no_bloquea_segunda() {
        tokio::time::pause();
        let usuario = Arc::new(Lenta::new());
        let cache = Arc::new(fuentes(usuario.clone(), Arc::new(FuenteFalsa::new())));
        let primero = tokio::spawn({
            let cache = cache.clone();
            async move { cache.episodios("Naruto").await }
        });
        usuario.inicio.notified().await;
        let segundo = tokio::spawn({
            let cache = cache.clone();
            async move { cache.episodios("Naruto").await }
        });
        tokio::task::yield_now().await;
        primero.abort();
        tokio::time::advance(Duration::from_millis(200)).await;
        assert_eq!(segundo.await.unwrap().unwrap().total, 10);
        assert_eq!(usuario.llamadas.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn episodios_frescos_auto_usa_fuente_automatica() {
        let usuario = Arc::new(FuenteFalsa::new().con_anime("Naruto", 10, "serie"));
        let auto = Arc::new(FuenteFalsa::new().con_anime("Naruto", 12, "serie"));
        let cache = fuentes(usuario.clone(), auto.clone());
        assert_eq!(
            cache
                .episodios_frescos("Naruto", Origen::Auto)
                .await
                .unwrap()
                .total,
            12
        );
        assert_eq!(cache.episodios("Naruto").await.unwrap().total, 12);
        assert_eq!(usuario.llamadas_episodios(), 0);
        assert_eq!(auto.llamadas_episodios(), 1);
    }

    #[tokio::test]
    async fn errores_no_se_guardan() {
        let usuario = Arc::new(FuenteFalsa::new().fallar_con(FuenteError::TiempoAgotado));
        let cache = fuentes(usuario.clone(), Arc::new(FuenteFalsa::new()));
        assert_eq!(
            cache.buscar("naruto").await,
            Err(FuenteError::TiempoAgotado)
        );
        assert_eq!(
            cache.buscar("naruto").await,
            Err(FuenteError::TiempoAgotado)
        );
        assert_eq!(usuario.llamadas_buscar(), 2);
    }

    #[test]
    fn extrae_caducidad_de_url() {
        assert_eq!(
            caducidad_de_url("https://h/a.m3u8?st=x&e=1999999999"),
            Some(1999999999)
        );
        assert_eq!(caducidad_de_url("https://h/a.m3u8?st=x"), None);
    }
}
