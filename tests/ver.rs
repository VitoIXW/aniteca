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
