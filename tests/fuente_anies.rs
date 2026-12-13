use std::{
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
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
    modo: PathBuf,
}

impl Entorno {
    fn nuevo() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("llamadas.log");
        let modo = dir.path().join("modo.txt");
        Self {
            _dir: dir,
            log,
            modo,
        }
    }

    fn fuente(&self, modo: &str, limites: Limites) -> AniEs {
        self.cambiar_modo(modo);
        AniEs::new(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fakes/ani-es"),
            limites,
        )
        .con_entorno(vec![
            ("FALSO_LOG".into(), self.log.to_string_lossy().into_owned()),
            (
                "FALSO_MODO_FICHERO".into(),
                self.modo.to_string_lossy().into_owned(),
            ),
        ])
    }

    fn cambiar_modo(&self, modo: &str) {
        std::fs::write(&self.modo, format!("{modo}\n")).unwrap();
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
async fn fallos_de_ani_es_registran_operacion_titulo_codigo_y_stderr() {
    struct Escritor(Arc<Mutex<Vec<u8>>>);
    impl Write for Escritor {
        fn write(&mut self, datos: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(datos);
            Ok(datos.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let salida = Arc::new(Mutex::new(Vec::new()));
    let copia = salida.clone();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(move || Escritor(copia.clone()))
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let e = Entorno::nuevo();
    let f = e.fuente("error4", limites(Duration::from_secs(2)));
    let _ = f.buscar("consulta").await;
    let _ = f.episodios("Serie").await;
    let _ = f.video("Serie", 1).await;
    let lento = e.fuente("lento", limites(Duration::from_millis(50)));
    let _ = lento.buscar("consulta lenta").await;
    let registro = String::from_utf8(salida.lock().unwrap().clone()).unwrap();
    for operacion in ["buscar", "episodios", "video"] {
        assert!(registro.contains(operacion), "{registro}");
    }
    assert!(registro.contains("consulta"), "{registro}");
    assert!(registro.contains("Serie"), "{registro}");
    assert!(registro.contains("codigo_salida=4"), "{registro}");
    assert!(registro.contains("mensaje final"), "{registro}");
    assert!(registro.contains("tiempo agotado"), "{registro}");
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
            tiempo: Duration::from_secs(1),
            tiempo_auto: Duration::from_secs(1),
        },
    );
    let inicio = Instant::now();
    let resultado = f.buscar("x").await;
    assert!(
        matches!(resultado, Err(FuenteError::TiempoAgotado)),
        "{resultado:?}"
    );
    assert!(inicio.elapsed() < Duration::from_secs(5));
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
    e.cambiar_modo("ok");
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

async fn esperar_nieto(e: &Entorno) -> i32 {
    let limite = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(linea) = e
            .lineas()
            .into_iter()
            .find(|linea| linea.starts_with("nieto\t"))
        {
            return linea.split('\t').nth(1).unwrap().parse().unwrap();
        }
        assert!(
            Instant::now() < limite,
            "el nieto no arrancó: {:?}",
            e.lineas()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn esperar_fin(e: &Entorno) {
    let limite = Instant::now() + Duration::from_secs(10);
    loop {
        if e.lineas().iter().any(|linea| linea.starts_with("fin\t")) {
            return;
        }
        assert!(
            Instant::now() < limite,
            "el script no terminó: {:?}",
            e.lineas()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn pid_existe(pid: i32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

async fn comprobar_pids_terminados(pids: &[i32]) {
    let limite = Instant::now() + Duration::from_secs(5);
    loop {
        if pids.iter().all(|&pid| !pid_existe(pid)) {
            return;
        }
        if Instant::now() >= limite {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let vivos: Vec<_> = pids
        .iter()
        .copied()
        .filter(|&pid| pid_existe(pid))
        .collect();
    for pid in &vivos {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status();
    }
    assert!(vivos.is_empty(), "siguen vivos los procesos {vivos:?}");
}

#[tokio::test]
async fn timeout_mata_todo_el_grupo_de_procesos() {
    let e = Entorno::nuevo();
    let f = e.fuente("nieto", limites(Duration::from_secs(2)));
    let inicio = Instant::now();
    let tarea = tokio::spawn(async move { f.buscar("x").await });
    let nieto = esperar_nieto(&e).await;
    let resultado = tarea.await.unwrap();
    assert!(
        matches!(resultado, Err(FuenteError::TiempoAgotado)),
        "{resultado:?}"
    );
    assert!(inicio.elapsed() < Duration::from_secs(5));
    let hijo = e.lineas()[0].split('\t').nth(1).unwrap().parse().unwrap();
    comprobar_pids_terminados(&[hijo, nieto]).await;
}

#[tokio::test]
async fn nieto_con_tuberias_abiertas_no_bloquea_la_llamada() {
    let e = Entorno::nuevo();
    let f = e.fuente("tuberias_abiertas", limites(Duration::from_secs(3)));
    let inicio = Instant::now();
    let tarea = tokio::spawn(async move { f.buscar("x").await });
    let nieto = esperar_nieto(&e).await;
    esperar_fin(&e).await;
    let respuesta = tokio::time::timeout(Duration::from_secs(5), tarea).await;
    assert!(inicio.elapsed() < Duration::from_secs(5));
    comprobar_pids_terminados(&[nieto]).await;
    assert!(matches!(respuesta, Ok(Ok(Err(FuenteError::Fallo(_))))));
}

#[tokio::test]
async fn cancelar_futuro_mata_hijo_y_nieto() {
    let e = Entorno::nuevo();
    let f = e.fuente("nieto", limites(Duration::from_secs(20)));
    let tarea = tokio::spawn(async move { f.buscar("x").await });
    let nieto = esperar_nieto(&e).await;
    let hijo = e.lineas()[0].split('\t').nth(1).unwrap().parse().unwrap();
    tarea.abort();
    assert!(tarea.await.unwrap_err().is_cancelled());
    comprobar_pids_terminados(&[hijo, nieto]).await;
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
