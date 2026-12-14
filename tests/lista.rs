#[allow(dead_code)]
mod comun;

use aniteca::modelo::{animes, etiquetas, nuevos, progreso, seguimiento, sesiones, usuarios};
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

async fn serie(pool: &sqlx::SqlitePool, titulo: &str, total: u32, estado: &str) {
    animes::actualizar_total(pool, titulo, total, Some("tv"))
        .await
        .unwrap();
    sqlx::query("UPDATE animes SET estado = ? WHERE titulo = ?")
        .bind(estado)
        .bind(titulo)
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn anime_concluido_y_todo_visto_pasa_a_vistos() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    serie(&pool, "Serie corta", 3, "Concluido").await;
    seguimiento::marcar_viendo(&pool, id, "Serie corta", true)
        .await
        .unwrap();
    progreso::marcar_todo(&pool, id, "Serie corta", 3)
        .await
        .unwrap();

    let (_, vistos) = comun::html(&app, "/lista?f=vistos", Some(&cookie)).await;
    assert!(tiene(&vistos, "Serie corta"));
    assert!(vistos.contains("aria-current=\"page\">Vistos<"));
    let (_, viendo) = comun::html(&app, "/lista?f=viendo", Some(&cookie)).await;
    assert!(!tiene(&viendo, "Serie corta"));
    let (_, todo) = comun::html(&app, "/lista", Some(&cookie)).await;
    assert_eq!(todo.matches("/anime?t=Serie%20corta").count(), 1);
    assert!(todo.contains("<span class=\"cartel-sub\">Visto</span>"));
}

#[tokio::test]
async fn sin_terminar_o_en_emision_no_es_visto() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    serie(&pool, "A medias", 3, "Concluido").await;
    serie(&pool, "En curso", 3, "En emisión").await;
    progreso::marcar_hasta(&pool, id, "A medias", 2)
        .await
        .unwrap();
    progreso::marcar_todo(&pool, id, "En curso", 3)
        .await
        .unwrap();
    seguimiento::marcar_esperando(&pool, id, "En curso", true)
        .await
        .unwrap();

    let (_, vistos) = comun::html(&app, "/lista?f=vistos", Some(&cookie)).await;
    assert!(!tiene(&vistos, "A medias"));
    assert!(!tiene(&vistos, "En curso"));
    assert!(vistos.contains("Aún no has terminado ningún anime."));
    let (_, esperando) = comun::html(&app, "/lista?f=esperando", Some(&cookie)).await;
    assert!(tiene(&esperando, "En curso"));
}

#[tokio::test]
async fn terminar_quita_viendo() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    serie(&pool, "Corta", 3, "Concluido").await;
    seguimiento::marcar_viendo(&pool, id, "Corta", true)
        .await
        .unwrap();
    progreso::marcar_hasta(&pool, id, "Corta", 2).await.unwrap();
    assert!(seguimiento::marca(&pool, id, "Corta").await.unwrap().viendo);
    progreso::guardar(&pool, id, "Corta", 3, 95.0, 100.0)
        .await
        .unwrap();
    assert!(!seguimiento::marca(&pool, id, "Corta").await.unwrap().viendo);
    let (_, vistos) = comun::html(&app, "/lista?f=vistos", Some(&cookie)).await;
    assert!(tiene(&vistos, "Corta"));
}

#[tokio::test]
async fn viendo_a_proposito_en_terminado_se_respeta() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    serie(&pool, "Corta", 3, "Concluido").await;
    progreso::marcar_todo(&pool, id, "Corta", 3).await.unwrap();
    seguimiento::marcar_viendo(&pool, id, "Corta", true)
        .await
        .unwrap();
    let (_, viendo) = comun::html(&app, "/lista?f=viendo", Some(&cookie)).await;
    assert!(tiene(&viendo, "Corta"));
    progreso::guardar(&pool, id, "Corta", 1, 95.0, 100.0)
        .await
        .unwrap();
    assert!(seguimiento::marca(&pool, id, "Corta").await.unwrap().viendo);
}

#[tokio::test]
async fn hasta_el_ultimo_quita_viendo() {
    let (_, pool) = comun::app().await;
    let (id, _) = usuario(&pool, "ana").await;
    serie(&pool, "Corta", 3, "Concluido").await;
    seguimiento::marcar_viendo(&pool, id, "Corta", true)
        .await
        .unwrap();
    progreso::marcar_hasta(&pool, id, "Corta", 3).await.unwrap();
    assert!(!seguimiento::marca(&pool, id, "Corta").await.unwrap().viendo);
}

