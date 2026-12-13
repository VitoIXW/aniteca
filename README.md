# Aniteca

Aniteca es una biblioteca web de anime para tu red local. Te permite buscar
series, ver episodios en el navegador, llevar el progreso y los vistos por
usuario y enterarte de los episodios nuevos. Está escrita en Rust (axum,
askama, SQLite) y usa el script [ani-es](https://github.com/Zhuchii/ani-es)
en modo `--json` para obtener episodios y enlaces de vídeo.

> **Importante:** el ani-es original todavía no tiene el modo `--json`.
> Mientras no se acepte el
> [pull request](https://github.com/Zhuchii/ani-es/pull/21), Aniteca usa el
> fork [VitoIXW/ani-es](https://github.com/VitoIXW/ani-es/tree/json-mode-pr),
> rama `json-mode-pr`. La imagen Docker ya lo incluye (submódulo
> `vendor/ani-es`); si ejecutas Aniteca sin Docker, usa ese fork, no el
> original.

## Qué hace

- **Inicio** con el anime que tienes a medias en grande («▶ Continuar») y
  filas de portadas: Continuar viendo, Episodios nuevos, Esperando, Viendo,
  Para ver luego e Historial.
- **Buscar** con resultados en rejilla de portadas.
- **Mi lista** con filtros (Viendo, Esperando, Para ver luego, Con nuevos y
  Vistos: los animes terminados).
- **Ficha** de cada anime con géneros, estudio, temporada, sinopsis,
  temporadas y relacionados y «Te puede gustar»; episodios por páginas de 100
  con progreso, visto y «marcar hasta aquí».
- **Reproductor** con indicador de carga, velocidad de reproducción (0,75× a
  2×), siguiente episodio automático con cuenta atrás y lista de episodios
  cercanos. El progreso se guarda solo y el episodio se marca visto al 90 %.
- **Episodios nuevos**: comprobación diaria de las series que sigues.
- **Varias cuentas** en casa, cada una con su progreso, sus listas y su color
  de acento (carmesí, violeta, ámbar, azul, verde o rosa).
- Pensada para el móvil (barra de pestañas abajo) y funciona también en el
  ordenador.

Los metadatos extra (portadas, géneros, relacionados…) se leen de la ficha
pública de JKAnime y son opcionales: si no están o fallan, todo sigue
funcionando. El diseño está descrito en [DESIGN.md](DESIGN.md).

> **Aviso.** Aniteca es una interfaz para sitios de terceros. No aloja,
> almacena ni distribuye ningún contenido de vídeo: solo consulta esos sitios
> mediante ani-es y reproduce en tu navegador los enlaces que ellos
> devuelven. Comprueba que su uso sea legal donde vives y respeta los
> términos de los sitios consultados.

## Instalación con Docker Compose

1. Crea una carpeta y descarga `compose.example.yaml` como `compose.yaml`:

   ```yaml
   services:
     aniteca:
       image: ghcr.io/vitoixw/aniteca:latest
       container_name: aniteca
       restart: unless-stopped
       ports:
         - "8080:8080"
       volumes:
         - ./datos:/data
       environment:
         TZ: Europe/Madrid
       read_only: true
       tmpfs:
         - /tmp
       cap_drop:
         - ALL
       security_opt:
         - no-new-privileges:true
   ```

2. La imagen se ejecuta con el usuario sin privilegios uid 10001, así que la
   carpeta de datos debe poder escribirla:

   ```bash
   mkdir datos && sudo chown 10001:10001 datos
   docker compose up -d
   ```

3. Abre `http://localhost:8080` (o la IP del equipo en tu red, por ejemplo
   `http://192.0.2.10:8080`).

También sin Compose:

```bash
docker run -d --name aniteca -p 8080:8080 -v aniteca-datos:/data \
  --read-only --tmpfs /tmp ghcr.io/vitoixw/aniteca:latest
```

## Primer arranque

Al abrir la web por primera vez se te pide crear la cuenta inicial. Después
puedes crear más usuarios desde la propia aplicación. La base de datos SQLite
vive en `/data/aniteca.db`; haz copia de la carpeta `datos`.

Si olvidas una contraseña, restablécela desde el servidor (la nueva
contraseña se lee por la entrada estándar):

```bash
docker exec -it aniteca aniteca restablecer admin
```

Si sirves Aniteca detrás de un proxy con HTTPS, activa
`ANITECA_COOKIE_SEGURA=true`.

## Variables de entorno

| Variable | Predeterminado | Descripción |
| --- | --- | --- |
| `ANITECA_PUERTO` | `8080` | Puerto de escucha dentro del contenedor. |
| `ANITECA_DB` | `/data/aniteca.db` | Ruta de la base de datos SQLite. |
| `ANITECA_ANIES` | `/opt/ani-es/ani-es` | Ruta del script ani-es. |
| `ANITECA_HORA_DIARIA` | `4` | Hora local (0 a 23) de la comprobación diaria de episodios nuevos. |
| `ANITECA_PAUSA_MIN` | `1` | Pausa mínima, en minutos, entre series durante la comprobación diaria. |
| `ANITECA_PAUSA_MAX` | `6` | Pausa máxima, en minutos, entre series (debe ser mayor o igual que la mínima). |
| `ANITECA_MAX_ANIES` | `3` | Máximo de procesos ani-es simultáneos. |
| `ANITECA_MAX_ANIES_AUTO` | `1` | Máximo de esos procesos reservado a tareas automáticas (no mayor que `ANITECA_MAX_ANIES`). |
| `ANITECA_TIMEOUT_SEG` | `20` | Tiempo máximo, en segundos, de una consulta a ani-es pedida por un usuario. |
| `ANITECA_TIMEOUT_AUTO_SEG` | `60` | Tiempo máximo, en segundos, de una consulta automática. |
| `ANITECA_COOKIE_SEGURA` | `false` | Marca la cookie de sesión como `Secure` (solo HTTPS). |
| `ANITECA_METADATOS` | `true` | Lee portada, sinopsis y estado de las páginas de JKAnime; `false` lo desactiva. |
| `TZ` | `UTC` | Zona horaria del contenedor; determina la hora de la comprobación diaria. |
| `RUST_LOG` | `info` | Nivel de registros. |

El navegador carga las portadas y el vídeo directamente desde los servidores de JKAnime.

## Nota sobre IPv6

Algunos servidores de vídeo solo completan la conexión TLS por IPv6. Los
contenedores de Docker no tienen IPv6 por defecto: si desde el contenedor
`curl` falla con un enlace de vídeo pero funciona desde el equipo anfitrión,
es esto. El reproductor corre en tu navegador, así que normalmente no
afecta a la reproducción; lo que sí necesita red es ani-es dentro del
contenedor para resolver episodios. Si ves fallos persistentes, activa IPv6
en Docker (`ipv6: true` en `daemon.json` o una red con IPv6 habilitado).

## Desarrollo

```bash
git clone --recurse-submodules https://github.com/VitoIXW/aniteca.git
cd aniteca
cargo test
cargo run
```

Las pruebas usan un ani-es falso (`tests/fakes/ani-es`) y no necesitan el
submódulo. Para ejecutar en local con el ani-es real:
`ANITECA_ANIES=vendor/ani-es/ani-es ANITECA_DB=./datos/aniteca.db cargo run`.

Imagen local: `docker build -t aniteca .`

El submódulo `vendor/ani-es` apunta al fork
[VitoIXW/ani-es](https://github.com/VitoIXW/ani-es) (rama `json-mode-pr`),
que añade el modo `--json` y se ha ofrecido al proyecto original como
[pull request](https://github.com/Zhuchii/ani-es/pull/21). Cuando se acepte,
el submódulo pasará a apuntar al original. Un workflow semanal abre un issue si el original recibe cambios.

## Créditos

- [ani-es](https://github.com/Zhuchii/ani-es), de Zhuchii: el script que
  consulta los sitios de anime. El modo `--json` viene del fork enlazado
  arriba.
- [hls.js](https://github.com/video-dev/hls.js) 1.7.5 (Apache-2.0) para
  reproducir HLS en el navegador; su licencia está en
  `static/LICENSE-hls.js.txt`.
- [Sofia Sans Extra Condensed](https://github.com/lettersoup/Sofia-Sans)
  (SIL Open Font License 1.1) para los títulos; su licencia está en
  `static/fuentes/OFL-sofia-sans.txt`.

## Licencia

[MIT](LICENSE)
