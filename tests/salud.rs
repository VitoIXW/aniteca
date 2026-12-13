use std::sync::Arc;

use aniteca::{
    comprobador::Comprobador,
    config::Config,
    fuente::{
        anies::{AniEs, Limites},
        cache::ConCache,
    },
    metadatos,
    web::{Estado, router},
};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use tower::ServiceExt;

#[tokio::test]
async fn salud_responde_ok() {
    let config = Config::desde(|_| None).unwrap();
    let anies = AniEs::new(config.anies.clone(), Limites::from(&config));
    let estado = Estado {
        config: Arc::new(config),
        pool: aniteca::db::en_memoria().await,
        intentos: Arc::new(aniteca::web::Intentos::default()),
        fuente: Arc::new(ConCache::new(
            Arc::new(anies.clone()),
            Arc::new(anies.automatica()),
        )),
        cliente: metadatos::cliente(),
        portadas: Arc::new(aniteca::metadatos::CachePortadas::default()),
        comprobador: Comprobador::new(),
    };
    let respuesta = router(estado)
        .oneshot(
            Request::builder()
                .uri("/salud")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(respuesta.status(), StatusCode::OK);
    assert_eq!(
        respuesta.into_body().collect().await.unwrap().to_bytes(),
        "ok"
    );
}
