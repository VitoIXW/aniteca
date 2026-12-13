#[allow(dead_code)]
mod comun;

use aniteca::modelo::{animes, nuevos, progreso, seguimiento, sesiones, usuarios};
use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use tower::ServiceExt;

async fn usuario(pool: &sqlx::SqlitePool, nombre: &str) -> (i64, String) {
    let id = usuarios::crear(pool, nombre, "clave-segura", false)
        .await
        .unwrap();
    let (token, _) = sesiones::crear(pool, id).await.unwrap();
    (id, format!("aniteca_sesion={token}"))
}

async fn anime(pool: &sqlx::SqlitePool, titulo: &str, total: u32) {
    animes::actualizar_total(pool, titulo, total, Some("tv"))
        .await
        .unwrap();
}

fn seccion<'a>(html: &'a str, titulo: &str, siguiente: &str) -> &'a str {
    let inicio = html.find(titulo).unwrap();
    let resto = &html[inicio..];
    &resto[..resto.find(siguiente).unwrap_or(resto.len())]
}

#[tokio::test]
async fn inicio_muestra_nuevos_continuacion_y_estrenos_solo_del_usuario() {
    let (app, pool) = comun::app().await;
    let (ana, cookie) = usuario(&pool, "ana").await;
    let (_, otra_cookie) = usuario(&pool, "luis").await;
    for (titulo, total) in [("One Piece", 1155), ("Naruto", 2), ("Kaiju Futuro", 0)] {
        anime(&pool, titulo, total).await;
        seguimiento::marcar_viendo(&pool, ana, titulo, true)
            .await
            .unwrap();
    }
    seguimiento::marcar_esperando(&pool, ana, "Kaiju Futuro", true)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "One Piece", 1050, 902.0, 1440.0)
        .await
        .unwrap();
    progreso::marcar_todo(&pool, ana, "Naruto", 2)
        .await
        .unwrap();
    nuevos::registrar(&pool, "One Piece", 1154, 1155)
        .await
        .unwrap();
    animes::guardar_metadatos(
        &pool,
        "One Piece",
        animes::Metadatos {
            estado: None,
            portada: Some("https://aniteca.example/one.jpg".into()),
            sinopsis: None,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let (status, html) = comun::html(&app, "/", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    let nuevos = seccion(&html, "Episodios nuevos", "Continuar viendo");
    assert!(nuevos.contains("One Piece"));
    assert!(nuevos.contains("2 episodios nuevos"));
    assert!(nuevos.contains("/anime?t=One%20Piece#ep-1154"));
    assert!(nuevos.contains("https://aniteca.example/one.jpg"));
    let continuar = seccion(&html, "Continuar viendo", "Estrenos esperados");
    assert!(continuar.contains("One Piece"));
    assert!(continuar.contains("ep. 1050 · 15:02"));
    assert!(continuar.contains("/ver?t=One%20Piece&#38;ep=1050"));
    assert!(!continuar.contains("Naruto"));
    assert!(
        seccion(&html, "Estrenos esperados", "</main>")
            .contains("href=\"/anime?t=Kaiju%20Futuro\"")
    );

    let (_, html) = comun::html(&app, "/", Some(&otra_cookie)).await;
    assert!(!html.contains("One Piece"));
    assert!(!html.contains("Naruto"));
    assert!(!html.contains("Kaiju Futuro"));
    assert!(html.contains("/buscar"));
    assert!(html.contains("name=\"q\""));
}

#[tokio::test]
async fn continuar_se_ordena_por_ultima_actividad() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    for titulo in ["Uno", "Dos"] {
        anime(&pool, titulo, 3).await;
        seguimiento::marcar_viendo(&pool, id, titulo, true)
            .await
            .unwrap();
    }
    progreso::guardar(&pool, id, "Uno", 1, 25.0, 100.0)
        .await
        .unwrap();
    progreso::guardar(&pool, id, "Dos", 1, 30.0, 100.0)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE progreso SET actualizado = actualizado + 1 WHERE usuario_id = ? AND titulo = 'Dos'",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    let continuar = seccion(&html, "Continuar viendo", "Estrenos esperados");
    assert!(continuar.find("Dos").unwrap() < continuar.find("Uno").unwrap());
}

#[tokio::test]
async fn descartar_desde_inicio_vuelve_a_inicio_y_quita_novedades() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    anime(&pool, "One Piece", 2).await;
    seguimiento::marcar_viendo(&pool, id, "One Piece", true)
        .await
        .unwrap();
    nuevos::registrar(&pool, "One Piece", 2, 2).await.unwrap();
    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    assert!(html.contains("Episodios nuevos"));
    assert!(seccion(&html, "Episodios nuevos", "Continuar viendo").contains("1 episodio nuevo"));
    let csrf = comun::csrf_de(&html);
    let respuesta = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/anime/descartar-nuevos")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "t=One%20Piece&csrf={csrf}&retorno=inicio"
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(respuesta.headers()[header::LOCATION], "/");
    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    assert!(!html.contains("Episodios nuevos"));

    nuevos::registrar(&pool, "One Piece", 2, 2).await.unwrap();
    let respuesta = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/anime/descartar-nuevos")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "t=One%20Piece&csrf={csrf}&retorno=https%3A%2F%2Faniteca.example"
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        respuesta.headers()[header::LOCATION],
        "/anime?t=One%20Piece"
    );
}
