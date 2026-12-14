use std::sync::Arc;

use aniteca::{
    comprobador::Comprobador,
    config::Config,
    db,
    fuente::{Episodios, Fuente, FuenteError, Video, cache::ConCache, falsa::FuenteFalsa},
    modelo::{animes, etiquetas, progreso, seguimiento, usuarios},
    web::{Estado, Intentos, router},
};
use async_trait::async_trait;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use sqlx::SqlitePool;
use tower::ServiceExt;

struct Catalogo(Arc<FuenteFalsa>);

#[async_trait]
impl Fuente for Catalogo {
    async fn buscar(&self, _: &str) -> Result<Vec<String>, FuenteError> {
        Ok(vec!["Fate/Zero".into(), "Naruto".into()])
    }
    async fn episodios(&self, titulo: &str) -> Result<Episodios, FuenteError> {
        self.0.episodios(titulo).await
    }
    async fn video(&self, titulo: &str, episodio: u32) -> Result<Video, FuenteError> {
        self.0.video(titulo, episodio).await
    }
}

async fn app(fuente: Arc<FuenteFalsa>, catalogo: bool) -> (Router, SqlitePool, String, i64) {
    app_config(fuente, catalogo, false, Arc::default()).await
}

async fn app_con_jkanime_fallando(fuente: Arc<FuenteFalsa>) -> (Router, SqlitePool, String, i64) {
    app_config(fuente, false, true, Arc::default()).await
}

async fn app_config(
    fuente: Arc<FuenteFalsa>,
    catalogo: bool,
    metadatos: bool,
    portadas: Arc<aniteca::metadatos::CachePortadas>,
) -> (Router, SqlitePool, String, i64) {
    let pool = db::en_memoria().await;
    let id = usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let origen: Arc<dyn Fuente> = if catalogo {
        Arc::new(Catalogo(fuente.clone()))
    } else {
        fuente.clone()
    };
    let (token, _) = aniteca::modelo::sesiones::crear(&pool, id).await.unwrap();
    let estado = Estado {
        config: Arc::new(
            Config::desde(|nombre| (nombre == "ANITECA_METADATOS").then(|| metadatos.to_string()))
                .unwrap(),
        ),
        pool: pool.clone(),
        intentos: Arc::new(Intentos::default()),
        fuente: Arc::new(ConCache::new(origen.clone(), origen)),
        cliente: if metadatos {
            reqwest::Client::builder()
                .proxy(reqwest::Proxy::https("http://127.0.0.1:9").unwrap())
                .timeout(std::time::Duration::from_millis(100))
                .build()
                .unwrap()
        } else {
            aniteca::metadatos::cliente()
        },
        portadas,
        comprobador: Comprobador::new(),
    };
    (router(estado), pool, format!("aniteca_sesion={token}"), id)
}

async fn get(app: &Router, path: &str, cookie: &str) -> (StatusCode, String) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(path)
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = String::from_utf8(
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    (status, body)
}

async fn post(app: &Router, path: &str, cookie: &str, body: &str) -> axum::response::Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
}

fn csrf(html: &str) -> String {
    html.split("name=\"csrf\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .into()
}

#[tokio::test]
async fn buscar_sin_portadas() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, _, cookie, _) = app(fuente, false).await;
    let (status, html) = get(&app, "/buscar?q=Naruto", &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("/anime?t=Naruto"));
    assert!(!html.contains("<img"));
}

#[tokio::test]
async fn buscar_rejilla() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv").con_anime(
        "Fate/Zero",
        2,
        "tv",
    ));
    let (app, pool, cookie, _) = app(fuente, true).await;
    animes::actualizar_total(&pool, "Naruto", 220, Some("tv"))
        .await
        .unwrap();
    let (_, html) = get(&app, "/buscar?q=naruto", &cookie).await;
    assert!(html.contains("class=\"rejilla\""));
    assert_eq!(html.matches("class=\"cartel\"").count(), 2);
    assert!(html.contains("2 resultados para"));
    assert!(html.contains("TV · 220 eps"));
    assert_eq!(html.matches("class=\"cartel-sub\"").count(), 1);
    assert!(html.contains("class=\"recuadro-titulo\""));
    assert!(!html.contains("autofocus"));
    let (_, vacia) = get(&app, "/buscar", &cookie).await;
    assert!(vacia.contains("autofocus"));
    assert!(!vacia.contains("class=\"rejilla\""));
}

#[tokio::test]
async fn buscar_sin_resultados() {
    let fuente = Arc::new(FuenteFalsa::new());
    let (app, _, cookie, _) = app(fuente, false).await;
    let (_, html) = get(&app, "/buscar?q=Nada", &cookie).await;
    assert!(html.contains("class=\"vacio\""));
    assert!(html.contains("No hay resultados para"));
}

