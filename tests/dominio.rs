use aniteca::{
    db,
    modelo::{
        animes::{self, Metadatos},
        listas, nuevos, progreso, seguimiento, usuarios as modelo_usuarios,
    },
};
use sqlx::SqlitePool;
use std::time::{Duration, Instant};

async fn usuarios(pool: &SqlitePool) -> (i64, i64) {
    for nombre in ["ana", "luis"] {
        sqlx::query(
            "INSERT INTO usuarios(nombre, hash, es_admin, creado) VALUES (?, 'hash', 0, 0)",
        )
        .bind(nombre)
        .execute(pool)
        .await
        .unwrap();
    }
    (1, 2)
}

#[tokio::test]
async fn anime_conserva_total_anterior_y_metadatos() {
    let pool = db::en_memoria().await;
    assert!(animes::obtener(&pool, "One Piece").await.unwrap().is_none());
    animes::asegurar(&pool, "One Piece").await.unwrap();
    assert_eq!(
        animes::actualizar_total(&pool, "One Piece", 1154, Some("Serie"))
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        animes::actualizar_total(&pool, "One Piece", 1155, Some("Serie"))
            .await
            .unwrap(),
        Some(1154)
    );
    animes::guardar_metadatos(
        &pool,
        "One Piece",
        Metadatos {
            estado: Some("En emisión".into()),
            portada: Some("/data/portada.jpg".into()),
            sinopsis: Some("Aventura".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    animes::marcar_nuevo_detectado(&pool, "One Piece", 1154, 1155)
        .await
        .unwrap();
    let anime = animes::obtener(&pool, "One Piece").await.unwrap().unwrap();
    assert_eq!(anime.total, 1155);
    assert_eq!(anime.tipo.as_deref(), Some("Serie"));
    assert_eq!(anime.estado.as_deref(), Some("En emisión"));
    assert_eq!(anime.nuevo_desde, Some(1154));
    assert_eq!(anime.nuevo_hasta, Some(1155));
    assert!(anime.comprobado.is_some());
    assert!(anime.metadatos.is_some());
}

#[tokio::test]
async fn seguir_y_esperar_son_independientes_por_usuario() {
    let pool = db::en_memoria().await;
    let (ana, luis) = usuarios(&pool).await;
    seguimiento::marcar_esperando(&pool, ana, "One Piece", true)
        .await
        .unwrap();
    assert_eq!(
        seguimiento::marca(&pool, ana, "One Piece").await.unwrap(),
        seguimiento::Marca {
            viendo: true,
            esperando: true,
            luego: false,
        }
    );
    assert_eq!(
        seguimiento::marca(&pool, luis, "One Piece").await.unwrap(),
        seguimiento::Marca {
            viendo: false,
            esperando: false,
            luego: false,
        }
    );
    assert_eq!(
        seguimiento::viendo(&pool, ana).await.unwrap(),
        vec!["One Piece"]
    );
    assert_eq!(
        seguimiento::viendo_por_alguien(&pool).await.unwrap(),
        vec!["One Piece"]
    );
    assert_eq!(
        seguimiento::esperando_por_alguien(&pool).await.unwrap(),
        vec!["One Piece"]
    );
    seguimiento::marcar_viendo(&pool, ana, "One Piece", false)
        .await
        .unwrap();
    assert_eq!(
        seguimiento::marca(&pool, ana, "One Piece").await.unwrap(),
        seguimiento::Marca {
            viendo: false,
            esperando: false,
            luego: false,
        }
    );
}

#[tokio::test]
async fn continuar_respeta_umbral_episodio_y_total() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    assert_eq!(
        progreso::continuar(&pool, ana, "One Piece", 0)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        progreso::continuar(&pool, ana, "One Piece", 1155)
            .await
            .unwrap(),
        Some(progreso::Continuar {
            episodio: 1,
            segundo: 0.0
        })
    );
    progreso::guardar(&pool, ana, "One Piece", 1050, 902.0, 1440.0)
        .await
        .unwrap();
    assert_eq!(
        progreso::continuar(&pool, ana, "One Piece", 1155)
            .await
            .unwrap(),
        Some(progreso::Continuar {
            episodio: 1050,
            segundo: 902.0
        })
    );
    progreso::guardar(&pool, ana, "One Piece", 1050, 1300.0, 1440.0)
        .await
        .unwrap();
    assert!(progreso::estados(&pool, ana, "One Piece").await.unwrap()[&1050].visto);
    assert_eq!(
        progreso::continuar(&pool, ana, "One Piece", 1155)
            .await
            .unwrap(),
        Some(progreso::Continuar {
            episodio: 1051,
            segundo: 0.0
        })
    );
    assert_eq!(
        progreso::continuar(&pool, ana, "One Piece", 1050)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn marcado_masivo_y_aislamiento() {
    let pool = db::en_memoria().await;
    let (ana, luis) = usuarios(&pool).await;
    progreso::marcar_hasta(&pool, ana, "One Piece", 1049)
        .await
        .unwrap();
    let estados = progreso::estados(&pool, ana, "One Piece").await.unwrap();
    assert_eq!(estados.len(), 1049);
    assert!(estados.values().all(|e| e.visto));
    assert!(!estados.contains_key(&1050));
    assert!(
        progreso::estados(&pool, luis, "One Piece")
            .await
            .unwrap()
            .is_empty()
    );
    let inicio = Instant::now();
    progreso::marcar_todo(&pool, ana, "One Piece", 1155)
        .await
        .unwrap();
    let estados = progreso::estados(&pool, ana, "One Piece").await.unwrap();
    assert_eq!(estados.len(), 1155);
    assert!(estados.values().all(|e| e.visto));
    progreso::desmarcar_todo(&pool, ana, "One Piece")
        .await
        .unwrap();
    assert!(inicio.elapsed() < Duration::from_secs(1));
    assert!(
        progreso::estados(&pool, ana, "One Piece")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn nuevos_solo_para_seguidores_y_visto_los_retira() {
    let pool = db::en_memoria().await;
    let (ana, luis) = usuarios(&pool).await;
    seguimiento::marcar_viendo(&pool, ana, "One Piece", true)
        .await
        .unwrap();
    nuevos::registrar(&pool, "One Piece", 1154, 1155)
        .await
        .unwrap();
    assert_eq!(
        nuevos::de_usuario(&pool, ana).await.unwrap(),
        vec![("One Piece".into(), vec![1154, 1155])]
    );
    assert!(nuevos::de_usuario(&pool, luis).await.unwrap().is_empty());
    progreso::guardar(&pool, ana, "One Piece", 1154, 95.0, 100.0)
        .await
        .unwrap();
    assert_eq!(
        nuevos::de_usuario(&pool, ana).await.unwrap()[0].1,
        vec![1155]
    );
    progreso::marcar(&pool, ana, "One Piece", 1154, false)
        .await
        .unwrap();
    assert_eq!(
        nuevos::de_usuario(&pool, ana).await.unwrap()[0].1,
        vec![1155]
    );
    nuevos::descartar(&pool, ana, "One Piece").await.unwrap();
    assert!(nuevos::de_usuario(&pool, ana).await.unwrap().is_empty());
}

#[tokio::test]
async fn continuar_elige_ultima_actualizacion_aunque_sea_episodio_menor() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    progreso::guardar(&pool, ana, "Serie", 3, 10.0, 100.0)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "Serie", 1, 25.0, 100.0)
        .await
        .unwrap();
    assert_eq!(
        progreso::continuar(&pool, ana, "Serie", 3).await.unwrap(),
        Some(progreso::Continuar {
            episodio: 1,
            segundo: 25.0
        })
    );
}

#[tokio::test]
async fn continuar_tras_marcados_masivos_sigue_el_ultimo_del_rango() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    progreso::guardar(&pool, ana, "One Piece", 1155, 25.0, 100.0)
        .await
        .unwrap();
    progreso::marcar_hasta(&pool, ana, "One Piece", 1049)
        .await
        .unwrap();
    assert_eq!(
        progreso::continuar(&pool, ana, "One Piece", 1155)
            .await
            .unwrap(),
        Some(progreso::Continuar {
            episodio: 1050,
            segundo: 0.0
        })
    );
    progreso::marcar_todo(&pool, ana, "One Piece", 1155)
        .await
        .unwrap();
    assert_eq!(
        progreso::continuar(&pool, ana, "One Piece", 1155)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn desmarcar_todo_reinicia_tras_marcado_parcial_o_completo() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    progreso::marcar_hasta(&pool, ana, "One Piece", 1049)
        .await
        .unwrap();
    progreso::desmarcar_todo(&pool, ana, "One Piece")
        .await
        .unwrap();
    assert_eq!(
        progreso::continuar(&pool, ana, "One Piece", 1155)
            .await
            .unwrap(),
        Some(progreso::Continuar {
            episodio: 1,
            segundo: 0.0
        })
    );
    progreso::marcar_todo(&pool, ana, "One Piece", 1155)
        .await
        .unwrap();
    progreso::desmarcar_todo(&pool, ana, "One Piece")
        .await
        .unwrap();
    assert_eq!(
        progreso::continuar(&pool, ana, "One Piece", 1155)
            .await
            .unwrap(),
        Some(progreso::Continuar {
            episodio: 1,
            segundo: 0.0
        })
    );
}

#[tokio::test]
async fn guardar_despues_de_marcar_hasta_conserva_visto_y_actualiza_posicion() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    progreso::marcar_hasta(&pool, ana, "One Piece", 10)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "One Piece", 3, 100.0, 1000.0)
        .await
        .unwrap();
    let estado = progreso::estados(&pool, ana, "One Piece").await.unwrap()[&3];
    assert!(estado.visto);
    assert_eq!(estado.segundo, 100.0);
    assert_eq!(estado.duracion, 1000.0);
    assert_eq!(
        progreso::continuar(&pool, ana, "One Piece", 1155)
            .await
            .unwrap(),
        // Segunda vista empezada: se retoma donde va, no salta al siguiente.
        Some(progreso::Continuar {
            episodio: 3,
            segundo: 100.0
        })
    );
}

#[tokio::test]
async fn guardar_desde_cero_no_desmarca_un_episodio_visto() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    progreso::marcar(&pool, ana, "One Piece", 5, true)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "One Piece", 5, 0.0, 1440.0)
        .await
        .unwrap();
    let estado = progreso::estados(&pool, ana, "One Piece").await.unwrap()[&5];
    assert!(estado.visto);
    assert_eq!(estado.segundo, 0.0);
    assert_eq!(estado.duracion, 1440.0);
    progreso::marcar(&pool, ana, "One Piece", 5, false)
        .await
        .unwrap();
    assert!(!progreso::estados(&pool, ana, "One Piece").await.unwrap()[&5].visto);
}

