use aniteca::db;
use sqlx::{Row, sqlite::SqlitePoolOptions};

#[tokio::test]
async fn migracion_conserva_datos_de_0_1() {
    let dir = tempfile::tempdir().unwrap();
    let ruta = dir.path().join("aniteca.sqlite");
    let pool = SqlitePoolOptions::new()
        .connect(&format!("sqlite://{}?mode=rwc", ruta.display()))
        .await
        .unwrap();
    let antiguas = dir.path().join("antiguas");
    std::fs::create_dir(&antiguas).unwrap();
    std::fs::copy(
        "migrations/0001_inicial.sql",
        antiguas.join("0001_inicial.sql"),
    )
    .unwrap();
    sqlx::migrate::Migrator::new(antiguas)
        .await
        .unwrap()
        .run(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO usuarios(id, nombre, hash, es_admin, creado) VALUES (1, 'ana', 'hash', 0, 1)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO seguimientos(usuario_id, titulo, desde, esperando) VALUES (1, 'Serie', 2, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO progreso(usuario_id, titulo, episodio, segundo, duracion, visto, actualizado) VALUES (1, 'Serie', 1, 30, 100, 0, 3)").execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO animes(titulo, metadatos) VALUES ('Serie', 123)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::migrate!().run(&pool).await.unwrap();
    let fila = sqlx::query("SELECT u.acento, a.metadatos, (SELECT count(*) FROM seguimientos) AS seguidos, (SELECT count(*) FROM progreso) AS progresos FROM usuarios u CROSS JOIN animes a").fetch_one(&pool).await.unwrap();
    assert_eq!(fila.get::<String, _>("acento"), "carmesi");
    assert_eq!(fila.get::<Option<i64>, _>("metadatos"), None);
    assert_eq!(fila.get::<i64, _>("seguidos"), 1);
    assert_eq!(fila.get::<i64, _>("progresos"), 1);
}

#[tokio::test]
async fn abre_ruta_con_espacio() {
    let dir = tempfile::tempdir().unwrap();
    let ruta = dir.path().join("base con espacio.sqlite");
    let pool = db::abrir(&ruta).await.unwrap();
    let cuenta: i64 = sqlx::query_scalar("SELECT count(*) FROM usuarios")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(cuenta, 0);
}
