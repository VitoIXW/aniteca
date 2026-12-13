# Diseño de Aniteca

Sistema visual de Aniteca a partir de la versión 0.2. Producto y principios:
[PRODUCT.md](PRODUCT.md). Todo lo que se construya en `templates/` y `static/`
sigue este documento.

## Idea

**Una sala de cine en casa con la cartelera en la pared.** Las portadas son el
contenido y el color; la interfaz es negra y se aparta. Lo que estás viendo
manda: siempre arriba, grande y a un toque.

Firma propia (lo que no es «otra web de streaming»): **los números de
episodio como rótulos**. Como no hay miniaturas de episodio, el número se
compone en grande, en la fuente condensada, como el rótulo de una claqueta o
la parrilla de una cadena: `EP 37`. Aparece en el héroe, en las filas de la
ficha, en el reproductor y en la cuenta atrás del siguiente episodio. Junto a
ella, la **línea de progreso en el borde inferior de cada portada**, en el
color de acento.

## Escena física y modo

Móvil en la mano, de noche o en una habitación con poca luz; a veces el PC.
Por eso el fondo es **oscuro**. Superficies de tipo *Operate* (navegar,
elegir, seguir viendo): controles estándar, navegación conocida; el mundo
aporta tipografía, paleta, densidad y la firma.

## Color

Estrategia: **neutros tintados + un acento** que hace trabajos concretos
(progreso, selección, estado activo, logotipo, acción principal sobre fondo
oscuro). Las portadas ponen el resto del color.

| Token (variable CSS) | Valor | Uso |
| --- | --- | --- |
| `--fondo` | `#0b0b0f` | Fondo de página |
| `--superficie` | `#15151c` | Tarjetas, filas de episodio, menús |
| `--superficie-2` | `#1f1f29` | Chips, campos, estado pulsado |
| `--borde` | `#ffffff1a` | Separadores |
| `--texto` | `#f3f3f6` | Texto principal |
| `--texto-2` | `#b4b4c0` | Texto secundario (contraste ≥ 4.5:1 sobre `--fondo`) |
| `--acento` | por usuario, por defecto `#e11d48` | Ver arriba |
| `--sobre-acento` | `#ffffff` | Texto sobre el acento |
| `--error` | `#f87171` | Mensajes de error |
| `--aviso` | `#fbbf24` | Avisos (datos no actualizados) |

Acentos disponibles (clave → color): `carmesi` #e11d48, `violeta` #8b5cf6,
`ambar` #f59e0b, `azul` #3b82f6, `verde` #10b981, `rosa` #ec4899. Se aplica
con `style="--acento: …"` en `<html>`. El texto sobre el acento es blanco solo
con `carmesi`; con los demás es negro (`--sobre-acento: #0b0b0f`), para
mantener contraste ≥ 4.5:1. El acento como color de texto sobre `--fondo` no
llega a 4.5:1 con carmesí: úsalo en iconos, bordes y rótulos grandes; en texto
pequeño, `--texto` o el acento aclarado (`color-mix(in srgb, var(--acento)
55%, #fff)`).

El botón principal **«▶ Continuar / Ver»** es **blanco con texto negro** (lo
más visible sobre portadas de cualquier color); el acento queda para estado y
progreso.

## Tipografía

- **Rótulo** (logotipo, títulos grandes, números de episodio, nombres de
  fila): *Sofia Sans Extra Condensed* 700/800, servida desde
  `static/fuentes/` (OFL; licencia en `static/fuentes/OFL-sofia-sans.txt`).
  Mayúsculas solo en el logotipo y en `EP`.
- **Texto e interfaz**: pila del sistema
  `system-ui, -apple-system, "Segoe UI", Roboto, sans-serif`.
- Números con `font-variant-numeric: tabular-nums` en tiempos y progreso.

Escala (rem): 0.75 · 0.875 · 1 (base 16 px) · 1.125 · 1.375 · 1.75 · 2.25 ·
3 (rótulo del héroe en escritorio). Títulos con `text-wrap: balance`;
interletraje mínimo -0.02em en el rótulo.

## Espacio y forma

- Unidad 4 px; espaciados 4 · 8 · 12 · 16 · 24 · 32 · 48.
- Margen lateral de página: 16 px en móvil, 32 px en ≥ 700 px, 48 px en
  ≥ 1200 px; el contenido no tiene ancho máximo salvo formularios (28rem) y
  sinopsis (65ch).
- Radios: portadas 6 px, botones 8 px, chips 999 px, menús 12 px.
- Sombras solo en menús y capas sobre el vídeo: `0 8px 24px #0009`.