#[tokio::test]
async fn luego_excluye_viendo() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    for (titulo, esperando) in [("Serie A", false), ("Serie B", true)] {
        seguimiento::marcar_luego(&pool, ana, titulo, true)
            .await
            .unwrap();
        assert!(seguimiento::marca(&pool, ana, titulo).await.unwrap().luego);
        if esperando {
            seguimiento::marcar_esperando(&pool, ana, titulo, true)
                .await
                .unwrap();
        } else {
            seguimiento::marcar_viendo(&pool, ana, titulo, true)
                .await
                .unwrap();
        }
        let marca = seguimiento::marca(&pool, ana, titulo).await.unwrap();
        assert!(marca.viendo);
        assert!(!marca.luego);
        assert_eq!(marca.esperando, esperando);
    }
}

#[tokio::test]
async fn primer_progreso_quita_luego() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    seguimiento::marcar_luego(&pool, ana, "Serie", true)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "Serie", 1, 30.0, 100.0)
        .await
        .unwrap();
    let marca = seguimiento::marca(&pool, ana, "Serie").await.unwrap();
    assert!(!marca.luego);
    assert!(!marca.viendo);
}

#[tokio::test]
async fn marcar_visto_quita_luego() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    for accion in ["marcar", "hasta", "todo"] {
        seguimiento::marcar_luego(&pool, ana, "Serie", true)
            .await
            .unwrap();
        match accion {
            "marcar" => progreso::marcar(&pool, ana, "Serie", 2, true)
                .await
                .unwrap(),
            "hasta" => progreso::marcar_hasta(&pool, ana, "Serie", 2)
                .await
                .unwrap(),
            _ => progreso::marcar_todo(&pool, ana, "Serie", 3).await.unwrap(),
        }
        assert!(
            !seguimiento::marca(&pool, ana, "Serie").await.unwrap().luego,
            "{accion}"
        );
    }
}