#[tokio::test]
async fn en_emision_todo_visto_no_quita_esperando() {
    let (_, pool) = comun::app().await;
    let (id, _) = usuario(&pool, "ana").await;
    serie(&pool, "En curso", 3, "En emisión").await;
    seguimiento::marcar_esperando(&pool, id, "En curso", true)
        .await
        .unwrap();
    progreso::marcar_todo(&pool, id, "En curso", 3)
        .await
        .unwrap();
    assert!(
        seguimiento::marca(&pool, id, "En curso")
            .await
            .unwrap()
            .esperando
    );
}

async fn enviar(
    app: &axum::Router,
    ruta: &str,
    cookie: &str,
    cuerpo: String,
) -> axum::response::Response {
    use tower::ServiceExt;
    app.clone()
        .oneshot(
            axum::http::Request::post(ruta)
                .header(axum::http::header::COOKIE, cookie)
                .header(
                    axum::http::header::CONTENT_TYPE,
                    "application/x-www-form-urlencoded",
                )
                .body(axum::body::Body::from(cuerpo))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn con_etiquetas(pool: &sqlx::SqlitePool, id: i64) -> (i64, i64) {
    let fav = etiquetas::listar(pool, id).await.unwrap()[0].id;
    let ff = etiquetas::crear(pool, id, "Fire Force").await.unwrap();
    for titulo in ["A", "B"] {
        etiquetas::poner(pool, id, fav, titulo, true).await.unwrap();
    }
    for titulo in ["Enen 3", "Enen 1", "Enen 2"] {
        etiquetas::poner(pool, id, ff, titulo, true).await.unwrap();
    }
    (fav, ff)
}

#[tokio::test]
async fn filtro_etiquetas_muestra_carpetas() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    let (fav, ff) = con_etiquetas(&pool, id).await;
    let (estado, html) = comun::html(&app, "/lista?f=etiquetas", Some(&cookie)).await;
    assert_eq!(estado, StatusCode::OK);
    assert!(html.contains("aria-current=\"page\">Etiquetas<"));
    assert_eq!(html.matches("class=\"carpeta\"").count(), 2);
    let favoritos = html.find(&format!("/lista/etiqueta?id={fav}\"")).unwrap();
    let fire = html.find(&format!("/lista/etiqueta?id={ff}\"")).unwrap();
    assert!(favoritos < fire);
    assert!(html.contains("2 animes"));
    assert!(html.contains("3 animes"));
    etiquetas::poner(&pool, id, fav, "A", false).await.unwrap();
    let (_, html) = comun::html(&app, "/lista?f=etiquetas", Some(&cookie)).await;
    assert!(html.contains("1 anime<"));
    // «Etiquetas» es el último filtro y no se mezcla con «Todo».
    let (_, todo) = comun::html(&app, "/lista", Some(&cookie)).await;
    assert!(!todo.contains("class=\"carpeta\""));
    let chips = todo.split("aria-label=\"Filtros\"").nth(1).unwrap();
    let chips = chips.split("</nav>").next().unwrap();
    assert!(chips.trim_end().ends_with(">Etiquetas</a>"));
}

#[tokio::test]
async fn filtro_etiquetas_solo_favoritos_vacia() {
    let (app, pool) = comun::app().await;
    let (_, cookie) = usuario(&pool, "ana").await;
    let (_, html) = comun::html(&app, "/lista?f=etiquetas", Some(&cookie)).await;
    assert_eq!(html.matches("class=\"carpeta\"").count(), 1);
    assert!(html.contains("Favoritos"));
    assert!(html.contains("0 animes"));
    assert!(html.contains("#i-favorito"));
}

#[tokio::test]
async fn pagina_etiqueta_ordena_y_escapa() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    let ff = etiquetas::crear(&pool, id, "Mezcla <i>").await.unwrap();
    for titulo in ["Zeta", "Alfa & \"Beta\"", "<b>"] {
        etiquetas::poner(&pool, id, ff, titulo, true).await.unwrap();
    }
    let (estado, html) =
        comun::html(&app, &format!("/lista/etiqueta?id={ff}"), Some(&cookie)).await;
    assert_eq!(estado, StatusCode::OK);
    assert!(!html.contains("<b>"));
    assert!(!html.contains("<i>"));
    let b = html.find("/anime?t=%3Cb%3E").unwrap();
    let alfa = html.find("/anime?t=Alfa%20%26%20%22Beta%22").unwrap();
    let zeta = html.find("/anime?t=Zeta").unwrap();
    assert!(b < alfa && alfa < zeta);
    let (_, vacia) = comun::html(
        &app,
        &format!(
            "/lista/etiqueta?id={}",
            etiquetas::listar(&pool, id).await.unwrap()[0].id
        ),
        Some(&cookie),
    )
    .await;
    assert!(vacia.contains("Esta etiqueta está vacía. Añade animes desde su ficha."));
}

