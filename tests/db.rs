use aniteca::db;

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
