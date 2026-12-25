/**
 * RodriOS Center — WhatsApp y Telegram en pestañas.
 * Estas webs no permiten mostrarse dentro de otra página, así que el programa de
 * escritorio (apps/center/desktop) las coloca como vistas nativas sobre #appsHost.
 */
(() => {
  const $ = (id) => document.getElementById(id);
  const view = $('view-chats');
  if (!view) return;
  const APPS = { whatsapp: { name: 'WhatsApp', url: 'https://web.whatsapp.com/' }, telegram: { name: 'Telegram', url: 'https://web.telegram.org/' } };
  const native = !!window.ipc;
  const open = [];
  let active = null, sent = '';

  function render() {
    document.querySelector('.apps-bar').innerHTML = Object.entries(APPS).map(([id, a]) => {
      const isOpen = open.includes(id);
      return `<span class="app-tab${id === active ? ' on' : ''}"><button type="button" class="app-open" data-app="${id}">${window.rodriosLogo(id, a.name, 18)}${a.name}</button>${
        isOpen ? `<button type="button" class="app-close" data-close="${id}" aria-label="Cerrar ${a.name}">×</button>` : ''}</span>`;
    }).join('');
    $('appsEmpty').textContent = native
      ? 'Elige WhatsApp o Telegram. La primera vez escanea el QR desde tu móvil.'
      : 'Para verlos aquí dentro, abre RodriOS con el acceso directo del escritorio. Desde un navegador se abren en otra ventana.';
    sync();
  }

  // Indica al programa de escritorio dónde dibujar cada servicio.
  function sync() {
    if (!native) return;
    const shown = view.classList.contains('is-active') && active && !$('viewer')?.classList.contains('open') && !document.querySelector('dialog[open]');
    const r = $('appsHost').getBoundingClientRect();
    const msg = JSON.stringify({
      open, show: shown ? active : null,
      x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height),
    });
    if (msg !== sent) { sent = msg; window.ipc.postMessage(msg); }
  }

  view.addEventListener('click', (e) => {
    const close = e.target.closest('[data-close]');
    if (close) {
      open.splice(open.indexOf(close.dataset.close), 1);
      if (active === close.dataset.close) active = open[0] || null;
      return render();
    }
    const b = e.target.closest('[data-app]');
    if (!b) return;
    const id = b.dataset.app;
    if (!native) { window.open(APPS[id].url, `rodrios-${id}`, 'popup,noopener,width=1100,height=780'); return; }
    if (!open.includes(id)) open.push(id);
    active = id;
    render();
  });

  document.addEventListener('rodrios:view', () => requestAnimationFrame(sync));
  window.addEventListener('resize', sync);
  document.addEventListener('rodrios:overlay', sync);
  new ResizeObserver(sync).observe($('appsHost'));
  setInterval(sync, 300);
  render();
})();