#[tokio::test]
async fn buscar_con_jkanime_fallando_muestra_resultados() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, _, cookie, _) = app_con_jkanime_fallando(fuente).await;
    let (status, html) = get(&app, "/buscar?q=Naruto", &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("/anime?t=Naruto"));
    assert!(!html.contains("<img"));
}

#[tokio::test]
async fn buscar_prefiere_portada_guardada_y_acepta_mayusculas_distintas() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let portadas = Arc::new(aniteca::metadatos::CachePortadas::default());
    portadas.guardar(
        "Naruto",
        vec![(
            "naruto".into(),
            "https://aniteca.example/jk.jpg".into(),
            None,
        )],
    );
    let (app, pool, cookie, _) = app_config(fuente, false, true, portadas).await;
    let (_, html) = get(&app, "/buscar?q=Naruto", &cookie).await;
    assert!(html.contains("https://aniteca.example/jk.jpg"));
    animes::guardar_metadatos(
        &pool,
        "Naruto",
        animes::Metadatos {
            portada: Some("https://aniteca.example/guardada.jpg".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (_, html) = get(&app, "/buscar?q=Naruto", &cookie).await;
    assert!(html.contains("https://aniteca.example/guardada.jpg"));
    assert!(!html.contains("https://aniteca.example/jk.jpg"));
}

#[tokio::test]
async fn busca_y_codifica_titulos() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv").con_anime(
        "Fate/Zero",
        2,
        "tv",
    ));
    let (app, pool, cookie, _) = app(fuente, true).await;
    animes::guardar_metadatos(
        &pool,
        "Fate/Zero",
        animes::Metadatos {
            estado: None,
            portada: Some("https://aniteca.example/fate.jpg".into()),
            sinopsis: None,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (status, html) = get(&app, "/buscar?q=naruto", &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("/anime?t=Naruto"));
    assert!(html.contains("/anime?t=Fate%2FZero"));
    assert!(html.contains("https://aniteca.example/fate.jpg"));
}

#[tokio::test]
async fn busqueda_quita_guiones_iniciales_antes_de_consultar() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, _, cookie, _) = app(fuente.clone(), false).await;
    for consulta in ["---Naruto", "---%20-Naruto"] {
        let (estado, html) = get(&app, &format!("/buscar?q={consulta}"), &cookie).await;
        assert_eq!(estado, StatusCode::OK);
        assert!(html.contains("/anime?t=Naruto"), "{consulta}");
    }
    assert_eq!(fuente.llamadas_buscar(), 1);
}