#[tokio::test]
async fn comprobador_ignora_luego() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    seguimiento::marcar_luego(&pool, ana, "Serie", true)
        .await
        .unwrap();
    assert!(
        seguimiento::viendo_por_alguien(&pool)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        seguimiento::esperando_por_alguien(&pool)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn acento_por_defecto_y_cambio() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    assert_eq!(
        modelo_usuarios::acento(&pool, ana).await.unwrap(),
        "carmesi"
    );
    modelo_usuarios::cambiar_acento(&pool, ana, "violeta")
        .await
        .unwrap();
    assert_eq!(
        modelo_usuarios::acento(&pool, ana).await.unwrap(),
        "violeta"
    );
    assert!(
        modelo_usuarios::cambiar_acento(&pool, ana, "negro")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn continuar_sin_seguimiento() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    animes::actualizar_total(&pool, "Serie A", 3, None)
        .await
        .unwrap();
    animes::actualizar_total(&pool, "Serie B", 2, None)
        .await
        .unwrap();
    animes::actualizar_total(&pool, "Serie C", 1, None)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "Serie A", 1, 30.0, 100.0)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "Serie B", 1, 95.0, 100.0)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "Serie C", 1, 95.0, 100.0)
        .await
        .unwrap();
    let filas = listas::continuar_viendo(&pool, ana, 10).await.unwrap();
    assert_eq!(filas.len(), 2);
    assert!(
        filas
            .iter()
            .any(|f| f.titulo == "Serie A" && f.episodio == Some(1) && f.segundo == 30.0)
    );
    assert!(
        filas
            .iter()
            .any(|f| f.titulo == "Serie B" && f.episodio == Some(2) && f.segundo == 0.0)
    );
}

