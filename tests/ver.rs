use std::sync::Arc;

use aniteca::{
    comprobador::Comprobador,
    config::Config,
    db,
    fuente::{FuenteError, cache::ConCache, falsa::FuenteFalsa},
    modelo::{animes, progreso, sesiones, usuarios},
    web::{Estado, Intentos, router},
};
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use sqlx::SqlitePool;
use tower::ServiceExt;

async fn app(fuente: Arc<FuenteFalsa>) -> (Router, SqlitePool, String, String, i64) {
    let pool = db::en_memoria().await;
    let id = usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let (token, csrf) = sesiones::crear(&pool, id).await.unwrap();
    animes::actualizar_total(&pool, "Naruto", 220, Some("tv"))
        .await
        .unwrap();
    let estado = Estado {
        config: Arc::new(
            Config::desde(|nombre| (nombre == "ANITECA_METADATOS").then(|| "false".into()))
                .unwrap(),
        ),
        pool: pool.clone(),
        intentos: Arc::new(Intentos::default()),
        fuente: Arc::new(ConCache::new(fuente.clone(), fuente)),
        cliente: aniteca::metadatos::cliente(),
        portadas: Arc::new(aniteca::metadatos::CachePortadas::default()),
        comprobador: Comprobador::new(),
    };
    (
        router(estado),
        pool,
        format!("aniteca_sesion={token}"),
        csrf,
        id,
    )
}

async fn pedir(
    app: &Router,
    method: &str,
    ruta: &str,
    cookie: Option<&str>,
    cuerpo: &str,
    csrf: Option<&str>,
) -> (StatusCode, String, String) {
    let mut peticion = Request::builder()
        .method(method)
        .uri(ruta)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        peticion = peticion.header(header::COOKIE, cookie);
    }
    if let Some(csrf) = csrf {
        peticion = peticion.header("X-CSRF-Token", csrf);
    }
    let respuesta = app
        .clone()
        .oneshot(peticion.body(Body::from(cuerpo.to_owned())).unwrap())
        .await
        .unwrap();
    let estado = respuesta.status();
    let tipo = respuesta
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let cuerpo = String::from_utf8(
        respuesta
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    (estado, tipo, cuerpo)
}

#[tokio::test]
async fn ver_reanuda_o_empieza_de_cero_si_visto() {
    let (app, pool, cookie, _, id) = app(Arc::new(FuenteFalsa::new())).await;
    progreso::guardar(&pool, id, "Naruto", 5, 300.0, 1440.0)
        .await
        .unwrap();
    let (estado, _, html) = pedir(&app, "GET", "/ver?t=Naruto&ep=5", Some(&cookie), "", None).await;
    assert_eq!(estado, StatusCode::OK);
    assert!(html.contains("data-inicio=\"300\""));
    assert!(html.contains("data-total=\"220\""));
    assert!(html.contains("playsinline controls"));
    assert!(html.contains("Episodio 5"));
    progreso::marcar(&pool, id, "Naruto", 5, true)
        .await
        .unwrap();
    let (_, _, html) = pedir(&app, "GET", "/ver?t=Naruto&ep=5", Some(&cookie), "", None).await;
    assert!(html.contains("data-inicio=\"0\""));
}

