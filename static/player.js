// El navegador recibe la URL del vídeo y reproduce el archivo desde su origen.
document.addEventListener('DOMContentLoaded', () => {
  const video = document.getElementById('reproductor');
  if (!video) return;

  const titulo = video.dataset.titulo;
  const episodio = Number(video.dataset.ep);
  const inicio = Number(video.dataset.inicio);
  const csrf = video.dataset.csrf;
  const aviso = document.getElementById('error-reproductor');
  const siguiente = document.getElementById('siguiente-episodio');
  let hls = null;
  let reintentado = false;
  let falloFinal = false;
  let cargando = false;
  let haEmpezado = false;
  let ultimaPosicion = inicio;
  let posicionPendiente = inicio;
  let posicionReintento = inicio;
  let esperandoMetadatos = false;

  function datosProgreso() {
    if (!haEmpezado || cargando || esperandoMetadatos) return null;
    const segundo = video.ended ? video.duration : video.currentTime;
    if (!Number.isFinite(segundo) || !Number.isFinite(video.duration) || video.duration <= 0) return null;
    return JSON.stringify({titulo, episodio, segundo, duracion: video.duration, csrf});
  }

  function guardar(conBeacon = false) {
    const datos = datosProgreso();
    if (!datos) return;
    if (conBeacon && navigator.sendBeacon) {
      navigator.sendBeacon('/api/progreso', new Blob([datos], {type: 'application/json'}));
    } else {
      fetch('/api/progreso', {
        method: 'POST',
        headers: {'Content-Type': 'application/json', 'X-CSRF-Token': csrf},
        body: datos,
        keepalive: true
      }).catch(() => {});
    }
  }

  function mostrarError() {
    if (falloFinal) return;
    falloFinal = true;
    aviso.textContent = 'No se pudo reproducir el episodio';
    aviso.hidden = false;
  }

  function fallo() {
    if (cargando || falloFinal) return;
    if (reintentado) {
      mostrarError();
    } else {
      reintentado = true;
      // La fuente anterior puede volver a emitir timeupdate al descargarse.
      posicionReintento = ultimaPosicion;
      cargar(true);
    }
  }

  function reproducir({url, tipo}) {
    if (hls) {
      hls.destroy();
      hls = null;
    }
    video.removeAttribute('src');
    video.load();
    const esHls = /mpegurl/i.test(tipo) || url.split('?')[0].endsWith('.m3u8');
    if (!esHls) {
      video.src = url;
      return;
    }
    // hls.js primero: el HLS nativo de Chrome en Android no reproduce estas
    // listas. El nativo queda para navegadores sin MSE (iPhone antiguos).
    if (window.Hls && Hls.isSupported()) {
      hls = new Hls();
      hls.on(Hls.Events.MEDIA_ATTACHED, () => hls.loadSource(url));
      hls.on(Hls.Events.ERROR, (_evento, datos) => {
        if (datos.fatal) fallo();
      });
      hls.attachMedia(video);
    } else if (video.canPlayType('application/vnd.apple.mpegurl')) {
      video.src = url;
    } else {
      fallo();
    }
  }

  async function cargar(nuevo = false) {
    cargando = true;
    try {
      const params = new URLSearchParams({t: titulo, ep: String(episodio)});
      if (nuevo) params.set('nuevo', '1');
      const respuesta = await fetch(`/api/video?${params}`);
      if (!respuesta.ok) throw new Error('No se pudo obtener el vídeo');
      const datos = await respuesta.json();
      posicionPendiente = nuevo ? posicionReintento : inicio;
      esperandoMetadatos = true;
      cargando = false;
      reproducir(datos);
    } catch (_error) {
      cargando = false;
      fallo();
    }
  }

  video.addEventListener('loadedmetadata', () => {
    if (posicionPendiente > 0 && Number.isFinite(video.duration) && posicionPendiente < video.duration) {
      video.currentTime = posicionPendiente;
    }
    posicionPendiente = 0;
    esperandoMetadatos = false;
  });
  video.addEventListener('playing', () => { haEmpezado = true; });
  video.addEventListener('timeupdate', () => {
    if (Number.isFinite(video.currentTime) && video.currentTime >= 0) {
      ultimaPosicion = video.currentTime;
    }
  });
  video.addEventListener('error', fallo);
  video.addEventListener('pause', () => guardar());
  video.addEventListener('ended', () => {
    guardar();
    if (siguiente) siguiente.classList.add('boton-principal');
  });
  window.addEventListener('pagehide', () => guardar(true));
  setInterval(() => {
    if (!video.paused && !video.ended) guardar();
  }, 10000);
  cargar();
});
