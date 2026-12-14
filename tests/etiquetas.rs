use aniteca::{
    db,
    modelo::{
        animes::{self, Metadatos},
        etiquetas::{self, ErrorEtiqueta},
        progreso, usuarios,
    },
};
use sqlx::SqlitePool;

async fn usuario(pool: &SqlitePool, nombre: &str) -> i64 {
    usuarios::crear(pool, nombre, "clave-segura", false)
        .await
        .unwrap()
}

fn nombres(lista: &[etiquetas::Etiqueta]) -> Vec<&str> {
    lista.iter().map(|e| e.nombre.as_str()).collect()
}

async fn favoritos_id(pool: &SqlitePool, usuario_id: i64) -> i64 {
    etiquetas::listar(pool, usuario_id).await.unwrap()[0].id
}

#[tokio::test]
async fn cada_usuario_tiene_favoritos() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool, "ana").await;
    let lista = etiquetas::listar(&pool, ana).await.unwrap();
    assert_eq!(nombres(&lista), ["Favoritos"]);
    assert!(lista[0].fija);
    assert_eq!(lista[0].total, 0);
}

#[tokio::test]
async fn crear_valida_y_no_repite() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool, "ana").await;
    let id = etiquetas::crear(&pool, ana, "  Fire Force ").await.unwrap();
    let etiqueta = etiquetas::obtener(&pool, ana, id).await.unwrap().unwrap();
    assert_eq!(etiqueta.nombre, "Fire Force");
    assert!(!etiqueta.fija);
    assert!(matches!(
        etiquetas::crear(&pool, ana, "fire force").await,
        Err(ErrorEtiqueta::Repetida)
    ));
    assert!(matches!(
        etiquetas::crear(&pool, ana, "favoritos").await,
        Err(ErrorEtiqueta::Repetida)
    ));
    assert!(matches!(
        etiquetas::crear(&pool, ana, "   ").await,
        Err(ErrorEtiqueta::NombreInvalido)
    ));
    assert!(matches!(
        etiquetas::crear(&pool, ana, &"a".repeat(41)).await,
        Err(ErrorEtiqueta::NombreInvalido)
    ));
    assert!(etiquetas::crear(&pool, ana, &"á".repeat(40)).await.is_ok());
    // Otro usuario sí puede usar el mismo nombre.
    let luis = usuario(&pool, "luis").await;
    assert!(etiquetas::crear(&pool, luis, "Fire Force").await.is_ok());
}

#[tokio::test]
async fn orden_y_mosaico() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool, "ana").await;
    etiquetas::crear(&pool, ana, "Zeta").await.unwrap();
    let accion = etiquetas::crear(&pool, ana, "acción").await.unwrap();
    for titulo in ["E", "c", "A", "d", "B"] {
        animes::guardar_metadatos(
            &pool,
            titulo,
            Metadatos {
                portada: Some(format!("https://img/{titulo}.jpg")),
                ..Metadatos::default()
            },
        )
        .await
        .unwrap();
        etiquetas::poner(&pool, ana, accion, titulo, true)
            .await
            .unwrap();
    }
    let lista = etiquetas::listar(&pool, ana).await.unwrap();
    assert_eq!(nombres(&lista), ["Favoritos", "acción", "Zeta"]);
    assert_eq!(lista[1].total, 5);
    assert_eq!(
        lista[1].portadas,
        [
            "https://img/A.jpg",
            "https://img/B.jpg",
            "https://img/c.jpg",
            "https://img/d.jpg"
        ]
    );
}

#[tokio::test]
async fn poner_y_quitar() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool, "ana").await;
    let ff = etiquetas::crear(&pool, ana, "Fire Force").await.unwrap();
    for titulo in ["Enen 2", "Enen 1"] {
        etiquetas::poner(&pool, ana, ff, titulo, true)
            .await
            .unwrap();
    }
    etiquetas::poner(&pool, ana, ff, "Enen 2", true)
        .await
        .unwrap();
    let titulos: Vec<String> = etiquetas::animes(&pool, ana, ff)
        .await
        .unwrap()
        .into_iter()
        .map(|fila| fila.titulo)
        .collect();
    assert_eq!(titulos, ["Enen 1", "Enen 2"]);
    let marcas: Vec<(String, bool)> = etiquetas::de_anime(&pool, ana, "Enen 1")
        .await
        .unwrap()
        .into_iter()
        .map(|(e, dentro)| (e.nombre, dentro))
        .collect();
    assert_eq!(
        marcas,
        [("Favoritos".into(), false), ("Fire Force".into(), true)]
    );
    etiquetas::poner(&pool, ana, ff, "Enen 1", false)
        .await
        .unwrap();
    assert_eq!(etiquetas::animes(&pool, ana, ff).await.unwrap().len(), 1);
    let fav = favoritos_id(&pool, ana).await;
    etiquetas::poner(&pool, ana, fav, "Enen 2", true)
        .await
        .unwrap();
    assert_eq!(
        etiquetas::favoritos(&pool, ana).await.unwrap()[0].titulo,
        "Enen 2"
    );
}

