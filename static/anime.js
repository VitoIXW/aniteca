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
    if (form.checkValidity()) cargando.hidden = false;
  });
  document.addEventListener('click', event => {
    const link = event.target.closest('a[href]');
    if (link && link.origin === location.origin && link.pathname !== location.pathname) cargando.hidden = false;
  });
  const ep = document.querySelector('[data-continuar-ep]')?.dataset.continuarEp;
  if (ep && !location.hash) document.getElementById(`ep-${ep}`)?.scrollIntoView({block: 'center'});
});
