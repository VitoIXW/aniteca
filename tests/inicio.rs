#[allow(dead_code)]
mod comun;

use aniteca::modelo::{animes, etiquetas, nuevos, progreso, seguimiento, sesiones, usuarios};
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
async fn inicio_vacio() {
    let (app, pool) = comun::app().await;
    let (_, cookie) = usuario(&pool, "ana").await;
    let (status, html) = comun::html(&app, "/", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("class=\"vacio\""));
    assert!(html.contains("href=\"/buscar\""));
    assert!(!html.contains("class=\"heroe\""));
}

#[tokio::test]
async fn inicio_heroe_continuar() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    anime(&pool, "Una serie", 12).await;
    progreso::guardar(&pool, id, "Una serie", 3, 125.0, 250.0)
        .await
        .unwrap();
    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    assert!(html.contains("class=\"heroe\""));
    assert!(html.contains("<h1>Una serie</h1>"));
    assert!(html.contains("/ver?t=Una%20serie&#38;ep=3"));
    assert!(html.contains("te quedaste en 2:05"));
    assert!(!html.contains("<h2>Continuar viendo</h2>"));
}

#[tokio::test]
async fn heroe_tras_episodio_visto_no_muestra_tiempo() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    anime(&pool, "Una serie", 12).await;
    progreso::marcar(&pool, id, "Una serie", 3, true)
        .await
        .unwrap();
    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    assert!(html.contains("/ver?t=Una%20serie&#38;ep=4"));
    assert!(!html.contains("te quedaste en"));
}

#[tokio::test]
async fn inicio_filas_en_orden() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    for titulo in ["Uno", "Dos", "Nuevo", "Espera", "Viendo", "Luego", "Visto"] {
        anime(&pool, titulo, 10).await;
    }
    for titulo in ["Uno", "Dos"] {
        progreso::guardar(&pool, id, titulo, 2, 20.0, 100.0)
            .await
            .unwrap();
    }
    seguimiento::marcar_viendo(&pool, id, "Nuevo", true)
        .await
        .unwrap();
    nuevos::registrar(&pool, "Nuevo", 4, 4).await.unwrap();
    seguimiento::marcar_esperando(&pool, id, "Espera", true)
        .await
        .unwrap();
    seguimiento::marcar_viendo(&pool, id, "Viendo", true)
        .await
        .unwrap();
    seguimiento::marcar_luego(&pool, id, "Luego", true)
        .await
        .unwrap();
    progreso::marcar(&pool, id, "Visto", 1, true).await.unwrap();
    let favoritos = etiquetas::listar(&pool, id).await.unwrap()[0].id;
    etiquetas::poner(&pool, id, favoritos, "Favorito", true)
        .await
        .unwrap();

    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    assert!(html.contains("/anime?t=Favorito"));
    let titulos = [
        "Continuar viendo",
        "Episodios nuevos",
        "Esperando",
        "Viendo",
        "Favoritos",
        "Para ver luego",
        "Historial",
    ];
    let posiciones: Vec<_> = titulos
        .iter()
        .map(|titulo| html.find(&format!("<h2>{titulo}</h2>")).unwrap())
        .collect();
    assert!(posiciones.windows(2).all(|par| par[0] < par[1]));
    assert!(!html.contains("Estrenos esperados"));
}

#[tokio::test]
async fn inicio_oculta_filas_vacias() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    anime(&pool, "Solo luego", 1).await;
    seguimiento::marcar_luego(&pool, id, "Solo luego", true)
        .await
        .unwrap();
    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    assert!(html.contains("<h2>Para ver luego</h2>"));
    for titulo in [
        "Continuar viendo",
        "Episodios nuevos",
        "Esperando",
        "Viendo",
        "Favoritos",
        "Historial",
    ] {
        assert!(!html.contains(&format!("<h2>{titulo}</h2>")));
    }
}

#[tokio::test]
async fn inicio_escapa_titulos() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    let titulo = "Tom & \"Jerry\" <1/2>";
    anime(&pool, titulo, 4).await;
    progreso::guardar(&pool, id, titulo, 1, 25.0, 100.0)
        .await
        .unwrap();
    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    assert!(html.contains("Tom &#38; &#34;Jerry&#34; &#60;1/2&#62;"));
    assert!(html.contains("/ver?t=Tom%20%26%20%22Jerry%22%20%3C1%2F2%3E&#38;ep=1"));
    assert!(!html.contains("<h1>Tom & \"Jerry\" <1/2></h1>"));
}