#[tokio::test]
async fn rutas_con_titulo_que_empieza_por_guion_devuelven_400() {
    let fuente = Arc::new(FuenteFalsa::new());
    let (app, _, cookie, _) = app(fuente.clone(), false).await;
    for ruta in ["/anime?t=-x", "/ver?t=-x&ep=1", "/api/video?t=-x&ep=1"] {
        assert_eq!(
            get(&app, ruta, &cookie).await.0,
            StatusCode::BAD_REQUEST,
            "{ruta}"
        );
    }
    let csrf = csrf(&get(&app, "/cuenta", &cookie).await.1);
    assert_eq!(
        post(
            &app,
            "/anime/viendo",
            &cookie,
            &format!("csrf={csrf}&t=-x&valor=1")
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(fuente.llamadas_episodios(), 0);
}

#[tokio::test]
async fn ficha_recibe_titulos_codificados_y_escapa_html() {
    let fuente = Arc::new(
        FuenteFalsa::new()
            .con_anime("Fate/Zero", 2, "tv")
            .con_anime("Gochuumon wa Usagi desu ka?", 2, "tv")
            .con_anime("Boruto: \"Naruto\" & Co", 2, "tv"),
    );
    let (app, _, cookie, _) = app(fuente.clone(), false).await;
    for path in [
        "Fate%2FZero",
        "Gochuumon%20wa%20Usagi%20desu%20ka%3F",
        "Boruto%3A%20%22Naruto%22%20%26%20Co",
    ] {
        assert_eq!(
            get(&app, &format!("/anime?t={path}"), &cookie).await.0,
            StatusCode::OK
        );
    }
    let (_, html) = get(
        &app,
        "/anime?t=Boruto%3A%20%22Naruto%22%20%26%20Co",
        &cookie,
    )
    .await;
    assert!(html.contains("&#34;Naruto&#34;"));
    assert!(html.contains("&#38; Co"));
    assert_eq!(fuente.llamadas_episodios(), 3);
}

#[tokio::test]
async fn seguimiento_cambia_y_se_refleja() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    let token = csrf(&html);
    for (ruta, valor, viendo, esperando) in [
        ("viendo", 1, true, false),
        ("esperando", 1, true, true),
        ("viendo", 0, false, false),
    ] {
        let response = post(
            &app,
            &format!("/anime/{ruta}"),
            &cookie,
            &format!("t=Naruto&valor={valor}&csrf={token}"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let marca = seguimiento::marca(&pool, id, "Naruto").await.unwrap();
        assert_eq!((marca.viendo, marca.esperando), (viendo, esperando));
        let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
        assert!(formulario(&html, "/anime/viendo").contains(if viendo {
            "aria-pressed=\"true\""
        } else {
            "aria-pressed=\"false\""
        }));
        assert!(
            formulario(&html, "/anime/esperando").contains(if esperando {
                "aria-pressed=\"true\""
            } else {
                "aria-pressed=\"false\""
            })
        );
    }
}

#[tokio::test]
async fn comprobacion_se_repite_si_ha_caducado() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, _) = app(fuente.clone(), false).await;
    get(&app, "/anime?t=Naruto", &cookie).await;
    get(&app, "/anime?t=Naruto", &cookie).await;
    assert_eq!(fuente.llamadas_episodios(), 1);
    sqlx::query("UPDATE animes SET comprobado = unixepoch() - 2400 WHERE titulo = 'Naruto'")
        .execute(&pool)
        .await
        .unwrap();
    get(&app, "/anime?t=Naruto", &cookie).await;
    assert_eq!(fuente.llamadas_episodios(), 2);
}

#[tokio::test]
async fn ficha_larga_muestra_la_pagina_de_continuacion() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("One Piece", 1155, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    animes::asegurar(&pool, "One Piece").await.unwrap();
    progreso::guardar(&pool, id, "One Piece", 1050, 902.0, 1440.0)
        .await
        .unwrap();
    let (status, html) = get(&app, "/anime?t=One%20Piece", &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Continuar EP 1050"));
    assert!(html.contains("Te quedaste en 15:02"));
    assert!(html.contains("id=\"ep-1050\""));
    assert!(html.contains("id=\"ep-1001\""));
    assert!(!html.contains("id=\"ep-1155\""));
    assert!(!html.contains("id=\"ep-1\""));
    let token = csrf(&html);
    assert_eq!(
        post(
            &app,
            "/anime/hasta",
            &cookie,
            &format!("t=One%20Piece&ep=1049&csrf={token}")
        )
        .await
        .status(),
        StatusCode::SEE_OTHER
    );
    let estados = progreso::estados(&pool, id, "One Piece").await.unwrap();
    assert_eq!(estados.len(), 1050);
    assert!((1..=1049).all(|ep| estados[&ep].visto));
}

#[tokio::test]
async fn ficha_sin_progreso_abre_ultima_pagina_y_muestra_rangos() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Serie", 250, "tv"));
    let (app, _, cookie, _) = app(fuente, false).await;
    let (status, html) = get(&app, "/anime?t=Serie", &cookie).await;
    assert_eq!(status, StatusCode::OK);
    for ep in [250, 201] {
        assert!(html.contains(&format!("id=\"ep-{ep}\"")));
    }
    for ep in [200, 1] {
        assert!(!html.contains(&format!("id=\"ep-{ep}\"")));
    }
    assert!(html.contains("href=\"/anime?t=Serie&#38;p=1\">1–100</a>"));
    assert!(html.contains("href=\"/anime?t=Serie&#38;p=2\">101–200</a>"));
    assert!(html.contains("aria-current=\"page\">201–250"));
    assert_eq!(
        html.matches("aria-label=\"Páginas de episodios\"").count(),
        2
    );
    assert!(html.contains("data-max-ep=\"250\""));
    assert!(html.contains("data-page-size=\"100\""));
    assert!(html.contains("data-url-base=\"/anime?t=Serie\""));
    assert!(html.contains("max=\"250\""));
}

#[tokio::test]
async fn ficha_abre_pagina_del_episodio_a_continuar() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Serie", 250, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    progreso::guardar(&pool, id, "Serie", 150, 42.0, 100.0)
        .await
        .unwrap();
    let (_, html) = get(&app, "/anime?t=Serie", &cookie).await;
    for ep in [150, 101, 200] {
        assert!(html.contains(&format!("id=\"ep-{ep}\"")));
    }
    assert!(!html.contains("id=\"ep-201\""));
}

