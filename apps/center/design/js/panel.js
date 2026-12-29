/**
 * RodriOS Center — Panel: tareas separadas por proyecto, con historial y atajos a cada carpeta.
 * Recibe los datos de terminal.js (evento rodrios:data) y solo pinta.
 */
(() => {
  const $ = (id) => document.getElementById(id);
  if (!$('boardView')) return;
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const LABEL = { working: 'Trabajando', waiting: 'Espera tu respuesta', idle: 'En reposo', done: 'Terminado', error: 'Terminó con error', off: 'Sin iniciar' };
  const clock = (ts) => new Date(ts * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const day = (ts) => new Date(ts * 1000).toLocaleDateString([], { day: 'numeric', month: 'short' });
  const lasted = (s) => (s < 60 ? `${s} s` : s < 3600 ? `${Math.round(s / 60)} min` : `${(s / 3600).toFixed(1)} h`);
  const cd = (path) => `cd "${path}"`;
  let data = null, selected = null, tasksSig = '', sessionsSig = '';

  const baseOf = (id) => data.agents.find((a) => a.id === String(id).split('~')[0]);
  const logo = (a, name, size) => window.rodriosLogo(!a ? '' : a.id === 'shell' || !a.cmd ? 'shell' : a.cmd.split(/\s+/)[0], name, size);
  const folderName = (path) => path.split(/[\\/]/).filter(Boolean).pop() || path;

  // Una carpeta por atajo guardado; las tareas traen la misma clave.
  function folders() {
    const map = new Map(data.saved.map((s) => [s.key, { ...s, tasks: [] }]));
    for (const t of data.tasks) {
      if (!map.has(t.key)) map.set(t.key, { key: t.key, name: folderName(t.project_path), path: t.project_path, open: null, exists: true, tasks: [] });
      map.get(t.key).tasks.push(t);
    }
    return [...map.values()];
  }

  // Situación de una tarea en palabras, color y avance (0 a 3).
  function state(k) {
    if (k.review) return { cls: 'wait', label: 'Requiere revisión', step: k.status === 'done' ? 3 : 2 };
    if (k.status === 'done') return { cls: 'done', label: 'Terminada', step: 3 };
    if (k.status === 'pending') return { cls: 'wait', label: 'Espera a los demás', step: 0 };
    if (k.status === 'starting') return { cls: 'run', label: 'Arrancando', step: 0 };
    const step = k.progress ? 2 : 1;
    if (k.status === 'running') {
      const live = k.live || 'working';
      return { cls: live === 'waiting' ? 'wait' : 'run', label: k.live ? LABEL[k.live] : 'En marcha', step, live };
    }
    return { cls: 'fail', label: k.status === 'error' ? 'Falló' : 'Se detuvo sin informe', step };
  }

  const CHECK = '<svg class="i" viewBox="0 0 24 24" width="14" height="14" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>';
  const STEPS = ['Recibió la tarea', 'Anotó su avance', 'Entregó el informe'];
  function stepper(k, s) {
    const done = [k.status !== 'pending', !!k.progress, !!k.report];
    const current = k.status === 'running' ? done.indexOf(false) : -1;
    return `<ol class="steps">${STEPS.map((t, i) => `<li class="${done[i] ? 'ok' : i === current ? 'now' : !['running', 'starting', 'pending'].includes(k.status) ? 'miss' : ''}"><i>${done[i] ? CHECK : i + 1}</i><span>${t}</span></li>`).join('')}</ol>`;
  }

  // Cada línea del avance es un punto en una línea de tiempo.
  const timeline = (text) => `<ul class="timeline">${text.split(/\r?\n/).map((l) => l.replace(/^\s*[-*]\s*/, '').trim()).filter(Boolean).map((l) => `<li>${esc(l)}</li>`).join('')}</ul>`;

  function task(k, open, workers) {
    const s = state(k);
    const waiting = workers.some((w) => w.status === 'running');
    const time = k.status === 'pending' ? 'empezará cuando terminen' : k.finished_at ? `de ${clock(k.created_at)} a ${clock(k.finished_at)} · tardó ${lasted(k.finished_at - k.created_at)}` : `lleva ${lasted(Math.max(0, Math.round(Date.now() / 1000) - k.created_at))}`;
    const fold = (id, title, html) => `<details data-id="${esc(id)}"${open.has(id) ? ' open' : ''}><summary>${title}</summary>${html}</details>`;
    const review = k.review ? `<div class="task-review"><strong>El Líder necesita que decidas</strong><div class="files-md">${window.rodriosMarkdown(k.review)}</div>
      <p>Responde en su terminal y, cuando esté resuelto, márcalo.</p><button type="button" class="btn btn-secondary btn-small" data-jump="${esc(k.project_id)}|${esc(k.agent_id)}">Ir a su terminal</button>
      <button type="button" class="btn btn-ghost btn-small" data-reviewed="${esc(k.id)}">Marcar como resuelta</button></div>` : '';
    return `<article class="task ${s.cls}${k.role === 'leader' ? ' leader' : ''}">
      <header>${logo(baseOf(k.agent_id), k.agent_name, 30)}<div><strong>${esc(k.agent_name)}</strong><small>${k.model ? `${esc(k.model)} · ` : ''}${time}</small></div><span class="pill ${s.cls}">${esc(s.label)}</span></header>
      <p class="task-text">${esc(k.task)}</p>
      ${k.branch ? `<p class="task-branch">Rama <code>${esc(k.branch)}</code>${k.isolated ? '' : ' (copia quitada)'}</p>` : ''}
      ${review}
      ${stepper(k, s)}
      ${k.progress ? fold(`a-${k.id}`, 'Ver avance', timeline(k.progress)) : ''}
      ${k.report ? fold(`r-${k.id}`, 'Ver informe', `<div class="files-md report">${window.rodriosMarkdown ? window.rodriosMarkdown(k.report) : esc(k.report)}</div>`) : ''}
      <footer>${k.status === 'pending' ? `${waiting ? '' : `<button type="button" data-integrate="${esc(k.id)}">Integrar lo que hay</button>`}<button type="button" data-forget-task="${esc(k.id)}">Cancelar Líder</button>` : `<button type="button" data-brief="${esc(k.project_path)}|${esc(k.id)}">Ver instrucciones</button>`}${k.isolated ? `<button type="button" data-review="${esc(k.project_path)}|${esc(k.id)}">Ver sus cambios</button>` : ''}${k.archived ? `<button type="button" data-forget-task="${esc(k.id)}">Quitar del historial</button>` : ''}</footer>
    </article>`;
  }

  // Las tareas lanzadas juntas (mismo objetivo y momento) forman un equipo.
  function teams(list) {
    const groups = [];
    for (const k of [...list].sort((a, b) => b.created_at - a.created_at)) {
      const g = groups.find((x) => x.key === k.key && (k.run ? x.run === k.run : x.goal === k.goal && Math.abs(x.at - k.created_at) < 60));
      if (g) g.tasks.unshift(k);
      else groups.push({ run: k.run, key: k.key, goal: k.goal, at: k.created_at, path: k.project_path, tasks: [k] });
    }
    // El Líder, al final de su equipo.
    groups.forEach((g) => g.tasks.sort((a, b) => (a.role === 'leader') - (b.role === 'leader')));
    return groups;
  }

  function team(g, open, showFolder) {
    const total = g.tasks.length;
    const done = g.tasks.filter((k) => k.status === 'done').length;
    const failed = g.tasks.filter((k) => k.status === 'error' || k.status === 'stopped').length;
    const percent = Math.round((g.tasks.reduce((sum, k) => sum + state(k).step, 0) / (total * 3)) * 100);
    const running = g.tasks.some((k) => k.status === 'running' || k.status === 'starting');
    const review = g.tasks.some((k) => k.review);
    const workers = g.tasks.filter((k) => k.role !== 'leader');
    const summary = review ? 'Requiere tu revisión' : done === total ? 'Objetivo cumplido' : `${done} de ${total} ${total === 1 ? 'tarea terminada' : 'tareas terminadas'}${failed ? ` · ${failed} sin terminar` : ''}`;
    return `<section class="team-run${done === total && !review ? ' complete' : ''}">
      <div class="team-run-head"><div class="ring" style="--p:${percent}"><b>${percent}%</b></div>
        <div><h4>${esc(g.goal)}</h4><small>${showFolder ? `${esc(folderName(g.path))} · ` : ''}${day(g.at)}, ${clock(g.at)} · ${summary}${running ? ' · en marcha' : ''}</small>
        <div class="bar">${g.tasks.map((k) => `<span class="${state(k).cls}" title="${esc(k.agent_name)}: ${esc(state(k).label)}"></span>`).join('')}</div></div></div>
      <div class="team-run-tools">${g.run ? `<button type="button" data-board="${esc(g.path)}">Ver pizarra</button>` : ''}${!running && g.tasks.some((k) => k.isolated) ? `<button type="button" data-clean="${esc(g.run)}">Quitar copias de trabajo</button>` : ''}</div>
      <div class="tasks">${g.tasks.map((k) => task(k, open, workers)).join('')}</div>
    </section>`;
  }

  function shortcut(f) {
    const status = !f.exists ? '<span class="pill fail">La carpeta ya no existe</span>' : f.open ? '<span class="pill done">Abierto</span>' : '<span class="pill">Cerrado</span>';
    return `<div class="shortcut"><div><strong>${esc(f.name)}</strong> ${status}<code>${esc(cd(f.path))}</code></div>
      ${f.exists ? `<button type="button" class="btn btn-primary btn-small" data-open-path="${esc(f.path)}">${f.open ? 'Ir a su terminal' : 'Abrir proyecto'}</button>` : ''}
      <button type="button" class="btn btn-ghost btn-small" data-copy="${esc(cd(f.path))}">Copiar cd</button>
      ${f.open ? '' : `<button type="button" class="btn btn-ghost btn-small" data-forget="${esc(f.path)}">Olvidar</button>`}</div>`;
  }

  function paint() {
    const list = folders();
    if (selected === null) selected = list.find((f) => f.open === data.projectId)?.key || '';
    if (selected && !list.some((f) => f.key === selected)) selected = '';
    const open = new Set([...document.querySelectorAll('#boardTasks details[open]')].map((d) => d.dataset.id));
    const tab = (key, name, tasks, title, closed) => {
      const running = tasks.filter((t) => t.status === 'running').length;
      return `<button type="button" class="${key === selected ? 'on' : ''}${closed ? ' closed' : ''}" data-folder="${esc(key)}" title="${esc(title)}">${running ? '<span class="term-dot working"></span>' : ''}${esc(name)}<small>${tasks.length}</small></button>`;
    };
    $('boardTabs').innerHTML = tab('', 'Todos', data.tasks, 'Todas las carpetas') + list.map((f) => tab(f.key, f.name, f.tasks, f.path, !f.open)).join('');
    const folder = list.find((f) => f.key === selected);
    $('boardShortcut').innerHTML = folder ? shortcut(folder) : '';
    const mine = folder ? folder.tasks : data.tasks;
    const current = mine.filter((k) => !k.archived), stored = mine.filter((k) => k.archived);
    const history = stored.length ? `<details class="history" data-id="history"${open.has('history') ? ' open' : ''}><summary>Historial guardado (${stored.length})</summary>${teams(stored).map((g) => team(g, open, !folder)).join('')}</details>` : '';
    $('boardTasks').innerHTML = (teams(current).map((g) => team(g, open, !folder)).join('')
      || `<p class="board-none">${folder ? 'No hay tareas actuales en este proyecto.' : 'Todavía no hay tareas. Créalas en la pestaña Equipo.'}</p>`) + history;
    $('boardClear').hidden = !data.tasks.some((k) => !k.archived && !['running', 'starting', 'pending'].includes(k.status));
  }

  function paintSessions() {
    const name = (id) => data.projects.find((p) => p.id === id)?.name || '—';
    $('boardSessions').innerHTML = data.sessions.map((s) => `<button type="button" class="board-card" data-jump="${esc(s.project_id)}|${esc(s.agent_id)}">${logo(baseOf(s.agent_id), s.name, 28)}
        <div><p><strong>${esc(s.name)}</strong> · ${esc(name(s.project_id))}${s.model ? ` · ${esc(s.model)}` : ''}</p><p class="board-meta">${esc(s.last_line)}</p>${data.usage[s.id] ? `<p class="board-usage">${esc(window.rodriosTerm.usageText(data.usage[s.id]))}</p>` : ''}</div>
        <span class="board-state"><span class="term-dot ${s.status}"></span>${LABEL[s.status]}</span></button>`).join('') || '<p class="board-none">No hay terminales abiertas.</p>';
  }

  function update() {
    if (!data || $('boardView').hidden) return;
    // El minuto entra en la firma para que "lleva 3 min" avance solo.
    const a = JSON.stringify([data.tasks, data.saved, selected, Math.floor(Date.now() / 60000)]);
    if (a !== tasksSig) { tasksSig = a; paint(); }
    const b = JSON.stringify([data.sessions, data.projects, data.usage]);
    if (b !== sessionsSig) { sessionsSig = b; paintSessions(); }
  }

  document.addEventListener('rodrios:data', (e) => { data = e.detail; update(); });
  document.addEventListener('rodrios:mode', (e) => { if (e.detail.mode === 'panel') { selected = null; tasksSig = sessionsSig = ''; update(); } });

  $('boardView').addEventListener('click', async (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    const d = b.dataset, term = window.rodriosTerm;
    if (d.folder !== undefined) { selected = d.folder; tasksSig = ''; update(); }
    else if (d.openPath) term.openPath(d.openPath);
    else if (d.copy) term.copy(d.copy);
    else if (d.brief) { const [path, id] = d.brief.split('|'); term.openFile(path, `.rodrios/tareas/${id}.md`); }
    else if (d.jump) term.jump(...d.jump.split('|'));
    else if (d.review) term.review(...d.review.split('|'));
    else if (d.board) term.openFile(d.board, '.rodrios/equipo/notas.md');
    else if (d.integrate) term.run(`/api/term/team/${d.integrate}/integrate`, 'POST');
    else if (d.reviewed) term.run(`/api/term/team/${d.reviewed}/reviewed`, 'POST');
    else if (d.clean && await window.rodriosConfirm({ title: '¿Quitar las copias de este equipo?', text: 'Se cierran sus terminales y se borran las carpetas. Sus cambios quedan guardados en sus ramas; lo que Git ignora (dependencias, .env) se pierde.', ok: 'Quitar', danger: true })) term.run(`/api/term/runs/${d.clean}/worktrees`, 'DELETE');
    else if (b.id === 'boardClear') term.run('/api/term/team', 'DELETE');
    else if (d.forgetTask && await window.rodriosConfirm({ title: '¿Quitar esta tarea del historial?', text: 'Los archivos del proyecto no se borran.', ok: 'Quitar', danger: true })) term.run(`/api/term/team/${d.forgetTask}`, 'DELETE');
    else if (d.forget && await window.rodriosConfirm({ title: '¿Olvidar este atajo?', text: `Se quita "${d.forget}" de la lista y se borra su historial de tareas. La carpeta y sus archivos NO se tocan.`, ok: 'Olvidar', danger: true })) term.run('/api/term/saved', 'DELETE', { path: d.forget });
  });
})();
