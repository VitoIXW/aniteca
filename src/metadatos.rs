use std::{
    collections::HashMap,
    sync::{Arc, OnceLock, Weak},
    time::Duration,
};

use scraper::{Html, Selector};
use sqlx::SqlitePool;
use tokio::sync::Mutex;

use crate::modelo::animes;

const AGENTE: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/91.0.4472.124 Safari/537.36";
type Cerrojos = Mutex<HashMap<String, Weak<Mutex<()>>>>;
static CERROJOS: OnceLock<Cerrojos> = OnceLock::new();
static CLIENTE: OnceLock<reqwest::Client> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ficha {
    pub slug: String,
    pub portada: Option<String>,
    pub sinopsis: Option<String>,
    pub estado: Option<String>,
}

pub fn cliente() -> reqwest::Client {
    CLIENTE
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .user_agent(AGENTE)
                .build()
                .expect("configuración válida del cliente")
        })
        .clone()
}

pub fn extraer_de_busqueda(html: &str, titulo: &str) -> Option<(String, Option<String>)> {
    let documento = Html::parse_document(html);
    let tarjeta = Selector::parse(".page_directorio .anime__item, .anime__item").ok()?;
    let nombre = Selector::parse(".anime__item__text h5 a").ok()?;
    let imagen = Selector::parse(".anime__item__pic[data-setbg]").ok()?;
    for item in documento.select(&tarjeta) {
        let Some(enlace) = item.select(&nombre).next() else {
            continue;
        };
        if enlace.text().collect::<String>().trim() != titulo {
            continue;
        }
        let url = reqwest::Url::parse(enlace.value().attr("href")?).ok()?;
        if url.scheme() != "https" || url.host_str() != Some("jkanime.net") {
            return None;
        }
        let mut segmentos = url.path_segments()?;
        let slug = segmentos.next()?.to_owned();
        if slug.is_empty() || segmentos.any(|segmento| !segmento.is_empty()) {
            return None;
        }
        let portada = item
            .select(&imagen)
            .next()
            .and_then(|n| n.value().attr("data-setbg"))
            .filter(|url| url.starts_with("https://"))
            .map(str::to_owned);
        return Some((slug, portada));
    }
    None
}

pub fn extraer_de_serie(html: &str) -> (Option<String>, Option<String>) {
    let documento = Html::parse_document(html);
    let sinopsis = Selector::parse(".anime_info p.scroll")
        .ok()
        .and_then(|selector| {
            documento
                .select(&selector)
                .next()
                .map(|n| n.text().collect::<String>().trim().to_owned())
        })
        .filter(|texto| !texto.is_empty());
    let estado = Selector::parse(".enemision")
        .ok()
        .and_then(|selector| {
            documento
                .select(&selector)
                .next()
                .map(|n| n.text().collect::<String>().trim().to_owned())
        })
        .filter(|texto| !texto.is_empty())
        .map(|texto| match texto.to_lowercase().as_str() {
            "en emision" | "en emisión" => "En emisión".to_owned(),
            "concluido" => "Concluido".to_owned(),
            _ => texto,
        });
    (sinopsis, estado)
}

impl Ficha {
    pub async fn obtener(cliente: &reqwest::Client, titulo: &str) -> Option<Self> {
        let consulta: String = titulo
            .chars()
            .map(|c| if "/?#&%;".contains(c) { ' ' } else { c })
            .collect::<String>()
            .replace(' ', "_");
        let url = format!("https://jkanime.net/buscar/{consulta}");
        let resultado = async {
            let busqueda = cliente
                .get(url)
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?
                .text()
                .await
                .ok()?;
            let (slug, portada) = extraer_de_busqueda(&busqueda, titulo)?;
            let ficha = cliente
                .get(format!("https://jkanime.net/{slug}/"))
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?
                .text()
                .await
                .ok()?;
            let (sinopsis, estado) = extraer_de_serie(&ficha);
            Some(Self {
                slug,
                portada,
                sinopsis,
                estado,
            })
        }
        .await;
        if resultado.is_none() {
            tracing::debug!(%titulo, "No se pudieron obtener metadatos de JKAnime");
        }
        resultado
    }
}

pub async fn actualizar_si_toca(pool: &SqlitePool, cliente: &reqwest::Client, titulo: &str) {
    let cerrojos = CERROJOS.get_or_init(|| Mutex::new(HashMap::new()));
    let cerrojo = {
        let mut mapa = cerrojos.lock().await;
        mapa.retain(|_, referencia| referencia.strong_count() > 0);
        mapa.entry(titulo.to_owned())
            .or_default()
            .upgrade()
            .unwrap_or_else(|| {
                let nuevo = Arc::new(Mutex::new(()));
                mapa.insert(titulo.to_owned(), Arc::downgrade(&nuevo));
                nuevo
            })
    };
    let _guardia = cerrojo.lock().await;
    let reciente = match animes::obtener(pool, titulo).await {
        Ok(Some(anime)) => anime
            .metadatos
            .is_some_and(|fecha| fecha > chrono::Utc::now().timestamp() - 86_400),
        Ok(None) => false,
        Err(error) => {
            tracing::debug!(%titulo, %error, "No se pudo consultar la fecha de metadatos");
            return;
        }
    };
    if reciente {
        return;
    }
    if let Some(ficha) = Ficha::obtener(cliente, titulo).await {
        let datos = animes::Metadatos {
            portada: ficha.portada,
            sinopsis: ficha.sinopsis,
            estado: ficha.estado,
            ..Default::default()
        };
        if let Err(error) = animes::guardar_metadatos(pool, titulo, datos).await {
            tracing::debug!(%titulo, %error, "No se pudieron guardar los metadatos");
        }
    }
}