#[tokio::test]
async fn ficha_acepta_pagina_y_descarta_parametros_invalidos() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Serie", 250, "tv"));
    let (app, _, cookie, _) = app(fuente, false).await;
    let (_, primera) = get(&app, "/anime?t=Serie&p=1", &cookie).await;
    assert!(primera.contains("id=\"ep-1\""));
    assert!(primera.contains("id=\"ep-100\""));
    assert!(!primera.contains("id=\"ep-101\""));
    for p in ["99", "abc", "0"] {
        let (status, html) = get(&app, &format!("/anime?t=Serie&p={p}"), &cookie).await;
        assert_eq!(status, StatusCode::OK, "{p}");
        assert!(!html.contains("id=\"ep-200\""), "{p}");
        assert!(html.contains("id=\"ep-250\""), "{p}");
    }
}

#[tokio::test]
async fn ficha_corta_no_muestra_navegacion() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Serie", 50, "tv"));
    let (app, _, cookie, _) = app(fuente, false).await;
    let (_, html) = get(&app, "/anime?t=Serie", &cookie).await;
    assert!(!html.contains("Páginas de episodios"));
    assert!(html.contains("id=\"ep-1\""));
    assert!(html.contains("id=\"ep-50\""));
}

#[tokio::test]
async fn visto_redirige_a_pagina_del_episodio() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Serie", 250, "tv"));
    let (app, _, cookie, _) = app(fuente, false).await;
    let (_, html) = get(&app, "/anime?t=Serie", &cookie).await;
    let respuesta = post(
        &app,
        "/anime/visto",
        &cookie,
        &format!("t=Serie&csrf={}&ep=150&visto=1", csrf(&html)),
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        respuesta.headers()[header::LOCATION],
        "/anime?t=Serie&p=2#ep-150"
    );
}

#[tokio::test]
async fn csrf_y_fallo_de_fuente() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (primera_app, _, cookie, _) = app(fuente, false).await;
    assert_eq!(
        post(&primera_app, "/anime/viendo", &cookie, "t=Naruto&valor=1")
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let fuente =
        Arc::new(FuenteFalsa::new().fallar_con(FuenteError::Fallo("fallo ficticio".into())));
    let (app, _, cookie, _) = app(fuente.clone(), false).await;
    let (status, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(html.contains("No se pudo obtener"));
    assert!(html.contains("Buscar"));
    assert_eq!(fuente.llamadas_episodios(), 1);
}

#[tokio::test]
async fn fallo_de_actualizacion_muestra_datos_guardados_sin_reintentar() {
    let fuente =
        Arc::new(FuenteFalsa::new().fallar_con(FuenteError::Fallo("fallo ficticio".into())));
    let (app, pool, cookie, _) = app(fuente.clone(), false).await;
    animes::actualizar_total(&pool, "Naruto", 3, Some("tv"))
        .await
        .unwrap();
    sqlx::query("UPDATE animes SET comprobado = unixepoch() - 2400 WHERE titulo = 'Naruto'")
        .execute(&pool)
        .await
        .unwrap();
    let (status, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("No se pudo actualizar desde JKAnime; mostrando datos guardados"));
    assert!(html.contains("id=\"ep-3\""));
    assert_eq!(fuente.llamadas_episodios(), 1);
}

#[tokio::test]
async fn entradas_malas_rechazadas_sin_cambiar_progreso() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 3, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    assert_eq!(
        get(&app, "/anime", &cookie).await.0,
        StatusCode::BAD_REQUEST
    );
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    let token = csrf(&html);
    for ruta in ["visto", "hasta"] {
        for ep in ["abc", "0", "4", "99999999999"] {
            let respuesta = post(
                &app,
                &format!("/anime/{ruta}"),
                &cookie,
                &format!("t=Naruto&csrf={token}&ep={ep}&visto=1"),
            )
            .await;
            assert_eq!(respuesta.status(), StatusCode::BAD_REQUEST, "{ruta}: {ep}");
            assert!(
                progreso::estados(&pool, id, "Naruto")
                    .await
                    .unwrap()
                    .is_empty(),
                "{ruta}: {ep}"
            );
        }
    }
}