#[tokio::test]
async fn no_se_toca_la_de_otro() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool, "ana").await;
    let luis = usuario(&pool, "luis").await;
    let suya = etiquetas::crear(&pool, luis, "Suya").await.unwrap();
    assert!(matches!(
        etiquetas::poner(&pool, ana, suya, "X", true).await,
        Err(ErrorEtiqueta::NoExiste)
    ));
    assert!(matches!(
        etiquetas::renombrar(&pool, ana, suya, "Mía").await,
        Err(ErrorEtiqueta::NoExiste)
    ));
    assert!(matches!(
        etiquetas::borrar(&pool, ana, suya).await,
        Err(ErrorEtiqueta::NoExiste)
    ));
    assert!(
        etiquetas::obtener(&pool, ana, suya)
            .await
            .unwrap()
            .is_none()
    );
    let intacta = etiquetas::obtener(&pool, luis, suya)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((intacta.nombre.as_str(), intacta.total), ("Suya", 0));
}

#[tokio::test]
async fn favoritos_es_fija() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool, "ana").await;
    let fav = favoritos_id(&pool, ana).await;
    assert!(matches!(
        etiquetas::renombrar(&pool, ana, fav, "Otra").await,
        Err(ErrorEtiqueta::Fija)
    ));
    assert!(matches!(
        etiquetas::borrar(&pool, ana, fav).await,
        Err(ErrorEtiqueta::Fija)
    ));
    let ff = etiquetas::crear(&pool, ana, "FF").await.unwrap();
    assert!(matches!(
        etiquetas::renombrar(&pool, ana, ff, "favoritos").await,
        Err(ErrorEtiqueta::Repetida)
    ));
    etiquetas::renombrar(&pool, ana, ff, " Fire Force ")
        .await
        .unwrap();
    // Cambiar solo mayúsculas del propio nombre está permitido.
    etiquetas::renombrar(&pool, ana, ff, "FIRE FORCE")
        .await
        .unwrap();
    assert_eq!(
        etiquetas::obtener(&pool, ana, ff)
            .await
            .unwrap()
            .unwrap()
            .nombre,
        "FIRE FORCE"
    );
}

#[tokio::test]
async fn borrar_etiqueta_no_toca_progreso() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool, "ana").await;
    let ff = etiquetas::crear(&pool, ana, "FF").await.unwrap();
    etiquetas::poner(&pool, ana, ff, "Enen", true)
        .await
        .unwrap();
    progreso::marcar(&pool, ana, "Enen", 1, true).await.unwrap();
    etiquetas::borrar(&pool, ana, ff).await.unwrap();
    assert!(etiquetas::obtener(&pool, ana, ff).await.unwrap().is_none());
    assert!(progreso::estados(&pool, ana, "Enen").await.unwrap()[&1].visto);
    let huerfanas: i64 = sqlx::query_scalar("SELECT count(*) FROM anime_etiquetas")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(huerfanas, 0);
}

#[tokio::test]
async fn borrar_usuario_borra_sus_etiquetas() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool, "ana").await;
    let ff = etiquetas::crear(&pool, ana, "FF").await.unwrap();
    etiquetas::poner(&pool, ana, ff, "Enen", true)
        .await
        .unwrap();
    usuarios::borrar(&pool, ana).await.unwrap();
    for consulta in [
        "SELECT count(*) FROM etiquetas",
        "SELECT count(*) FROM anime_etiquetas",
    ] {
        let filas: i64 = sqlx::query_scalar(consulta).fetch_one(&pool).await.unwrap();
        assert_eq!(filas, 0, "{consulta}");
    }
}

#[tokio::test]
async fn mayusculas_con_tilde_tambien_se_repiten() {
    let pool = db::en_memoria().await;
    let ana = usuario(&pool, "ana").await;
    etiquetas::crear(&pool, ana, "Épico").await.unwrap();
    assert!(matches!(
        etiquetas::crear(&pool, ana, "épico").await,
        Err(ErrorEtiqueta::Repetida)
    ));
    let otra = etiquetas::crear(&pool, ana, "Ánime").await.unwrap();
    assert!(matches!(
        etiquetas::renombrar(&pool, ana, otra, "ÉPICO").await,
        Err(ErrorEtiqueta::Repetida)
    ));
    etiquetas::renombrar(&pool, ana, otra, "ánime")
        .await
        .unwrap();
}