#[tokio::test]
async fn renombrar_y_borrar() {
    let (app, pool) = comun::app().await;
    let (id, cookie) = usuario(&pool, "ana").await;
    let (fav, ff) = con_etiquetas(&pool, id).await;
    let (_, html) = comun::html(&app, &format!("/lista/etiqueta?id={fav}"), Some(&cookie)).await;
    assert!(!html.contains("/etiquetas/renombrar"));
    assert!(!html.contains("/etiquetas/borrar"));
    let (_, html) = comun::html(&app, &format!("/lista/etiqueta?id={ff}"), Some(&cookie)).await;
    let token = comun::csrf_de(&html);
    let borrar = html.split("action=\"/etiquetas/borrar\"").nth(1).unwrap();
    assert!(borrar.split('>').next().unwrap().contains("data-confirmar"));
    let respuesta = enviar(
        &app,
        "/etiquetas/renombrar",
        &cookie,
        format!("id={ff}&nombre=FF&csrf={token}"),
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    let (_, html) = comun::html(&app, &format!("/lista/etiqueta?id={ff}"), Some(&cookie)).await;
    assert!(html.contains("<h1>FF</h1>"));
    let respuesta = enviar(
        &app,
        "/etiquetas/renombrar",
        &cookie,
        format!("id={ff}&nombre=favoritos&csrf={token}"),
    )
    .await;
    let destino = respuesta.headers()["location"].to_str().unwrap().to_owned();
    assert!(destino.contains("aviso=repetida"), "{destino}");
    let (_, html) = comun::html(&app, &destino, Some(&cookie)).await;
    assert!(html.contains("Ya tienes una etiqueta con ese nombre"));
    let respuesta = enviar(
        &app,
        "/etiquetas/borrar",
        &cookie,
        format!("id={ff}&csrf={token}"),
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(respuesta.headers()["location"], "/lista?f=etiquetas");
    let (estado, _) = comun::html(&app, &format!("/lista/etiqueta?id={ff}"), Some(&cookie)).await;
    assert_eq!(estado, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn etiqueta_ajena_404() {
    let (app, pool) = comun::app().await;
    let (_, cookie) = usuario(&pool, "ana").await;
    let (otro, _) = usuario(&pool, "luis").await;
    let ajena = etiquetas::crear(&pool, otro, "Suya").await.unwrap();
    let (estado, html) =
        comun::html(&app, &format!("/lista/etiqueta?id={ajena}"), Some(&cookie)).await;
    assert_eq!(estado, StatusCode::NOT_FOUND);
    let (_, cuenta) = comun::html(&app, "/cuenta", Some(&cookie)).await;
    let token = comun::csrf_de(&cuenta);
    for (ruta, cuerpo) in [
        (
            "/etiquetas/renombrar",
            format!("id={ajena}&nombre=Mía&csrf={token}"),
        ),
        ("/etiquetas/borrar", format!("id={ajena}&csrf={token}")),
    ] {
        assert_eq!(
            enviar(&app, ruta, &cookie, cuerpo).await.status(),
            StatusCode::NOT_FOUND,
            "{ruta}"
        );
    }
    assert_eq!(
        etiquetas::obtener(&pool, otro, ajena)
            .await
            .unwrap()
            .unwrap()
            .nombre,
        "Suya"
    );
    let _ = html;
    let (estado, _) = comun::html(&app, "/lista/etiqueta?id=abc", Some(&cookie)).await;
    assert_eq!(estado, StatusCode::BAD_REQUEST);
}