#[tokio::test]
async fn api_video_usa_cache_y_renueva_una_url() {
    let fuente =
        Arc::new(FuenteFalsa::new().con_video("Naruto", 5, "https://aniteca.example/video.mp4"));
    let (app, _, cookie, _, _) = app(fuente.clone()).await;
    for _ in 0..2 {
        let (estado, tipo, cuerpo) = pedir(
            &app,
            "GET",
            "/api/video?t=Naruto&ep=5",
            Some(&cookie),
            "",
            None,
        )
        .await;
        assert_eq!(estado, StatusCode::OK);
        assert!(tipo.starts_with("application/json"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&cuerpo).unwrap(),
            serde_json::json!({"url":"https://aniteca.example/video.mp4","tipo":"mp4"})
        );
    }
    assert_eq!(fuente.llamadas_video(), 1);
    assert_eq!(
        pedir(
            &app,
            "GET",
            "/api/video?t=Naruto&ep=5&nuevo=1",
            Some(&cookie),
            "",
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(fuente.llamadas_video(), 2);
}

#[tokio::test]
async fn api_video_rechaza_rango_y_devuelve_fallo_de_fuente() {
    let fuente =
        Arc::new(FuenteFalsa::new().fallar_con(FuenteError::Fallo("fallo ficticio".into())));
    let (app, _, cookie, _, _) = app(fuente.clone()).await;
    let (estado, tipo, cuerpo) = pedir(
        &app,
        "GET",
        "/api/video?t=Naruto&ep=999",
        Some(&cookie),
        "",
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::NOT_FOUND);
    assert!(tipo.starts_with("application/json"));
    assert!(serde_json::from_str::<serde_json::Value>(&cuerpo).unwrap()["error"].is_string());
    assert_eq!(fuente.llamadas_video(), 0);
    let (estado, tipo, cuerpo) = pedir(
        &app,
        "GET",
        "/api/video?t=Naruto&ep=5",
        Some(&cookie),
        "",
        None,
    )
    .await;
    assert_eq!(estado, StatusCode::BAD_GATEWAY);
    assert!(tipo.starts_with("application/json"));
    assert!(serde_json::from_str::<serde_json::Value>(&cuerpo).unwrap()["error"].is_string());
}

#[tokio::test]
async fn ver_muestra_error_html_con_navegacion_si_falla_la_fuente() {
    let fuente =
        Arc::new(FuenteFalsa::new().fallar_con(FuenteError::Fallo("fallo ficticio".into())));
    let (app, pool, cookie, _, _) = app(fuente).await;
    sqlx::query("UPDATE animes SET comprobado = NULL WHERE titulo = 'Naruto'")
        .execute(&pool)
        .await
        .unwrap();
    let (estado, tipo, cuerpo) =
        pedir(&app, "GET", "/ver?t=Naruto&ep=5", Some(&cookie), "", None).await;
    assert_eq!(estado, StatusCode::BAD_GATEWAY);
    assert!(tipo.starts_with("text/html"));
    assert!(cuerpo.contains("No se pudo obtener el anime"));
    assert!(cuerpo.contains("class=\"pestanas\""));
    assert!(cuerpo.contains("href=\"/buscar\""));
}

#[tokio::test]
async fn progreso_guarda_y_exige_sesion_y_csrf() {
    let (app, pool, cookie, csrf, id) = app(Arc::new(FuenteFalsa::new())).await;
    let cuerpo =
        serde_json::json!({"titulo":"Naruto","episodio":5,"segundo":1300.0,"duracion":1440.0})
            .to_string();
    assert_eq!(
        pedir(&app, "POST", "/api/progreso", Some(&cookie), &cuerpo, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (estado, tipo, cuerpo_error) =
        pedir(&app, "POST", "/api/progreso", None, &cuerpo, None).await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);
    assert!(tipo.starts_with("application/json"));
    assert!(serde_json::from_str::<serde_json::Value>(&cuerpo_error).unwrap()["error"].is_string());
    assert_eq!(
        pedir(
            &app,
            "POST",
            "/api/progreso",
            Some(&cookie),
            &cuerpo,
            Some(&csrf)
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert!(progreso::estados(&pool, id, "Naruto").await.unwrap()[&5].visto);
    let cuerpo = serde_json::json!({"titulo":"Naruto","episodio":6,"segundo":120.0,"duracion":1440.0,"csrf":csrf}).to_string();
    assert_eq!(
        pedir(&app, "POST", "/api/progreso", Some(&cookie), &cuerpo, None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn progreso_rechaza_datos_invalidos_y_cuerpo_grande() {
    let (app, pool, cookie, csrf, id) = app(Arc::new(FuenteFalsa::new())).await;
    for (ep, segundo, duracion) in [
        (0, 1.0, 10.0),
        (221, 1.0, 10.0),
        (1, -1.0, 10.0),
        (1, 0.0, 0.0),
        (1, 16.0, 10.0),
    ] {
        let cuerpo = serde_json::json!({"titulo":"Naruto","episodio":ep,"segundo":segundo,"duracion":duracion,"csrf":csrf}).to_string();
        let (estado, tipo, _) =
            pedir(&app, "POST", "/api/progreso", Some(&cookie), &cuerpo, None).await;
        assert_eq!(estado, StatusCode::BAD_REQUEST);
        assert!(tipo.starts_with("application/json"));
    }
    let cuerpo = serde_json::json!({"titulo":"Naruto","episodio":1,"segundo":1.0,"duracion":10.0,"csrf":csrf,"extra":"x".repeat(5000)}).to_string();
    assert_eq!(
        pedir(&app, "POST", "/api/progreso", Some(&cookie), &cuerpo, None)
            .await
            .0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert!(
        progreso::estados(&pool, id, "Naruto")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn estaticos_del_reproductor_tienen_tipo_correcto() {
    let (app, _, _, _, _) = app(Arc::new(FuenteFalsa::new())).await;
    for (ruta, tipo) in [
        ("/static/hls.min.js", "text/javascript"),
        ("/static/player.js", "text/javascript"),
        ("/static/LICENSE-hls.js.txt", "text/plain"),
    ] {
        let (estado, recibido, _) = pedir(&app, "GET", ruta, None, "", None).await;
        assert_eq!(estado, StatusCode::OK, "{ruta}");
        assert!(recibido.starts_with(tipo), "{ruta}: {recibido}");
    }
}

fn plano(html: &str) -> String {
    html.replace("&#38;", "&").replace("&amp;", "&")
}

#[tokio::test]
async fn ver_tiene_capa_de_carga() {
    let (app, _, cookie, _, _) = app(Arc::new(FuenteFalsa::new())).await;
    let (_, _, html) = pedir(&app, "GET", "/ver?t=Naruto&ep=5", Some(&cookie), "", None).await;
    assert!(html.contains("class=\"cargando-video\""));
    assert!(html.contains("Cargando episodio 5"));
    assert!(html.contains("id=\"velocidad\""));
    assert!(!html.contains("poster="));
}

#[tokio::test]
async fn ver_usa_la_portada_si_hay() {
    let (app, pool, cookie, _, _) = app(Arc::new(FuenteFalsa::new())).await;
    sqlx::query(
        "UPDATE animes SET portada = 'https://aniteca.example/p.jpg' WHERE titulo = 'Naruto'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (_, _, html) = pedir(&app, "GET", "/ver?t=Naruto&ep=5", Some(&cookie), "", None).await;
    assert!(html.contains("poster=\"https://aniteca.example/p.jpg\""));
    assert!(html.contains("cargando-fondo"));
}

#[tokio::test]
async fn ver_siguiente_automatico() {
    let (app, _, cookie, _, _) = app(Arc::new(FuenteFalsa::new())).await;
    let (_, _, html) = pedir(&app, "GET", "/ver?t=Naruto&ep=3", Some(&cookie), "", None).await;
    assert!(plano(&html).contains("data-siguiente=\"/ver?t=Naruto&ep=4\""));
    assert!(html.contains("class=\"siguiente\""));
    assert!(html.contains("<small>EP</small> 4"));
}

#[tokio::test]
async fn ver_titulo_raro_escapado_y_codificado() {
    let (app, pool, cookie, _, _) = app(Arc::new(FuenteFalsa::new())).await;
    animes::actualizar_total(&pool, "A&B \"x\"", 12, Some("tv"))
        .await
        .unwrap();
    let (_, _, html) = pedir(
        &app,
        "GET",
        "/ver?t=A%26B%20%22x%22&ep=3",
        Some(&cookie),
        "",
        None,
    )
    .await;
    assert!(
        html.contains("data-titulo=\"A&amp;B &quot;x&quot;\"")
            || html.contains("data-titulo=\"A&#38;B &#34;x&#34;\"")
    );
    assert!(html.contains("ep=4"));
    assert!(!plano(&html).contains("t=A&B"));
}

#[tokio::test]
async fn ver_ultimo_episodio_sin_siguiente() {
    let (app, pool, cookie, _, _) = app(Arc::new(FuenteFalsa::new())).await;
    animes::actualizar_total(&pool, "Corto", 12, Some("tv"))
        .await
        .unwrap();
    animes::actualizar_total(&pool, "Unico", 1, Some("pelicula"))
        .await
        .unwrap();
    let (_, _, html) = pedir(&app, "GET", "/ver?t=Corto&ep=12", Some(&cookie), "", None).await;
    assert!(!html.contains("data-siguiente"));
    assert!(!html.contains("class=\"siguiente\""));
    assert!(html.contains("ep=11"));
    let (_, _, html) = pedir(&app, "GET", "/ver?t=Unico&ep=1", Some(&cookie), "", None).await;
    assert!(!html.contains("data-siguiente"));
    assert!(!html.contains("Anterior"));
    assert!(!html.contains("Siguiente"));
}

#[tokio::test]
async fn ver_lista_cercanos() {
    let (app, pool, cookie, _, id) = app(Arc::new(FuenteFalsa::new())).await;
    animes::actualizar_total(&pool, "Corto", 12, Some("tv"))
        .await
        .unwrap();
    progreso::marcar(&pool, id, "Corto", 2, true).await.unwrap();
    let (_, _, html) = pedir(&app, "GET", "/ver?t=Corto&ep=1", Some(&cookie), "", None).await;
    let html = plano(&html);
    for ep in 1..=12 {
        assert!(
            html.contains(&format!("href=\"/ver?t=Corto&ep={ep}\"")),
            "ep {ep}"
        );
    }
    assert!(html.contains("aria-current=\"page\""));
    assert!(html.contains("class=\"chip visto\" href=\"/ver?t=Corto&ep=2\""));
    assert!(html.contains("class=\"chip\" href=\"/ver?t=Corto&ep=3\""));
    assert!(html.contains("href=\"/anime?t=Corto&p=1#ep-1\""));
    assert!(html.contains("Todos los episodios"));

    animes::actualizar_total(&pool, "Largo", 100, Some("tv"))
        .await
        .unwrap();
    let (_, _, html) = pedir(&app, "GET", "/ver?t=Largo&ep=50", Some(&cookie), "", None).await;
    let html = plano(&html);
    for ep in [30, 50, 90] {
        assert!(
            html.contains(&format!("href=\"/ver?t=Largo&ep={ep}\"")),
            "ep {ep}"
        );
    }
    for ep in [29, 91] {
        assert!(
            !html.contains(&format!("href=\"/ver?t=Largo&ep={ep}\"")),
            "ep {ep}"
        );
    }
}

#[tokio::test]
async fn ver_retoma_la_segunda_vista() {
    let (app, pool, cookie, _, id) = app(Arc::new(FuenteFalsa::new())).await;
    progreso::marcar_todo(&pool, id, "Naruto", 220)
        .await
        .unwrap();
    progreso::guardar(&pool, id, "Naruto", 5, 300.0, 1440.0)
        .await
        .unwrap();
    let (_, _, html) = pedir(&app, "GET", "/ver?t=Naruto&ep=5", Some(&cookie), "", None).await;
    assert!(html.contains("data-inicio=\"300\""));
}
