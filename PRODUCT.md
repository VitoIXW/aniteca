# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Una casa: pocas personas (dos o tres), cada una con su cuenta y sus propias
listas. Ven anime con subtítulos en español sobre todo desde el **móvil**
(Chrome en Android), también desde el PC y la tablet, en la red local. El
momento típico: un rato libre, abrir Aniteca y seguir con lo que estaban
viendo, o mirar si ha salido el episodio nuevo de algo que esperan.

## Product Purpose

Ver anime en español sin los anuncios ni las ventanas emergentes de los sitios
de streaming no oficiales, con lo que esos sitios no dan: continuar en el
minuto exacto, vistos por usuario, listas propias (Viendo, Esperando, Para ver
luego) y aviso de episodios nuevos y estrenos. Éxito: entrar y estar viendo el
siguiente episodio en uno o dos toques.

## Positioning

Biblioteca personal y privada que vive en un servidor de casa: no aloja vídeo
ni tiene catálogo propio; consulta los sitios mediante el script ani-es y
recuerda por ti dónde ibas.

## Operating Context

- Se sirve por HTTP en la red local desde un servidor pequeño (por ejemplo una
  Raspberry Pi) dentro de Docker.
- El vídeo (HLS) y las portadas los descarga el navegador directamente de los
  CDN del sitio de origen; el servidor solo da las páginas y guarda el estado.
- Uso a ratos, a menudo con una mano en el móvil.

## Capabilities and Constraints

- Buscar, ficha con episodios (paginados de 100 en 100), reproductor con
  continuar, vistos (uno, hasta aquí, todos; automático al 90 %), Viendo,
  Esperando, Para ver luego, episodios nuevos, Historial, cuentas creadas por
  el administrador.
- Páginas generadas en el servidor (Rust, axum, askama); CSS y JavaScript
  escritos a mano, sin frameworks, sin compilación de front-end, sin recursos
  de terceros (fuentes, scripts) salvo hls.js incluido en el proyecto.
- Las acciones son formularios que funcionan sin JavaScript.
- Portadas, sinopsis, géneros, estudio, temporada, relacionados y
  recomendados vienen de páginas de JKAnime y son **solo estéticos**: si
  faltan o fallan, todo funciona igual.
- No hay miniaturas de episodio: los episodios se muestran por su número.
- Interfaz en español.

## Brand Commitments

- Nombre: **Aniteca**.
- Dirección aprobada: oscura, con las portadas como protagonistas, en la línea
  de las plataformas de streaming, pero con identidad propia (no copiar marca
  ni logotipo de ninguna).
- Color de acento por defecto carmesí, configurable por cada usuario.

## Evidence on Hand

- Portadas reales del CDN de JKAnime (formato vertical 2:3).
- No hay capturas, testimonios ni cifras: no inventarlos.

## Product Principles

1. Seguir viendo es lo primero: lo que estás viendo, siempre a la vista y a un
   toque.
2. Lo esencial nunca depende de lo accesorio: si el sitio de origen falla en
   lo estético, la app sigue entera.
3. Ligera para un servidor pequeño y un móvil normal.
4. Privada y de casa: sin anuncios, sin rastreo, sin datos personales.

## Accessibility & Inclusion

Objetivos táctiles de al menos 44 px, foco visible, buen contraste sobre fondo
oscuro, navegable con teclado en el PC, respeta `prefers-reduced-motion`.
