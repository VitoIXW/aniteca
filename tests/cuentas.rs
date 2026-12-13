mod comun;

use aniteca::{cli, modelo::usuarios};
use axum::{
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use http_body_util::BodyExt;
use std::{
    io::Write,
    process::{Command, Stdio},
};
use tower::ServiceExt;

async fn post(app: &axum::Router, ruta: &str, cuerpo: &str, cookie: &str) -> Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(ruta)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(header::COOKIE, cookie)
                .body(Body::from(cuerpo.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn texto(respuesta: Response) -> String {
    String::from_utf8(
        respuesta
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap()
}

#[tokio::test]
async fn cambiar_acento_cambia_variable() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "ana", "clave-segura").await;
    let cuenta = comun::html(&app, "/cuenta", Some(&cookie)).await.1;
    let csrf = comun::csrf_de(&cuenta);
    assert!(cuenta.contains("name=\"acento\""));
    let respuesta = post(
        &app,
        "/cuenta/acento",
        &format!("csrf={csrf}&acento=violeta"),
        &cookie,
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(respuesta.headers()[header::LOCATION], "/cuenta");
    let cuenta = comun::html(&app, "/cuenta", Some(&cookie)).await.1;
    assert!(cuenta.contains("--acento: #8b5cf6"));
    assert!(cuenta.contains("value=\"violeta\" checked"));
}

#[tokio::test]
async fn acento_invalido_400() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "ana", "clave-segura").await;
    let csrf = comun::csrf_de(&comun::html(&app, "/cuenta", Some(&cookie)).await.1);
    let respuesta = post(
        &app,
        "/cuenta/acento",
        &format!("csrf={csrf}&acento=desconocido"),
        &cookie,
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::BAD_REQUEST);
    assert_eq!(usuarios::acento(&pool, 1).await.unwrap(), "carmesi");
}

#[tokio::test]
async fn acento_sin_csrf_403() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "ana", "clave-segura").await;
    assert_eq!(
        post(&app, "/cuenta/acento", "acento=violeta", &cookie)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn cuenta_admin_enlaza_usuarios() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "admin", "clave-segura", true)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "admin", "clave-segura").await;
    let cuenta = comun::html(&app, "/cuenta", Some(&cookie)).await.1;
    assert!(cuenta.contains("href=\"/admin/usuarios\">Usuarios</a>"));
}

#[tokio::test]
async fn cuenta_no_admin_sin_usuarios() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "ana", "clave-segura").await;
    let cuenta = comun::html(&app, "/cuenta", Some(&cookie)).await.1;
    assert!(!cuenta.contains("href=\"/admin/usuarios\""));
}

