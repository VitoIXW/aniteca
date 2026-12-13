use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex as MutexSync, OnceLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use scraper::{ElementRef, Html, Selector};
use sqlx::SqlitePool;
use tokio::{
    sync::{Mutex, Notify},
    time::Instant,
};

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
    pub generos: Vec<String>,
    pub estudio: Option<String>,
    pub temporada: Option<String>,
    pub relacionados: Vec<animes::Relacionado>,
    pub recomendados: Vec<animes::Recomendado>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DatosSerie {
    pub sinopsis: Option<String>,
    pub estado: Option<String>,
    pub generos: Vec<String>,
    pub estudio: Option<String>,
    pub temporada: Option<String>,
    pub relacionados: Vec<animes::Relacionado>,
    pub recomendados: Vec<animes::Recomendado>,
}

type PortadaBusqueda = (String, String, Option<String>);

struct EntradaPortadas {
    hasta: Instant,
    orden: u64,
    portadas: Vec<PortadaBusqueda>,
}

#[derive(Default)]
pub struct CachePortadas {
    datos: MutexSync<HashMap<String, EntradaPortadas>>,
    en_curso: MutexSync<HashSet<String>>,
    aviso: Notify,
    siguiente: AtomicU64,
}

impl CachePortadas {
    pub fn obtener(&self, consulta: &str) -> Option<Vec<PortadaBusqueda>> {
        self.datos
            .lock()
            .unwrap()
            .get(consulta)
            .filter(|entrada| Instant::now() < entrada.hasta)
            .map(|entrada| entrada.portadas.clone())
    }

    pub fn guardar(&self, consulta: &str, portadas: Vec<PortadaBusqueda>) {
        let mut datos = self.datos.lock().unwrap();
        let ahora = Instant::now();
        datos.retain(|_, entrada| entrada.hasta > ahora);
        if !datos.contains_key(consulta)
            && datos.len() >= 200
            && let Some(clave) = datos
                .iter()
                .min_by_key(|(_, entrada)| entrada.orden)
                .map(|(clave, _)| clave.clone())
        {
            datos.remove(&clave);
        }
        datos.insert(
            consulta.to_owned(),
            EntradaPortadas {
                hasta: ahora + Duration::from_secs(3600),
                orden: self.siguiente.fetch_add(1, Ordering::Relaxed),
                portadas,
            },
        );
        drop(datos);
        self.aviso.notify_waiters();
    }

    pub fn iniciar(self: &Arc<Self>, cliente: reqwest::Client, consulta: &str) {
        if self.obtener(consulta).is_some() {
            return;
        }
        let mut en_curso = self.en_curso.lock().unwrap();
        if !en_curso.insert(consulta.to_owned()) {
            return;
        }
        drop(en_curso);
        let cache = self.clone();
        let consulta = consulta.to_owned();
        tokio::spawn(async move {
            let resultado = tokio::time::timeout(Duration::from_secs(5), async {
                cliente
                    .get(url_busqueda(&consulta))
                    .send()
                    .await
                    .ok()?
                    .error_for_status()
                    .ok()?
                    .text()
                    .await
                    .ok()
            })
            .await
            .ok()
            .flatten();
            if let Some(html) = resultado {
                cache.guardar(&consulta, portadas_de_busqueda(&html));
            }
            cache.en_curso.lock().unwrap().remove(&consulta);
            cache.aviso.notify_waiters();
        });
    }

    pub async fn esperar(
        &self,
        consulta: &str,
        duracion: Duration,
    ) -> Option<Vec<PortadaBusqueda>> {
        let limite = Instant::now() + duracion;
        loop {
            let aviso = self.aviso.notified();
            tokio::pin!(aviso);
            aviso.as_mut().enable();
            if let Some(portadas) = self.obtener(consulta) {
                return Some(portadas);
            }
            if !self.en_curso.lock().unwrap().contains(consulta) {
                return None;
            }
            let restante = limite.saturating_duration_since(Instant::now());
            if tokio::time::timeout(restante, aviso).await.is_err() {
                return self.obtener(consulta);
            }
        }
    }
}

fn texto(elemento: ElementRef<'_>) -> String {
    elemento.text().collect::<String>().trim().to_owned()
}

fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("selector CSS válido")
}

fn url_https(url: &str) -> Option<String> {
    url.starts_with("https://").then(|| url.to_owned())
}

