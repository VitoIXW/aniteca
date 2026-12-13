use aniteca::metadatos::{actualizar_si_toca, extraer_de_busqueda, extraer_de_serie};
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
    let (sinopsis, estado) = extraer_de_serie(SERIE);
    assert!(sinopsis.as_deref().is_some_and(|s| s.contains("Hokage")));
    assert_eq!(estado.as_deref(), Some("Concluido"));
    assert_eq!(
        extraer_de_serie("<div class='enemision'> En emision </div>")
            .1
            .as_deref(),
        Some("En emisión")
    );
}

#[test]
fn ignora_html_malformado_y_portadas_no_https() {
    for html in ["", "basura", "<html><body></body></html>"] {
        assert_eq!(extraer_de_busqueda(html, "Naruto"), None);
        assert_eq!(extraer_de_serie(html), (None, None));
    }
    let html = "<div class='anime__item'><div class='anime__item__pic' data-setbg='http://example.test/a.jpg'></div><div class='anime__item__text'><h5><a href='https://jkanime.net/naruto/'>Naruto</a></h5></div></div>";
    assert_eq!(
        extraer_de_busqueda(html, "Naruto"),
        Some(("naruto".into(), None))
    );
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
