/**
 * RodriOS Center — Centro de comando multiagente.
 * Proyectos en horizontal, agentes en vertical; cada celda es una terminal real.
 * Cambiar de celda solo oculta la terminal: el proceso sigue trabajando.
 */
(() => {
  const $ = (id) => document.getElementById(id);
  const view = $('view-agentes');
  if (!view) return;

  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const LABEL = { working: 'Trabajando', waiting: 'Espera tu respuesta', idle: 'En reposo', done: 'Terminado', error: 'Terminó con error', off: 'Sin iniciar' };
  const data = { agents: [], projects: [], sessions: [], saved: [], usage: {} };
  let usageAt = 0, templates = [];
  let tasks = [], mode = 'terms', teamSig = '', savedSig = '', seenRunning = new Set();
  const logoKey = (a) => (!a ? '' : a.id === 'shell' || !a.cmd ? 'shell' : a.cmd.split(/\s+/)[0]);
  // Los miembros de un equipo tienen id `<agente>~xxxxxxxx`: usan el logo de su IA.
  const baseOf = (id) => data.agents.find((a) => a.id === String(id).split('~')[0]);
  let models = {}, modelFor = null;
  // Agentes guardados más las copias que un equipo tiene abiertas en este proyecto.
  const cards = () => [...data.agents, ...data.sessions.filter((s) => s.project_id === projectId && s.agent_id.includes('~'))
    .map((s) => ({ id: s.agent_id, name: s.name, cmd: baseOf(s.agent_id)?.cmd, model: s.model, member: true }))];
  const card = (id) => cards().find((a) => a.id === id);
  const logoOf = (a, name, size) => window.rodriosLogo(logoKey(a), a?.name || name, size);
  const terms = new Map(); // id de sesión -> { el, term, fit, ws }
  let projectId = localStorage.getItem('rodrios_term_project');
  let agentId = localStorage.getItem('rodrios_term_agent');
  let denied = false, lastSig = '', handoffSeq = null;

  const visible = () => view.classList.contains('is-active');
  const sessionOf = (p, a) => data.sessions.find((s) => s.project_id === p && s.agent_id === a);

  async function api(url, method = 'GET', body) {
    const res = await fetch(url, {
      method, cache: 'no-store',
      headers: { 'X-RodriOS': '1', ...(body ? { 'Content-Type': 'application/json' } : {}) },
      body: body ? JSON.stringify(body) : undefined,
    });
    const json = res.status === 204 ? null : await res.json().catch(() => null);
    if (!res.ok) throw Object.assign(new Error(json?.error || 'No se pudo completar'), { status: res.status });
    return json;
  }

  const showError = (msg) => { $('termError').textContent = msg || ''; $('termError').hidden = !msg; };

  async function refresh() {
    if (denied) return;
    try {
      const [overview, list] = await Promise.all([api('/api/term'), api('/api/term/team')]);
      Object.assign(data, overview);
      // Leer los registros cuesta más: con menos frecuencia.
      if (Date.now() - usageAt > 6000) { usageAt = Date.now(); data.usage = await api('/api/term/usage').catch(() => ({})); }
      notifyFinished(list);
      tasks = list;
      // Un comando escrito en PowerShell abrió un agente: ir a su pestaña.
      const seq = data.handoff?.seq || 0;
      if (handoffSeq !== null && seq > handoffSeq && visible()) {
        ({ project_id: projectId, agent_id: agentId } = data.handoff);
        setTimeout(() => showCurrent(true));
      }
      handoffSeq = seq;
    } catch (e) {
      if (e.status === 403) { denied = true; showError(e.message); }
      return;
    }
    if (!data.projects.some((p) => p.id === projectId)) projectId = data.projects[0]?.id || null;
    if (!card(agentId)) agentId = data.agents[0]?.id || null;
    for (const [id, t] of terms) if (!data.sessions.some((s) => s.id === id)) drop(id, t);
    render();
    renderTeam();
    renderSaved();
    publish();
  }

  const publish = () => document.dispatchEvent(new CustomEvent('rodrios:data', { detail: { ...data, tasks, projectId } }));

  // Atajos a carpetas que se usaron antes y ahora no están abiertas.
  function renderSaved() {
    const closed = data.saved.filter((s) => !s.open && s.exists);
    const sig = JSON.stringify(closed);
    if (sig === savedSig) return;
    savedSig = sig;
    $('termSaved').hidden = !closed.length;
    $('termSaved').innerHTML = `<option value="">Guardados (${closed.length})…</option>${closed.map((s) => `<option value="${esc(s.path)}">${esc(s.name)} — ${esc(s.path)}</option>`).join('')}`;
  }

  // ---------- Consumo ----------
  const thousands = (n) => (n < 1000 ? `${n}` : n < 1e6 ? `${Math.round(n / 1000)} mil` : `${(n / 1e6).toFixed(1)} M`);
  const usageText = (u) => [
    `Contexto: ${thousands(u.context)} tokens${u.window ? ` (${Math.round((u.context / u.window) * 100)} % de ${thousands(u.window)})` : ''}`,
    u.files_read === null ? '' : `${u.files_read} ${u.files_read === 1 ? 'archivo leído' : 'archivos leídos'}`,
    u.quota === null ? '' : `cuota usada: ${Math.round(u.quota)} %`,
    u.model,
  ].filter(Boolean).join(' · ');

  // ---------- Terminales ----------
  function drop(id, t) {
    t.ws.onclose = null;
    t.ws.close(); t.term.dispose(); t.el.remove();
    terms.delete(id);
  }

  function attach(id) {
    if (terms.has(id)) return terms.get(id);
    const el = document.createElement('div');
    el.className = 'term-screen';
    $('termStage').appendChild(el);
    const term = new Terminal({
      cursorBlink: true, fontSize: 13, scrollback: 5000,
      fontFamily: '"Cascadia Mono", Consolas, monospace',
      theme: { background: '#0b0f14', foreground: '#e6edf5' },
    });
    const fit = new FitAddon.FitAddon();
    term.loadAddon(fit);
    term.open(el);
    const ws = new WebSocket(`ws://${location.host}/api/term/sessions/${id}/ws`);
    ws.binaryType = 'arraybuffer';
    const send = (m) => { if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify(m)); };
    ws.onmessage = (m) => term.write(new Uint8Array(m.data));
    ws.onopen = () => { send({ t: 'r', c: term.cols, r: term.rows }); };
    ws.onclose = () => term.write('\r\n\x1b[90m[desconectado]\x1b[0m\r\n');
    term.onData((d) => send({ t: 'i', d }));
    term.onResize(({ cols, rows }) => send({ t: 'r', c: cols, r: rows }));
    // Ctrl+C copia si hay texto seleccionado; Ctrl+V pega.
    term.attachCustomKeyEventHandler((e) => {
      if (e.type !== 'keydown' || !e.ctrlKey) return true;
      const k = e.key.toLowerCase();
      if (k === 'v') return false;
      if (k === 'c' && term.hasSelection()) return false;
      return true;
    });
    const t = { el, term, fit, ws };
    terms.set(id, t);
    return t;
  }

  function showCurrent(focus) {
    const s = sessionOf(projectId, agentId);
    const current = s && visible() && mode === 'terms' ? attach(s.id) : null;
    terms.forEach((t) => t.el.classList.toggle('is-active', t === current));
    if (current) {
      current.fit.fit();
      if (focus) current.term.focus();
    }
  }

  // ---------- Pintado ----------
  const dot = (status) => `<span class="term-dot ${status}" title="${LABEL[status]}"></span>`;
  const worst = (list) => ['waiting', 'error', 'working', 'idle', 'done'].find((s) => list.some((x) => x.status === s)) || 'off';

  function render(force) {
    const waiting = data.sessions.filter((s) => s.status === 'waiting').length;
    $('navAgentsBadge').hidden = !waiting;
    $('navAgentsBadge').textContent = waiting;

    const sig = JSON.stringify([data, projectId, agentId]);
    if (!force && sig === lastSig) return;
    lastSig = sig;

    $('termProjects').innerHTML = data.projects.map((p) => `<button type="button" class="term-project${p.id === projectId ? ' on' : ''}" data-project="${esc(p.id)}" title="${esc(p.path)}">
      ${dot(worst(data.sessions.filter((s) => s.project_id === p.id)))}${esc(p.name)}</button>`).join('');
    $('termAgents').innerHTML = cards().map((a) => {
      const status = sessionOf(projectId, a.id)?.status || 'off';
      const use = data.usage[sessionOf(projectId, a.id)?.id];
      return `<button type="button" class="term-agent${a.id === agentId ? ' on' : ''}" data-agent="${esc(a.id)}"${use ? ` title="${esc(usageText(use))}"` : ''}>
        ${dot(status)}<span class="term-agent-logo">${logoOf(a, a.name, 30)}</span><strong>${esc(a.name)}</strong><small>${LABEL[status]}</small>${a.model ? `<em>${esc(a.model)}</em>` : ''}${use ? `<em class="ctx">${thousands(use.context)} de contexto</em>` : ''}</button>`;
    }).join('');

    const project = data.projects.find((p) => p.id === projectId);
    const agent = card(agentId);
    const session = sessionOf(projectId, agentId);
    $('termTitle').textContent = project && agent ? `${agent.name} · ${project.path}` : 'Añade un proyecto para empezar';
    $('termClose').hidden = !session;
    $('termRemoveProject').hidden = !project;
    $('termRemoveAgent').hidden = !agent || !!agent.member || agent.id === 'shell';
    const pick = !session && !!project && !!agent?.models;
    $('termModel').hidden = !pick;
    // Solo al cambiar de agente, para no borrar lo que se está escribiendo.
    if (pick && modelFor !== agent.id) {
      modelFor = agent.id;
      $('termModel').value = localStorage.getItem(`rodrios_model_${agent.id}`) || '';
      fillModels($('modelList'), agent);
    }
    $('termEmpty').hidden = !!session;
    $('termStart').hidden = !(project && agent);
    $('termStart').textContent = agent ? `Iniciar ${agent.name}` : 'Iniciar';
    $('termEmptyText').textContent = project ? `${agent?.name || 'El agente'} todavía no está abierto en ${project.name}.` : 'Añade arriba la carpeta de un proyecto.';
    showCurrent(false);
  }

  // ---------- Equipo y panel ----------
  const fillModels = (list, a) => { list.innerHTML = (models[logoKey(a)] || []).map((m) => `<option value="${esc(m.id)}" label="${esc(m.name)}"></option>`).join(''); };
  const TASK_LABEL = { running: 'En marcha', done: 'Terminada', stopped: 'Detenida sin informe', error: 'Falló' };
  const clock = (ts) => new Date(ts * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const lasted = (s) => (s < 60 ? `${s} s` : `${Math.round(s / 60)} min`);

  function toast(msg) {
    const el = document.createElement('div');
    el.className = 'toast2 ok';
    el.textContent = msg;
    $('toasts').appendChild(el);
    setTimeout(() => el.remove(), 6000);
  }

  function notifyFinished(list) {
    for (const k of list) if (k.status !== 'running' && seenRunning.has(k.id)) toast(`${k.agent_name}: ${TASK_LABEL[k.status].toLowerCase()}`);
    seenRunning = new Set(list.filter((k) => k.status === 'running').map((k) => k.id));
  }

  function setMode(next) {
    mode = next;
    document.querySelectorAll('#termModes button').forEach((b) => b.classList.toggle('on', b.dataset.mode === mode));
    $('termGrid').hidden = mode !== 'terms';
    $('teamForm').hidden = mode !== 'team';
    $('boardView').hidden = mode !== 'panel';
    $('skillsView').hidden = mode !== 'skills';
    $('filesView').hidden = mode !== 'files';
    $('reviewView').hidden = mode !== 'review';
    $('libraryView').hidden = mode !== 'library';
    $('termTop').hidden = mode === 'skills';
    document.dispatchEvent(new CustomEvent('rodrios:mode', { detail: { mode, projects: data.projects, projectId } }));
    showCurrent(mode === 'terms');
    publish();
  }

  // Las filas se crean a mano y no se redibujan, para no borrar lo que se está escribiendo.
  const MAX_TEAM = 8;
  const rows = () => [...$('teamRows').children];
  const teamAgents = () => data.agents.filter((a) => a.team);

  function addRow(preset) {
    if (rows().length >= MAX_TEAM || !teamAgents().length) return;
    const ai = $('teamAi').value;
    const row = document.createElement('div');
    row.className = 'team-card';
    row.innerHTML = `<button type="button" class="team-x" data-drop aria-label="Quitar agente" title="Quitar">×</button>
      <div class="team-card-head"><span class="team-logo"></span></div>
      <select data-ai aria-label="IA">${teamAgents().map((a) => `<option value="${esc(a.id)}">${esc(a.name)}</option>`).join('')}</select>
      <input data-name maxlength="30" placeholder="Rol: diseño, pruebas…" aria-label="Rol del agente" />
      <input data-model placeholder="Modelo predeterminado" aria-label="Modelo" />
      <datalist></datalist>
      <textarea data-task rows="4" maxlength="4000" placeholder="Su tarea"></textarea>`;
    const list = row.querySelector('datalist');
    list.id = `models-${Math.random().toString(36).slice(2)}`;
    row.querySelector('[data-model]').setAttribute('list', list.id);
    const chosen = preset?.agent_id && teamAgents().some((a) => a.id === preset.agent_id) ? preset.agent_id : ai;
    if (chosen) row.querySelector('[data-ai]').value = chosen;
    $('teamRows').appendChild(row);
    syncRow(row);
    if (preset) {
      row.querySelector('[data-name]').value = preset.name || '';
      row.querySelector('[data-task]').value = preset.task || '';
      if (!row.querySelector('[data-model]').disabled) row.querySelector('[data-model]').value = preset.model || '';
    }
    syncAdd();
  }

  const syncAdd = () => { $('teamAdd').hidden = !teamAgents().length || rows().length >= MAX_TEAM; };

  function syncRow(row) {
    const select = row.querySelector('[data-ai]');
    if ($('teamAi').value) select.value = $('teamAi').value;
    select.hidden = !!$('teamAi').value;
    const agent = data.agents.find((a) => a.id === select.value);
    const model = row.querySelector('[data-model]');
    row.querySelector('.team-logo').innerHTML = logoOf(agent, agent?.name, 26);
    model.disabled = !agent?.models;
    model.placeholder = agent?.models ? 'Modelo predeterminado' : 'Se elige dentro de la IA';
    if (model.dataset.ai !== select.value) { model.value = ''; model.dataset.ai = select.value; }
    fillModels(row.querySelector('datalist'), agent);
  }

  function renderTeam() {
    const sig = JSON.stringify([teamAgents(), models]);
    if (sig === teamSig) return;
    teamSig = sig;
    const before = $('teamAi').value;
    $('teamAi').innerHTML = teamAgents().map((a) => `<option value="${esc(a.id)}">${esc(a.name)}</option>`).join('') + '<option value="">Varias IA (elegir en cada agente)</option>';
    if ([...$('teamAi').options].some((o) => o.value === before) && $('teamRows').children.length) $('teamAi').value = before;
    if (!rows().length) { addRow(); addRow(); } else rows().forEach(syncRow);
    syncAdd();
    const leader = $('teamLeaderAi').value;
    $('teamLeaderAi').innerHTML = teamAgents().map((a) => `<option value="${esc(a.id)}">${esc(a.name)}</option>`).join('');
    if (leader) $('teamLeaderAi').value = leader;
    syncLeader();
  }

  function syncLeader() {
    const isolated = $('teamIsolate').checked;
    $('teamLeader').disabled = !isolated;
    $('teamLeaderPick').hidden = !(isolated && $('teamLeader').checked);
    const agent = data.agents.find((a) => a.id === $('teamLeaderAi').value);
    const model = $('teamLeaderModel');
    model.disabled = !agent?.models;
    model.placeholder = agent?.models ? 'Modelo predeterminado' : 'Se elige dentro de la IA';
    if (model.dataset.ai !== $('teamLeaderAi').value) { model.value = ''; model.dataset.ai = $('teamLeaderAi').value; }
    fillModels($('teamLeaderModels'), agent);
  }
  const leaderChoice = () => ($('teamIsolate').checked && $('teamLeader').checked && $('teamLeaderAi').value
    ? { agent_id: $('teamLeaderAi').value, model: $('teamLeaderModel').value.trim() } : null);
  const rowValues = () => rows().map((r) => ({
    agent_id: r.querySelector('[data-ai]').value,
    name: r.querySelector('[data-name]').value.trim(),
    model: r.querySelector('[data-model]').value.trim(),
    task: r.querySelector('[data-task]').value.trim(),
  }));

  // ---------- Plantillas de equipo ----------
  const BUILT_IN = [
    { name: 'Líder + Backend + Interfaz + Pruebas', isolate: true, leader: {}, members: [
      { name: 'Implementador Backend', task: 'Implementa la parte del servidor y los datos del objetivo común. No toques la interfaz.' },
      { name: 'Implementador de interfaz', task: 'Implementa la parte visual del objetivo común respetando el diseño existente. No toques el servidor.' },
      { name: 'Tester', task: 'Escribe y ejecuta pruebas del objetivo común. Anota en la pizarra los fallos que encuentres.' },
    ] },
    { name: 'Líder + dos propuestas', isolate: true, leader: {}, members: [
      { name: 'Propuesta A', task: 'Resuelve el objetivo común de la forma más sencilla posible.' },
      { name: 'Propuesta B', task: 'Resuelve el objetivo común pensando en que crezca y sea fácil de mantener.' },
    ] },
  ];
  const allTemplates = () => [...BUILT_IN, ...templates];
  function paintTemplates(pick = '') {
    $('teamTemplate').innerHTML = `<option value="">Usar una plantilla de equipo…</option>${allTemplates().map((t, i) => `<option value="${i}">${esc(t.name)}</option>`).join('')}`;
    const at = allTemplates().findIndex((t) => t.name === pick);
    $('teamTemplate').value = at < 0 ? '' : String(at);
    $('teamTemplateDelete').hidden = at < BUILT_IN.length;
  }
  const loadTemplates = (pick) => api('/api/term/templates').then((t) => { templates = t; paintTemplates(pick); }).catch(() => paintTemplates());
  $('teamTemplate').addEventListener('change', (e) => {
    const t = allTemplates()[+e.target.value];
    $('teamTemplateDelete').hidden = !e.target.value || +e.target.value < BUILT_IN.length;
    if (!e.target.value || !t) return;
    $('teamAi').value = '';
    $('teamRows').innerHTML = '';
    t.members.forEach(addRow);
    rows().forEach(syncRow);
    $('teamIsolate').checked = t.isolate;
    $('teamLeader').checked = !!t.leader;
    if (t.leader?.agent_id) $('teamLeaderAi').value = t.leader.agent_id;
    syncLeader();
    if (t.leader?.model) $('teamLeaderModel').value = t.leader.model;
    syncAdd();
  });
  $('teamTemplateSave').addEventListener('click', () => run(async () => {
    const name = $('teamTemplateName').value.trim();
    if (!name) throw new Error('Escribe un nombre para la plantilla');
    if (BUILT_IN.some((t) => t.name === name)) throw new Error('Ese nombre ya lo usa una plantilla incluida');
    await api('/api/term/templates', 'POST', { name, isolate: $('teamIsolate').checked, leader: leaderChoice(), members: rowValues() });
    $('teamTemplateName').value = '';
    await loadTemplates(name);
    toast(`Plantilla "${name}" guardada`);
  }));
  $('teamTemplateDelete').addEventListener('click', async () => {
    const t = allTemplates()[+$('teamTemplate').value];
    if (t && await window.rodriosConfirm({ title: `¿Borrar la plantilla "${t.name}"?`, text: '', ok: 'Borrar', danger: true })) run(async () => { await api(`/api/term/templates/${encodeURIComponent(t.name)}`, 'DELETE'); await loadTemplates(); });
  });
  ['teamIsolate', 'teamLeader', 'teamLeaderAi'].forEach((id) => $(id).addEventListener('change', syncLeader));

  $('teamAi').addEventListener('change', () => rows().forEach(syncRow));
  $('teamAdd').addEventListener('click', () => addRow());
  $('teamRows').addEventListener('change', (e) => { if (e.target.matches('[data-ai]')) syncRow(e.target.closest('.team-card')); });
  $('teamRows').addEventListener('click', (e) => { if (e.target.closest('[data-drop]')) { e.target.closest('.team-card').remove(); syncAdd(); } });

  $('termModes').addEventListener('click', (e) => { const b = e.target.closest('[data-mode]'); if (b) setMode(b.dataset.mode); });
  $('teamForm').addEventListener('submit', (e) => {
    e.preventDefault();
    run(async () => {
      const list = rowValues().filter((x) => x.task);
      if (!projectId) throw new Error('Añade primero un proyecto');
      if (!$('teamGoal').value.trim() || !list.length) throw new Error('Escribe el objetivo y al menos una tarea');
      await api('/api/term/team', 'POST', { project_id: projectId, goal: $('teamGoal').value, tasks: list, isolate: $('teamIsolate').checked, leader: leaderChoice() });
      document.querySelectorAll('#teamRows [data-task]').forEach((el) => (el.value = ''));
      $('teamGoal').value = '';
      setMode('panel');
    });
  });

  // ---------- Acciones ----------
  async function run(fn) {
    showError('');
    try { await fn(); } catch (e) { showError(e.message); }
    await refresh();
  }

  view.addEventListener('click', (e) => {
    const p = e.target.closest('[data-project]'), a = e.target.closest('[data-agent]');
    if (!p && !a) return;
    if (p) { projectId = p.dataset.project; localStorage.setItem('rodrios_term_project', projectId); }
    if (a) { agentId = a.dataset.agent; localStorage.setItem('rodrios_term_agent', agentId); }
    showError('');
    render(true);
    showCurrent(true);
    if (p && ['files', 'library', 'review'].includes(mode)) setMode(mode);
  });

  $('termStart').addEventListener('click', () => run(async () => {
    const model = $('termModel').hidden ? '' : $('termModel').value.trim();
    await api('/api/term/sessions', 'POST', { project_id: projectId, agent_id: agentId, model });
    localStorage.setItem(`rodrios_model_${agentId}`, model);
    await refresh();
    showCurrent(true);
  }));
  const ask = window.rodriosConfirm;
  $('termClose').addEventListener('click', async () => {
    const s = sessionOf(projectId, agentId);
    if (s && await ask({ title: '¿Cerrar esta terminal?', text: 'Se detendrá lo que esté ejecutando.', ok: 'Cerrar terminal', danger: true })) run(() => api(`/api/term/sessions/${s.id}`, 'DELETE'));
  });
  $('termRemoveProject').addEventListener('click', async () => {
    const p = data.projects.find((x) => x.id === projectId);
    if (p && await ask({ title: `¿Quitar el proyecto "${p.name}" de la lista?`, text: 'Se cierran sus terminales. La carpeta y sus archivos NO se borran.', ok: 'Quitar', danger: true })) run(() => api(`/api/term/projects/${p.id}`, 'DELETE'));
  });
  $('termRemoveAgent').addEventListener('click', async () => {
    const a = data.agents.find((x) => x.id === agentId);
    if (a && await ask({ title: `¿Quitar el agente "${a.name}"?`, text: 'Se cierran sus terminales en todos los proyectos.', ok: 'Quitar', danger: true })) run(() => api(`/api/term/agents/${a.id}`, 'DELETE'));
  });
  $('termProjectForm').addEventListener('submit', (e) => {
    e.preventDefault();
    run(async () => {
      if (!$('termPath').value.trim()) throw new Error('Escribe la ruta de la carpeta');
      const p = await api('/api/term/projects', 'POST', { path: $('termPath').value });
      projectId = p.id; $('termPath').value = '';
    });
  });
  $('termAgentForm').addEventListener('submit', (e) => {
    e.preventDefault();
    run(async () => {
      if (!$('termAgentName').value.trim()) throw new Error('Escribe el nombre del agente');
      const a = await api('/api/term/agents', 'POST', { name: $('termAgentName').value, cmd: $('termAgentCmd').value });
      agentId = a.id; e.target.reset();
    });
  });

  function select(project, agent) {
    projectId = project; localStorage.setItem('rodrios_term_project', project);
    if (agent) { agentId = agent; localStorage.setItem('rodrios_term_agent', agent); }
    render(true);
  }

  // Abrir una carpeta guardada: vuelve a la lista y deja un PowerShell ya situado en ella.
  async function openPath(path) {
    showError('');
    try {
      const p = await api('/api/term/projects', 'POST', { path });
      await refresh();
      const current = data.sessions.find((s) => s.project_id === p.id);
      select(p.id, current ? current.agent_id : 'shell');
      setMode('terms');
      if (!current) await api('/api/term/sessions', 'POST', { project_id: p.id, agent_id: 'shell', model: '' });
      await refresh();
      showCurrent(true);
      toast(`Abierto: cd "${p.path}"`);
    } catch (e) { showError(e.message); }
  }
  $('termSaved').addEventListener('change', (e) => { const path = e.target.value; e.target.value = ''; if (path) openPath(path); });

  // Para references.js y panel.js.
  window.rodriosTerm = {
    openPath,
    usageText,
    // Abre la pestaña de revisión en la copia de un agente.
    review: async (path, source) => {
      await run(async () => select((await api('/api/term/projects', 'POST', { path })).id));
      setMode('review');
      document.dispatchEvent(new CustomEvent('rodrios:review', { detail: source }));
    },
    run: (url, method, body) => run(() => api(url, method, body)),
    jump: (project, agent) => { select(project, agent); setMode('terms'); },
    copy: (text) => navigator.clipboard.writeText(text).then(() => toast(`Copiado: ${text}`), () => showError('No se pudo copiar')),
    toast,
    openFile: async (path, file) => {
      await run(async () => select((await api('/api/term/projects', 'POST', { path })).id));
      setMode('files');
      document.dispatchEvent(new CustomEvent('rodrios:open-file', { detail: file }));
    },
    project: () => data.projects.find((p) => p.id === projectId),
    // Escribe en la terminal visible, sin pulsar Intro.
    type: (text) => {
      const t = terms.get(sessionOf(projectId, agentId)?.id);
      if (!t || t.ws.readyState !== WebSocket.OPEN) return false;
      t.ws.send(JSON.stringify({ t: 'i', d: text }));
      t.term.focus();
      return true;
    },
    error: showError,
  };

  new ResizeObserver(() => { if (visible()) showCurrent(false); }).observe($('termStage'));
  document.addEventListener('rodrios:view', (e) => { if (e.detail === 'agentes') refresh().then(() => showCurrent(true)); });
  setInterval(() => { if (!document.hidden) refresh(); }, 1500);
  api('/api/term/models').then((m) => { models = m; modelFor = null; refresh(); }).catch(() => {});
  refresh();
  loadTemplates();
})();