#[tokio::test]
async fn inicio_heroe_de_nuevos_y_generos_limitados() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    anime(&pool, "Nueva serie", 10).await;
    seguimiento::marcar_viendo(&pool, id, "Nueva serie", true)
        .await
        .unwrap();
    nuevos::registrar(&pool, "Nueva serie", 4, 5).await.unwrap();
    animes::guardar_metadatos(
        &pool,
        "Nueva serie",
        animes::Metadatos {
            portada: Some("https://aniteca.example/nueva.jpg".into()),
            generos: vec![
                "Acción".into(),
                "Aventura".into(),
                "Comedia".into(),
                "Drama".into(),
            ],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    let heroe = seccion(&html, "class=\"heroe\"", "</section>");
    assert!(heroe.contains("<h1>Nueva serie</h1>"));
    assert!(heroe.contains("<small>EP</small> 4"));
    assert!(heroe.contains("2 nuevos"));
    assert!(heroe.contains("href=\"/ver?t=Nueva%20serie&#38;ep=4\""));
    assert!(heroe.contains(">Ver</a>"));
    assert!(heroe.contains(">Acción</span>"));
    assert!(heroe.contains(">Aventura</span>"));
    assert!(heroe.contains(">Comedia</span>"));
    assert!(!heroe.contains(">Drama</span>"));
    assert!(heroe.contains("fetchpriority=\"high\""));
    assert!(!heroe.contains("loading=\"lazy\""));
}

#[tokio::test]
async fn inicio_progreso_redondeado_y_sin_barra_si_duracion_cero() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    for titulo in ["Heroe", "Redondear", "Sin duración"] {
        anime(&pool, titulo, 10).await;
    }
    progreso::guardar(&pool, id, "Sin duración", 1, 25.0, 0.0)
        .await
        .unwrap();
    progreso::guardar(&pool, id, "Redondear", 1, 33.6, 100.0)
        .await
        .unwrap();
    progreso::guardar(&pool, id, "Heroe", 1, 50.0, 100.0)
        .await
        .unwrap();
    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    let continuar = seccion(&html, "<h2>Continuar viendo</h2>", "</section>");
    let redondear = seccion(continuar, "href=\"/ver?t=Redondear", "</li>");
    assert!(redondear.contains("style=\"width: 34%\""));
    let sin_duracion = seccion(continuar, "href=\"/ver?t=Sin%20duraci", "</li>");
    assert!(!sin_duracion.contains("class=\"progreso\""));
}

#[tokio::test]
async fn inicio_muestra_nuevos_heroe_y_esperando_solo_del_usuario() {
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
    let nuevos = seccion(&html, "<h2>Episodios nuevos</h2>", "<h2>Esperando</h2>");
    assert!(nuevos.contains("One Piece"));
    assert!(nuevos.contains("2 nuevos"));
    assert!(nuevos.contains("/anime?t=One%20Piece#ep-1154"));
    assert!(nuevos.contains("https://aniteca.example/one.jpg"));
    let heroe = seccion(&html, "class=\"heroe\"", "<h2>Episodios nuevos</h2>");
    assert!(heroe.contains("<h1>One Piece</h1>"));
    assert!(heroe.contains("te quedaste en 15:02"));
    assert!(heroe.contains("/ver?t=One%20Piece&#38;ep=1050"));
    assert!(!html.contains("<h2>Continuar viendo</h2>"));
    assert!(
        seccion(&html, "<h2>Esperando</h2>", "<h2>Viendo</h2>")
            .contains("href=\"/anime?t=Kaiju%20Futuro\"")
    );

    let (_, html) = comun::html(&app, "/", Some(&otra_cookie)).await;
    assert!(!html.contains("One Piece"));
    assert!(!html.contains("Naruto"));
    assert!(!html.contains("Kaiju Futuro"));
    assert!(html.contains("/buscar"));
    assert!(html.contains("class=\"vacio\""));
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
    let heroe = seccion(&html, "class=\"heroe\"", "<h2>Continuar viendo</h2>");
    assert!(heroe.contains("<h1>Dos</h1>"));
    let continuar = seccion(&html, "<h2>Continuar viendo</h2>", "</section>");
    assert!(continuar.contains("Uno"));
    assert!(!continuar.contains(">Dos</span>"));
}

#[tokio::test]
async fn descartar_nuevos_vuelve_a_inicio_y_quita_novedades() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    anime(&pool, "One Piece", 2).await;
    seguimiento::marcar_viendo(&pool, id, "One Piece", true)
        .await
        .unwrap();
    nuevos::registrar(&pool, "One Piece", 2, 2).await.unwrap();
    let (_, html) = comun::html(&app, "/", Some(&cookie)).await;
    assert!(html.contains("Episodios nuevos"));
    assert!(seccion(&html, "<h2>Episodios nuevos</h2>", "<h2>Viendo</h2>").contains("1 nuevo<"));
    let (_, cuenta) = comun::html(&app, "/cuenta", Some(&cookie)).await;
    let csrf = comun::csrf_de(&cuenta);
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
