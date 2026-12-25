/**
 * RodriOS Center — Skills: buscar, revisar e instalar desde fuentes oficiales.
 * El navegador solo envía identificadores; las rutas las decide el servidor.
 */
(() => {
  const $ = (id) => document.getElementById(id);
  if (!$('skillsView')) return;

  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const TARGET = { claude: 'Claude Code', codex: 'Codex' };
  const PAGE = 60;
  let data = { sources: [], catalog: [], installed: [] }, previews = new Map(), busy = '';

  async function api(url, method = 'GET', body) {
    const res = await fetch(url, {
      method, cache: 'no-store',
      headers: { 'X-RodriOS': '1', ...(body ? { 'Content-Type': 'application/json' } : {}) },
      body: body ? JSON.stringify(body) : undefined,
    });
    const json = await res.json().catch(() => null);
    if (!res.ok) throw new Error(json?.error || 'No se pudo completar');
    return json;
  }

  const showError = (msg) => { $('skillError').textContent = msg || ''; $('skillError').hidden = !msg; };
  const scope = () => $('skillScope').value;

  async function refresh() {
    try { data = await api(`/api/skills?project_id=${encodeURIComponent(scope())}`); } catch (e) { showError(e.message); }
    render();
  }

  async function run(label, fn) {
    if (busy) return;
    busy = label; showError(''); render();
    try { await fn(); } catch (e) { showError(e.message); }
    busy = '';
    await refresh();
  }

  const openKeys = () => new Set([...document.querySelectorAll('#skillsView details[data-key][open]')].map((d) => d.dataset.key));
  const details = (key, open) => `<details data-key="${esc(key)}"${open.has(key) ? ' open' : ''}><summary>Revisar contenido</summary>${body(key)}</details>`;

  function body(key) {
    const p = previews.get(key);
    if (!p) return '<p>Cargando…</p>';
    if (p.error) return `<p>${esc(p.error)}</p>`;
    const scripts = p.files.filter((f) => f.script).map((f) => f.path);
    const warnings = p.warnings.length ? `<p class="skill-warn">Revísala con atención: ${esc(p.warnings.join(' · '))}.</p>` : '';
    const es = p.spanish
      ? `<p><strong>Traducción automática</strong> para leer; el agente usa el original y manda el original.${p.truncated ? ' Está recortada.' : ''}</p><pre>${esc(p.spanish)}</pre><p><strong>Original</strong></p>`
      : `<button type="button" class="btn btn-secondary btn-small" data-translate="${esc(key)}"${busy ? ' disabled' : ''}>${busy === `es:${key}` ? 'Traduciendo…' : 'Leer en español'}</button>`;
    return `<p>${p.files.length} archivo(s)${scripts.length ? `. Scripts que el agente podría ejecutar: ${esc(scripts.join(', '))}` : ', sin scripts'}.</p>${warnings}${es}<pre>${esc(p.content)}</pre>`;
  }

  function render() {
    const open = openKeys();
    $('skillSources').innerHTML = data.sources.map((s) => `<button type="button" class="btn btn-secondary btn-small" data-update="${esc(s.id)}"${busy ? ' disabled' : ''} title="${esc(s.url)}">
      ${busy === s.id ? 'Descargando…' : `${s.commit ? 'Actualizar' : 'Descargar'} ${esc(s.name)}`}</button>
      <span>${s.commit ? `versión ${esc(s.commit)} · ${new Date(s.updated * 1000).toLocaleDateString()}` : 'sin descargar'}</span>`).join('');

    $('skillInstalled').innerHTML = data.installed.map((s) => `<div class="skill-card"><div class="skill-head">
      <strong>${esc(s.folder)}</strong><span class="skill-tag">${TARGET[s.target]} · ${s.project_id ? 'este proyecto' : 'todo el PC'}</span>
      ${s.managed ? `<button type="button" class="btn btn-ghost btn-small" data-remove="${esc(s.folder)}" data-target="${esc(s.target)}" data-project="${esc(s.project_id)}">Quitar</button>` : '<span class="skill-tag">instalada por ti</span>'}
      </div><p>${esc(s.description)}</p>${details(`installed:${s.target}:${s.project_id}:${s.folder}`, open)}</div>`).join('') || '<p class="board-none">No hay skills instaladas aquí.</p>';

    renderList();
  }

  function renderList() {
    const words = $('skillSearch').value.toLowerCase().split(/\s+/).filter(Boolean);
    const found = data.catalog.filter((s) => words.every((w) => `${s.key} ${s.name} ${s.description}`.toLowerCase().includes(w)));
    $('skillCount').textContent = `Catálogo (${found.length})`;
    const open = openKeys();
    $('skillList').innerHTML = found.slice(0, PAGE).map((s) => `<div class="skill-card"><div class="skill-head">
      <strong>${esc(s.name)}</strong><span class="skill-tag">${esc(data.sources.find((x) => x.id === s.source)?.name)}</span>
      ${s.scripts ? '<span class="skill-tag warn">incluye scripts</span>' : ''}
      <button type="button" class="btn btn-primary btn-small" data-install="${esc(s.key)}"${busy ? ' disabled' : ''}>Instalar</button></div>
      <p>${esc(s.description)}</p>
      ${details(s.key, open)}</div>`).join('')
      + (found.length > PAGE ? `<p class="board-none">Se muestran ${PAGE}. Escribe en el buscador para afinar.</p>` : '')
      || `<p class="board-none">${data.catalog.length ? 'Nada coincide con la búsqueda.' : 'Pulsa “Descargar” para traer el catálogo oficial.'}</p>`;
  }

  async function preview(key) {
    if (previews.has(key)) return;
    try {
      previews.set(key, await api(`/api/skills/preview?key=${encodeURIComponent(key)}`));
    } catch (e) { previews.set(key, { error: e.message }); }
    render();
  }

  $('skillsView').addEventListener('click', (e) => {
    const b = e.target.closest('[data-translate]');
    if (!b) return;
    const key = b.dataset.translate;
    run(`es:${key}`, async () => {
      const r = await api('/api/skills/translate', 'POST', { key });
      previews.set(key, { ...previews.get(key), spanish: r.text, truncated: r.truncated });
    });
  });

  // "toggle" no burbujea: se escucha en fase de captura.
  $('skillsView').addEventListener('toggle', (e) => { if (e.target.open && e.target.dataset.key) preview(e.target.dataset.key); }, true);
  $('skillSearch').addEventListener('input', renderList);
  $('skillScope').addEventListener('change', refresh);
  $('skillSources').addEventListener('click', (e) => {
    const b = e.target.closest('[data-update]');
    if (b) run(b.dataset.update, async () => { previews = new Map(); await api('/api/skills/update', 'POST', { source: b.dataset.update }); });
  });
  $('skillList').addEventListener('click', (e) => {
    const b = e.target.closest('[data-install]');
    if (!b) return;
    const s = data.catalog.find((x) => x.key === b.dataset.install);
    const target = $('skillTarget').value;
    const where = scope() ? `el proyecto ${$('skillScope').selectedOptions[0].textContent}` : 'todo el PC';
    if (!confirm(`¿Instalar "${s.name}" para ${TARGET[target]} en ${where}?\n\n${s.scripts ? 'Incluye scripts que el agente podría ejecutar. ' : ''}Revisa su contenido antes si no lo has hecho.`)) return;
    run('install', () => api('/api/skills/install', 'POST', { key: s.key, target, project_id: scope() }));
  });
  $('skillInstalled').addEventListener('click', (e) => {
    const b = e.target.closest('[data-remove]');
    if (b && confirm(`¿Quitar la skill "${b.dataset.remove}"?`)) {
      run('remove', () => api('/api/skills/remove', 'POST', { folder: b.dataset.remove, target: b.dataset.target, project_id: b.dataset.project }));
    }
  });

  document.addEventListener('rodrios:skills-changed', () => { previews = new Map(); refresh(); });
  document.addEventListener('rodrios:mode', (e) => {
    if (e.detail.mode !== 'skills') return;
    const before = scope();
    $('skillScope').innerHTML = '<option value="">Todo el PC</option>' + e.detail.projects.map((p) => `<option value="${esc(p.id)}">Proyecto ${esc(p.name)}</option>`).join('');
    $('skillScope').value = before;
    refresh();
  });
})();
