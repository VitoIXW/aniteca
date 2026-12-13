use aniteca::{
    db,
    modelo::usuarios::{self, ErrorUsuario},
};
use sqlx::Row;

#[tokio::test]
async fn crea_y_verifica_admin_sin_exponer_contrasena() {
    let pool = db::en_memoria().await;
    let id = usuarios::crear(&pool, "Admin", "contraseña-larga", true)
        .await
        .unwrap();
    let usuario = usuarios::verificar(&pool, "Admin", "contraseña-larga")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(usuario.id, id);
    assert_eq!(usuario.nombre, "Admin");
    assert!(usuario.es_admin);
    assert!(
        usuarios::verificar(&pool, "Admin", "otra-contraseña")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        usuarios::verificar(&pool, "admin", "contraseña-larga")
            .await
            .unwrap()
            .is_some()
    );

    let hash: String = sqlx::query("SELECT hash FROM usuarios WHERE id = ?")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("hash");
    assert!(hash.starts_with("$argon2id$"));
    assert!(!hash.contains("contraseña-larga"));
}

#[tokio::test]
async fn rechaza_nombres_duplicados_y_entradas_invalidas() {
    let pool = db::en_memoria().await;
    usuarios::crear(&pool, "ana", "contraseña-larga", false)
        .await
        .unwrap();
    assert!(matches!(
        usuarios::crear(&pool, "ANA", "contraseña-larga", false).await,
        Err(ErrorUsuario::NombreRepetido)
    ));
    assert!(matches!(
        usuarios::crear(&pool, "luis", "1234567", false).await,
        Err(ErrorUsuario::ContrasenaCorta)
    ));
    for nombre in ["a b", "abcdefghijklmnopqrstuvwxyzabcdefg"] {
        assert!(matches!(
            usuarios::crear(&pool, nombre, "contraseña-larga", false).await,
            Err(ErrorUsuario::NombreInvalido)
        ));
    }
}

#[tokio::test]
async fn borra_relaciones_en_cascada() {
    let pool = db::en_memoria().await;
    let id = usuarios::crear(&pool, "luis", "contraseña-larga", false)
        .await
        .unwrap();
    sqlx::query("INSERT INTO animes(titulo) VALUES ('Serie')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO seguimientos(usuario_id, titulo, desde) VALUES (?, 'Serie', 1)")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO progreso(usuario_id, titulo, episodio, segundo, duracion, visto, actualizado) VALUES (?, 'Serie', 1, 0, 0, 0, 1)").bind(id).execute(&pool).await.unwrap();
    usuarios::borrar(&pool, id).await.unwrap();
    for (tabla, consulta) in [
        (
            "seguimientos",
            "SELECT count(*) FROM seguimientos WHERE usuario_id = ?",
        ),
        (
            "progreso",
            "SELECT count(*) FROM progreso WHERE usuario_id = ?",
        ),
    ] {
        let cuenta: i64 = sqlx::query_scalar(consulta)
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(cuenta, 0, "{tabla}");
    }
}

#[tokio::test]
async fn lista_cambia_contrasena_y_detecta_base_vacia() {
    let pool = db::en_memoria().await;
    assert!(!usuarios::hay_usuarios(&pool).await.unwrap());
    let id = usuarios::crear(&pool, "ana", "contraseña-larga", false)
        .await
        .unwrap();
    assert!(usuarios::hay_usuarios(&pool).await.unwrap());
    let lista = usuarios::listar(&pool).await.unwrap();
    assert_eq!(lista.len(), 1);
    assert_eq!(lista[0].nombre, "ana");
    assert!(matches!(
        usuarios::cambiar_contrasena(&pool, id, "1234567").await,
        Err(ErrorUsuario::ContrasenaCorta)
    ));
    usuarios::cambiar_contrasena(&pool, id, "nueva-contraseña")
        .await
        .unwrap();
    assert!(
        usuarios::verificar(&pool, "ana", "contraseña-larga")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        usuarios::verificar(&pool, "ana", "nueva-contraseña")
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test(flavor = "current_thread")]
async fn argon2_no_bloquea_runtime_al_crear_ni_verificar() {
    use std::time::{Duration, Instant};
    let pool = db::en_memoria().await;
    let inicio = Instant::now();
    let mut crear = Box::pin(usuarios::crear(&pool, "admin", "clave-segura", true));
    tokio::select! {
        biased;
        _ = &mut crear => {}
        _ = tokio::task::yield_now() => {}
    }
    assert!(
        inicio.elapsed() < Duration::from_millis(150),
        "el hash bloqueó el runtime"
    );
    crear.await.unwrap();

    let inicio = Instant::now();
    let verificar = tokio::spawn({
        let pool = pool.clone();
        async move {
            usuarios::verificar(&pool, "admin", "clave-segura")
                .await
                .unwrap()
        }
    });
    tokio::task::yield_now().await;
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(
        inicio.elapsed() < Duration::from_millis(150),
        "la verificación bloqueó el runtime"
    );
    assert!(verificar.await.unwrap().is_some());
}
