# Aniteca

Servidor web para consultar anime en una red local mediante `ani-es --json`.

## Desarrollo

```bash
cargo run
```

El servidor escucha en `0.0.0.0:8080` por defecto. `GET /salud` responde `ok`.
La configuración se lee de variables `ANITECA_*`; sus valores predeterminados
se definen en `src/config.rs`.
