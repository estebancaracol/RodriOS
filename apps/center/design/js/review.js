/**
 * RodriOS Center — Centro de revisión: cambios del directorio principal o de la copia de cada
 * agente, diferencias línea por línea, aceptar o descartar por archivo y commit.
 */
(() => {
  const $ = (id) => document.getElementById(id);
  if (!$('reviewView')) return;
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const Code = window.rodriosCode;
  const badge = (path) => { const t = Code.info(path); return `<b class="ftype" style="--c:${t.color}">${esc(t.badge)}</b>`; };
  const note = (text) => `<p class="board-none">${esc(text)}</p>`;
  let project = '', active = false, source = 'main', selected = '', against = '', data = null, version = null;
  let lastList = '', lastDiff = '', suggested = '', ticks = 0, loading = false, again = false;

  async function api(url, body) {
    const res = await fetch(url, {
      cache: 'no-store', method: body ? 'POST' : 'GET',
      headers: body ? { 'X-RodriOS': '1', 'Content-Type': 'application/json' } : {},
      body: body ? JSON.stringify(body) : undefined,
    });
    const json = await res.json().catch(() => null);
    if (!res.ok) throw new Error(json?.error || 'No se pudo completar');
    return json;
  }
  const query = (extra) => `?source=${encodeURIComponent(source)}${extra || ''}`;
  const error = (msg) => { $('reviewError').textContent = msg || ''; $('reviewError').hidden = !msg; };

  // Mensaje sugerido a partir de lo aceptado, sin gastar IA.
  function suggest() {
    const staged = data.files.filter((f) => f.staged);
    if (!staged.length) return '';
    const verb = staged.every((f) => f.state === 'nuevo' || f.state === 'añadido') ? 'Añade' : staged.every((f) => f.state === 'borrado') ? 'Elimina' : 'Actualiza';
    const names = staged.slice(0, 2).map((f) => f.path.split('/').pop()).join(', ');
    return `${verb} ${names}${staged.length > 2 ? ` y ${staged.length - 2} más` : ''}`;
  }

  // Quién tocó el archivo en su copia.
  function by(names, main, own) {
    const list = main ? names : names.filter((n) => n !== own);
    return list.length ? `<small class="by">${main ? 'De ' : 'También: '}${esc(list.join(', '))}</small>` : '';
  }

  function paintList() {
    const main = source === 'main';
    $('reviewSource').innerHTML = `<option value="main">Directorio principal</option>${data.sources.map((s) => `<option value="${esc(s.id)}">${esc(s.name)} (${s.total})</option>`).join('')}`;
    $('reviewSource').value = source;
    const current = data.sources.find((s) => s.id === source);
    $('reviewBranch').textContent = `${data.total} ${data.total === 1 ? 'archivo cambiado' : 'archivos cambiados'} · ${main ? data.branch || 'sin rama' : current?.branch || ''}`;
    $('reviewFiles').innerHTML = data.files.map((f) => `<button type="button" data-file="${esc(f.path)}" title="${esc(f.path)}" class="${f.path === selected ? 'on' : ''}">
      ${badge(f.path)}<span>${esc(f.path)}${by(f.by, main, current?.name)}</span>
      <small class="s-${esc(f.state)}">${f.staged ? 'aceptado' : esc(f.state)}</small></button>`).join('')
      || note(main ? 'No hay cambios desde el último commit.' : 'Este agente todavía no cambió nada.');
    $('reviewCommit').hidden = !main;
    $('reviewCommitButton').disabled = !data.staged;
    $('reviewCommitButton').textContent = data.staged ? `Commit de ${data.staged} ${data.staged === 1 ? 'archivo' : 'archivos'}` : 'Commit';
    const box = $('reviewMessage'), next = suggest();
    // No se pisa lo que haya escrito el usuario.
    if (box.value === suggested) box.value = next;
    suggested = next;
  }

  async function paintDiff() {
    const file = data?.files.find((f) => f.path === selected);
    if (!file) { lastDiff = ''; $('reviewDiff').innerHTML = note('Elige un archivo de la izquierda para ver sus diferencias línea por línea.'); return; }
    const asked = `${source}|${selected}|${against}`;
    let out;
    try { out = await api(`/api/review/${project}/diff${query(`&path=${encodeURIComponent(selected)}&against=${encodeURIComponent(against)}`)}`); } catch (e) { $('reviewDiff').innerHTML = note(e.message); lastDiff = ''; return; }
    if (asked !== `${source}|${selected}|${against}`) return;
    const main = source === 'main';
    const others = [{ id: 'main', name: 'Directorio principal' }, ...data.sources].filter((s) => s.id !== source);
    const sig = JSON.stringify([selected, source, against, out, file.staged, others.map((o) => o.id)]);
    if (sig === lastDiff) return;
    lastDiff = sig;
    const label = against ? others.find((o) => o.id === against)?.name : '';
    const body = out.binary ? note('Archivo binario: no hay líneas que comparar.') : out.diff ? window.rodriosDiff(out.diff, against ? `De "${label}" (rojo) a la copia elegida (verde).` : undefined) : note('Sin diferencias.');
    const scroll = $('reviewDiff').querySelector('.files-body')?.scrollTop || 0;
    $('reviewDiff').innerHTML = `<div class="files-info">${badge(selected)}<div><strong>${esc(selected)}</strong><small>${esc(file.state)}${file.staged ? ' · aceptado, entra en el commit' : ''}</small></div>
      ${others.length ? `<select data-against aria-label="Comparar con"><option value="">Comparar con el último commit</option>${others.map((o) => `<option value="${esc(o.id)}"${o.id === against ? ' selected' : ''}>Comparar con ${esc(o.name)}</option>`).join('')}</select>` : ''}
      ${file.staged ? '<button type="button" class="btn btn-ghost btn-small" data-act="unaccept">Quitar del commit</button>' : `<button type="button" class="btn btn-primary btn-small" data-act="accept">${main ? 'Aceptar' : 'Traer al principal'}</button>`}
      <button type="button" class="btn btn-ghost btn-small" data-act="discard">Descartar</button></div>
      <div class="files-body">${body}</div>`;
    $('reviewDiff').querySelector('.files-body').scrollTop = scroll;
  }

  async function load() {
    if (!project) return;
    // Pedido mientras se estaba leyendo: se atiende al terminar, no se pierde.
    if (loading) { again = true; return; }
    loading = true;
    const at = project, wanted = source;
    try {
      let next;
      try { next = await api(`/api/review/${at}${query()}`); } catch (e) {
        if (source === 'main' || wanted !== source) throw e;
        source = 'main'; against = '';
        next = await api(`/api/review/${at}${query()}`);
      }
      // Una respuesta de la fuente anterior ya no vale.
      if (at !== project || (wanted !== source && source !== 'main')) { again = true; return; }
      data = next;
      if (!data.files.some((f) => f.path === selected)) selected = data.files[0]?.path || '';
      const sig = JSON.stringify([data, source, selected]);
      if (sig !== lastList) { lastList = sig; paintList(); }
      error('');
      await paintDiff();
    } catch (e) {
      data = null; lastList = lastDiff = '';
      $('reviewFiles').innerHTML = ''; $('reviewCommit').hidden = true; $('reviewBranch').textContent = 'Revisión';
      $('reviewDiff').innerHTML = note(e.message);
    } finally {
      loading = false;
      if (again) { again = false; load(); }
    }
  }

  function reset(id) {
    project = id; selected = against = lastList = lastDiff = suggested = ''; data = null; version = null; source = 'main';
    $('reviewMessage').value = ''; $('reviewFiles').innerHTML = ''; $('reviewDiff').innerHTML = '';
  }

  document.addEventListener('rodrios:mode', (e) => {
    active = e.detail.mode === 'review';
    if (!active) return;
    if (e.detail.projectId !== project) reset(e.detail.projectId || '');
    if (project) load(); else $('reviewDiff').innerHTML = note('Añade primero un proyecto.');
  });
  // Abrir directamente la copia de un agente desde el Panel.
  document.addEventListener('rodrios:review', (e) => { source = e.detail; selected = against = lastList = lastDiff = ''; load(); });

  $('reviewSource').addEventListener('change', (e) => { source = e.target.value; selected = against = lastDiff = ''; load(); });
  $('reviewFiles').addEventListener('click', (e) => {
    const b = e.target.closest('[data-file]');
    if (!b) return;
    selected = b.dataset.file; against = ''; lastList = '';
    $('reviewDiff').innerHTML = note('Cargando…');
    lastDiff = '';
    load();
  });
  $('reviewDiff').addEventListener('change', (e) => { if (e.target.matches('[data-against]')) { against = e.target.value; lastDiff = ''; paintDiff(); } });
  $('reviewDiff').addEventListener('click', async (e) => {
    const action = e.target.closest('[data-act]')?.dataset.act;
    if (!action) return;
    const path = selected, where = source;
    if (action === 'discard' && !await window.rodriosConfirm({ title: '¿Descartar los cambios de este archivo?', text: `${path}\nVuelve a como estaba en el último commit. Se guarda una copia en .rodrios/descartados.`, ok: 'Descartar', danger: true })) return;
    try {
      await api(`/api/review/${project}`, { source: where, path, action });
      error('');
      if (action === 'accept' && where !== 'main') window.rodriosTerm.toast(`${path} traído al directorio principal`);
    } catch (e2) { error(e2.message); return; }
    lastList = lastDiff = '';
    load();
  });
  $('reviewCommit').addEventListener('submit', async (e) => {
    e.preventDefault();
    $('reviewCommitButton').disabled = true;
    try {
      const out = await api(`/api/review/${project}/commit`, { message: $('reviewMessage').value });
      window.rodriosTerm.toast(`Commit ${out.hash} creado`);
      $('reviewMessage').value = suggested = '';
      error('');
    } catch (e2) { error(e2.message); }
    lastList = lastDiff = '';
    load();
  });
  $('reviewRefresh').addEventListener('click', () => { lastList = lastDiff = ''; load(); });

  // El servidor vigila la carpeta: solo se vuelve a leer cuando algo cambió.
  setInterval(async () => {
    if (!active || !project || document.hidden || !$('reviewView').offsetParent) return;
    try {
      const next = (await api(`/api/review/${project}/version`)).version;
      const changed = next !== version;
      version = next;
      if (changed || (next === null && ++ticks % 4 === 0)) load();
    } catch {}
  }, 1200);
})();
