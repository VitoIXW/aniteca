mod comun;

use aniteca::{
    db,
    modelo::{sesiones, usuarios},
};
use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use tower::ServiceExt;

async fn post(
    app: &axum::Router,
    ruta: &str,
    cuerpo: &str,
    cookie: Option<&str>,
) -> axum::response::Response {
    let mut peticion = Request::builder()
        .method("POST")
        .uri(ruta)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie {
        peticion = peticion.header(header::COOKIE, cookie);
    }
    app.clone()
        .oneshot(peticion.body(Body::from(cuerpo.to_owned())).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn primer_arranque_crea_admin_y_cierra_configuracion() {
    let (app, pool) = comun::app().await;
    let respuesta = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        respuesta.headers()[header::LOCATION],
        "/configuracion-inicial"
    );
    let respuesta = post(
        &app,
        "/configuracion-inicial",
        "nombre=admin&contrasena=clave-segura&repetir=clave-segura",
        None,
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(respuesta.headers()[header::LOCATION], "/");
    assert!(
        respuesta.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("HttpOnly")
    );
    assert!(
        respuesta.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("SameSite=Lax")
    );
    assert!(
        usuarios::verificar(&pool, "admin", "clave-segura")
            .await
            .unwrap()
            .unwrap()
            .es_admin
    );
    let respuesta = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/configuracion-inicial")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(respuesta.headers()[header::LOCATION], "/entrar");
    assert_eq!(
        post(
            &app,
            "/configuracion-inicial",
            "nombre=ana&contrasena=clave-segura&repetir=clave-segura",
            None
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn entrar_errores_y_limite_de_intentos() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "ana", "clave-segura").await;
    let (estado, cuerpo) = comun::html(&app, "/", Some(&cookie)).await;
    assert_eq!(estado, StatusCode::OK);
    assert!(cuerpo.contains("ana"));
    for _ in 0..5 {
        let respuesta = post(&app, "/entrar", "nombre=ana&contrasena=incorrecta", None).await;
        assert_eq!(respuesta.status(), StatusCode::OK);
        assert!(respuesta.headers().get(header::SET_COOKIE).is_none());
        let cuerpo = respuesta.into_body().collect().await.unwrap().to_bytes();
        assert!(String::from_utf8_lossy(&cuerpo).contains("Usuario o contraseña incorrectos"));
    }
    assert_eq!(
        post(&app, "/entrar", "nombre=ana&contrasena=incorrecta", None)
            .await
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn entrar_rechaza_nombre_largo_sin_crear_intento() {
    use aniteca::{
        config::Config,
        fuente::{cache::ConCache, falsa::FuenteFalsa},
        web::{Estado, Intentos, router},
    };
    use std::sync::Arc;
    let pool = db::en_memoria().await;
    let intentos = Arc::new(Intentos::default());
    let fuente = Arc::new(FuenteFalsa::new());
    let app = router(Estado {
        config: Arc::new(Config::desde(|_| None).unwrap()),
        pool,
        intentos: intentos.clone(),
        fuente: Arc::new(ConCache::new(fuente.clone(), fuente)),
        cliente: aniteca::metadatos::cliente(),
        portadas: Arc::new(aniteca::metadatos::CachePortadas::default()),
        comprobador: aniteca::comprobador::Comprobador::new(),
    });
    let respuesta = post(
        &app,
        "/entrar",
        "nombre=abcdefghijklmnopqrstuvwxyzabcdefg&contrasena=clave-segura",
        None,
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::OK);
    let cuerpo = respuesta.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&cuerpo).contains("Usuario o contraseña incorrectos"));
    assert_eq!(intentos.cantidad(), 0);
}

#[tokio::test]
async fn salir_exige_csrf_y_revoca_cookie() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    usuarios::crear(&pool, "luis", "clave-segura", false)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "ana", "clave-segura").await;
    let otra = comun::entrar(&app, "luis", "clave-segura").await;
    let (_, html) = comun::html(&app, "/cuenta", Some(&cookie)).await;
    let csrf = comun::csrf_de(&html);
    let (_, otro_html) = comun::html(&app, "/cuenta", Some(&otra)).await;
    let otro_csrf = comun::csrf_de(&otro_html);
    assert_eq!(
        post(&app, "/salir", "", Some(&cookie)).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(&app, "/salir", &format!("csrf={otro_csrf}"), Some(&cookie))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(&app, "/salir", &format!("csrf={csrf}"), Some(&cookie))
            .await
            .status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        comun::html(&app, "/", Some(&cookie)).await.0,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn sesion_guarda_hash_y_caduca() {
    let pool = db::en_memoria().await;
    let id = usuarios::crear(&pool, "admin", "clave-segura", true)
        .await
        .unwrap();
    let (token, csrf) = sesiones::crear(&pool, id).await.unwrap();
    assert_eq!(
        sesiones::buscar(&pool, &token).await.unwrap().unwrap().1,
        csrf
    );
    let guardado: String = sqlx::query_scalar("SELECT token_hash FROM sesiones")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_ne!(guardado, token);
    assert_eq!(token.len(), 43);
    assert!(
        token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    );
    let restante: i64 = sqlx::query_scalar("SELECT caduca - unixepoch() FROM sesiones")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!((7_776_000 - 2..=7_776_000).contains(&restante));
    sqlx::query("UPDATE sesiones SET caduca = unixepoch() - 1")
        .execute(&pool)
        .await
        .unwrap();
    assert!(sesiones::buscar(&pool, &token).await.unwrap().is_none());
    sesiones::borrar(&pool, &token).await.unwrap();
}

#[tokio::test]
async fn crear_sesion_purga_las_caducadas() {
    let pool = db::en_memoria().await;
    let id = usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let (caducada, _) = sesiones::crear(&pool, id).await.unwrap();
    sqlx::query("UPDATE sesiones SET caduca = unixepoch() - 1")
        .execute(&pool)
        .await
        .unwrap();
    let (vigente, _) = sesiones::crear(&pool, id).await.unwrap();
    assert!(sesiones::buscar(&pool, &caducada).await.unwrap().is_none());
    assert!(sesiones::buscar(&pool, &vigente).await.unwrap().is_some());
    let cuenta: i64 = sqlx::query_scalar("SELECT count(*) FROM sesiones")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(cuenta, 1);
}

#[tokio::test]
async fn solo_un_admin_en_solicitudes_simultaneas() {
    let (app, pool) = comun::app().await;
    let primera = post(
        &app,
        "/configuracion-inicial",
        "nombre=ana&contrasena=clave-segura&repetir=clave-segura",
        None,
    );
    let segunda = post(
        &app,
        "/configuracion-inicial",
        "nombre=luis&contrasena=clave-segura&repetir=clave-segura",
        None,
    );
    let (primera, segunda) = tokio::join!(primera, segunda);
    let estados = [primera.status(), segunda.status()];
    assert!(estados.contains(&StatusCode::SEE_OTHER));
    assert!(estados.contains(&StatusCode::FORBIDDEN));
    let cuenta: i64 = sqlx::query_scalar("SELECT count(*) FROM usuarios")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(cuenta, 1);
}

#[tokio::test]
async fn extractores_protegen_api_y_admin() {
    use aniteca::{
        config::Config,
        web::{
            Estado, Intentos,
            auth::{Admin, Sesion},
        },
    };
    use axum::{Router, routing::get};
    use std::sync::Arc;
    let pool = db::en_memoria().await;
    let id = usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let (token, _) = sesiones::crear(&pool, id).await.unwrap();
    let estado = Estado {
        config: Arc::new(Config::desde(|_| None).unwrap()),
        pool,
        intentos: Arc::new(Intentos::default()),
        fuente: Arc::new(aniteca::fuente::cache::ConCache::new(
            Arc::new(aniteca::fuente::falsa::FuenteFalsa::new()),
            Arc::new(aniteca::fuente::falsa::FuenteFalsa::new()),
        )),
        cliente: aniteca::metadatos::cliente(),
        portadas: Arc::new(aniteca::metadatos::CachePortadas::default()),
        comprobador: aniteca::comprobador::Comprobador::new(),
    };
    let app = Router::new()
        .route("/api/prueba", get(|_: Sesion| async { "ok" }))
        .route("/admin", get(|Admin(_): Admin| async { "ok" }))
        .with_state(estado);
    let respuesta = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/prueba")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(respuesta.status(), StatusCode::UNAUTHORIZED);
    let respuesta = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/admin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    let respuesta = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/admin")
                .header(header::COOKIE, format!("aniteca_sesion={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(respuesta.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn cookie_segura_segun_configuracion() {
    use aniteca::{
        config::Config,
        web::{Estado, Intentos, router},
    };
    use std::sync::Arc;
    let pool = db::en_memoria().await;
    usuarios::crear(&pool, "admin", "clave-segura", true)
        .await
        .unwrap();
    let estado = Estado {
        config: Arc::new(
            Config::desde(|clave| (clave == "ANITECA_COOKIE_SEGURA").then(|| "true".to_owned()))
                .unwrap(),
        ),
        pool,
        intentos: Arc::new(Intentos::default()),
        fuente: Arc::new(aniteca::fuente::cache::ConCache::new(
            Arc::new(aniteca::fuente::falsa::FuenteFalsa::new()),
            Arc::new(aniteca::fuente::falsa::FuenteFalsa::new()),
        )),
        cliente: aniteca::metadatos::cliente(),
        portadas: Arc::new(aniteca::metadatos::CachePortadas::default()),
        comprobador: aniteca::comprobador::Comprobador::new(),
    };
    let respuesta = post(
        &router(estado),
        "/entrar",
        "nombre=admin&contrasena=clave-segura",
        None,
    )
    .await;
    let cookie = respuesta.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("; Secure"));
    assert!(cookie.contains("Max-Age=7776000"));
    assert!(cookie.contains("Path=/"));
}

#[tokio::test]
async fn error_escapa_texto_html() {
    use aniteca::web::error::AppError;
    use axum::response::IntoResponse;
    let respuesta = AppError(StatusCode::BAD_REQUEST, "<script>alert(1)</script>").into_response();
    let cuerpo = respuesta.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(cuerpo.to_vec()).unwrap();
    assert!(
        html.contains("&#60;script&#62;alert(1)&#60;/script&#62;"),
        "{html}"
    );
    assert!(!html.contains("<script>"));
}

#[tokio::test]
async fn intentos_paralelos_no_superan_cinco_verificaciones() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let (a, b, c, d, e, f) = tokio::join!(
        post(&app, "/entrar", "nombre=ana&contrasena=incorrecta", None),
        post(&app, "/entrar", "nombre=ana&contrasena=incorrecta", None),
        post(&app, "/entrar", "nombre=ana&contrasena=incorrecta", None),
        post(&app, "/entrar", "nombre=ana&contrasena=incorrecta", None),
        post(&app, "/entrar", "nombre=ana&contrasena=incorrecta", None),
        post(&app, "/entrar", "nombre=ana&contrasena=incorrecta", None),
    );
    let estados = [
        a.status(),
        b.status(),
        c.status(),
        d.status(),
        e.status(),
        f.status(),
    ];
    assert_eq!(
        estados
            .iter()
            .filter(|&&estado| estado == StatusCode::OK)
            .count(),
        5
    );
    assert_eq!(
        estados
            .iter()
            .filter(|&&estado| estado == StatusCode::TOO_MANY_REQUESTS)
            .count(),
        1
    );
}
