use std::{
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::{Duration, Instant},
};

use aniteca::fuente::{
    Fuente, FuenteError,
    anies::{AniEs, Limites},
};
use tempfile::TempDir;

struct Entorno {
    _dir: TempDir,
    log: PathBuf,
}

impl Entorno {
    fn nuevo() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("llamadas.log");
        Self { _dir: dir, log }
    }

    fn fuente(&self, modo: &str, limites: Limites) -> AniEs {
        let script = self._dir.path().join("ani-es");
        let falso = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fakes/ani-es");
        std::fs::write(
            &script,
            format!(
                "#!/usr/bin/env bash\nFALSO_LOG='{}' FALSO_MODO='{modo}' exec '{}' \"$@\"\n",
                self.log.display(),
                falso.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        AniEs::new(script, limites)
    }

    fn lineas(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

fn limites(tiempo: Duration) -> Limites {
    Limites {
        max_total: 3,
        max_auto: 1,
        tiempo,
        tiempo_auto: tiempo,
    }
}

#[tokio::test]
async fn argumentos_json_y_respuestas_se_conservan() {
    let e = Entorno::nuevo();
    let f = e.fuente("ok", limites(Duration::from_secs(2)));
    assert_eq!(
        f.buscar("one piece").await.unwrap(),
        vec!["One Piece", "Otro anime"]
    );
    let episodios = f.episodios("Fate/Zero").await.unwrap();
    assert_eq!((episodios.total, episodios.tipo.as_str()), (24, "Serie"));
    let video = f.video("Fate/Zero", 7).await.unwrap();
    assert_eq!(
        (video.url.as_str(), video.tipo.as_str()),
        ("https://aniteca.example/video", "mp4")
    );
    let lineas = e.lineas();
    assert!(lineas[0].contains("\t--json\tbuscar\tone piece\t"));
    assert!(lineas[2].contains("\t--json\tepisodios\tFate/Zero\t"));
    assert!(lineas[4].contains("\t--json\tvideo\tFate/Zero\t7\t"));
}

#[tokio::test]
async fn codigos_y_json_invalido_se_traducen() {
    for modo in ["error2", "error3", "error4", "basura"] {
        let e = Entorno::nuevo();
        let error = e
            .fuente(modo, limites(Duration::from_secs(2)))
            .buscar("x")
            .await
            .unwrap_err();
        match (modo, error) {
            ("error2", FuenteError::Uso(m))
            | ("error3", FuenteError::NoEncontrado(m))
            | ("error4", FuenteError::Fallo(m)) => assert_eq!(m, "mensaje final"),
            ("basura", FuenteError::Fallo(_)) => {}
            (_, otro) => panic!("error inesperado: {otro:?}"),
        }
    }
}

#[tokio::test]
async fn timeout_mata_proceso_y_libera_permiso() {
    let e = Entorno::nuevo();
    let f = e.fuente(
        "lento",
        Limites {
            max_total: 1,
            max_auto: 1,
            tiempo: Duration::from_millis(200),
            tiempo_auto: Duration::from_millis(200),
        },
    );
    let inicio = Instant::now();
    assert!(matches!(
        f.buscar("x").await,
        Err(FuenteError::TiempoAgotado)
    ));
    assert!(inicio.elapsed() < Duration::from_secs(2));
    let pid: i32 = e.lineas()[0].split('\t').nth(1).unwrap().parse().unwrap();
    let limite = Instant::now() + Duration::from_secs(2);
    loop {
        if !std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
        {
            break;
        }
        assert!(Instant::now() < limite, "el proceso {pid} sigue vivo");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    e.fuente("ok", limites(Duration::from_secs(1)));
    assert_eq!(
        f.buscar("x").await.unwrap(),
        vec!["One Piece", "Otro anime"]
    );
    assert_eq!(
        e.lineas()
            .iter()
            .filter(|l| l.starts_with("inicio"))
            .count(),
        2
    );
}

#[tokio::test]
async fn entorno_es_aislado_y_stdin_es_dev_null() {
    let e = Entorno::nuevo();
    let f = e.fuente("ok", limites(Duration::from_secs(2)));
    f.buscar("x").await.unwrap();
    f.buscar("y").await.unwrap();
    let inicios: Vec<_> = e
        .lineas()
        .into_iter()
        .filter(|l| l.starts_with("inicio"))
        .collect();
    let campos: Vec<Vec<_>> = inicios.iter().map(|l| l.split('\t').collect()).collect();
    for c in &campos {
        assert_eq!(c[4], "si");
        assert!(!std::path::Path::new(c[2]).exists());
        assert!(!std::path::Path::new(c[3]).exists());
        assert_ne!(c[2], c[3]);
    }
    assert_ne!(campos[0][2], campos[1][2]);
}

async fn esperar_inicios(e: &Entorno, minimo: usize) {
    let limite = Instant::now() + Duration::from_secs(3);
    loop {
        if e.lineas()
            .iter()
            .filter(|l| l.starts_with("inicio"))
            .count()
            >= minimo
        {
            return;
        }
        assert!(
            Instant::now() < limite,
            "no arrancaron {minimo} procesos: {:?}",
            e.lineas()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn automaticas_y_usuarios_respetan_ambos_semaforos() {
    let e = Entorno::nuevo();
    let f = e.fuente("lento", limites(Duration::from_secs(2)));
    let auto = f.automatica();
    let mut tareas = Vec::new();
    for _ in 0..3 {
        let a = auto.clone();
        tareas.push(tokio::spawn(async move { a.buscar("auto").await }));
    }
    esperar_inicios(&e, 1).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        e.lineas()
            .iter()
            .filter(|l| l.starts_with("inicio"))
            .count(),
        1
    );
    for _ in 0..3 {
        let u = f.clone();
        tareas.push(tokio::spawn(async move { u.buscar("usuario").await }));
    }
    esperar_inicios(&e, 3).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        e.lineas()
            .iter()
            .filter(|l| l.starts_with("inicio"))
            .count(),
        3
    );
    for tarea in tareas {
        let _ = tarea.await.unwrap();
    }
    assert_eq!(
        e.lineas()
            .iter()
            .filter(|l| l.starts_with("inicio"))
            .count(),
        6
    );
}

#[tokio::test]
async fn cuatro_usuarios_no_superan_tres_procesos_simultaneos() {
    let e = Entorno::nuevo();
    let f = e.fuente("lento", limites(Duration::from_secs(1)));
    let mut tareas = Vec::new();
    for _ in 0..4 {
        let u = f.clone();
        tareas.push(tokio::spawn(async move { u.buscar("x").await }));
    }
    esperar_inicios(&e, 3).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        e.lineas()
            .iter()
            .filter(|l| l.starts_with("inicio"))
            .count(),
        3
    );
    for tarea in tareas {
        let _ = tarea.await.unwrap();
    }
    assert_eq!(
        e.lineas()
            .iter()
            .filter(|l| l.starts_with("inicio"))
            .count(),
        4
    );
}

#[tokio::test]
async fn fuente_falsa_configurable_y_contada() {
    use aniteca::fuente::falsa::FuenteFalsa;
    let f = FuenteFalsa::new()
        .con_anime("Serie", 12, "Serie")
        .con_video("Serie", 2, "https://aniteca.example/2");
    assert_eq!(f.buscar("Ser").await.unwrap(), vec!["Serie"]);
    assert_eq!(f.episodios("Serie").await.unwrap().total, 12);
    assert_eq!(
        f.video("Serie", 2).await.unwrap().url,
        "https://aniteca.example/2"
    );
    assert_eq!(f.llamadas_buscar(), 1);
    assert_eq!(f.llamadas_episodios(), 1);
    assert_eq!(f.llamadas_video(), 1);
}

#[tokio::test]
async fn automatica_usa_su_propio_tiempo() {
    let e = Entorno::nuevo();
    let f = e.fuente(
        "lento",
        Limites {
            max_total: 2,
            max_auto: 1,
            tiempo: Duration::from_secs(2),
            tiempo_auto: Duration::from_millis(200),
        },
    );
    let inicio = Instant::now();
    assert!(matches!(
        f.automatica().buscar("x").await,
        Err(FuenteError::TiempoAgotado)
    ));
    assert!(inicio.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn fuente_falsa_propaga_error_configurado() {
    use aniteca::fuente::falsa::FuenteFalsa;
    let f = FuenteFalsa::new().fallar_con(FuenteError::Fallo("fallo simulado".into()));
    assert_eq!(
        f.buscar("x").await.unwrap_err(),
        FuenteError::Fallo("fallo simulado".into())
    );
    assert_eq!(f.llamadas_buscar(), 1);
}