#[tokio::test]
async fn historial_ordenado() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    progreso::guardar(&pool, ana, "Primera", 1, 10.0, 100.0)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "Segunda", 2, 20.0, 100.0)
        .await
        .unwrap();
    let filas = listas::historial(&pool, ana, 10).await.unwrap();
    assert_eq!(
        filas.iter().map(|f| f.titulo.as_str()).collect::<Vec<_>>(),
        vec!["Segunda", "Primera"]
    );
    assert_eq!(filas[0].episodio, Some(2));
}

#[tokio::test]
async fn metadatos_json_invalido_es_vacio() {
    let pool = db::en_memoria().await;
    animes::asegurar(&pool, "Serie").await.unwrap();
    sqlx::query("UPDATE animes SET generos = 'no json' WHERE titulo = 'Serie'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        animes::obtener(&pool, "Serie")
            .await
            .unwrap()
            .unwrap()
            .generos
            .is_empty()
    );
}

#[tokio::test]
async fn hasta_aqui_desmarca_los_posteriores() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    progreso::marcar_todo(&pool, ana, "Serie", 24)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "Serie", 20, 30.0, 100.0)
        .await
        .unwrap();
    progreso::marcar_hasta(&pool, ana, "Serie", 16)
        .await
        .unwrap();
    let estados = progreso::estados(&pool, ana, "Serie").await.unwrap();
    for ep in 1..=16 {
        assert!(estados[&ep].visto, "ep {ep}");
    }
    for ep in 17..=24 {
        assert!(!estados[&ep].visto, "ep {ep}");
    }
    assert_eq!(estados[&20].segundo, 30.0);
    assert_eq!(
        progreso::continuar(&pool, ana, "Serie", 24).await.unwrap(),
        Some(progreso::Continuar {
            episodio: 17,
            segundo: 0.0
        })
    );
}

