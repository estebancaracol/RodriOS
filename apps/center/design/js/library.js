/**
 * RodriOS Center — Biblioteca: skills y servidores MCP, cómo llamarlos desde cada terminal
 * e importación de skills guardadas en el PC.
 */
(() => {
  const $ = (id) => document.getElementById(id);
  if (!$('libraryView')) return;
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  let project = '', picked = [];

  async function api(url, method = 'GET', body) {
    const json = body && !(body instanceof FormData);
    const res = await fetch(url, {
      method, cache: 'no-store',
      headers: { 'X-RodriOS': '1', ...(json ? { 'Content-Type': 'application/json' } : {}) },
      body: json ? JSON.stringify(body) : body,
    });
    const reply = res.status === 204 ? null : await res.json().catch(() => null);
    if (!res.ok) throw new Error(reply?.error || 'No se pudo completar');
    return reply;
  }
  const showError = (m) => { $('libraryError').textContent = m || ''; $('libraryError').hidden = !m; };

  const tool = { claude: 'Claude Code y OpenCode', codex: 'Codex y OpenCode' };
  // Cómo se llama una skill en cada entorno, según la carpeta donde está.
  const CALLS = {
    claude: [['Claude Code', '/'], ['OpenCode', '@']],
    codex: [['Codex', '$'], ['OpenCode', '@']],
  };
  const chip = (env, command) => `<button type="button" class="call" data-copy="${esc(command)}" title="Copiar para pegarlo en ${env}"><small>${env}</small><code>${esc(command)}</code></button>`;

  const skill = (s) => `<article class="skill-card"><div class="lib-head"><strong>${esc(s.folder)}</strong>
      <span class="lib-tag">${tool[s.target]}</span><span class="lib-tag">${s.project_id ? 'Este proyecto' : 'Todo el PC'}</span>
      ${s.managed ? `<button type="button" class="btn btn-ghost btn-small" data-remove="${esc(s.folder)}|${esc(s.target)}|${esc(s.project_id)}">Quitar</button>` : ''}</div>
      <p>${esc(s.description)}</p>
      <div class="calls">${CALLS[s.target].map(([env, mark]) => chip(env, mark + s.folder)).join('')}</div>
      <details data-key="installed:${esc(s.target)}:${esc(s.project_id)}:${esc(s.folder)}"><summary>Ver contenido</summary><pre>Cargando…</pre></details></article>`;

  const MCP_LIST = { 'Claude Code': 'claude mcp list', Codex: 'codex mcp list', OpenCode: 'opencode mcp list' };
  const server = (i) => `<article class="skill-card"><div class="lib-head"><strong>${esc(i.name)}</strong>
      <span class="lib-tag">${esc(i.tool)}</span><span class="lib-tag">${esc(i.scope)}</span></div><p>${esc(i.detail)}</p>
      <div class="calls">${chip('Pídelo en el chat', `Usa el MCP ${i.name} para `)}${chip(`Comprobar en PowerShell`, MCP_LIST[i.tool])}</div></article>`;

  const section = (title, items, paint, empty) => `<div class="board-head"><h3>${title} (${items.length})</h3></div>${items.length ? `<div class="lib-grid">${items.map(paint).join('')}</div>` : `<p class="board-none">${empty}</p>`}`;

  async function refresh() {
    showError('');
    if (!$('libraryList').children.length) $('libraryList').innerHTML = '<p class="board-none">Cargando…</p>';
    try {
      const q = `?project_id=${encodeURIComponent(project)}`;
      const [skills, other] = await Promise.all([api(`/api/skills${q}`), api(`/api/library${q}`)]);
      const by = (origin) => skills.installed.filter((s) => s.origin === origin);
      $('libraryList').innerHTML = section('Mis skills', by('propia'), skill, 'Aún no has creado ninguna. Se crean en la pestaña Skills.')
        + section('Importadas de mi PC', by('importada'), skill, 'Ninguna todavía. Usa "Importar una skill".')
        + section('Instaladas desde el catálogo', by('catalogo'), skill, 'Ninguna todavía.')
        + section('Otras skills de tu equipo', by('externa'), skill, 'No hay otras.')
        + section('Servidores MCP', other.mcp, server, 'No hay ninguno configurado.');
    } catch (e) { showError(e.message); }
  }

  // ---------- Importar ----------
  const form = (confirm) => {
    const data = new FormData();
    data.append('target', $('impTarget').value);
    data.append('project_id', $('impScope').value === 'project' ? project : '');
    data.append('confirm', confirm ? '1' : '0');
    for (const f of picked) {
      data.append('path', f.webkitRelativePath || f.name);
      data.append('file', f);
    }
    return data;
  };
  const reset = () => { picked = []; $('impPreview').innerHTML = ''; $('impFile').value = ''; $('impFolder').value = ''; };

  // Primero se revisa lo elegido; solo se guarda al confirmar.
  async function review() {
    if (!picked.length) return;
    $('impStatus').textContent = 'Revisando…';
    try {
      const p = await api('/api/skills/import', 'POST', form(false));
      const alerts = [...p.warnings, ...(p.scripts ? ['Incluye scripts que un agente podría ejecutar'] : [])];
      $('impPreview').innerHTML = `<article class="skill-card"><div class="lib-head"><strong>${esc(p.name)}</strong><span class="lib-tag">${p.files.length} ${p.files.length === 1 ? 'archivo' : 'archivos'}</span></div>
        <p>${esc(p.description || 'Sin descripción: el agente no sabrá cuándo usarla.')}</p>
        ${alerts.length ? `<p class="skill-warn">Revisa antes de guardar: ${esc(alerts.join(' · '))}.</p>` : ''}
        <details><summary>Leer SKILL.md</summary><pre>${esc(p.content)}</pre></details>
        <details><summary>Lista de archivos</summary><pre>${esc(p.files.join('\n'))}</pre></details>
        ${p.exists ? '<p class="skill-warn">Ya tienes una skill con ese nombre en ese destino: no se sobrescribe.</p>' : '<button type="button" class="btn btn-primary btn-small" data-import>Guardar en mi biblioteca</button>'}
        <button type="button" class="btn btn-ghost btn-small" data-cancel>Cancelar</button></article>`;
      $('impStatus').textContent = '';
    } catch (e) { $('impPreview').innerHTML = ''; $('impStatus').textContent = e.message; }
  }

  for (const id of ['impFile', 'impFolder']) $(id).addEventListener('change', (e) => { picked = [...e.target.files]; review(); });
  $('impTarget').addEventListener('change', review);
  $('impScope').addEventListener('change', review);

  $('libraryView').addEventListener('click', async (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    if (b.dataset.copy) window.rodriosTerm.copy(b.dataset.copy);
    else if (b.dataset.pick) $(b.dataset.pick).click();
    else if (b.hasAttribute('data-cancel')) reset();
    else if (b.hasAttribute('data-import')) {
      b.disabled = true;
      try {
        await api('/api/skills/import', 'POST', form(true));
        reset();
        $('impStatus').textContent = 'Importada. Los agentes la ven al abrirlos de nuevo.';
        document.dispatchEvent(new CustomEvent('rodrios:skills-changed'));
        await refresh();
      } catch (err) { b.disabled = false; $('impStatus').textContent = err.message; }
    } else if (b.dataset.remove) {
      const [folder, target, project_id] = b.dataset.remove.split('|');
      if (!await window.rodriosConfirm({ title: `¿Quitar la skill "${folder}"?`, text: 'Se borra su carpeta. Si no tienes otra copia, no se puede recuperar.', ok: 'Quitar', danger: true })) return;
      try { await api('/api/skills/remove', 'POST', { folder, target, project_id }); await refresh(); } catch (err) { showError(err.message); }
    }
  });

  document.addEventListener('rodrios:mode', (e) => {
    if (e.detail.mode !== 'library') return;
    if (project !== (e.detail.projectId || '')) reset();
    project = e.detail.projectId || '';
    const name = e.detail.projects.find((p) => p.id === project)?.name;
    $('impScope').innerHTML = `<option value="">Todo el PC</option>${name ? `<option value="project">Solo ${esc(name)}</option>` : ''}`;
    refresh();
  });
  $('libraryList').addEventListener('toggle', async (e) => {
    const d = e.target;
    if (!d.open || d.dataset.loaded) return;
    d.dataset.loaded = '1';
    try {
      const data = await api(`/api/skills/preview?key=${encodeURIComponent(d.dataset.key)}`);
      d.querySelector('pre').textContent = data.content ?? data.text ?? '';
    } catch (err) { d.querySelector('pre').textContent = err.message; delete d.dataset.loaded; }
  }, true);
})();
