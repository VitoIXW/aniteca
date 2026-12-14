// El navegador recibe la URL del vídeo y reproduce el archivo desde su origen.
// Centra el episodio actual en la fila deslizable sin mover la página en
// vertical (scrollIntoView también desplazaría la ventana).
document.addEventListener('DOMContentLoaded', () => {
  const fila = document.getElementById('episodios-cercanos');
  const actual = fila?.querySelector('[aria-current="page"]');
  if (fila && actual) {
    fila.scrollLeft = actual.offsetLeft - fila.offsetLeft - (fila.clientWidth - actual.offsetWidth) / 2;
  }
});

document.addEventListener('DOMContentLoaded', () => {
  const video = document.getElementById('reproductor');
  if (!video) return;

  const titulo = video.dataset.titulo;
  const episodio = Number(video.dataset.ep);
  const inicio = Number(video.dataset.inicio);
  const csrf = video.dataset.csrf;
  const aviso = document.getElementById('error-reproductor');
  const urlSiguiente = video.dataset.siguiente || '';
  const capaCarga = document.getElementById('cargando-video');
  const capaSiguiente = document.getElementById('capa-siguiente');
  const cuentaSegundos = document.getElementById('cuenta-segundos');
  const cuentaProgreso = document.getElementById('cuenta-progreso');
  const cuentaAviso = document.getElementById('cuenta-aviso');
  const selectorVelocidad = document.getElementById('velocidad');
  const SEGUNDOS_CUENTA = 10;
  let temporizadorCuenta = null;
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

  function ocultarCarga() {
    if (capaCarga) capaCarga.hidden = true;
  }

  function guardarVelocidad(valor) {
    try { localStorage.setItem('aniteca.velocidad', String(valor)); } catch (_e) { /* sin almacenamiento */ }
  }

  function leerVelocidad() {
    try {
      const valor = Number(localStorage.getItem('aniteca.velocidad'));
      if (selectorVelocidad && [...selectorVelocidad.options].some((o) => Number(o.value) === valor)) return valor;
    } catch (_e) { /* sin almacenamiento */ }
    return 1;
  }

  function aplicarVelocidad() {
    const valor = leerVelocidad();
    video.playbackRate = valor;
    if (selectorVelocidad) selectorVelocidad.value = String(valor);
  }

  function pararCuenta() {
    if (temporizadorCuenta !== null) {
      clearInterval(temporizadorCuenta);
      temporizadorCuenta = null;
    }
    if (capaSiguiente) capaSiguiente.hidden = true;
    if (cuentaProgreso) cuentaProgreso.classList.remove('corriendo');
  }

  function iniciarCuenta() {
    if (!urlSiguiente || !capaSiguiente || temporizadorCuenta !== null) return;
    const fin = performance.now() + SEGUNDOS_CUENTA * 1000;
    cuentaSegundos.textContent = String(SEGUNDOS_CUENTA);
    capaSiguiente.hidden = false;
    const verYa = capaSiguiente.querySelector('a');
    if (verYa) verYa.focus({ preventScroll: true });
    if (cuentaProgreso) {
      cuentaProgreso.classList.remove('corriendo');
      void cuentaProgreso.getBoundingClientRect();
      cuentaProgreso.classList.add('corriendo');
    }
    temporizadorCuenta = setInterval(() => {
      const quedan = Math.max(0, Math.ceil((fin - performance.now()) / 1000));
      cuentaSegundos.textContent = String(quedan);
      if (cuentaAviso && quedan > 0 && quedan <= 3) cuentaAviso.textContent = `Siguiente episodio en ${quedan}`;
      if (quedan <= 0) {
        clearInterval(temporizadorCuenta);
        temporizadorCuenta = null;
        location.href = urlSiguiente;
      }
    }, 250);
  }

  function mostrarError() {
    if (falloFinal) return;
    falloFinal = true;
    ocultarCarga();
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
    aplicarVelocidad();
  });
  video.addEventListener('playing', () => { haEmpezado = true; ocultarCarga(); });
  video.addEventListener('canplay', ocultarCarga);
  // Un mp4 directo con preload="metadata" puede no llegar a «canplay» sin que
  // el usuario pulse; con los metadatos ya se puede reproducir.
  video.addEventListener('loadedmetadata', ocultarCarga);
  video.addEventListener('play', pararCuenta);
  video.addEventListener('seeking', pararCuenta);
  if (selectorVelocidad) {
    selectorVelocidad.value = String(leerVelocidad());
    selectorVelocidad.addEventListener('change', () => {
      const valor = Number(selectorVelocidad.value);
      video.playbackRate = valor;
      guardarVelocidad(valor);
    });
  }
  const cancelar = document.getElementById('cancelar-siguiente');
  if (cancelar) cancelar.addEventListener('click', pararCuenta);
  video.addEventListener('timeupdate', () => {
    if (Number.isFinite(video.currentTime) && video.currentTime >= 0) {
      ultimaPosicion = video.currentTime;
    }
  });
  video.addEventListener('error', fallo);
  video.addEventListener('pause', () => guardar());
  video.addEventListener('ended', () => {
    guardar();
    iniciarCuenta();
  });
  window.addEventListener('pagehide', () => guardar(true));
  setInterval(() => {
    if (!video.paused && !video.ended) guardar();
  }, 10000);
  cargar();
});