#[tokio::test]
async fn volver_a_ver_continua_la_segunda_vista() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    progreso::marcar_todo(&pool, ana, "Serie", 3).await.unwrap();
    assert_eq!(
        progreso::continuar(&pool, ana, "Serie", 3).await.unwrap(),
        None
    );
    progreso::guardar(&pool, ana, "Serie", 1, 300.0, 1400.0)
        .await
        .unwrap();
    assert_eq!(
        progreso::continuar(&pool, ana, "Serie", 3).await.unwrap(),
        Some(progreso::Continuar {
            episodio: 1,
            segundo: 300.0
        })
    );
    let fila = listas::continuar_viendo(&pool, ana, 10).await.unwrap();
    assert_eq!(fila.len(), 1);
    assert_eq!((fila[0].episodio, fila[0].segundo), (Some(1), 300.0));
    progreso::guardar(&pool, ana, "Serie", 1, 1350.0, 1400.0)
        .await
        .unwrap();
    assert_eq!(
        progreso::continuar(&pool, ana, "Serie", 3).await.unwrap(),
        Some(progreso::Continuar {
            episodio: 2,
            segundo: 0.0
        })
    );
}

#[tokio::test]
async fn marcar_visto_pone_el_segundo_a_cero() {
    let pool = db::en_memoria().await;
    let (ana, _) = usuarios(&pool).await;
    progreso::guardar(&pool, ana, "Serie", 5, 300.0, 1440.0)
        .await
        .unwrap();
    progreso::guardar(&pool, ana, "Serie", 6, 300.0, 1440.0)
        .await
        .unwrap();
    progreso::marcar(&pool, ana, "Serie", 5, true)
        .await
        .unwrap();
    progreso::marcar_hasta(&pool, ana, "Serie", 6)
        .await
        .unwrap();
    let estados = progreso::estados(&pool, ana, "Serie").await.unwrap();
    assert_eq!(estados[&5].segundo, 0.0);
    assert_eq!(estados[&6].segundo, 0.0);
}

#[tokio::test]
async fn al_concluir_por_metadatos_se_quita_el_seguimiento() {
    let pool = db::en_memoria().await;
    let (ana, luis) = usuarios(&pool).await;
    let estado = |texto: &str| Metadatos {
        estado: Some(texto.into()),
        ..Metadatos::default()
    };
    animes::actualizar_total(&pool, "Serie", 3, Some("tv"))
        .await
        .unwrap();
    animes::guardar_metadatos(&pool, "Serie", estado("En emisión"))
        .await
        .unwrap();
    // Ana lo ve entero mientras se emite; Luis va por la mitad.
    seguimiento::marcar_esperando(&pool, ana, "Serie", true)
        .await
        .unwrap();
    progreso::marcar_todo(&pool, ana, "Serie", 3).await.unwrap();
    seguimiento::marcar_viendo(&pool, luis, "Serie", true)
        .await
        .unwrap();
    progreso::marcar_hasta(&pool, luis, "Serie", 1)
        .await
        .unwrap();
    assert!(
        seguimiento::marca(&pool, ana, "Serie")
            .await
            .unwrap()
            .esperando
    );
    animes::guardar_metadatos(&pool, "Serie", estado("Concluido"))
        .await
        .unwrap();
    assert!(
        !seguimiento::marca(&pool, ana, "Serie")
            .await
            .unwrap()
            .viendo
    );
    assert!(
        seguimiento::marca(&pool, luis, "Serie")
            .await
            .unwrap()
            .viendo
    );
    // Si después lo marca a propósito para volver a verlo, refrescar los
    // metadatos no se lo quita.
    seguimiento::marcar_viendo(&pool, ana, "Serie", true)
        .await
        .unwrap();
    animes::guardar_metadatos(&pool, "Serie", estado("Concluido"))
        .await
        .unwrap();
    assert!(
        seguimiento::marca(&pool, ana, "Serie")
            .await
            .unwrap()
            .viendo
    );
}
