/**
 * RodriOS Center — Crear skills propias: plantilla, IA en la web, OpenCode gratis o Claude/Codex.
 * Todas terminan en el mismo borrador. Nada se guarda sin que el usuario pulse "Guardar skill".
 */
(() => {
  const $ = (id) => document.getElementById(id);
  if (!$('skillCreate')) return;

  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const WEB = { claude: 'https://claude.ai/', chatgpt: 'https://chatgpt.com/', gemini: 'https://gemini.google.com/' };
  let models = {}, questions = [], freeLoaded = false, way = localStorage.getItem('rodrios_skill_way') || 'form';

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

  const status = (text) => ($('creStatus').textContent = text);
  const isFree = () => way === 'opencode';
  const request = () => ({ ai: $('creAi').value, model: isFree() ? $('creFree').value : $('creModel').value.trim(), idea: $('creIdea').value.trim() });
  const fillModels = () => { $('creModels').innerHTML = (models[$('creAi').value] || []).map((m) => `<option value="${esc(m.id)}" label="${esc(m.name)}"></option>`).join(''); };

  async function loadFree() {
    if (freeLoaded) return;
    freeLoaded = true;
    $('creFree').innerHTML = '<option value="">Buscando modelos gratuitos…</option>';
    try {
      const { models: list } = await api('/api/skills/ai/free-models');
      $('creFree').innerHTML = list.map((m) => `<option value="${esc(m)}">${esc(m.replace('opencode/', ''))}</option>`).join('') || '<option value="">No se encontraron modelos gratuitos</option>';
      if (!list.length) freeLoaded = false;
    } catch (e) { freeLoaded = false; status(e.message); }
  }

  function choose(next) {
    way = next;
    localStorage.setItem('rodrios_skill_way', way);
    $('creWays').querySelectorAll('[data-way]').forEach((b) => { b.classList.toggle('on', b.dataset.way === way); b.setAttribute('aria-checked', b.dataset.way === way); });
    const ai = way === 'opencode' || way === 'paid';
    document.querySelectorAll('#skillCreate [data-pane]').forEach((p) => (p.hidden = p.dataset.pane !== (ai ? 'ai' : way)));
    if (ai) {
      if (isFree()) $('creAi').value = 'opencode';
      else if ($('creAi').value === 'opencode') $('creAi').value = 'claude';
      $('creAiLabel').hidden = $('creModel').hidden = isFree();
      $('creFree').hidden = !isFree();
      $('creNote').textContent = isFree()
        ? 'OpenCode trabaja sin permisos para tocar tu PC. Algunos modelos gratuitos guardan lo que envías para entrenar: no escribas datos personales ni contraseñas.'
        : 'Cada consulta gasta cuota de tu cuenta.';
      questions = []; $('creQuestions').innerHTML = ''; $('creMake').hidden = true;
      fillModels();
      if (isFree()) loadFree();
    }
    status('');
  }

  // Muestra el borrador común, con los avisos de la misma revisión que usa la importación.
  async function draft(d) {
    $('creName').value = d.name;
    $('creDesc').value = d.description;
    $('creBody').value = d.instructions;
    let warnings = d.warnings;
    if (!warnings) {
      const data = new FormData();
      data.append('target', 'claude');
      data.append('path', 'SKILL.md');
      data.append('file', new Blob([`---\nname: borrador\ndescription: borrador\n---\n${d.instructions}`]), 'SKILL.md');
      warnings = await fetch('/api/skills/import', { method: 'POST', headers: { 'X-RodriOS': '1' }, body: data }).then((r) => (r.ok ? r.json() : null)).then((r) => r?.warnings || []).catch(() => []);
    }
    $('creWarn').textContent = warnings.length ? `Revisa antes de guardar: ${warnings.join(' · ')}.` : '';
    $('creWarn').hidden = !warnings.length;
    $('creDraft').hidden = false;
    $('creDraft').scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  }

  async function run(waiting, fn) {
    const buttons = [$('creAsk'), $('creMake'), $('creSave'), $('tplMake'), $('webUse')];
    buttons.forEach((b) => (b.disabled = true));
    status(waiting);
    try {
      status((await fn()) || '');
    } catch (e) {
      status(e.message);
    }
    buttons.forEach((b) => (b.disabled = false));
  }

  // ---------- Plantilla sin IA ----------
  const slug = (text) => text.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').split('-').slice(0, 5).join('-').slice(0, 64);
  const items = (id) => $(id).value.split('\n').map((l) => l.replace(/^\s*(?:[-*]|\d+\.)\s*/, '').trim()).filter(Boolean);

  $('tplMake').addEventListener('click', () => run('Armando…', async () => {
    const what = $('tplWhat').value.trim(), when = $('tplWhen').value.trim(), result = $('tplResult').value.trim();
    const steps = items('tplSteps'), avoid = items('tplAvoid');
    if (!what || !when || !steps.length) throw new Error('Completa qué hace, cuándo usarla y al menos un paso');
    const instructions = [`# ${what}`, `## Cuándo usarla\n${when}`, `## Pasos\n${steps.map((s, i) => `${i + 1}. ${s}`).join('\n')}`,
      result && `## Resultado esperado\n${result}`, avoid.length && `## No hacer\n${avoid.map((a) => `- ${a}`).join('\n')}`].filter(Boolean).join('\n\n');
    await draft({ name: slug(what), description: `${what}. Úsala ${when.charAt(0).toLowerCase()}${when.slice(1)}`, instructions });
    return 'Borrador armado sin usar ninguna IA. Revísalo y guárdalo.';
  }));

  // ---------- IA en la web: copiar y pegar ----------
  const webPrompt = (idea) => `Escribe en español una "skill" (instrucciones reutilizables para un agente de programación) a partir de esta idea. Usa solo lo que digo: no inventes requisitos, rutas ni programas; si algo falta, deja una nota "Por definir". No incluyas comandos que se ejecuten solos, scripts, ni instrucciones para saltarse confirmaciones o permisos.\nResponde SOLO con un objeto JSON: {"name":"nombre-en-minusculas-con-guiones","description":"una línea: qué hace y cuándo usarla","instructions":"cuerpo en Markdown, sin cabecera ---"}\n\nMi idea:\n${idea}`;

  $('webCopy').addEventListener('click', () => run('Copiando…', async () => {
    const idea = $('webIdea').value.trim();
    if (!idea) throw new Error('Escribe primero tu idea');
    await navigator.clipboard.writeText(webPrompt(idea));
    return 'Instrucción copiada. Abre una IA, pégala (Ctrl+V), y copia su respuesta aquí abajo.';
  }));

  document.querySelectorAll('#skillCreate [data-web]').forEach((b) => b.addEventListener('click', () => {
    if (window.ipc) window.ipc.postMessage(JSON.stringify({ popup: b.dataset.web }));
    else window.open(WEB[b.dataset.web], `rodrios-${b.dataset.web}`, 'popup,noopener,width=440,height=680');
  }));

  $('webUse').addEventListener('click', () => run('Leyendo la respuesta…', async () => {
    const text = $('webReply').value.trim();
    if (!text) throw new Error('Pega primero la respuesta de la IA');
    let d = null;
    try { d = JSON.parse(text.slice(text.indexOf('{'), text.lastIndexOf('}') + 1)); } catch {}
    const ok = typeof d?.instructions === 'string';
    await draft(ok
      ? { name: slug(String(d.name || '')), description: String(d.description || ''), instructions: d.instructions }
      : { name: slug($('webIdea').value), description: $('webIdea').value.trim().slice(0, 200), instructions: text });
    return ok ? 'Borrador listo. Léelo antes de guardar.' : 'La respuesta no venía en el formato pedido: la puse entera en las instrucciones para que la ordenes.';
  }));

  // ---------- Preguntas y borrador con IA ----------
  $('creAi').addEventListener('change', () => { $('creModel').value = ''; fillModels(); });

  $('creAsk').addEventListener('click', () => run('La IA está pensando las preguntas…', async () => {
    if (!request().idea) throw new Error('Escribe primero tu idea');
    ({ questions } = await api('/api/skills/ai/questions', 'POST', request()));
    $('creQuestions').innerHTML = questions.map((q, i) => `<div><label for="creA${i}">${esc(q.question)}</label>
      <textarea id="creA${i}" rows="2" maxlength="2000" placeholder="${esc(q.example)}"></textarea></div>`).join('');
    $('creMake').hidden = false;
    return 'Responde lo que sepas; lo que dejes vacío quedará por definir.';
  }));

  $('creMake').addEventListener('click', () => run('La IA está redactando el borrador…', async () => {
    const answers = questions.map((q, i) => ({ question: q.question, answer: $(`creA${i}`).value.trim() || '(sin respuesta)' }));
    await draft(await api('/api/skills/ai/draft', 'POST', { ...request(), answers }));
    return 'Borrador listo. La IA puede equivocarse: léelo y corrígelo antes de guardar.';
  }));

  // ---------- Guardar ----------
  $('creSave').addEventListener('click', () => run('Guardando…', async () => {
    const name = $('creName').value.trim();
    await api('/api/skills/create', 'POST', {
      name, description: $('creDesc').value, instructions: $('creBody').value,
      target: $('skillTarget').value, project_id: $('skillScope').value,
    });
    document.dispatchEvent(new CustomEvent('rodrios:skills-changed'));
    const mark = $('skillTarget').value === 'codex' ? '$' : '/';
    return `✓ Guardada "${name}". Reinicia el agente y llámala con ${mark}${name} (en OpenCode, @${name}).`;
  }));

  $('creWays').addEventListener('click', (e) => { const b = e.target.closest('[data-way]'); if (b) choose(b.dataset.way); });
  choose(way);
  api('/api/term/models').then((m) => { models = m; fillModels(); }).catch(() => {});
})();