#[tokio::test]
async fn ficha_muestra_metadatos_guardados_y_omite_portada_insegura() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, _) = app(fuente, false).await;
    animes::guardar_metadatos(
        &pool,
        "Naruto",
        animes::Metadatos {
            estado: Some("En emisión".into()),
            portada: Some("https://aniteca.example/portada.jpg".into()),
            sinopsis: Some("Aventura & amistad".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(html.contains("En emisión"));
    assert!(html.contains("https://aniteca.example/portada.jpg"));
    assert!(html.contains("referrerpolicy=\"no-referrer\""));
    assert!(html.contains("Aventura &#38; amistad"));
    sqlx::query(
        "UPDATE animes SET portada = 'http://aniteca.example/portada.jpg' WHERE titulo = 'Naruto'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(!html.contains("http://aniteca.example/portada.jpg"));
}

#[tokio::test]
async fn acciones_de_episodios_y_nuevos_redirigen_y_actualizan_datos() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 3, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    let token = csrf(&html);
    let cuerpo = |extra: &str| format!("t=Naruto&csrf={token}&{extra}");
    let respuesta = post(&app, "/anime/visto", &cookie, &cuerpo("ep=2&visto=1")).await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        respuesta.headers()[header::LOCATION],
        "/anime?t=Naruto&p=1#ep-2"
    );
    assert!(progreso::estados(&pool, id, "Naruto").await.unwrap()[&2].visto);
    post(&app, "/anime/visto", &cookie, &cuerpo("ep=2&visto=0")).await;
    assert!(!progreso::estados(&pool, id, "Naruto").await.unwrap()[&2].visto);
    post(&app, "/anime/todo", &cookie, &cuerpo("")).await;
    let estados = progreso::estados(&pool, id, "Naruto").await.unwrap();
    assert!((1..=3).all(|ep| estados[&ep].visto));
    post(&app, "/anime/desmarcar-todo", &cookie, &cuerpo("")).await;
    assert!(
        progreso::estados(&pool, id, "Naruto")
            .await
            .unwrap()
            .is_empty()
    );
    post(&app, "/anime/viendo", &cookie, &cuerpo("valor=1")).await;
    aniteca::modelo::nuevos::registrar(&pool, "Naruto", 2, 3)
        .await
        .unwrap();
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(html.contains("Nuevo"));
    post(&app, "/anime/descartar-nuevos", &cookie, &cuerpo("")).await;
    assert!(
        aniteca::modelo::nuevos::de_usuario(&pool, id)
            .await
            .unwrap()
            .is_empty()
    );
}

const PORTADA_FICHA: &str = "https://aniteca.example/naruto.jpg";

fn metadatos_completos() -> animes::Metadatos {
    animes::Metadatos {
        estado: Some("Finalizado".into()),
        portada: Some(PORTADA_FICHA.into()),
        sinopsis: Some("Un ninja joven sueña con ser Hokage.".into()),
        generos: ["Shounen", "Acción", "Aventura", "Comedia", "Drama"]
            .map(String::from)
            .to_vec(),
        estudio: Some("Pierrot".into()),
        temporada: Some("Otoño 2002".into()),
        relacionados: vec![
            animes::Relacionado {
                titulo: "Naruto Shippuden".into(),
                tipo: Some("TV".into()),
                relacion: "Secuela".into(),
                portada: Some("https://aniteca.example/shippuden.jpg".into()),
            },
            animes::Relacionado {
                titulo: "Naruto Especial".into(),
                tipo: None,
                relacion: "Precuela".into(),
                portada: None,
            },
        ],
        recomendados: vec![animes::Recomendado {
            titulo: "Bleach".into(),
            tipo: None,
            portada: Some("https://aniteca.example/bleach.jpg".into()),
        }],
    }
}

fn formulario<'a>(html: &'a str, accion: &str) -> &'a str {
    let desde = html
        .find(&format!("action=\"{accion}\""))
        .unwrap_or_else(|| panic!("falta el formulario {accion}"));
    html[desde..].split("</form>").next().unwrap()
}

#[tokio::test]
async fn ficha_muestra_generos_y_relacionados() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, _) = app(fuente, false).await;
    animes::guardar_metadatos(&pool, "Naruto", metadatos_completos())
        .await
        .unwrap();
    let (status, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert_eq!(status, StatusCode::OK);
    for texto in [
        "Shounen",
        "Pierrot",
        "Otoño 2002",
        "Secuela",
        "Precuela",
        "Naruto Shippuden",
        "Temporadas y relacionados",
        "Te puede gustar",
        "Bleach",
        "/anime?t=Naruto%20Shippuden",
        "/anime?t=Bleach",
        PORTADA_FICHA,
    ] {
        assert!(html.contains(texto), "{texto}");
    }
    assert!(html.contains("Aventura"));
    assert!(!html.contains("Drama"), "máximo cuatro géneros");
    assert!(html.contains("class=\"recuadro-titulo\">Naruto Especial"));
}

#[tokio::test]
async fn ficha_sin_metadatos_no_muestra_secciones() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, _, cookie, _) = app(fuente, false).await;
    let (status, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("<h1>Naruto</h1>"));
    assert!(html.contains("class=\"heroe\""));
    assert!(!html.contains("Temporadas y relacionados"));
    assert!(!html.contains("Te puede gustar"));
    assert!(!html.contains("<img"));
}

