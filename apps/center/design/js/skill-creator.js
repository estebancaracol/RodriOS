/**
 * RodriOS Center — Crear skills propias: idea → preguntas de la IA → borrador → revisar → guardar.
 * Nada se guarda sin que el usuario pulse "Guardar skill".
 */
(() => {
  const $ = (id) => document.getElementById(id);
  if (!$('skillCreate')) return;

  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  let models = {}, questions = [];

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

  const request = () => ({ ai: $('creAi').value, model: $('creModel').value.trim(), idea: $('creIdea').value.trim() });
  const fillModels = () => { $('creModels').innerHTML = (models[$('creAi').value] || []).map((m) => `<option value="${esc(m.id)}" label="${esc(m.name)}"></option>`).join(''); };

  async function run(waiting, fn) {
    const buttons = [$('creAsk'), $('creMake'), $('creSave')];
    buttons.forEach((b) => (b.disabled = true));
    $('creStatus').textContent = waiting;
    try {
      $('creStatus').textContent = (await fn()) || '';
    } catch (e) {
      $('creStatus').textContent = e.message;
    }
    buttons.forEach((b) => (b.disabled = false));
  }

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
    const d = await api('/api/skills/ai/draft', 'POST', { ...request(), answers });
    $('creName').value = d.name;
    $('creDesc').value = d.description;
    $('creBody').value = d.instructions;
    $('creWarn').textContent = d.warnings.length ? `Revisa antes de guardar: ${d.warnings.join(' · ')}.` : '';
    $('creWarn').hidden = !d.warnings.length;
    $('creDraft').hidden = false;
    return 'Borrador listo. La IA puede equivocarse: léelo y corrígelo antes de guardar.';
  }));

  $('creSave').addEventListener('click', () => run('Guardando…', async () => {
    const name = $('creName').value.trim();
    await api('/api/skills/create', 'POST', {
      name, description: $('creDesc').value, instructions: $('creBody').value,
      target: $('skillTarget').value, project_id: $('skillScope').value,
    });
    document.dispatchEvent(new CustomEvent('rodrios:skills-changed'));
    return `Guardada "${name}" según "Instalar para" y "En". Los agentes la ven al abrirlos de nuevo.`;
  }));

  api('/api/term/models').then((m) => { models = m; fillModels(); }).catch(() => {});
})();