fn slug_jkanime(url: &str) -> Option<String> {
    let url = reqwest::Url::parse(url).ok()?;
    if url.scheme() != "https" || url.host_str() != Some("jkanime.net") {
        return None;
    }
    let mut segmentos = url.path_segments()?;
    let slug = segmentos.next()?.to_owned();
    if slug.is_empty() || segmentos.any(|segmento| !segmento.is_empty()) {
        return None;
    }
    Some(slug)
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

pub fn extraer_de_serie(html: &str) -> DatosSerie {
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
    let mut datos = DatosSerie {
        sinopsis,
        estado,
        ..Default::default()
    };
    let enlace = selector("a");
    let etiqueta = selector("span");
    for li in documento.select(&selector("li")) {
        let Some(nombre) = li.select(&etiqueta).next().map(texto) else {
            continue;
        };
        let valores: Vec<String> = li
            .select(&enlace)
            .map(texto)
            .filter(|s| !s.is_empty())
            .collect();
        match nombre.as_str() {
            "Generos:" if datos.generos.is_empty() => datos.generos = valores,
            "Studios:" if datos.estudio.is_none() => datos.estudio = valores.into_iter().next(),
            "Temporada:" if datos.temporada.is_none() => {
                datos.temporada = valores.into_iter().next()
            }
            _ => {}
        }
    }
    if let Some(bloque) = documento
        .select(&selector("h3"))
        .find(|h| texto(*h) == "Temporadas y relacionados")
        .and_then(|h| h.parent())
        .and_then(ElementRef::wrap)
    {
        let mut relacion = String::new();
        let mut dentro = false;
        for hijo in bloque.children().filter_map(ElementRef::wrap) {
            match hijo.value().name() {
                "h3" if texto(hijo) == "Temporadas y relacionados" => dentro = true,
                "h3" if dentro => break,
                "h5" if dentro => relacion = texto(hijo),
                "a" if dentro && !relacion.is_empty() && datos.relacionados.len() < 20 => {
                    let Some(slug) = hijo.value().attr("href").and_then(slug_jkanime) else {
                        continue;
                    };
                    let nombre = texto(hijo);
                    let (titulo, tipo) = match nombre.rsplit_once(" (") {
                        Some((titulo, tipo)) if tipo.ends_with(')') => (
                            titulo.to_owned(),
                            Some(tipo.trim_end_matches(')').to_owned()),
                        ),
                        _ => (nombre, None),
                    };
                    if titulo.is_empty() {
                        continue;
                    }
                    datos.relacionados.push(animes::Relacionado {
                        titulo,
                        tipo,
                        relacion: relacion.clone(),
                        portada: Some(format!(
                            "https://cdn.jkdesa.com/assets/images/animes/image/{slug}.jpg"
                        )),
                    });
                }
                _ => {}
            }
        }
    }
    for item in documento
        .select(&selector("section#relacionados .anime__item"))
        .take(12)
    {
        let Some(titulo) = item
            .select(&selector("h5 a"))
            .next()
            .map(texto)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let portada = item
            .select(&selector("[data-setbg]"))
            .next()
            .and_then(|n| n.value().attr("data-setbg"))
            .and_then(url_https);
        let tipo = item
            .select(&selector("li.peli"))
            .next()
            .map(texto)
            .filter(|s| !s.is_empty());
        datos.recomendados.push(animes::Recomendado {
            titulo,
            tipo,
            portada,
        });
    }
    datos
}

pub fn portadas_de_busqueda(html: &str) -> Vec<(String, String, Option<String>)> {
    let documento = Html::parse_document(html);
    documento
        .select(&selector(".page_directorio .anime__item"))
        .filter_map(|item| {
            let titulo = item
                .select(&selector(".anime__item__text h5 a"))
                .next()
                .map(texto)?;
            let portada = item
                .select(&selector("[data-setbg]"))
                .next()?
                .value()
                .attr("data-setbg")
                .and_then(url_https)?;
            let tipo = item
                .select(&selector("li.anime, li.peli"))
                .next()
                .map(texto)
                .filter(|s| !s.is_empty());
            (!titulo.is_empty()).then_some((titulo, portada, tipo))
        })
        .collect()
}

pub fn url_busqueda(titulo: &str) -> String {
    let consulta: String = titulo
        .chars()
        .map(|c| if "/?#&%;".contains(c) { ' ' } else { c })
        .collect::<String>()
        .replace(' ', "_");
    format!("https://jkanime.net/buscar/{consulta}")
}

impl Ficha {
    pub async fn obtener(cliente: &reqwest::Client, titulo: &str) -> Option<Self> {
        let url = url_busqueda(titulo);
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
            let datos = extraer_de_serie(&ficha);
            Some(Self {
                slug,
                portada,
                sinopsis: datos.sinopsis,
                estado: datos.estado,
                generos: datos.generos,
                estudio: datos.estudio,
                temporada: datos.temporada,
                relacionados: datos.relacionados,
                recomendados: datos.recomendados,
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
            generos: ficha.generos,
            estudio: ficha.estudio,
            temporada: ficha.temporada,
            relacionados: ficha.relacionados,
            recomendados: ficha.recomendados,
        };
        if let Err(error) = animes::guardar_metadatos(pool, titulo, datos).await {
            tracing::debug!(%titulo, %error, "No se pudieron guardar los metadatos");
        }
    }
}
