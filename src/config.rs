use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail};

#[derive(Debug, Clone)]
pub struct Config {
    pub puerto: u16,
    pub db: PathBuf,
    pub anies: PathBuf,
    pub hora_diaria: u32,
    pub pausa: (Duration, Duration),
    pub max_anies: usize,
    pub max_anies_auto: usize,
    pub timeout: Duration,
    pub timeout_auto: Duration,
    pub cookie_segura: bool,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Self::desde(|nombre| std::env::var(nombre).ok())
    }

    pub fn desde(vars: impl Fn(&str) -> Option<String>) -> Result<Self> {
        fn numero<T: std::str::FromStr>(
            vars: &impl Fn(&str) -> Option<String>,
            nombre: &str,
            defecto: T,
        ) -> Result<T>
        where
            T::Err: std::error::Error + Send + Sync + 'static,
        {
            vars(nombre)
                .map(|valor| {
                    valor
                        .parse()
                        .with_context(|| format!("Valor inválido para {nombre}"))
                })
                .unwrap_or(Ok(defecto))
        }

        fn ruta(
            vars: &impl Fn(&str) -> Option<String>,
            nombre: &str,
            defecto: &str,
        ) -> Result<PathBuf> {
            let valor = vars(nombre).unwrap_or_else(|| defecto.to_owned());
            if valor.is_empty() {
                bail!("Valor inválido para {nombre}: la ruta está vacía");
            }
            Ok(PathBuf::from(valor))
        }

        let hora_diaria = numero(&vars, "ANITECA_HORA_DIARIA", 4_u32)?;
        if hora_diaria > 23 {
            bail!("Valor inválido para ANITECA_HORA_DIARIA: debe estar entre 0 y 23");
        }
        let pausa_min = numero(&vars, "ANITECA_PAUSA_MIN", 1_u64)?;
        let pausa_max = numero(&vars, "ANITECA_PAUSA_MAX", 6_u64)?;
        if pausa_min > pausa_max {
            bail!("ANITECA_PAUSA_MIN debe ser menor o igual que ANITECA_PAUSA_MAX");
        }
        let pausa_min = pausa_min
            .checked_mul(60)
            .context("Valor inválido para ANITECA_PAUSA_MIN: desborda segundos")?;
        let pausa_max = pausa_max
            .checked_mul(60)
            .context("Valor inválido para ANITECA_PAUSA_MAX: desborda segundos")?;

        Ok(Self {
            puerto: numero(&vars, "ANITECA_PUERTO", 8080_u16)?,
            db: ruta(&vars, "ANITECA_DB", "/data/aniteca.db")?,
            anies: ruta(&vars, "ANITECA_ANIES", "/opt/ani-es/ani-es")?,
            hora_diaria,
            pausa: (
                Duration::from_secs(pausa_min),
                Duration::from_secs(pausa_max),
            ),
            max_anies: numero(&vars, "ANITECA_MAX_ANIES", 3_usize)?,
            max_anies_auto: numero(&vars, "ANITECA_MAX_ANIES_AUTO", 1_usize)?,
            timeout: Duration::from_secs(numero(&vars, "ANITECA_TIMEOUT_SEG", 20_u64)?),
            timeout_auto: Duration::from_secs(numero(&vars, "ANITECA_TIMEOUT_AUTO_SEG", 60_u64)?),
            cookie_segura: numero(&vars, "ANITECA_COOKIE_SEGURA", false)?,
        })
    }
}

#[cfg(test)]
mod pruebas {
    use std::{path::PathBuf, time::Duration};

    use super::Config;

    #[test]
    fn usa_valores_por_defecto() {
        let config = Config::desde(|_| None).unwrap();

        assert_eq!(config.puerto, 8080);
        assert_eq!(config.db, PathBuf::from("/data/aniteca.db"));
        assert_eq!(config.anies, PathBuf::from("/opt/ani-es/ani-es"));
        assert_eq!(config.hora_diaria, 4);
        assert_eq!(
            config.pausa,
            (Duration::from_secs(60), Duration::from_secs(360))
        );
        assert_eq!(config.max_anies, 3);
        assert_eq!(config.max_anies_auto, 1);
        assert_eq!(config.timeout, Duration::from_secs(20));
        assert_eq!(config.timeout_auto, Duration::from_secs(60));
        assert!(!config.cookie_segura);
    }

    #[test]
    fn puerto_invalido_nombra_variable() {
        let error =
            Config::desde(|nombre| (nombre == "ANITECA_PUERTO").then(|| "abc".into())).unwrap_err();
        assert!(error.to_string().contains("ANITECA_PUERTO"));
    }

    #[test]
    fn rechaza_hora_fuera_de_rango() {
        let error = Config::desde(|nombre| (nombre == "ANITECA_HORA_DIARIA").then(|| "24".into()))
            .unwrap_err();
        assert!(error.to_string().contains("ANITECA_HORA_DIARIA"));
    }

    #[test]
    fn rechaza_pausa_invertida() {
        let error = Config::desde(|nombre| (nombre == "ANITECA_PAUSA_MIN").then(|| "7".into()))
            .unwrap_err();
        assert!(error.to_string().contains("ANITECA_PAUSA_MIN"));
        assert!(error.to_string().contains("ANITECA_PAUSA_MAX"));
    }

    #[test]
    fn rechaza_pausa_que_desborda_segundos() {
        let error = Config::desde(|nombre| {
            (nombre == "ANITECA_PAUSA_MIN" || nombre == "ANITECA_PAUSA_MAX")
                .then(|| u64::MAX.to_string())
        })
        .unwrap_err();
        assert!(error.to_string().contains("ANITECA_PAUSA_MIN"));
    }

    #[test]
    fn cada_valor_invalido_nombra_su_variable() {
        for nombre in [
            "ANITECA_PUERTO",
            "ANITECA_DB",
            "ANITECA_ANIES",
            "ANITECA_HORA_DIARIA",
            "ANITECA_PAUSA_MIN",
            "ANITECA_PAUSA_MAX",
            "ANITECA_MAX_ANIES",
            "ANITECA_MAX_ANIES_AUTO",
            "ANITECA_TIMEOUT_SEG",
            "ANITECA_TIMEOUT_AUTO_SEG",
            "ANITECA_COOKIE_SEGURA",
        ] {
            let invalido = if nombre == "ANITECA_DB" || nombre == "ANITECA_ANIES" {
                ""
            } else {
                "abc"
            };
            let error =
                Config::desde(|clave| (clave == nombre).then(|| invalido.into())).unwrap_err();
            assert!(
                error.to_string().contains(nombre),
                "error de {nombre}: {error}"
            );
        }
    }
}
