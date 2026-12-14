// Portada rota: el cartel muestra el título; el héroe se queda con el fondo.
function portadaRota(imagen) {
  if (imagen.closest('.cartel-imagen')) {
    const recuadro = document.createElement('span');
    recuadro.className = 'recuadro-titulo';
    recuadro.textContent = imagen.dataset.titulo || '';
    imagen.replaceWith(recuadro);
  } else if (imagen.closest('.heroe-fondo')) {
    imagen.remove();
  }
}

document.addEventListener('error', event => {
  if (event.target instanceof HTMLImageElement) portadaRota(event.target);
}, true);

// Este script es «defer»: las portadas que fallaron antes de cargarlo no
// dispararon el evento anterior, así que se revisan aquí.
document.querySelectorAll('.cartel-imagen img, .heroe-fondo img').forEach(imagen => {
  if (imagen.complete && imagen.naturalWidth === 0) portadaRota(imagen);
});

document.addEventListener('DOMContentLoaded', () => {
  const cargando = document.getElementById('cargando');
  document.addEventListener('submit', event => {
    const form = event.target;
    if (form.matches('.ir-episodio')) {
      event.preventDefault();
      const ep = Number(form.querySelector('input').value);
      if (Number.isInteger(ep) && ep >= 1 && ep <= Number(form.dataset.maxEp)) {
        const fila = document.getElementById(`ep-${ep}`);
        if (fila) {
          fila.scrollIntoView({behavior: 'smooth'});
          history.replaceState(null, '', `#ep-${ep}`);
        } else {
          const pagina = Math.floor((ep - 1) / Number(form.dataset.pageSize)) + 1;
          location.assign(`${form.dataset.urlBase}&p=${pagina}#ep-${ep}`);
        }
      }
      return;
    }
    // Acciones que borran datos piden confirmación; sin JS se envían igual.
    if (form.dataset.confirmar && !confirm(form.dataset.confirmar)) {
      event.preventDefault();
      return;
    }
    if (form.checkValidity()) cargando.hidden = false;
  });
  // Los menús «⋯» se cierran al pulsar fuera; sin JS siguen funcionando.
  document.addEventListener('click', event => {
    document.querySelectorAll('.menu-acciones[open]').forEach(menu => {
      if (!menu.contains(event.target)) menu.removeAttribute('open');
    });
    const link = event.target.closest('a[href]');
    if (link && link.origin === location.origin && link.pathname !== location.pathname) cargando.hidden = false;
  });
});
