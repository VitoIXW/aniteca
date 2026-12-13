use aniteca::metadatos::{
    CachePortadas, actualizar_si_toca, extraer_de_busqueda, extraer_de_serie, portadas_de_busqueda,
};
use aniteca::{db, modelo::animes};

const BUSQUEDA: &str = include_str!("fixtures/meta_buscar.html");
const SERIE: &str = include_str!("fixtures/meta_serie.html");

#[test]
fn busca_titulo_exacto_y_portada_segura() {
    assert_eq!(
        extraer_de_busqueda(BUSQUEDA, "Naruto"),
        Some((
            "naruto".into(),
            Some("https://cdn.jkdesa.com/assets/images/animes/image/naruto.jpg".into())
        ))
    );
    assert_eq!(
        extraer_de_busqueda(BUSQUEDA, "Naruto Shippuden").map(|(slug, _)| slug),
        Some("naruto-shippuden".into())
    );
    assert_eq!(extraer_de_busqueda(BUSQUEDA, "Naruto inexistente"), None);
}

#[test]
fn extrae_sinopsis_y_normaliza_estado() {
    let datos = extraer_de_serie(SERIE);
    assert!(
        datos
            .sinopsis
            .as_deref()
            .is_some_and(|s| s.contains("Hokage"))
    );
    assert_eq!(datos.estado.as_deref(), Some("Concluido"));
    assert_eq!(
        extraer_de_serie("<div class='enemision'> En emision </div>")
            .estado
            .as_deref(),
        Some("En emisión")
    );
}

#[test]
fn ignora_html_malformado_y_portadas_no_https() {
    for html in ["", "basura", "<html><body></body></html>"] {
        assert_eq!(extraer_de_busqueda(html, "Naruto"), None);
        assert_eq!(extraer_de_serie(html), Default::default());
    }
    let html = "<div class='anime__item'><div class='anime__item__pic' data-setbg='http://example.test/a.jpg'></div><div class='anime__item__text'><h5><a href='https://jkanime.net/naruto/'>Naruto</a></h5></div></div>";
    assert_eq!(
        extraer_de_busqueda(html, "Naruto"),
        Some(("naruto".into(), None))
    );
}

#[test]
fn extrae_generos_estudio_temporada() {
    let datos = extraer_de_serie(SERIE);
    assert_eq!(
        datos.generos,
        [
            "Super Poderes",
            "Shounen",
            "Artes Marciales",
            "Comedia",
            "Accion"
        ]
    );
    assert_eq!(datos.estudio.as_deref(), Some("Pierrot"));
    assert_eq!(datos.temporada.as_deref(), Some("Otoño 2002"));
}

#[test]
fn extrae_relacionados() {
    let datos = extraer_de_serie(SERIE);
    let primero = &datos.relacionados[0];
    assert_eq!(primero.titulo, "Naruto Shippuden");
    assert_eq!(primero.tipo.as_deref(), Some("Serie"));
    assert_eq!(primero.relacion, "Secuela");
    assert_eq!(
        primero.portada.as_deref(),
        Some("https://cdn.jkdesa.com/assets/images/animes/image/naruto-shippuden.jpg")
    );
    assert!(datos.relacionados.iter().any(|r| r.relacion == "Adicional"));
}

#[test]
fn extrae_recomendados() {
    let datos = extraer_de_serie(SERIE);
    assert!(
        datos
            .recomendados
            .iter()
            .any(|r| r.titulo == "Black Clover (TV)"
                && r.portada.as_deref()
                    == Some(
                        "https://cdn.jkdesa.com/assets/images/animes/image/black-clover-tv.jpg"
                    ))
    );
}

#[test]
fn serie_sin_secciones_da_vacios() {
    let datos = extraer_de_serie("<html><body></body></html>");
    assert!(datos.generos.is_empty());
    assert_eq!(datos.estudio, None);
    assert_eq!(datos.temporada, None);
    assert!(datos.relacionados.is_empty());
    assert!(datos.recomendados.is_empty());
}

#[test]
fn serie_lee_etiquetas_en_contenedor_minimo() {
    let html = "<ul><li><span>Generos:</span><a>Accion</a></li><li><span>Studios:</span><a>Pierrot</a></li></ul><div><h3>Temporadas y relacionados</h3><h5>Secuela</h5><a href='https://jkanime.net/otra/'>Otra (Serie)</a></div>";
    let datos = extraer_de_serie(html);
    assert_eq!(datos.generos, ["Accion"]);
    assert_eq!(datos.estudio.as_deref(), Some("Pierrot"));
    assert_eq!(datos.relacionados[0].titulo, "Otra");
}

#[test]
fn portadas_de_busqueda_lee_todas() {
    let portadas = portadas_de_busqueda(BUSQUEDA);
    assert!(portadas.len() >= 2);
    assert!(
        portadas
            .iter()
            .all(|(_, url, _)| url.starts_with("https://"))
    );
    assert!(portadas.iter().any(|(titulo, _, _)| titulo == "Naruto"));
}

#[tokio::test]
async fn cache_portadas_caduca_y_limita_consultas() {
    tokio::time::pause();
    let cache = CachePortadas::default();
    cache.guardar(
        "primera",
        vec![(
            "Naruto".into(),
            "https://aniteca.example/n.jpg".into(),
            None,
        )],
    );
    assert_eq!(cache.obtener("primera").unwrap().len(), 1);
    for numero in 0..200 {
        cache.guardar(&format!("consulta-{numero}"), Vec::new());
    }
    assert_eq!(cache.obtener("primera"), None);
    tokio::time::advance(std::time::Duration::from_secs(3601)).await;
    assert_eq!(cache.obtener("consulta-199"), None);
}

#[tokio::test]
async fn no_actualiza_metadatos_recientes() {
    let pool = db::en_memoria().await;
    animes::guardar_metadatos(
        &pool,
        "Naruto",
        animes::Metadatos {
            portada: None,
            sinopsis: Some("Ya guardada".into()),
            estado: Some("Concluido".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let cliente = reqwest::Client::new();
    actualizar_si_toca(&pool, &cliente, "Naruto").await;
    assert_eq!(
        animes::obtener(&pool, "Naruto")
            .await
            .unwrap()
            .unwrap()
            .sinopsis
            .as_deref(),
        Some("Ya guardada")
    );
}