#[tokio::test]
async fn marcar_luego_y_luego_viendo() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(formulario(&html, "/anime/luego").contains("aria-pressed=\"false\""));
    let token = csrf(&html);
    let respuesta = post(
        &app,
        "/anime/luego",
        &cookie,
        &format!("t=Naruto&valor=1&csrf={token}"),
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(respuesta.headers()[header::LOCATION], "/anime?t=Naruto");
    assert!(seguimiento::marca(&pool, id, "Naruto").await.unwrap().luego);
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(formulario(&html, "/anime/luego").contains("aria-pressed=\"true\""));
    assert!(formulario(&html, "/anime/luego").contains("name=\"valor\" value=\"0\""));
    post(
        &app,
        "/anime/viendo",
        &cookie,
        &format!("t=Naruto&valor=1&csrf={token}"),
    )
    .await;
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(formulario(&html, "/anime/luego").contains("aria-pressed=\"false\""));
    assert!(formulario(&html, "/anime/viendo").contains("aria-pressed=\"true\""));
    let marca = seguimiento::marca(&pool, id, "Naruto").await.unwrap();
    assert!(marca.viendo && !marca.luego);
    post(
        &app,
        "/anime/luego",
        &cookie,
        &format!("t=Naruto&valor=0&csrf={token}"),
    )
    .await;
    assert!(!seguimiento::marca(&pool, id, "Naruto").await.unwrap().luego);
    assert_eq!(
        post(&app, "/anime/luego", &cookie, "t=Naruto&valor=1")
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(
            &app,
            "/anime/luego",
            &cookie,
            &format!("t=Naruto&valor=7&csrf={token}")
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn menu_acciones_sin_js() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, _, cookie, _) = app(fuente, false).await;
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    for ep in [1, 2] {
        let fila = html
            .split(&format!("id=\"ep-{ep}\">"))
            .nth(1)
            .unwrap()
            .split("</li>")
            .next()
            .unwrap();
        assert!(fila.contains("<details class=\"menu-acciones\">"), "{ep}");
        assert!(fila.contains(&format!("aria-label=\"Acciones del episodio {ep}\"")));
        assert!(fila.contains(&format!("aria-label=\"Ver episodio {ep}\"")));
        assert!(fila.contains("action=\"/anime/visto\""));
        assert!(fila.contains("action=\"/anime/hasta\""));
        assert!(fila.contains("Marcar visto"));
        assert!(!fila.contains("onclick"));
    }
    let menu = html
        .split("aria-label=\"Más acciones\"")
        .nth(1)
        .unwrap()
        .split("</details>")
        .next()
        .unwrap();
    assert!(!menu.contains("Marcar todo visto"));
    assert!(menu.contains("Desmarcar todo"));
    assert!(!html.contains("Descartar nuevos"));
}

#[tokio::test]
async fn ficha_no_encontrada_redirige_a_buscar() {
    let fuente = Arc::new(FuenteFalsa::new());
    let (app, _, cookie, _) = app(fuente, false).await;
    let respuesta = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/anime?t=Tom%20%26%20%22Jerry%22%20%3C1%2F2%3E")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        respuesta.headers()[header::LOCATION],
        "/buscar?q=Tom%20%26%20%22Jerry%22%20%3C1%2F2%3E"
    );
}

#[tokio::test]
async fn ficha_con_titulo_raro_escapa_y_codifica() {
    let titulo = "Tom & \"Jerry\" <1/2>";
    let fuente = Arc::new(FuenteFalsa::new().con_anime(titulo, 2, "tv"));
    let (app, pool, cookie, _) = app(fuente, false).await;
    let mut datos = metadatos_completos();
    datos.relacionados[0].titulo = titulo.into();
    animes::guardar_metadatos(&pool, titulo, datos)
        .await
        .unwrap();
    let ruta = "/anime?t=Tom%20%26%20%22Jerry%22%20%3C1%2F2%3E";
    let (status, html) = get(&app, ruta, &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!html.contains("<1/2>"));
    assert!(!html.contains("Tom & \"Jerry\""));
    assert!(html.contains("Tom &#38; &#34;Jerry&#34; &#60;1/2&#62;"));
    assert!(html.contains("/ver?t=Tom%20%26%20%22Jerry%22%20%3C1%2F2%3E&#38;ep=2"));
    assert!(html.contains("data-url-base=\"/anime?t=Tom%20%26%20%22Jerry%22%20%3C1%2F2%3E\""));
    assert!(!html.contains(" onclick=") && !html.contains(" onerror="));
}

