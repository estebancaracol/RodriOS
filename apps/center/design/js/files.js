/**
 * RodriOS Center — Visor de archivos al estilo de un editor (solo lectura):
 * árbol desplegable, varias pestañas y hasta tres columnas para comparar.
 */
(() => {
  const $ = (id) => document.getElementById(id);
  if (!$('filesView')) return;
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const MAX_GROUPS = 3, MAX_TABS = 12;
  let project = '', active = false, changesSig = '', focus = 0;
  let groups = [{ tabs: [], active: '' }];
  let dirs = new Set();
  const cache = new Map(); // ruta -> contenido
  const views = new Map(); // ruta -> "main", "raw" o "diff"

  async function api(url) {
    const res = await fetch(url, { cache: 'no-store' });
    const json = await res.json().catch(() => null);
    if (!res.ok) throw new Error(json?.error || 'No se pudo leer');
    return json;
  }
  const url = (path, extra = '') => `/api/files/${project}${extra}?path=${encodeURIComponent(path)}`;
  const size = (n) => (n < 1024 ? `${n} B` : n < 1048576 ? `${Math.round(n / 1024)} KB` : `${(n / 1048576).toFixed(1)} MB`);
  const note = (text) => `<p class="board-none">${esc(text)}</p>`;
  const Code = window.rodriosCode;
  const badge = (path) => { const t = Code.info(path); return `<b class="ftype" style="--c:${t.color}">${esc(t.badge)}</b>`; };
  const fileName = (path) => path.split('/').pop();

  // Markdown básico. Todo se escapa primero, así que el archivo no puede meter HTML.
  const inline = (s) => esc(s)
    .replace(/`([^`]+)`/g, '<code>$1</code>')
    .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
    .replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, '<u title="$2">$1</u>');
  function markdown(text) {
    let html = '', code = null, list = '';
    const close = () => { if (list) html += `</${list}>`; list = ''; };
    for (const line of text.split(/\r?\n/)) {
      if (line.trimStart().startsWith('```')) {
        if (code === null) { close(); code = []; } else { html += `<pre>${esc(code.join('\n'))}</pre>`; code = null; }
        continue;
      }
      if (code !== null) { code.push(line); continue; }
      const head = line.match(/^(#{1,6})\s+(.*)/);
      const item = line.match(/^\s*(?:([-*+])|\d+\.)\s+(.*)/);
      if (item) {
        const tag = item[1] ? 'ul' : 'ol';
        if (list !== tag) { close(); html += `<${tag}>`; list = tag; }
        html += `<li>${inline(item[2])}</li>`;
        continue;
      }
      close();
      if (head) html += `<h${head[1].length}>${inline(head[2])}</h${head[1].length}>`;
      else if (line.startsWith('>')) html += `<blockquote>${inline(line.slice(1))}</blockquote>`;
      else if (/^\s*(---|\*\*\*)\s*$/.test(line)) html += '<hr />';
      else if (line.trim()) html += `<p>${inline(line)}</p>`;
    }
    if (code !== null) html += `<pre>${esc(code.join('\n'))}</pre>`;
    close();
    return html;
  }

  const rows = (html) => `<pre class="files-code">${html.map((l) => `<span>${l || ' '}</span>`).join('')}</pre>`;
  const source = (text, family) => rows(Code.lines(text.replace(/\r/g, '').replace(/\n$/, ''), family));

  // Los cambios sin la cabecera técnica de Git, con los números de línea de cada lado.
  function changed(diff, help = 'Comparado con el último commit.') {
    let oldAt = 0, newAt = 0, body = false, added = 0, removed = 0, html = '';
    for (const l of diff.replace(/\r/g, '').replace(/\n$/, '').split('\n')) {
      const hunk = l.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)/);
      if (hunk) { [oldAt, newAt] = [+hunk[1], +hunk[2]]; body = true; html += `<div class="hunk">Desde la línea ${newAt}</div>`; continue; }
      if (!body || l.startsWith('\\')) continue;
      const kind = l[0] === '+' ? 'add' : l[0] === '-' ? 'del' : '';
      if (kind === 'add') added++;
      if (kind === 'del') removed++;
      const n = kind === 'del' ? oldAt++ : newAt++;
      if (!kind) oldAt++;
      html += `<div class="${kind}"><small>${n}</small><b>${kind === 'add' ? '+' : kind === 'del' ? '−' : ''}</b><span>${esc(l.slice(1)) || ' '}</span></div>`;
    }
    return `<p class="diff-help"><span class="add">+${added} añadidas</span><span class="del">−${removed} quitadas</span>${esc(help)}</p><div class="files-diff">${html}</div>`;
  }

  window.rodriosMarkdown = markdown;
  window.rodriosDiff = changed;

  // ---------- Memoria de lo que está abierto en cada proyecto ----------
  const storeKey = () => `rodrios_files_${project}`;
  function save() {
    if (project) localStorage.setItem(storeKey(), JSON.stringify({ groups, focus, dirs: [...dirs] }));
  }
  function restore() {
    let saved = null;
    try { saved = JSON.parse(localStorage.getItem(storeKey())); } catch {}
    groups = saved?.groups?.length ? saved.groups.slice(0, MAX_GROUPS) : [{ tabs: [], active: '' }];
    focus = Math.min(saved?.focus || 0, groups.length - 1);
    dirs = new Set(saved?.dirs || []);
    cache.clear(); views.clear();
  }

  // ---------- Contenido ----------
  async function load(path) {
    try { cache.set(path, await api(url(path))); } catch (e) { cache.set(path, { kind: 'error', message: e.message }); }
  }

  const viewOf = (path) => views.get(path) || 'main';
  const isMd = (path) => /\.(md|markdown)$/i.test(path);

  function body(path) {
    const data = cache.get(path);
    if (!data) return note('Cargando…');
    if (data.kind === 'error') return note(data.message);
    if (data.kind === 'image') return `<img src="${esc(url(path, '/image'))}" alt="${esc(path)}" />`;
    if (data.kind === 'large') return note(`Archivo demasiado grande para mostrarlo (${size(data.size)}).`);
    if (data.kind !== 'text') return note(`Archivo binario (${size(data.size)}).`);
    if (viewOf(path) === 'diff' && data.diff) return changed(data.diff);
    if (isMd(path) && viewOf(path) !== 'raw') return `<article class="files-md">${markdown(data.text)}</article>`;
    return source(data.text, Code.info(path).family);
  }

  const outlineOf = (path) => (cache.get(path)?.kind === 'text' ? Code.outline(cache.get(path).text, Code.info(path).family) : []);

  function info(path) {
    const data = cache.get(path);
    if (!data || data.kind === 'error') return '';
    const t = Code.info(path), view = viewOf(path);
    const text = data.kind === 'text';
    const parts = view === 'diff' ? [] : outlineOf(path);
    const facts = [t.label, text ? `${data.text.replace(/\n$/, '').split('\n').length} líneas` : '', size(data.size)].filter(Boolean).join(' · ');
    return `<div class="files-info">${badge(path)}<div><strong>${esc(t.about)}</strong><small>${esc(path)} · ${esc(facts)}</small></div>
      ${parts.length ? `<select data-outline aria-label="Ir a una parte del archivo"><option value="">Contenido (${parts.length})…</option>${parts.map((p, i) => `<option value="${i}">${esc(p.kind)} · ${esc(p.name)} (línea ${p.line})</option>`).join('')}</select>` : ''}
      ${data.diff ? `<button type="button" class="btn btn-ghost btn-small" data-view="diff">${view === 'diff' ? 'Ver archivo' : 'Ver cambios'}</button>` : ''}
      ${isMd(path) && view !== 'diff' ? `<button type="button" class="btn btn-ghost btn-small" data-view="raw">${view === 'raw' ? 'Ver formato' : 'Ver código'}</button>` : ''}</div>`;
  }

  function tabs(g, i) {
    return `<div class="ed-tabs" role="tablist">${g.tabs.map((p) => `<div class="ed-tab${p === g.active ? ' on' : ''}" title="${esc(p)}"><button type="button" role="tab" data-tab="${esc(p)}">${badge(p)}<span>${esc(fileName(p))}</span></button><button type="button" class="ed-x" data-close="${esc(p)}" aria-label="Cerrar ${esc(fileName(p))}">×</button></div>`).join('')}
      <span class="ed-gap"></span>${i === groups.length - 1 && groups.length < MAX_GROUPS ? '<button type="button" class="ed-act" data-split title="Abrir otra columna para ver dos archivos a la vez">Dividir</button>' : ''}
      ${groups.length > 1 ? '<button type="button" class="ed-act" data-unsplit title="Cerrar esta columna">× Columna</button>' : ''}</div>`;
  }

  // Redibuja las columnas sin perder por dónde iba cada una.
  function paint() {
    const scrolls = new Map([...$('filesEditors').querySelectorAll('.files-body')].map((b) => [b.dataset.path, b.scrollTop]));
    $('filesEditors').innerHTML = groups.map((g, i) => `<section class="files-main${i === focus && groups.length > 1 ? ' focus' : ''}" data-group="${i}">
      ${tabs(g, i)}${g.active ? info(g.active) : ''}
      <div class="files-body" data-path="${esc(g.active)}">${g.active ? body(g.active) : note(groups.length > 1 ? 'Haz clic en esta columna y elige un archivo a la izquierda.' : 'Elige un archivo de la izquierda. Puedes abrir varios en pestañas y dividir la pantalla para compararlos.')}</div></section>`).join('');
    $('filesEditors').querySelectorAll('.files-body').forEach((b) => (b.scrollTop = scrolls.get(b.dataset.path) || 0));
    document.querySelectorAll('#filesTree [data-file], #filesChanges [data-file]').forEach((b) => b.classList.toggle('on', b.dataset.file === groups[focus]?.active));
  }

  async function open(path) {
    const g = groups[focus];
    if (!g.tabs.includes(path)) {
      g.tabs.push(path);
      if (g.tabs.length > MAX_TABS) g.tabs.shift();
    }
    g.active = path;
    save();
    paint();
    await load(path);
    paint();
  }

  function close(i, path) {
    const g = groups[i], at = g.tabs.indexOf(path);
    g.tabs.splice(at, 1);
    if (g.active === path) g.active = g.tabs[Math.min(at, g.tabs.length - 1)] || '';
    if (!g.tabs.length && groups.length > 1) { groups.splice(i, 1); focus = Math.min(focus, groups.length - 1); }
    save();
    paint();
  }

  // ---------- Explorador ----------
  async function folder(path, depth) {
    const data = await api(url(path));
    const join = (name) => (path ? `${path}/${name}` : name);
    const rows = await Promise.all(data.entries.map(async (e) => {
      const full = join(e.name), indent = `style="padding-left:${6 + depth * 14}px"`;
      if (!e.dir) return `<button type="button" data-file="${esc(full)}" ${indent}>${badge(e.name)}<span>${esc(e.name)}</span></button>`;
      const opened = dirs.has(full);
      const inside = opened ? await folder(full, depth + 1).catch(() => '') : '';
      return `<button type="button" data-dir="${esc(full)}" aria-expanded="${opened}" ${indent}><b class="ftype fdir${opened ? ' open' : ''}"></b><span>${esc(e.name)}</span></button>${inside}`;
    }));
    return rows.join('') + (data.truncated ? note('Hay más elementos que no se muestran.') : '');
  }

  async function tree() {
    const at = project;
    try {
      const html = await folder('', 0);
      if (at !== project) return;
      $('filesTree').innerHTML = html || note('Carpeta vacía.');
      $('filesTree').querySelector(`[data-file="${CSS.escape(groups[focus]?.active || '')}"]`)?.classList.add('on');
    } catch (e) { $('filesTree').innerHTML = note(e.message); }
  }

  async function changes() {
    const at = project;
    try {
      const data = await api(`/api/files/${at}/status`);
      const sig = JSON.stringify([at, data]);
      if (at !== project || sig === changesSig) return false;
      changesSig = sig;
      $('filesBranch').textContent = data.git ? `Cambios (${data.total}) · ${data.branch || 'sin rama'}` : 'Modificados hace poco';
      $('filesChanges').innerHTML = data.changes.map((c) => `<button type="button" data-file="${esc(c.path)}" title="${esc(c.path)}">${badge(c.path)}<span>${esc(c.path)}</span><small class="s-${esc(c.state || '')}">${esc(c.state || new Date(c.at * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }))}</small></button>`).join('')
        || note(data.git ? 'Sin cambios desde el último commit.' : 'Carpeta vacía.');
      return true;
    } catch (e) { $('filesChanges').innerHTML = note(e.message); return false; }
  }

  async function reload() {
    changesSig = '';
    await Promise.all([changes(), tree(), ...groups.filter((g) => g.active).map((g) => load(g.active))]);
    paint();
  }

  document.addEventListener('rodrios:mode', (e) => {
    active = e.detail.mode === 'files';
    if (!active) return;
    if (e.detail.projectId !== project) {
      project = e.detail.projectId || '';
      restore();
      $('filesTree').innerHTML = $('filesChanges').innerHTML = '';
      paint();
    }
    if (project) reload();
    else $('filesTree').innerHTML = note('Añade primero un proyecto.');
  });
  document.addEventListener('rodrios:open-file', (e) => open(e.detail));

  $('filesView').addEventListener('click', (e) => {
    const column = e.target.closest('[data-group]');
    if (column && +column.dataset.group !== focus) {
      focus = +column.dataset.group;
      $('filesEditors').querySelectorAll('.files-main').forEach((el) => el.classList.toggle('focus', el === column));
      save();
    }
    const b = e.target.closest('button');
    if (!b) return;
    const d = b.dataset;
    if (d.dir !== undefined) { dirs.has(d.dir) ? dirs.delete(d.dir) : dirs.add(d.dir); save(); tree(); }
    else if (d.file) open(d.file);
    else if (d.tab) { groups[focus].active = d.tab; save(); paint(); load(d.tab).then(paint); }
    else if (d.close) close(focus, d.close);
    else if (b.hasAttribute('data-split')) {
      const current = groups[focus].active;
      groups.push({ tabs: current ? [current] : [], active: current });
      focus = groups.length - 1;
      save(); paint();
    } else if (b.hasAttribute('data-unsplit')) {
      groups.splice(focus, 1);
      focus = Math.max(0, focus - 1);
      save(); paint();
    } else if (d.view) {
      const path = groups[focus].active;
      views.set(path, viewOf(path) === d.view ? 'main' : d.view);
      paint();
    }
  });

  // Lleva a una parte del archivo y la resalta un momento.
  $('filesEditors').addEventListener('change', (e) => {
    if (!e.target.matches('[data-outline]') || !e.target.value) return;
    const column = e.target.closest('[data-group]'), path = groups[+column.dataset.group].active;
    const index = +e.target.value;
    const el = column.querySelector('.files-md')
      ? column.querySelectorAll('.files-md h1, .files-md h2, .files-md h3')[index]
      : column.querySelectorAll('.files-code > span')[outlineOf(path)[index]?.line - 1];
    if (!el) return;
    el.scrollIntoView({ block: 'center' });
    el.classList.add('flash');
    setTimeout(() => el.classList.remove('flash'), 1600);
  });

  $('filesRefresh').addEventListener('click', reload);

  // Mientras se mira, refleja lo que van cambiando los agentes.
  setInterval(async () => {
    if (!active || !project || document.hidden || !$('filesView').offsetParent) return;
    if (await changes()) reload();
  }, 4000);
})();