#[tokio::test]
async fn cuenta_y_admin_rechazan_post_sin_csrf_y_usuario_no_admin() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "admin", "clave-segura", true)
        .await
        .unwrap();
    usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let admin = comun::entrar(&app, "admin", "clave-segura").await;
    let ana = comun::entrar(&app, "ana", "clave-segura").await;
    assert_eq!(
        post(
            &app,
            "/cuenta/contrasena",
            "actual=clave-segura&nueva=otra-clave&repetir=otra-clave",
            &ana
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    for (ruta, cuerpo) in [
        ("/admin/usuarios", "nombre=luis&contrasena=clave-larga"),
        ("/admin/usuarios/borrar", "id=2"),
        ("/admin/usuarios/restablecer", "id=2&contrasena=clave-larga"),
    ] {
        assert_eq!(
            post(&app, ruta, cuerpo, &admin).await.status(),
            StatusCode::FORBIDDEN,
            "{ruta} sin CSRF"
        );
        assert_eq!(
            post(&app, ruta, cuerpo, &ana).await.status(),
            StatusCode::FORBIDDEN,
            "{ruta} de usuario normal"
        );
    }
}

#[tokio::test]
async fn cuenta_cambia_contrasena_y_rechaza_actual_incorrecta() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "ana", "clave-vieja", false)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "ana", "clave-vieja").await;
    let csrf = comun::csrf_de(&comun::html(&app, "/cuenta", Some(&cookie)).await.1);
    let respuesta = post(
        &app,
        "/cuenta/contrasena",
        &format!("csrf={csrf}&actual=mal&nueva=clave-nueva&repetir=clave-nueva"),
        &cookie,
    )
    .await;
    assert!(texto(respuesta).await.contains("incorrecta"));
    assert!(
        usuarios::verificar(&pool, "ana", "clave-vieja")
            .await
            .unwrap()
            .is_some()
    );
    let respuesta = post(
        &app,
        "/cuenta/contrasena",
        &format!("csrf={csrf}&actual=clave-vieja&nueva=clave-nueva&repetir=clave-nueva"),
        &cookie,
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert!(
        usuarios::verificar(&pool, "ana", "clave-vieja")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        usuarios::verificar(&pool, "ana", "clave-nueva")
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn admin_crea_borra_y_revoca_sesion_con_cascada() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "admin", "clave-segura", true)
        .await
        .unwrap();
    usuarios::crear(&pool, "ana", "clave-segura", false)
        .await
        .unwrap();
    let cookie_ana = comun::entrar(&app, "ana", "clave-segura").await;
    assert_eq!(
        comun::html(&app, "/admin/usuarios", Some(&cookie_ana))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let cookie = comun::entrar(&app, "admin", "clave-segura").await;
    let csrf = comun::csrf_de(&comun::html(&app, "/admin/usuarios", Some(&cookie)).await.1);
    let respuesta = post(
        &app,
        "/admin/usuarios",
        &format!("csrf={csrf}&nombre=luis&contrasena=clave-larga&es_admin=on"),
        &cookie,
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    let lista = comun::html(&app, "/admin/usuarios", Some(&cookie)).await.1;
    assert!(lista.contains("luis"));
    let luis = usuarios::verificar(&pool, "luis", "clave-larga")
        .await
        .unwrap()
        .unwrap();
    assert!(luis.es_admin);
    let cookie_luis = comun::entrar(&app, "luis", "clave-larga").await;
    sqlx::query("INSERT INTO seguimientos(usuario_id,titulo,desde) VALUES (?,'Serie',0)")
        .bind(luis.id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO progreso(usuario_id,titulo,episodio,segundo,duracion,visto,actualizado) VALUES (?,'Serie',1,0,20,0,0)").bind(luis.id).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO episodios_nuevos(usuario_id,titulo,episodio,detectado) VALUES (?,'Serie',2,0)",
    )
    .bind(luis.id)
    .execute(&pool)
    .await
    .unwrap();
    let respuesta = post(
        &app,
        "/admin/usuarios/borrar",
        &format!("csrf={csrf}&id={}", luis.id),
        &cookie,
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    let respuesta = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/")
                .header(header::COOKIE, &cookie_luis)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert_eq!(respuesta.headers()[header::LOCATION], "/entrar");
    for tabla in [
        "usuarios",
        "sesiones",
        "seguimientos",
        "progreso",
        "episodios_nuevos",
    ] {
        let consulta = match tabla {
            "usuarios" => "SELECT count(*) FROM usuarios WHERE id = ?",
            "sesiones" => "SELECT count(*) FROM sesiones WHERE usuario_id = ?",
            "seguimientos" => "SELECT count(*) FROM seguimientos WHERE usuario_id = ?",
            "progreso" => "SELECT count(*) FROM progreso WHERE usuario_id = ?",
            _ => "SELECT count(*) FROM episodios_nuevos WHERE usuario_id = ?",
        };
        let cuenta: i64 = sqlx::query_scalar(consulta)
            .bind(luis.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(cuenta, 0, "{tabla}");
    }
    let admin = usuarios::verificar(&pool, "admin", "clave-segura")
        .await
        .unwrap()
        .unwrap();
    let respuesta = post(
        &app,
        "/admin/usuarios/borrar",
        &format!("csrf={csrf}&id={}", admin.id),
        &cookie,
    )
    .await;
    assert!(texto(respuesta).await.contains("propia cuenta"));
    assert!(
        usuarios::verificar(&pool, "admin", "clave-segura")
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn admin_restablece_contrasena_y_cierra_sesiones() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "admin", "clave-segura", true)
        .await
        .unwrap();
    let id = usuarios::crear(&pool, "luis", "clave-vieja", false)
        .await
        .unwrap();
    let cookie_admin = comun::entrar(&app, "admin", "clave-segura").await;
    let cookie_luis = comun::entrar(&app, "luis", "clave-vieja").await;
    let csrf = comun::csrf_de(
        &comun::html(&app, "/admin/usuarios", Some(&cookie_admin))
            .await
            .1,
    );
    let respuesta = post(
        &app,
        "/admin/usuarios/restablecer",
        &format!("csrf={csrf}&id={id}&contrasena=clave-nueva"),
        &cookie_admin,
    )
    .await;
    assert_eq!(respuesta.status(), StatusCode::SEE_OTHER);
    assert!(
        usuarios::verificar(&pool, "luis", "clave-nueva")
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        usuarios::verificar(&pool, "luis", "clave-vieja")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        comun::html(&app, "/", Some(&cookie_luis)).await.0,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn cli_restablece_valida_y_recupera_admin() {
    let (app, pool) = comun::app().await;
    usuarios::crear(&pool, "admin", "clave-vieja", false)
        .await
        .unwrap();
    let cookie = comun::entrar(&app, "admin", "clave-vieja").await;
    assert!(
        cli::restablecer(&pool, "nadie", "clave-nueva")
            .await
            .is_err()
    );
    assert!(cli::restablecer(&pool, "admin", "corta").await.is_err());
    cli::restablecer(&pool, "admin", "clave-nueva")
        .await
        .unwrap();
    let usuario = usuarios::verificar(&pool, "admin", "clave-nueva")
        .await
        .unwrap()
        .unwrap();
    assert!(usuario.es_admin);
    assert!(
        usuarios::verificar(&pool, "admin", "clave-vieja")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        comun::html(&app, "/", Some(&cookie)).await.0,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn ejecutable_restablece_desde_stdin_y_devuelve_codigos_correctos() {
    let temporal = tempfile::tempdir().unwrap();
    let ruta = temporal.path().join("aniteca.db");
    let pool = aniteca::db::abrir(&ruta).await.unwrap();
    usuarios::crear(&pool, "ana", "clave-vieja", false)
        .await
        .unwrap();
    pool.close().await;

    let mut hijo = Command::new(env!("CARGO_BIN_EXE_aniteca"))
        .args(["restablecer", "ana"])
        .env("ANITECA_DB", &ruta)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    hijo.stdin
        .take()
        .unwrap()
        .write_all(b"clave-nueva\n")
        .unwrap();
    let salida = hijo.wait_with_output().unwrap();
    assert!(
        salida.status.success(),
        "{}",
        String::from_utf8_lossy(&salida.stderr)
    );
    let pool = aniteca::db::abrir(&ruta).await.unwrap();
    assert!(
        usuarios::verificar(&pool, "ana", "clave-nueva")
            .await
            .unwrap()
            .is_some()
    );
    pool.close().await;

    let mut hijo = Command::new(env!("CARGO_BIN_EXE_aniteca"))
        .args(["restablecer", "nadie"])
        .env("ANITECA_DB", &ruta)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    hijo.stdin
        .take()
        .unwrap()
        .write_all(b"clave-nueva\n")
        .unwrap();
    let salida = hijo.wait_with_output().unwrap();
    assert_eq!(salida.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&salida.stderr).contains("Usuario inexistente"));
}
