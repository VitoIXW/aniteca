use aniteca::{
    comprobador::Comprobador,
    config::Config,
    db,
    fuente::{
        anies::{AniEs, Limites},
        cache::ConCache,
    },
    metadatos,
    web::{Estado, Intentos, router},
};
use axum::{
    Router,
    body::Body,
    http::{Request, header},
};
use http_body_util::BodyExt;
use sqlx::SqlitePool;
use std::sync::Arc;
use tower::ServiceExt;

pub async fn app() -> (Router, SqlitePool) {
    let pool = db::en_memoria().await;
    let config =
        Config::desde(|nombre| (nombre == "ANITECA_METADATOS").then(|| "false".into())).unwrap();
    let anies = AniEs::new(config.anies.clone(), Limites::from(&config));
    let estado = Estado {
        config: Arc::new(config),
        pool: pool.clone(),
        intentos: Arc::new(Intentos::default()),
        fuente: Arc::new(ConCache::new(
            Arc::new(anies.clone()),
            Arc::new(anies.automatica()),
        )),
        cliente: metadatos::cliente(),
        portadas: Arc::new(aniteca::metadatos::CachePortadas::default()),
        comprobador: Comprobador::new(),
    };
    (router(estado), pool)
}

pub async fn entrar(app: &Router, nombre: &str, contrasena: &str) -> String {
    let cuerpo = format!("nombre={nombre}&contrasena={contrasena}");
    let respuesta = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/entrar")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(cuerpo))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(respuesta.status(), 303);
    respuesta.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

pub fn csrf_de(html: &str) -> String {
    let marcador = "name=\"csrf\" value=\"";
    html.split(marcador)
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned()
}

pub async fn html(
    app: &Router,
    ruta: &str,
    cookie: Option<&str>,
) -> (axum::http::StatusCode, String) {
    let mut peticion = Request::builder().uri(ruta);
    if let Some(cookie) = cookie {
        peticion = peticion.header(header::COOKIE, cookie);
    }
    let respuesta = app
        .clone()
        .oneshot(peticion.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let estado = respuesta.status();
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
    (estado, cuerpo)
}