#[tokio::test]
async fn ficha_marca_visto_actual_y_progreso() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 3, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    animes::asegurar(&pool, "Naruto").await.unwrap();
    progreso::marcar(&pool, id, "Naruto", 1, true)
        .await
        .unwrap();
    progreso::guardar(&pool, id, "Naruto", 2, 30.0, 120.0)
        .await
        .unwrap();
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(html.contains("Continuar EP 2"));
    assert!(html.contains("Te quedaste en 0:30"));
    assert!(html.contains("width: 25%"));
    assert!(html.contains("class=\"episodio visto\" id=\"ep-1\""));
    assert!(html.contains("class=\"episodio actual\" id=\"ep-2\""));
    assert!(html.contains("Visto"));
}

#[tokio::test]
async fn ficha_sin_progreso_ofrece_empezar() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 3, "tv"));
    let (app, _, cookie, _) = app(fuente, false).await;
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(html.contains("Empezar"));
    assert!(html.contains("/ver?t=Naruto&#38;ep=1"));
}

#[tokio::test]
async fn ficha_marca_anime_visto_entero() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    animes::guardar_metadatos(&pool, "Naruto", metadatos_completos())
        .await
        .unwrap();
    let (_, antes) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(formulario(&antes, "/anime/todo").contains("aria-pressed=\"false\""));
    progreso::marcar_todo(&pool, id, "Naruto", 2).await.unwrap();
    let (_, despues) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(formulario(&despues, "/anime/desmarcar-todo").contains("aria-pressed=\"true\""));
}

async fn concluido(pool: &SqlitePool, titulo: &str) {
    sqlx::query("UPDATE animes SET estado = 'Concluido' WHERE titulo = ?")
        .bind(titulo)
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn visto_entero_es_un_boton_que_alterna() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, _) = app(fuente, false).await;
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    concluido(&pool, "Naruto").await;
    let acciones = html.split("ficha-acciones").nth(1).unwrap();
    let boton = formulario(acciones, "/anime/todo");
    assert!(boton.contains("aria-pressed=\"false\""));
    assert!(boton.contains("Visto entero"));
    let token = csrf(&html);
    let response = post(
        &app,
        "/anime/todo",
        &cookie,
        &format!("t=Naruto&csrf={token}"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    let acciones = html.split("ficha-acciones").nth(1).unwrap();
    let boton = formulario(acciones, "/anime/desmarcar-todo");
    assert!(boton.contains("aria-pressed=\"true\""));
    assert!(boton.contains("data-confirmar"));
    assert!(!html.contains("action=\"/anime/todo\""));
}

#[tokio::test]
async fn episodio_visto_lleva_marca() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    let _ = get(&app, "/anime?t=Naruto", &cookie).await;
    progreso::marcar(&pool, id, "Naruto", 1, true)
        .await
        .unwrap();
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    let fila = html
        .split("id=\"ep-1\">")
        .next()
        .unwrap()
        .rsplit("<li ")
        .next()
        .unwrap()
        .to_owned()
        + html
            .split("id=\"ep-1\">")
            .nth(1)
            .unwrap()
            .split("</li>")
            .next()
            .unwrap();
    assert!(fila.contains("class=\"episodio visto"));
    let estado = fila.split("episodio-estado").nth(1).unwrap();
    assert!(estado.split("</span>").next().unwrap().contains("#i-visto"));
}

#[tokio::test]
async fn anime_js_no_salta_al_episodio() {
    let fuente = Arc::new(FuenteFalsa::new());
    let (app, _, cookie, _) = app(fuente, false).await;
    let (estado, js) = get(&app, "/static/anime.js", &cookie).await;
    assert_eq!(estado, StatusCode::OK);
    assert!(!js.contains("continuarEp"));
    assert!(js.contains("dataset.confirmar"));
}

#[tokio::test]
async fn visto_entero_ofrece_ver_de_nuevo() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    let _ = get(&app, "/anime?t=Naruto", &cookie).await;
    concluido(&pool, "Naruto").await;
    progreso::marcar_todo(&pool, id, "Naruto", 2).await.unwrap();
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    let heroe = html.split("heroe-acciones").nth(1).unwrap();
    assert!(heroe.contains("/ver?t=Naruto&#38;ep=1"));
    assert!(heroe.contains("Ver de nuevo"));
    assert!(!html.contains("Al día"));
}

fn ubicacion(response: &axum::response::Response) -> String {
    response.headers()[axum::http::header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned()
}

fn etiqueta_en_ficha<'a>(html: &'a str, nombre: &str) -> &'a str {
    let panel = html
        .split("menu-etiquetas")
        .nth(1)
        .expect("falta el panel de etiquetas")
        .split("</details>")
        .next()
        .unwrap();
    let fin = panel
        .find(&format!(">{nombre}</button>"))
        .unwrap_or_else(|| panic!("falta la etiqueta {nombre}"));
    let inicio = panel[..fin].rfind("<form").unwrap();
    &panel[inicio..fin]
}

