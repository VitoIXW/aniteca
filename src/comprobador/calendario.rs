use std::time::Duration;

use chrono::{DateTime, Days, LocalResult, TimeZone};
use rand::{Rng, RngExt};

const SEMANA: i64 = 7 * 24 * 60 * 60;
const SEIS_HORAS: i64 = 6 * 60 * 60;
const DOS_HORAS: i64 = 2 * 60 * 60;
const DOS_DIAS: i64 = 2 * 24 * 60 * 60;

/// Devuelve la siguiente hora local, omitiendo fechas en las que no existe.
pub fn siguiente_diaria<Tz: TimeZone>(ahora: DateTime<Tz>, hora: u32) -> DateTime<Tz> {
    assert!(hora < 24, "la hora diaria debe estar entre 0 y 23");
    let mut dia = ahora.date_naive();
    loop {
        let local = dia.and_hms_opt(hora, 0, 0).expect("hora válida");
        match ahora.timezone().from_local_datetime(&local) {
            LocalResult::Single(fecha) if fecha > ahora => return fecha,
            LocalResult::Ambiguous(primera, segunda) => {
                if primera > ahora {
                    return primera;
                }
                if segunda > ahora {
                    return segunda;
                }
            }
            _ => {}
        }
        dia = dia.checked_add_days(Days::new(1)).expect("fecha válida");
    }
}

pub fn esperando_toca(intervalo: Option<(i64, i64)>, comprobado: Option<i64>, ahora: i64) -> bool {
    let Some((desde, hasta)) = intervalo else {
        return false;
    };
    let inicio = desde.saturating_add(SEMANA).saturating_sub(SEIS_HORAS);
    let fin = hasta.saturating_add(SEMANA).saturating_add(DOS_DIAS);
    ahora >= inicio
        && ahora < fin
        && comprobado.is_none_or(|fecha| ahora.saturating_sub(fecha) > DOS_HORAS)
}

pub fn pausa_aleatoria(min: Duration, max: Duration, rng: &mut impl Rng) -> Duration {
    assert!(min <= max, "la pausa mínima debe ser menor que la máxima");
    let nanos = rng.random_range(min.as_nanos()..=max.as_nanos());
    Duration::new(
        (nanos / 1_000_000_000) as u64,
        (nanos % 1_000_000_000) as u32,
    )
}

#[cfg(test)]
mod pruebas {
    use super::{esperando_toca, pausa_aleatoria, siguiente_diaria};
    use chrono::{FixedOffset, TimeZone};
    use rand::{SeedableRng, rngs::StdRng};
    use std::time::Duration;

    #[test]
    fn calendario_diario_y_zonas_horarias() {
        for offset in [1, 2] {
            let tz = FixedOffset::east_opt(offset * 3600).unwrap();
            let antes = tz.with_ymd_and_hms(2026, 12, 8, 3, 59, 0).unwrap();
            let justo = tz.with_ymd_and_hms(2026, 12, 8, 4, 0, 0).unwrap();
            assert_eq!(siguiente_diaria(antes, 4), justo);
            assert_eq!(
                siguiente_diaria(justo, 4),
                tz.with_ymd_and_hms(2026, 12, 9, 4, 0, 0).unwrap()
            );
        }
    }

    #[test]
    fn calendario_esperando_respeta_ventana_y_antiguedad() {
        let tz = FixedOffset::east_opt(3600).unwrap();
        let ts = |d, h, m| {
            tz.with_ymd_and_hms(2026, 12, d, h, m, 0)
                .unwrap()
                .timestamp()
        };
        let intervalo = Some((ts(8, 16, 0), ts(8, 18, 0)));
        assert!(!esperando_toca(intervalo, Some(ts(15, 6, 0)), ts(15, 9, 0)));
        assert!(esperando_toca(
            intervalo,
            Some(ts(15, 7, 30)),
            ts(15, 10, 30)
        ));
        assert!(!esperando_toca(
            intervalo,
            Some(ts(15, 9, 30)),
            ts(15, 10, 30)
        ));
        assert!(!esperando_toca(
            intervalo,
            Some(ts(15, 7, 30)),
            ts(18, 19, 0)
        ));
        assert!(!esperando_toca(None, None, ts(15, 10, 30)));
    }

    #[test]
    fn calendario_esperando_intervalo_de_un_dia() {
        let tz = FixedOffset::east_opt(3600).unwrap();
        let ts = |d, h, m| {
            tz.with_ymd_and_hms(2026, 12, d, h, m, 0)
                .unwrap()
                .timestamp()
        };
        let intervalo = Some((ts(8, 4, 0), ts(9, 4, 0)));
        assert!(!esperando_toca(intervalo, None, ts(14, 21, 0)));
        assert!(esperando_toca(intervalo, None, ts(14, 22, 30)));
        assert!(esperando_toca(intervalo, None, ts(16, 12, 0)));
        assert!(!esperando_toca(intervalo, None, ts(19, 12, 0)));
    }

    #[test]
    fn pausas_dentro_de_configuracion() {
        for semilla in 0..1000 {
            let mut rng = StdRng::seed_from_u64(semilla);
            let pausa =
                pausa_aleatoria(Duration::from_secs(60), Duration::from_secs(360), &mut rng);
            assert!((Duration::from_secs(60)..=Duration::from_secs(360)).contains(&pausa));
        }
    }
}