## Componentes (clase CSS → qué es)

- `.barra-superior`: logotipo «ANITECA» en rótulo con el acento; en ≥ 1024 px (PC),
  enlaces Inicio / Buscar / Mi lista / Cuenta y campo de búsqueda.
- `.pestanas`: barra inferior fija en < 1024 px (móvil y tablet) con 4 pestañas (icono SVG +
  texto), la activa con el icono en `--acento` y el texto en `--texto` con `aria-current="page"`; respeta
  `env(safe-area-inset-bottom)`. El `<main>` deja hueco para ella.
- `.heroe`: portada a todo el ancho (altura 62vh en móvil, máx. 520 px; en
  escritorio la portada ocupa la mitad derecha con degradado hacia la
  izquierda), degradado hacia `--fondo`, rótulo grande, `EP N` y botones.
- `.fila`: título de fila en rótulo + carril horizontal con
  `scroll-snap-type: x mandatory`, sin barra de desplazamiento visible,
  carteles de 112 px (móvil) a 160 px (escritorio).
- `.cartel`: portada 2:3 (`aspect-ratio: 2/3; object-fit: cover`), título
  debajo en una o dos líneas, subtítulo en `--texto-2`, `.progreso` pegada al
  borde inferior de la portada, `.insignia` arriba a la izquierda (nuevos,
  día de emisión).
- `.recuadro-titulo`: sustituto de portada (misma forma 2:3, `--superficie-2`,
  título en rótulo centrado). Nunca un `<img>` sin `src`.
- `.rejilla`: rejilla de carteles; 3 columnas hasta 480 px, después
  `repeat(auto-fill, minmax(140px, 1fr))`.
- `.chip` (filtros, páginas, géneros): pastilla; activa con fondo `--acento`.
  `.chips` las agrupa y pasa a otra línea si no caben (el filtro activo
  siempre visible).
- `.boton` (secundario: `--superficie-2`), `.boton-principal` (blanco, texto
  negro), `.boton-icono` (icono + etiqueta debajo, 44 px de alto mínimo;
  activo en `--acento`).
- `.episodio`: fila con `.rotulo-ep` (número grande en rótulo, en un
  recuadro de 56 px), estado, `.progreso` y `.menu-acciones`.
- `.menu-acciones`: `<details>` con `<summary>` «⋯» (botón de 44 px) y un
  panel `--superficie` con los formularios; funciona sin JS.
- `.vacio`: estado vacío con una frase y un `.boton-principal`.
- `.cargando-video`: capa sobre el vídeo con la portada difuminada, un anillo
  que gira en `--acento` y «Cargando episodio N…».
- `.siguiente`: capa final con `EP N+1` en rótulo, anillo de cuenta atrás de
  10 s en `--acento`, «▶ Ver ya» y «Cancelar».

## Iconos

SVG propios inline (un `<symbol>` por icono en `base.html`, usados con
`<use>`), trazo de 2 px, esquinas redondeadas, 24×24, `currentColor`:
inicio, buscar, lista, cuenta, reproducir, viendo (estrella), esperando
(reloj), ver luego (marcador), visto (check), más (⋯), anterior, siguiente.
No se usan emojis como iconos.

## Movimiento

Un solo momento con intención: al entrar en una ficha o en Inicio, el héroe
aparece con un fundido de 300 ms (`cubic-bezier(.16,1,.3,1)`) desde
`opacity .4`. Pulsar un botón o cartel: `scale(.97)` 100 ms. El anillo de
carga gira (1 s lineal). Con `prefers-reduced-motion: reduce` no hay fundido
ni escala, y el anillo de carga se queda quieto y relleno de acento suave.

## Estados

- Foco: `outline: 3px solid var(--acento); outline-offset: 2px` en todo lo
  interactivo.
- Pulsado/hover: fondo un paso más claro; portadas `brightness(1.1)`.
- Deshabilitado: opacidad .5 y `cursor: not-allowed`.
- Error: texto `--error` con frase que dice qué pasó y qué hacer.
- Aviso de datos guardados: `.aviso` con `--aviso`.
- Selección de texto y barra de desplazamiento teñidas con el acento.

## Reglas

- Imágenes de portada siempre con `referrerpolicy="no-referrer"`,
  `loading="lazy"` (salvo el héroe) y `alt` con el título.
- Si una imagen falla (`onerror`), se cambia por `.recuadro-titulo`.
- Todo lo de JKAnime es opcional: secciones vacías no se pintan.
- Sin recursos de terceros: ni fuentes ni scripts de CDN.
