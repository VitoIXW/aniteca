use std::sync::Arc;

use aniteca::{
    config::Config,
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
    let estado = Estado {
        config: Arc::new(Config::desde(|_| None).unwrap()),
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
