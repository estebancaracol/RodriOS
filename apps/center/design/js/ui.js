/**
 * RodriOS Center — Piezas de interfaz propias: confirmaciones y listas de sugerencias.
 * Sustituyen a los avisos y desplegables genéricos del sistema.
 */
(() => {
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

  // ---------- Confirmación ----------
  window.rodriosConfirm = ({ title, text = '', ok = 'Aceptar', danger = false }) => new Promise((resolve) => {
    const d = document.createElement('dialog');
    d.className = `dlg${danger ? ' danger' : ''}`;
    d.innerHTML = `<form method="dialog"><h3>${esc(title)}</h3>${text ? `<p>${esc(text)}</p>` : ''}
      <div class="dlg-actions"><button class="btn btn-secondary" value="no" autofocus>Cancelar</button>
      <button class="btn ${danger ? 'btn-danger confirm' : 'btn-primary'}" value="yes">${esc(ok)}</button></div></form>`;
    d.addEventListener('close', () => {
      d.remove();
      document.dispatchEvent(new Event('rodrios:overlay'));
      resolve(d.returnValue === 'yes');
    });
    document.body.appendChild(d);
    d.showModal();
    // Las vistas nativas de los chats tapan la página: hay que ocultarlas mientras tanto.
    document.dispatchEvent(new Event('rodrios:overlay'));
  });

  // ---------- Sugerencias para <input list="..."> ----------
  const menu = document.createElement('div');
  menu.className = 'menu';
  menu.setAttribute('role', 'listbox');
  menu.hidden = true;
  let input = null, active = -1;

  const close = () => { menu.hidden = true; input = null; };

  function paint(filter) {
    const list = document.getElementById(input.dataset.list);
    const all = list ? [...list.querySelectorAll('option')].map((o) => ({ value: o.value, name: o.getAttribute('label') || o.value })) : [];
    const q = filter ? input.value.trim().toLowerCase() : '';
    const found = all.filter((o) => `${o.value} ${o.name}`.toLowerCase().includes(q));
    if (!found.length) { menu.hidden = true; return; }
    active = -1;
    menu.innerHTML = (q ? '' : '<button type="button" role="option" data-value="">El predeterminado</button>')
      + found.map((o) => `<button type="button" role="option" data-value="${esc(o.value)}">${esc(o.name)}</button>`).join('');
    // Dentro de un <dialog> modal o de la página: siempre encima y pegado al campo.
    document.body.appendChild(menu);
    menu.hidden = false;
    const r = input.getBoundingClientRect();
    const below = window.innerHeight - r.bottom - 12;
    const up = below < 180 && r.top > below;
    menu.style.left = `${r.left}px`;
    menu.style.width = `${Math.max(r.width, 220)}px`;
    menu.style.maxHeight = `${Math.min(280, up ? r.top - 12 : below)}px`;
    menu.style.top = up ? 'auto' : `${r.bottom + 6}px`;
    menu.style.bottom = up ? `${window.innerHeight - r.top + 6}px` : 'auto';
  }

  function pick(value) {
    const target = input;
    close();
    target.value = value;
    target.dispatchEvent(new Event('change', { bubbles: true }));
  }

  function open(el, filter) {
    // Se quita `list` para que no aparezca además el desplegable del sistema.
    if (el.getAttribute('list')) { el.dataset.list = el.getAttribute('list'); el.removeAttribute('list'); }
    if (!el.dataset.list || el.disabled) return;
    input = el;
    el.autocomplete = 'off';
    paint(filter);
  }

  const isField = (el) => el instanceof HTMLInputElement && (el.hasAttribute('list') || !!el.dataset.list);
  document.addEventListener('focusin', (e) => { if (isField(e.target)) open(e.target, false); });
  document.addEventListener('click', (e) => { if (isField(e.target)) open(e.target, false); else if (!menu.contains(e.target)) close(); });
  document.addEventListener('input', (e) => { if (isField(e.target)) open(e.target, true); });
  document.addEventListener('focusout', (e) => { if (e.target === input) close(); });
  menu.addEventListener('mousedown', (e) => e.preventDefault()); // no quitar el foco del campo
  menu.addEventListener('click', (e) => { const b = e.target.closest('[data-value]'); if (b) pick(b.dataset.value); });
  document.addEventListener('keydown', (e) => {
    if (!input || menu.hidden) return;
    const items = [...menu.children];
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      active = (active + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length;
      items.forEach((b, i) => b.classList.toggle('on', i === active));
      items[active].scrollIntoView({ block: 'nearest' });
      e.preventDefault();
    } else if (e.key === 'Enter' && active >= 0) { e.preventDefault(); pick(items[active].dataset.value); }
    else if (e.key === 'Escape' || e.key === 'Tab') close();
  });
  window.addEventListener('resize', close);
  document.addEventListener('scroll', (e) => { if (e.target !== menu) close(); }, true);
})();
