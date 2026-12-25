/**
 * RodriOS Center — Imágenes recibidas (o pegadas) como referencia para los agentes.
 * Se copian a `<proyecto>/.rodrios/referencias/` y se escribe su ruta en la terminal.
 */
(() => {
  const $ = (id) => document.getElementById(id);
  const panel = $('termImages');
  if (!panel) return;
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  let images = [];

  async function api(url, options = {}) {
    const res = await fetch(url, { cache: 'no-store', ...options, headers: { 'X-RodriOS': '1', ...options.headers } });
    const json = await res.json().catch(() => null);
    if (!res.ok) throw new Error(json?.error || 'No se pudo completar');
    return json;
  }

  const attempt = async (fn) => {
    window.rodriosTerm.error('');
    try { await fn(); } catch (e) { window.rodriosTerm.error(e.message); }
  };

  async function load() {
    const list = await api('/api/transfers');
    images = list.filter((t) => t.kind === 'file' && /^image\/(png|jpe?g|gif|webp|bmp)/.test(t.content_type || '')).slice(0, 40);
    panel.innerHTML = images.map((t) => `<figure><img src="${esc(t.view_url)}" alt="${esc(t.name)}" title="${esc(t.name)}" loading="lazy" />
      <figcaption><button type="button" data-use="${esc(t.id)}">Usar</button><button type="button" data-copy="${esc(t.id)}">Copiar</button></figcaption></figure>`).join('')
      || '<p>Aún no hay imágenes. Envíalas desde Compartir o pega una con Ctrl+V sobre la terminal.</p>';
  }

  async function use(transferId) {
    const project = window.rodriosTerm.project();
    if (!project) throw new Error('Añade primero un proyecto');
    const { path, name } = await api(`/api/term/projects/${project.id}/reference`, {
      method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ transfer_id: transferId }),
    });
    if (!window.rodriosTerm.type(`"${path}" `)) throw new Error(`Guardada en .rodrios/referencias/${name}. Abre una terminal para usarla`);
    panel.hidden = true;
  }

  // El portapapeles solo admite PNG.
  async function copy(image) {
    const png = async () => {
      const bitmap = await createImageBitmap(await (await fetch(image.view_url)).blob());
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
      canvas.getContext('2d').drawImage(bitmap, 0, 0);
      return canvas.convertToBlob({ type: 'image/png' });
    };
    await navigator.clipboard.write([new ClipboardItem({ 'image/png': png() })]);
  }

  $('termImagesBtn').addEventListener('click', () => {
    panel.hidden = !panel.hidden;
    if (!panel.hidden) attempt(load);
  });
  panel.addEventListener('click', (e) => {
    const u = e.target.closest('[data-use]'), c = e.target.closest('[data-copy]');
    if (u) attempt(() => use(u.dataset.use));
    if (c) attempt(async () => { await copy(images.find((t) => t.id === c.dataset.copy)); c.textContent = 'Copiada'; });
  });

  // Ctrl+V con una imagen sobre la terminal: se guarda y se escribe su ruta.
  $('termStage').addEventListener('paste', (e) => {
    const file = [...(e.clipboardData?.files || [])].find((f) => f.type.startsWith('image/'));
    if (!file) return;
    e.preventDefault();
    e.stopPropagation();
    attempt(async () => {
      const form = new FormData();
      form.append('from', 'PC');
      form.append('file', file, `pegada-${Date.now()}.${file.type.split('/')[1].replace('jpeg', 'jpg')}`);
      const sent = await api('/api/transfers/file', { method: 'POST', body: form });
      await use(sent.id || sent.transfer?.id);
    });
  }, true);
})();
