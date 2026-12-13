#[allow(dead_code)]
mod comun;

use aniteca::modelo::usuarios;
use axum::{body::Body, http::Request};
use tower::ServiceExt;

#[tokio::test]
async fn la_pagina_lleva_el_acento_del_usuario() {
    let (app, pool) = comun::app().await;
    let usuario = usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "ana", "clave-segura").await;

    let (_, cuerpo) = comun::html(&app, "/cuenta", Some(&cookie)).await;
    assert!(cuerpo.contains("--acento: #e11d48"));

    usuarios::cambiar_acento(&pool, usuario, "ambar")
        .await
        .unwrap();
    let (_, cuerpo) = comun::html(&app, "/cuenta", Some(&cookie)).await;
    assert!(cuerpo.contains("--acento: #f59e0b"));
    assert!(cuerpo.contains("--sobre-acento: #0b0b0f"));
}

#[tokio::test]
async fn acento_desconocido_da_carmesi() {
    assert_eq!(usuarios::colores_acento("fucsia"), ("#e11d48", "#ffffff"));
    assert_eq!(usuarios::colores_acento("verde"), ("#10b981", "#0b0b0f"));
}

#[tokio::test]
async fn pestanas_marcan_la_seccion_activa() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "ana", "clave-segura").await;

    let (_, cuerpo) = comun::html(&app, "/cuenta", Some(&cookie)).await;
    assert!(cuerpo.contains("class=\"pestanas\""));
    assert!(cuerpo.contains("<a href=\"/cuenta\" aria-current=\"page\">"));
    assert!(!cuerpo.contains("<a href=\"/\" aria-current=\"page\">"));
    // Salir vive ahora en Cuenta.
    assert!(cuerpo.contains("action=\"/salir\""));
}

#[tokio::test]
async fn sin_sesion_no_hay_pestanas() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "ana", "clave-segura", true)
        .await
        .unwrap();
    let (_, cuerpo) = comun::html(&app, "/entrar", None).await;
    assert!(!cuerpo.contains("class=\"pestanas\""));
    assert!(cuerpo.contains("--acento: #e11d48"));
}

#[tokio::test]
async fn sirve_la_fuente_incrustada() {
    let (app, _) = comun::app().await;
    for ruta in [
        "/static/fuentes/sofia-sans-extra-condensed-latin.woff2",
        "/static/fuentes/sofia-sans-extra-condensed-latin-ext.woff2",
    ] {
        let respuesta = app
            .clone()
            .oneshot(Request::builder().uri(ruta).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(respuesta.status(), 200, "{ruta}");
        assert_eq!(respuesta.headers()["content-type"], "font/woff2");
    }
    let (estado, licencia) = comun::html(&app, "/static/fuentes/OFL-sofia-sans.txt", None).await;
    assert_eq!(estado, 200);
    assert!(licencia.contains("SIL Open Font License"));
}

fn luminancia(hex: &str) -> f64 {
    let canal = |i: usize| {
        let c = f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * canal(1) + 0.7152 * canal(3) + 0.0722 * canal(5)
}

#[test]
fn texto_sobre_cada_acento_tiene_contraste_aa() {
    for (clave, color, sobre) in usuarios::ACENTOS {
        let (a, b) = (luminancia(color), luminancia(sobre));
        let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
        assert!(ratio >= 4.5, "{clave}: {ratio:.2}");
    }
}
