#[allow(dead_code)]
mod comun;

use aniteca::modelo::{animes, nuevos, seguimiento, sesiones, usuarios};
use axum::http::StatusCode;

async fn usuario(pool: &sqlx::SqlitePool, nombre: &str) -> (i64, String) {
    let id = usuarios::crear(pool, nombre, "clave-segura", false)
        .await
        .unwrap();
    let (token, _) = sesiones::crear(pool, id).await.unwrap();
    (id, format!("aniteca_sesion={token}"))
}

async fn preparar(pool: &sqlx::SqlitePool, id: i64) {
    for titulo in ["Serie viendo", "Serie espera", "Serie luego"] {
        animes::actualizar_total(pool, titulo, 12, Some("tv"))
            .await
            .unwrap();
    }
    seguimiento::marcar_viendo(pool, id, "Serie viendo", true)
        .await
        .unwrap();
    seguimiento::marcar_esperando(pool, id, "Serie espera", true)
        .await
        .unwrap();
    seguimiento::marcar_luego(pool, id, "Serie luego", true)
        .await
        .unwrap();
    nuevos::registrar(pool, "Serie viendo", 4, 5).await.unwrap();
}

fn tiene(html: &str, titulo: &str) -> bool {
    html.contains(&format!("<span class=\"cartel-titulo\">{titulo}</span>"))
}

#[tokio::test]
async fn todo_no_repite_un_titulo_en_dos_listas() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    preparar(&pool, id).await;
    // Estado incoherente a propósito: el mismo título en Viendo y en Para ver luego.
    sqlx::query(
        "INSERT INTO para_ver_luego (usuario_id, titulo, desde) VALUES (?, 'Serie viendo', 0)",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    let (_, todo) = comun::html(&app, "/lista", Some(&cookie)).await;
    assert_eq!(todo.matches("/anime?t=Serie%20viendo").count(), 1);
}

#[tokio::test]
async fn lista_filtra() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    preparar(&pool, id).await;
    let (estado, todo) = comun::html(&app, "/lista", Some(&cookie)).await;
    assert_eq!(estado, StatusCode::OK);
    assert!(todo.contains("<h1>Mi lista</h1>"));
    assert!(todo.contains("class=\"rejilla\""));
    for titulo in ["Serie viendo", "Serie espera", "Serie luego"] {
        assert_eq!(
            todo.matches(&format!("/anime?t={}", titulo.replace(' ', "%20")))
                .count(),
            1
        );
    }
    assert!(todo.contains("2 nuevos"));
    let casos = [
        ("viendo", "Serie viendo", ["Serie espera", "Serie luego"]),
        ("esperando", "Serie espera", ["Serie viendo", "Serie luego"]),
        ("luego", "Serie luego", ["Serie viendo", "Serie espera"]),
        ("nuevos", "Serie viendo", ["Serie espera", "Serie luego"]),
    ];
    for (filtro, si, no) in casos {
        let (_, html) = comun::html(&app, &format!("/lista?f={filtro}"), Some(&cookie)).await;
        assert!(tiene(&html, si), "{filtro}");
        for otro in no {
            assert!(!tiene(&html, otro), "{filtro} {otro}");
        }
        assert!(html.contains("aria-current=\"page\""));
    }
}

#[tokio::test]
async fn lista_filtro_desconocido_es_todo() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    preparar(&pool, id).await;
    let (_, base) = comun::html(&app, "/lista", Some(&cookie)).await;
    let (estado, raro) = comun::html(&app, "/lista?f=basura", Some(&cookie)).await;
    assert_eq!(estado, StatusCode::OK);
    assert_eq!(base, raro);
}

#[tokio::test]
async fn lista_vacia_mensaje() {
    let (app, pool) = comun::app().await;
    let (_, cookie) = usuario(&pool, "ana").await;
    for filtro in ["todo", "viendo", "esperando", "luego", "nuevos"] {
        let (estado, html) = comun::html(&app, &format!("/lista?f={filtro}"), Some(&cookie)).await;
        assert_eq!(estado, StatusCode::OK);
        assert!(html.contains("class=\"vacio\""), "{filtro}");
        assert!(html.contains("href=\"/buscar\""), "{filtro}");
        assert!(!html.contains("class=\"rejilla\""), "{filtro}");
    }
}

#[tokio::test]
async fn lista_escapa_titulos_raros_y_sin_portada() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    let raro = "Tom & \"Jerry\" <1/2>";
    animes::actualizar_total(&pool, raro, 3, Some("tv"))
        .await
        .unwrap();
    seguimiento::marcar_viendo(&pool, id, raro, true)
        .await
        .unwrap();
    let (estado, html) = comun::html(&app, "/lista", Some(&cookie)).await;
    assert_eq!(estado, StatusCode::OK);
    assert!(!html.contains("<1/2>"));
    assert!(html.contains("&#60;1/2&#62;"));
    assert!(html.contains("class=\"recuadro-titulo\""));
    assert!(!html.contains("<img src"));
}

#[tokio::test]
async fn lista_requiere_sesion() {
    let (app, _) = comun::app().await;
    let (estado, _) = comun::html(&app, "/lista", None).await;
    assert_ne!(estado, StatusCode::OK);
}