#[tokio::test]
async fn ficha_muestra_etiquetas_y_las_alterna() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, id) = app(fuente, false).await;
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(html.contains("<details class=\"menu-acciones menu-etiquetas\">"));
    // «Favoritos» es un botón propio con la estrella, fuera del panel.
    let panel = html.split("menu-etiquetas").nth(1).unwrap();
    let panel = panel.split("</details>").next().unwrap();
    assert!(!panel.contains("Favorito"));
    let acciones = html.split("ficha-acciones").nth(1).unwrap();
    let antes_del_panel = acciones.split("menu-etiquetas").next().unwrap();
    let boton = |html: &str| -> String {
        let fin = html
            .find(">Favorito</button>")
            .expect("falta el botón Favorito");
        let inicio = html[..fin].rfind("<form").unwrap();
        html[inicio..fin].to_owned()
    };
    let favorito = boton(antes_del_panel);
    assert!(favorito.contains("action=\"/etiquetas/poner\""));
    assert!(favorito.contains("aria-pressed=\"false\""));
    assert!(favorito.contains("#i-favorito"));
    let fav_id = etiquetas::listar(&pool, id).await.unwrap()[0].id;
    let token = csrf(&html);
    let response = post(
        &app,
        "/etiquetas/poner",
        &cookie,
        &format!("t=Naruto&id={fav_id}&valor=1&csrf={token}"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert!(ubicacion(&response).starts_with("/anime?t=Naruto"));
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    let favorito = boton(&html);
    assert!(favorito.contains("aria-pressed=\"true\""));
    assert!(favorito.contains("name=\"valor\" value=\"0\""));
    assert_eq!(
        etiquetas::favoritos(&pool, id).await.unwrap()[0].titulo,
        "Naruto"
    );
    // Viendo usa ahora el ojo.
    assert!(formulario(&html, "/anime/viendo").contains("#i-viendo"));
    assert!(html.contains("<symbol id=\"i-favorito\""));
}

#[tokio::test]
async fn crear_etiqueta_desde_la_ficha() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, _, cookie, _) = app(fuente, false).await;
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    let token = csrf(&html);
    let response = post(
        &app,
        "/etiquetas/crear",
        &cookie,
        &format!("t=Naruto&nombre=Shonen&csrf={token}"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert!(ubicacion(&response).starts_with("/anime?t=Naruto"));
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    assert!(etiqueta_en_ficha(&html, "Shonen").contains("aria-pressed=\"true\""));
    for (nombre, aviso, texto) in [
        (
            "shonen",
            "aviso=repetida",
            "Ya tienes una etiqueta con ese nombre",
        ),
        (
            "%20%20",
            "aviso=nombre",
            "El nombre debe tener entre 1 y 40 caracteres",
        ),
    ] {
        let response = post(
            &app,
            "/etiquetas/crear",
            &cookie,
            &format!("t=Naruto&nombre={nombre}&csrf={token}"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        let destino = ubicacion(&response);
        assert!(destino.contains(aviso), "{destino}");
        let (estado, html) = get(&app, &destino, &cookie).await;
        assert_eq!(estado, StatusCode::OK);
        assert!(html.contains(texto), "{nombre}");
    }
}

#[tokio::test]
async fn etiqueta_ajena_da_404_y_exige_csrf() {
    let fuente = Arc::new(FuenteFalsa::new().con_anime("Naruto", 2, "tv"));
    let (app, pool, cookie, _) = app(fuente, false).await;
    let otro = usuarios::crear(&pool, "otro", "clave-segura", false)
        .await
        .unwrap();
    let ajena = etiquetas::listar(&pool, otro).await.unwrap()[0].id;
    let (_, html) = get(&app, "/anime?t=Naruto", &cookie).await;
    let token = csrf(&html);
    let response = post(
        &app,
        "/etiquetas/poner",
        &cookie,
        &format!("t=Naruto&id={ajena}&valor=1&csrf={token}"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(etiquetas::favoritos(&pool, otro).await.unwrap().is_empty());
    for (ruta, cuerpo) in [
        ("/etiquetas/poner", format!("t=Naruto&id={ajena}&valor=1")),
        ("/etiquetas/crear", "t=Naruto&nombre=X".to_owned()),
    ] {
        assert_eq!(
            post(&app, ruta, &cookie, &cuerpo).await.status(),
            StatusCode::FORBIDDEN,
            "{ruta}"
        );
    }
}
