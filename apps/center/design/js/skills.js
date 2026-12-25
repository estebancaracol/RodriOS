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
  // Qué IA puede usar cada skill. OpenCode lee los dos formatos.
  const AIS = { claude: 'Claude Code', codex: 'Codex', opencode: 'OpenCode' };
  const SOURCE_TARGET = { anthropic: 'claude', openai: 'codex' };
  let shown;
  try { shown = new Set(JSON.parse(localStorage.getItem('rodrios_skill_ais'))); } catch {}
  if (!shown?.size) shown = new Set(Object.keys(AIS));
  const usable = (target) => shown.has(target) || shown.has('opencode');
  let data = { sources: [], catalog: [], installed: [] }, previews = new Map(), busy = '', need = '', translator = { installed: false, bytes: 0 }, worker = null, jobs = 0, progress = 0;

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

  // Envía fragmentos al motor, que trabaja en segundo plano para no congelar la ventana.
  function engine(texts, onProgress) {
    worker ||= new Worker('./js/translate-worker.js');
    const id = ++jobs;
    return new Promise((resolve, reject) => {
      const done = (fn, value) => { worker?.removeEventListener('message', listen); clearTimeout(timer); fn(value); };
      const stop = () => { worker?.terminate(); worker = null; reject(new Error('El traductor no respondió')); };
      let timer = setTimeout(stop, 120000);
      const listen = ({ data: m }) => {
        if (m.id !== id) return;
        if (m.error) return done(reject, new Error(m.error));
        if (m.results) return done(resolve, m.results);
        clearTimeout(timer); timer = setTimeout(stop, 120000);
        onProgress?.(m.progress);
      };
      worker.addEventListener('message', listen);
      worker.postMessage({ id, texts });
    });
  }

  async function refresh() {
    try { translator = await api('/api/translator'); } catch {}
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
    const size = `${(translator.bytes / 1e6).toFixed(1).replace('.', ',')} MB`;
    const action = translator.installed
      ? `<button type="button" class="btn btn-secondary btn-small" data-translate="${esc(key)}"${busy ? ' disabled' : ''}>${busy === `es:${key}` ? `Traduciendo… ${Math.round(progress * 100)} %` : 'Leer en español'}</button>`
      : `<button type="button" class="btn btn-secondary btn-small" data-get-translator${busy ? ' disabled' : ''}>${busy === 'translator' ? 'Descargando…' : `Instalar traductor (${size})`}</button><p>Se descarga de Mozilla una sola vez. Después traduce en tu PC, gratis y sin enviar el texto a ningún sitio.</p>`;
    const es = p.spanish
      ? `<p><strong>Traducción automática</strong> hecha en tu PC, para leer; el agente usa el original.${p.content.length >= 40000 ? ' Está recortada.' : ''} <button type="button" class="btn btn-secondary btn-small" data-untranslate="${esc(key)}">Quitar traducción</button></p><pre>${esc(p.spanish)}</pre><p><strong>Original</strong></p>`
      : `${p.esError ? `<p class="skill-warn">${esc(p.esError)}</p>` : ''}${action}`;
    return `<p>${p.files.length} archivo(s)${scripts.length ? `. Scripts que el agente podría ejecutar: ${esc(scripts.join(', '))}` : ', sin scripts'}.</p>${warnings}${es}<pre>${esc(p.content)}</pre>`;
  }

  function render() {
    const open = openKeys();
    $('skillSources').innerHTML = data.sources.map((s) => `<button type="button" class="btn btn-secondary btn-small" data-update="${esc(s.id)}"${busy ? ' disabled' : ''} title="${esc(s.url)}">
      ${busy === s.id ? 'Descargando…' : `${s.commit ? 'Actualizar' : 'Descargar'} ${esc(s.name)}`}</button>
      <span>${s.commit ? `versión ${esc(s.commit)} · ${new Date(s.updated * 1000).toLocaleDateString()}` : 'sin descargar'}</span>`).join('');

    $('skillAis').innerHTML = Object.entries(AIS).map(([id, name]) => `<button type="button" class="switch" role="switch" aria-checked="${shown.has(id)}" data-ai-switch="${id}"><i></i>${window.rodriosLogo(id, name, 16)}${name}</button>`).join('');

    $('skillInstalled').innerHTML = data.installed.filter((s) => usable(s.target)).map((s) => `<div class="skill-card"><div class="skill-head">
      <strong>${esc(s.folder)}</strong><span class="skill-tag">${TARGET[s.target]} · ${s.project_id ? 'este proyecto' : 'todo el PC'}</span>
      ${s.managed ? `<button type="button" class="btn btn-ghost btn-small" data-remove="${esc(s.folder)}" data-target="${esc(s.target)}" data-project="${esc(s.project_id)}">Quitar</button>` : '<span class="skill-tag">instalada por ti</span>'}
      </div><p>${esc(s.description)}</p>${details(`installed:${s.target}:${s.project_id}:${s.folder}`, open)}</div>`).join('') || '<p class="board-none">No hay skills instaladas aquí.</p>';

    renderList();
  }

  function renderList() {
    const { find, NEEDS } = window.rodriosFinder;
    $('skillNeeds').innerHTML = [{ id: '', name: 'Todas' }, ...NEEDS].map((n) => `<button type="button" class="chip2${n.id === need ? ' on' : ''}" data-need="${n.id}">${n.name}</button>`).join('');
    const found = find(data.catalog.filter((s) => usable(SOURCE_TARGET[s.source])), $('skillSearch').value, need);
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
    if (e.target.closest('[data-get-translator]')) return run('translator', async () => { translator = await api('/api/translator', 'POST'); });
    const off = e.target.closest('[data-untranslate]');
    if (off) {
      const p = previews.get(off.dataset.untranslate);
      previews.set(off.dataset.untranslate, { ...p, spanish: '', cached: p.spanish });
      return render();
    }
    const b = e.target.closest('[data-translate]');
    if (!b) return;
    const key = b.dataset.translate;
    // Si ya se tradujo, se muestra al instante.
    if (previews.get(key).cached) {
      previews.set(key, { ...previews.get(key), spanish: previews.get(key).cached });
      return render();
    }
    run(`es:${key}`, async () => {
      progress = 0;
      try {
        const spanish = await window.rodriosTranslateMarkdown(previews.get(key).content, (texts) => engine(texts, (p) => { progress = p; render(); }));
        previews.set(key, { ...previews.get(key), spanish, esError: '' });
      } catch (e) {
        previews.set(key, { ...previews.get(key), esError: e.message });
      }
    });
  });

  // "toggle" no burbujea: se escucha en fase de captura.
  $('skillsView').addEventListener('toggle', (e) => { if (e.target.open && e.target.dataset.key) preview(e.target.dataset.key); }, true);
  $('skillSearch').addEventListener('input', renderList);
  $('skillAis').addEventListener('click', (e) => {
    const b = e.target.closest('[data-ai-switch]');
    if (!b) return;
    const id = b.dataset.aiSwitch;
    if (!shown.delete(id)) shown.add(id);
    localStorage.setItem('rodrios_skill_ais', JSON.stringify([...shown]));
    render();
  });
  $('skillNeeds').addEventListener('click', (e) => {
    const b = e.target.closest('[data-need]');
    if (b) { need = b.dataset.need; renderList(); }
  });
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
    const project_id = scope();
    window.rodriosConfirm({
      title: `¿Instalar "${s.name}"?`,
      text: `Para ${TARGET[target]} en ${where}.\n\n${s.scripts ? 'Incluye scripts que el agente podría ejecutar. ' : ''}Revisa su contenido antes si no lo has hecho.`,
      ok: 'Instalar',
    }).then((yes) => { if (yes) run('install', () => api('/api/skills/install', 'POST', { key: s.key, target, project_id })); });
  });
  $('skillInstalled').addEventListener('click', async (e) => {
    const b = e.target.closest('[data-remove]');
    if (b && await window.rodriosConfirm({ title: `¿Quitar la skill "${b.dataset.remove}"?`, ok: 'Quitar', danger: true })) {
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
