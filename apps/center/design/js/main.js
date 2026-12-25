/**
 * RodriOS Center — UI de escritorio
 * - Navegación entre vistas.
 * - Módulo "live": conectado al core (Inicio, Dispositivos y Compartir en tiempo real vía SSE).
 */

// =====================================================================
// Navegación
// =====================================================================
(() => {
  const navItems = Array.from(document.querySelectorAll('.nav-item[data-view]'));
  const views = Array.from(document.querySelectorAll('.view[id^="view-"]'));
  const titleEl = document.getElementById('pageTitle');
  const subtitleEl = document.getElementById('pageSubtitle');

  const meta = {
    inicio: { title: 'Inicio', subtitle: 'Comparte entre tus dispositivos y trabaja con agentes desde tu PC.' },
    dispositivos: { title: 'Dispositivos', subtitle: 'Gestiona y vincula tus móviles y equipos.' },
    compartir: { title: 'Compartir', subtitle: 'Envía archivos, enlaces y texto entre tus dispositivos.' },
    chats: { title: 'Chats', subtitle: 'WhatsApp y Telegram dentro de RodriOS.' },
    agentes: { title: 'Agentes', subtitle: 'Tus proyectos y agentes, cada uno en su terminal.' },
  };

  function showView(name) {
    if (!meta[name]) return;
    navItems.forEach((btn) => {
      const active = btn.dataset.view === name;
      btn.classList.toggle('is-active', active);
      if (active) btn.setAttribute('aria-current', 'page'); else btn.removeAttribute('aria-current');
    });
    views.forEach((view) => view.classList.toggle('is-active', view.id === `view-${name}`));
    titleEl.textContent = meta[name].title;
    subtitleEl.textContent = meta[name].subtitle;
    if (location.hash !== `#${name}`) history.replaceState(null, '', `#${name}`);
    const content = document.querySelector('.content');
    if (content) content.scrollTop = 0;
    document.dispatchEvent(new CustomEvent('rodrios:view', { detail: name }));
  }
  window.rodriosShowView = showView;

  navItems.forEach((btn) => btn.addEventListener('click', () => showView(btn.dataset.view)));
  document.addEventListener('click', (e) => {
    const target = e.target.closest('[data-goto]');
    if (!target) return;
    e.preventDefault();
    showView(target.getAttribute('data-goto'));
  });

  function syncFromHash() {
    const name = (location.hash || '#inicio').replace('#', '');
    showView(meta[name] ? name : 'inicio');
  }
  window.addEventListener('hashchange', syncFromHash);
  syncFromHash();

  // "Vincular dispositivo" lleva a Dispositivos y resalta la tarjeta del QR.
  document.getElementById('btnVincular')?.addEventListener('click', (e) => {
    e.preventDefault();
    showView('dispositivos');
    setTimeout(() => {
      const card = document.getElementById('cardAddDevice');
      if (!card) return;
      card.style.boxShadow = '0 0 0 3px rgba(79,140,255,0.3)';
      card.style.borderColor = '#6aa3ff';
      setTimeout(() => { card.style.boxShadow = ''; card.style.borderColor = ''; }, 1200);
    }, 50);
  });
})();

// =====================================================================
// Live: conexión con el core
// =====================================================================
(() => {
  const $ = (id) => document.getElementById(id);
  const ME = 'PC (hub)';
  const state = {
    items: [], peers: [], info: null, filter: 'all', query: '', openId: null,
    known: new Set(), firstLoad: true, onlineIds: null, view: location.hash.slice(1) || 'inicio', unseen: 0, connected: false,
  };
  let es = null, reloadT = null, peersT = null, pollT = null, stopped = false;

  // ---------- Utilidades ----------
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const icon = (n, size = 18) => `<svg class="i" width="${size}" height="${size}"><use href="#i-${n}"/></svg>`;
  function fmtBytes(n) { if (n < 1024) return n + ' B'; if (n < 1048576) return (n / 1024).toFixed(1) + ' KB'; if (n < 1073741824) return (n / 1048576).toFixed(1) + ' MB'; return (n / 1073741824).toFixed(2) + ' GB'; }
  function fmtRel(ts) {
    const d = Math.max(0, Date.now() / 1000 - ts);
    if (d < 45) return 'ahora';
    if (d < 3600) return `hace ${Math.round(d / 60)} min`;
    if (d < 86400) return `hace ${Math.round(d / 3600)} h`;
    return new Date(ts * 1000).toLocaleDateString([], { day: 'numeric', month: 'short' });
  }
  function dayLabel(ts) {
    const d = new Date(ts * 1000), t = new Date();
    if (d.toDateString() === t.toDateString()) return 'Hoy';
    const y = new Date(t); y.setDate(t.getDate() - 1);
    if (d.toDateString() === y.toDateString()) return 'Ayer';
    return d.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' });
  }
  function category(t) {
    if (t.kind === 'link') return 'link';
    if (t.kind === 'text') return 'text';
    const ct = t.content_type || '', n = t.name || '';
    if (ct.startsWith('image/') || /\.(png|jpe?g|gif|webp|bmp|svg)$/i.test(n)) return 'image';
    if (ct.startsWith('video/') || /\.(mp4|webm|mov|m4v)$/i.test(n)) return 'video';
    if (ct.startsWith('audio/') || /\.(mp3|wav|ogg|m4a|aac|flac)$/i.test(n)) return 'audio';
    if (ct === 'application/pdf' || /\.pdf$/i.test(n)) return 'pdf';
    return 'file';
  }
  const tile = (t, big) => {
    const c = category(t);
    if (c === 'image' && t.view_url && !big) return `<div class="tile2 t-image"><img src="${esc(t.view_url)}" alt="" loading="lazy"></div>`;
    return `<div class="tile2 t-${c}">${icon(c)}</div>`;
  };
  const hostOf = (u) => { try { return new URL(u).hostname.replace(/^www\./, ''); } catch { return u; } };
  const displayName = (t) => (category(t) === 'link' ? hostOf(t.text || t.name) : t.name);

  async function copyText(text) {
    try { if (navigator.clipboard && window.isSecureContext) { await navigator.clipboard.writeText(text); return true; } } catch {}
    const ta = document.createElement('textarea');
    ta.value = text; ta.style.position = 'fixed'; ta.style.opacity = '0';
    document.body.appendChild(ta); ta.select();
    let ok = false; try { ok = document.execCommand('copy'); } catch {}
    ta.remove(); return ok;
  }

  function toast(msg, type = '', ic = 'bell') {
    const el = document.createElement('div');
    el.className = 'toast2 ' + type;
    el.innerHTML = `<span class="ti">${icon(ic, 15)}</span><span>${esc(msg)}</span>`;
    $('toasts').appendChild(el);
    setTimeout(() => { el.classList.add('out'); setTimeout(() => el.remove(), 320); }, 3400);
  }

  async function api(url, opts = {}) {
    const headers = Object.assign({ 'X-RodriOS': '1' }, opts.headers || {});
    const res = await fetch(url, Object.assign({ cache: 'no-store', credentials: 'same-origin' }, opts, { headers }));
    if (res.status === 401) throw new Error('unauthorized');
    return res;
  }

  // ---------- Estado de conexión ----------
    function setLive(mode, msg) {
    state.connected = mode === 'on';
    document.querySelectorAll('[data-live]').forEach((el) => {
      el.className = 'live-pill ' + (mode === 'on' ? 'on' : mode === 'off' ? 'off' : '');
      el.querySelector('.txt').textContent = msg || (mode === 'on' ? 'En vivo' : mode === 'off' ? 'Sin conexión' : 'Conectando...');
    });
    const txt = $('coreStatusText'), dot = $('coreDot');
    if (txt) txt.textContent = msg || (mode === 'on' ? 'Conectado · en vivo' : mode === 'off' ? 'Sin conexión' : 'Conectando...');
    if (dot) { dot.classList.toggle('status-dot-ok', mode === 'on'); dot.classList.toggle('status-dot-warn', mode !== 'on'); }
  }

  async function loadInfo() {
    try {
      const info = await (await fetch('/api/info', { cache: 'no-store' })).json();
      state.info = info;
      document.querySelectorAll('[data-share-url]').forEach((el) => (el.textContent = info.share_url || location.origin));
      document.querySelectorAll('[data-pin]').forEach((el) => (el.textContent = info.pin || 'Solo en el PC'));
    } catch {
      setLive('off');
    }
  }

  // ---------- Dispositivos ----------
  async function loadPeers() {
    try {
      const peers = await (await api('/api/peers')).json();
      const nowOnline = new Set(peers.filter((p) => p.online).map((p) => p.id));
      if (state.onlineIds) {
        peers.forEach((p) => { if (p.online && !state.onlineIds.has(p.id)) toast(`${p.name} se conectó`, 'ok', p.kind === 'mobile-web' ? 'phone' : 'monitor'); });
      }
      state.onlineIds = nowOnline;
      state.peers = peers;
      renderPeers();
    } catch (e) {
      if (e.message === 'unauthorized') renderUnauthorized();
    }
  }

  function peerIcon(p) { return p.kind === 'mobile-web' ? 'phone' : 'monitor'; }

  function renderPeers() {
    const peers = state.peers;
    const online = peers.filter((p) => p.online).length;
    $('statOnline').textContent = online;
    $('statPaired').textContent = peers.length;
    $('statDevicesMeta').innerHTML = peers.length
      ? `<span class="pill pill-green">● ${online} en línea</span> <span class="pill pill-blue">● ${peers.length} emparejado${peers.length === 1 ? '' : 's'}</span>`
      : 'Ningún móvil emparejado todavía';
    const badge = $('navDevicesBadge');
    badge.hidden = !peers.length; badge.textContent = peers.length;

    // Inicio
    const home = $('homeDevices');
    const pcRow = `<div class="device-row">
        <div class="device-icon device-icon-pc" aria-hidden="true">${icon('monitor', 20)}</div>
        <div class="device-info"><p class="device-name">Este PC <span class="tag tag-green">Hub</span></p><p class="device-meta">${esc(state.info?.share_url || '')}</p></div>
      </div>`;
    home.innerHTML = pcRow + (peers.length
      ? peers.slice(0, 4).map((p) => `<div class="device-row${p.online ? '' : ' device-row-muted'}">
          <div class="device-icon device-icon-phone" aria-hidden="true">${icon(peerIcon(p), 20)}</div>
          <div class="device-info">
            <p class="device-name">${esc(p.name)} <span class="tag ${p.online ? 'tag-green' : 'tag-gray'}">${p.online ? 'En línea' : 'Desconectado'}</span></p>
            <p class="device-meta">${p.online ? 'Conectado por Wi‑Fi' : 'Visto ' + fmtRel(p.last_seen)}</p>
          </div>
          <div class="device-actions"><button class="icon-btn" title="Compartir" data-goto="compartir">${icon('share', 17)}</button></div>
        </div>`).join('')
      : `<div class="live-empty">Escanea el QR en <a href="#dispositivos" data-goto="dispositivos" style="color:#8fbeff">Dispositivos</a> para conectar tu móvil.</div>`);

    // Vista Dispositivos
    const grid = $('devicesGrid');
    const cards = peers.map((p, i) => `<article class="device-card${p.online ? '' : ' device-card-muted'}" style="animation-delay:${i * 40}ms">
        <div class="device-card-top">
          <div class="device-card-icon device-icon-phone" aria-hidden="true">${icon(peerIcon(p), 24)}</div>
          <span class="tag ${p.online ? 'tag-green' : 'tag-gray'}"><span class="online-dot ${p.online ? 'on' : ''}"></span> ${p.online ? 'En línea' : 'Desconectado'}</span>
        </div>
        <h3 class="device-card-name">${esc(p.name)}</h3>
        <p class="device-card-meta">${p.kind === 'mobile-web' ? 'Móvil · navegador' : 'Equipo · navegador'}</p>
        <div class="device-card-details">
          <div class="detail"><span class="detail-label">Conexión</span><span class="detail-value">Wi‑Fi (red local)</span></div>
          <div class="detail"><span class="detail-label">Última actividad</span><span class="detail-value">${p.online ? 'Ahora' : fmtRel(p.last_seen)}</span></div>
          <div class="detail"><span class="detail-label">Envíos</span><span class="detail-value">${state.items.filter((t) => t.from === p.name).length}</span></div>
        </div>
        <div class="device-card-actions">
          <button class="btn btn-secondary btn-small" data-goto="compartir">${icon('share', 14)} Compartir</button>
          <button class="btn btn-danger btn-small" data-revoke="${esc(p.id)}" data-name="${esc(p.name)}"><span>Desvincular</span></button>
        </div>
      </article>`).join('');
    const addCard = `<article class="device-card device-card-add qr-card" id="cardAddDevice">
        <img src="/api/qr" alt="Código QR para vincular un móvil" />
        <p class="add-device-title">${peers.length ? 'Vincular otro dispositivo' : 'Vincular un dispositivo'}</p>
        <p class="add-device-text">Escanéalo con la cámara y escribe el PIN. Puedes conectar todos los que quieras.</p>
        <p class="pin-big">${esc(state.info?.pin || '------')}</p>
      </article>`;
    grid.innerHTML = cards + addCard;
  }

  let revokeT = null;
  document.addEventListener('click', async (e) => {
    const b = e.target.closest('[data-revoke]');
    if (!b) return;
    if (!b.classList.contains('confirm')) {
      b.classList.add('confirm'); b.querySelector('span').textContent = '¿Seguro?';
      clearTimeout(revokeT); revokeT = setTimeout(() => { b.classList.remove('confirm'); b.querySelector('span').textContent = 'Desvincular'; }, 3000);
      return;
    }
    try {
      const res = await api('/api/peers/' + encodeURIComponent(b.dataset.revoke), { method: 'DELETE' });
      if (!res.ok && res.status !== 404) throw new Error();
      toast(`${b.dataset.name} desvinculado`, 'ok', 'check');
      loadPeers();
    } catch { toast('No se pudo desvincular', 'err', 'x'); }
  });

  // ---------- Transferencias ----------
  async function loadTransfers() {
    try {
      const data = await (await api('/api/transfers')).json();
      const items = Array.isArray(data) ? data : [];
      const fresh = new Set();
      if (!state.firstLoad) items.forEach((t) => { if (!state.known.has(t.id)) fresh.add(t.id); });
      state.known = new Set(items.map((t) => t.id));
      state.firstLoad = false;
      state.items = items;
      renderFeed(fresh);
      renderHome();
    } catch (e) {
      if (e.message === 'unauthorized') renderUnauthorized(); else setLive('off');
    }
  }

  function renderUnauthorized() {
    const msg = `<div class="empty2"><div class="bubble">${icon('lock', 26)}</div><strong>Esta vista es para el PC</strong>Ábrela en <b>http://localhost:${esc(state.info?.port || location.port)}/app/</b> en el equipo donde corre el core. Desde el móvil usa la URL del QR.</div>`;
    $('transferListLive').innerHTML = msg;
    $('homeActivity').innerHTML = '<li class="live-empty">Sin autorización.</li>';
    $('homeDevices').innerHTML = '<div class="live-empty">Sin autorización.</div>';
    setLive('off');
  }

  function renderHome() {
    const today = state.items.filter((t) => dayLabel(t.created_at) === 'Hoy');
    $('statToday').textContent = today.length;
    const files = today.filter((t) => t.kind === 'file').length;
    $('statTodayMeta').textContent = today.length ? `${files} archivo${files === 1 ? '' : 's'} · ${today.length - files} nota${today.length - files === 1 ? '' : 's'}/enlace${today.length - files === 1 ? '' : 's'}` : 'Archivos, enlaces y notas';

    const dot = { image: 'dot-violet', video: 'dot-violet', audio: 'dot-amber', pdf: 'dot-amber', file: 'dot-cyan', link: 'dot-cyan', text: 'dot-green' };
    const verb = { image: 'una foto', video: 'un video', audio: 'un audio', pdf: 'un PDF', file: 'un archivo', link: 'un enlace', text: 'una nota' };
    const list = $('homeActivity');
    if (!state.items.length) { list.innerHTML = '<li class="live-empty">Aún no hay actividad. Comparte algo para empezar.</li>'; return; }
    list.innerHTML = state.items.slice(0, 6).map((t, i) => {
      const c = category(t);
      return `<li class="activity-row clickable" data-open="${esc(t.id)}" style="animation-delay:${i * 30}ms">
        <span class="activity-dot ${dot[c]}"></span>
        <div style="min-width:0">
          <p class="activity-text"><strong>${esc(t.from || 'web')}</strong> compartió ${verb[c]}: ${esc(displayName(t))}</p>
          <p class="activity-time">${fmtRel(t.created_at)} · compartir</p>
        </div>
      </li>`;
    }).join('');
  }

  function matches(t) {
    const c = category(t), f = state.filter;
    if (f !== 'all') {
      if (f === 'doc' && !(c === 'file' || c === 'pdf')) return false;
      if (f !== 'doc' && f !== c) return false;
    }
    if (state.query) {
      const q = state.query.toLowerCase();
      if (![t.name, t.text, t.from].some((v) => (v || '').toLowerCase().includes(q))) return false;
    }
    return true;
  }

  function renderFeed(fresh = new Set()) {
    const list = $('transferListLive');
    $('feedCount').textContent = state.items.length;
    const items = state.items.filter(matches);
    if (!state.items.length) {
      list.innerHTML = `<div class="empty2"><div class="bubble">${icon('inbox', 26)}</div><strong>Todavía no hay nada</strong>Escribe una nota, pega un enlace o suelta un archivo: aparecerá aquí y en tus dispositivos.</div>`;
      return;
    }
    if (!items.length) {
      list.innerHTML = `<div class="empty2"><div class="bubble">${icon('search', 26)}</div><strong>Sin resultados</strong>Prueba con otro filtro o búsqueda.</div>`;
      return;
    }
    let html = '', last = '', idx = 0;
    for (const t of items) {
      const day = dayLabel(t.created_at);
      if (day !== last) { if (last) html += '</div>'; html += `<div class="day2">${esc(day)}</div><div class="items2">`; last = day; }
      const c = category(t);
      const act = c === 'text' || c === 'link'
        ? `<button class="icon-btn" data-copy="${esc(t.id)}" title="Copiar">${icon('copy', 17)}</button>`
        : `<a class="icon-btn" href="${esc(t.download_url || '#')}" data-stop title="Descargar">${icon('download', 17)}</a>`;
      const size = c === 'text' || c === 'link' ? '' : `<span class="sep">·</span><span>${fmtBytes(t.size_bytes || 0)}</span>`;
      html += `<div class="item2${fresh.has(t.id) ? ' new' : ''}" data-open="${esc(t.id)}" style="animation-delay:${Math.min(idx++, 12) * 20}ms">
        ${tile(t)}
        <div style="min-width:0">
          <div class="it2-name" title="${esc(t.name)}">${esc(displayName(t))}</div>
          <div class="it2-meta"><span class="from">${esc(t.from || 'web')}</span>${size}<span class="sep">·</span><span>${fmtRel(t.created_at)}</span></div>
        </div>
        ${act}
      </div>`;
    }
    list.innerHTML = html + '</div>';
  }

  document.addEventListener('click', async (e) => {
    const cp = e.target.closest('[data-copy]');
    if (cp) {
      e.stopPropagation();
      const t = state.items.find((x) => x.id === cp.dataset.copy);
      (t && (await copyText(t.text || ''))) ? toast('Copiado al portapapeles', 'ok', 'check') : toast('No se pudo copiar', 'err', 'x');
      return;
    }
    if (e.target.closest('[data-stop]')) return;
    const row = e.target.closest('[data-open]');
    if (row) openViewer(row.dataset.open);
  });

  $('feedChips').addEventListener('click', (e) => {
    const chip = e.target.closest('.chip2'); if (!chip) return;
    document.querySelectorAll('.chip2').forEach((c) => c.classList.toggle('on', c === chip));
    state.filter = chip.dataset.f; renderFeed();
  });
  $('feedSearch').addEventListener('input', () => { state.query = $('feedSearch').value.trim(); renderFeed(); });

  // Búsqueda global de la barra superior -> historial.
  const globalSearch = $('globalSearch');
  globalSearch?.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter') return;
    window.rodriosShowView('compartir');
    $('feedSearch').value = globalSearch.value; state.query = globalSearch.value.trim(); renderFeed();
  });

  // ---------- Visor ----------
  function openViewer(id) {
    const t = state.items.find((x) => x.id === id); if (!t) return;
    state.openId = id;
    const c = category(t), src = esc(t.view_url || '');
    $('vTile').outerHTML = tile(t, true).replace('class="tile2', 'id="vTile" class="tile2');
    $('vTitle').textContent = displayName(t);
    $('vMeta').textContent = [t.from && `de ${t.from}`, c !== 'text' && c !== 'link' ? fmtBytes(t.size_bytes || 0) : null, new Date(t.created_at * 1000).toLocaleString()].filter(Boolean).join(' · ');
    let body;
    if (c === 'image') body = `<img src="${src}" alt="${esc(t.name)}">`;
    else if (c === 'video') body = `<video controls autoplay src="${src}"></video>`;
    else if (c === 'audio') body = `<div style="width:100%;max-width:520px;text-align:center"><div class="tile2 t-audio" style="width:84px;height:84px;border-radius:24px;margin:0 auto 18px">${icon('audio', 34)}</div><audio controls autoplay src="${src}"></audio></div>`;
    else if (c === 'pdf') body = `<iframe src="${src}" title="${esc(t.name)}"></iframe>`;
    else if (c === 'link') { const href = /^https?:\/\//i.test(t.text) ? t.text : '#'; body = `<div class="xv-link"><div class="tile2 t-link" style="width:56px;height:56px;border-radius:16px;margin:0 auto">${icon('link', 24)}</div><div class="host">${esc(hostOf(t.text))}</div><a href="${esc(href)}" target="_blank" rel="noopener noreferrer">${esc(t.text)}</a></div>`; }
    else if (c === 'text') body = `<pre>${esc(t.text)}</pre>`;
    else body = `<div style="text-align:center;color:var(--text-muted)"><div class="tile2 t-file" style="width:72px;height:72px;border-radius:20px;margin:0 auto 12px">${icon('file', 30)}</div><b style="display:block;color:var(--text);margin-bottom:4px">Sin vista previa</b>Puedes abrirlo o descargarlo.</div>`;
    $('vBody').innerHTML = body;

    const acts = [];
    if (c === 'text' || c === 'link') acts.push(`<button class="btn btn-secondary" data-a="copy">${icon('copy', 15)}Copiar</button>`);
    if (c === 'link') acts.push(`<a class="btn btn-primary" href="${esc(/^https?:\/\//i.test(t.text) ? t.text : '#')}" target="_blank" rel="noopener noreferrer">${icon('external', 15)}Abrir enlace</a>`);
    if (t.view_url) acts.push(`<a class="btn btn-secondary" href="${src}" target="_blank" rel="noopener">${icon('external', 15)}Abrir en pestaña</a>`);
    if (t.download_url) acts.push(`<a class="btn btn-primary" href="${esc(t.download_url)}">${icon('download', 15)}Descargar</a>`);
    acts.push(`<span class="grow"></span><button class="btn btn-danger" data-a="delete">${icon('trash', 15)}<span>Eliminar</span></button>`);
    $('vActions').innerHTML = acts.join('');
    $('viewer').classList.add('open'); $('viewer').setAttribute('aria-hidden', 'false');
  }
  function closeViewer() {
    if (!$('viewer').classList.contains('open')) return;
    $('viewer').classList.remove('open'); $('viewer').setAttribute('aria-hidden', 'true');
    state.openId = null;
    setTimeout(() => { if (!state.openId) $('vBody').innerHTML = ''; }, 300);
  }
  $('vClose').addEventListener('click', closeViewer);
  $('viewer').addEventListener('click', (e) => { if (e.target === $('viewer')) closeViewer(); });
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape') closeViewer(); });

  let delT = null;
  $('vActions').addEventListener('click', async (e) => {
    const b = e.target.closest('[data-a]'); if (!b) return;
    const t = state.items.find((x) => x.id === state.openId); if (!t) return;
    if (b.dataset.a === 'copy') { (await copyText(t.text || '')) ? toast('Copiado al portapapeles', 'ok', 'check') : toast('No se pudo copiar', 'err', 'x'); }
    if (b.dataset.a === 'delete') {
      if (!b.classList.contains('confirm')) {
        b.classList.add('confirm'); b.querySelector('span').textContent = '¿Seguro? Clic otra vez';
        clearTimeout(delT); delT = setTimeout(() => { b.classList.remove('confirm'); b.querySelector('span').textContent = 'Eliminar'; }, 3000);
        return;
      }
      try {
        const res = await api('/api/transfers/' + encodeURIComponent(t.id), { method: 'DELETE' });
        if (!res.ok && res.status !== 404) throw new Error();
        state.items = state.items.filter((x) => x.id !== t.id);
        closeViewer(); renderFeed(); renderHome(); toast('Eliminado', 'ok', 'trash');
      } catch { toast('No se pudo eliminar', 'err', 'x'); }
    }
  });

  // ---------- Enviar texto ----------
  async function sendText(text) {
    text = (text || '').trim(); if (!text) return false;
    try {
      const res = await api('/api/transfers/text', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ text, to: 'hub' }) });
      const data = await res.json(); if (!res.ok) throw new Error(data.error || 'Error');
      toast('Enviado a tus dispositivos', 'ok', 'check');
      return true;
    } catch (e) { toast(e.message === 'unauthorized' ? 'Sin autorización' : e.message, 'err', 'x'); return false; }
  }

  const ta = $('shareText');
  function onTextChange() {
    const v = ta.value.trim();
    $('btnSendShare').disabled = !v;
    $('shareHint').outerHTML = /^https?:\/\/\S+$/i.test(v)
      ? `<span class="kind2" id="shareHint">${icon('link', 12)}Enlace</span>`
      : '<span class="hint2" id="shareHint">Ctrl + Enter para enviar</span>';
    ta.style.height = 'auto'; ta.style.height = Math.min(320, Math.max(130, ta.scrollHeight)) + 'px';
  }
  ta.addEventListener('input', onTextChange);
  ta.addEventListener('keydown', (e) => { if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); $('btnSendShare').click(); } });
  $('btnSendShare').addEventListener('click', async () => {
    $('btnSendShare').disabled = true;
    if (await sendText(ta.value)) { ta.value = ''; }
    onTextChange();
  });

  // Compartir rápido (Inicio)
  const quickText = $('quickText');
  $('quickSend').addEventListener('click', async () => { if (await sendText(quickText.value)) quickText.value = ''; });
  quickText.addEventListener('keydown', (e) => { if (e.key === 'Enter') $('quickSend').click(); });

  // Pestañas
  $('seg2').addEventListener('click', (e) => {
    const b = e.target.closest('button[data-tab]'); if (!b) return;
    const file = b.dataset.tab === 'file';
    document.querySelectorAll('#seg2 button').forEach((x) => x.classList.toggle('on', x === b));
    $('seg2').classList.toggle('right', file);
    $('tab2Text').hidden = file; $('tab2File').hidden = !file;
  });

  // ---------- Subida de archivos (cola) ----------
  const queue = []; let uploading = false;
  function enqueue(files) {
    for (const f of files) {
      const li = document.createElement('li');
      li.className = 'q2';
      li.innerHTML = `<span class="q2-i">${icon('upload', 15)}</span><div style="min-width:0"><div class="q2-n">${esc(f.name)}</div><div class="q2-bar"><i></i></div></div><span class="q2-s">En cola</span>`;
      $('shareQueue').appendChild(li);
      queue.push({ file: f, li });
    }
    pump();
  }
  function pump() {
    if (uploading || !queue.length) return;
    uploading = true;
    const { file, li } = queue.shift();
    const bar = li.querySelector('.q2-bar > i'), st = li.querySelector('.q2-s');
    const fd = new FormData(); fd.append('to', 'hub'); fd.append('file', file);
    const xhr = new XMLHttpRequest();
    xhr.open('POST', '/api/transfers/file');
    xhr.setRequestHeader('X-RodriOS', '1');
    xhr.upload.onprogress = (e) => { if (e.lengthComputable) { const p = Math.round((e.loaded / e.total) * 100); bar.style.width = p + '%'; st.textContent = p + '%'; } };
    const finish = (ok, msg) => {
      li.classList.add(ok ? 'done' : 'err');
      li.querySelector('.q2-i').innerHTML = icon(ok ? 'check' : 'x', 15);
      st.textContent = msg; if (ok) bar.style.width = '100%';
      if (ok) setTimeout(() => { li.style.transition = 'opacity .3s'; li.style.opacity = '0'; setTimeout(() => li.remove(), 300); }, 2500);
      uploading = false; pump();
    };
    xhr.onload = () => {
      let data = {}; try { data = JSON.parse(xhr.responseText); } catch {}
      if (xhr.status >= 200 && xhr.status < 300) finish(true, fmtBytes(file.size));
      else finish(false, data.error || 'Error ' + xhr.status);
    };
    xhr.onerror = () => finish(false, 'Error de red');
    xhr.send(fd);
  }
  function wireDrop(zone, input, onFiles) {
    zone.addEventListener('click', () => input.click());
    zone.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); input.click(); } });
    input.addEventListener('change', () => { if (input.files.length) onFiles(Array.from(input.files)); input.value = ''; });
    ['dragenter', 'dragover'].forEach((ev) => zone.addEventListener(ev, (e) => { e.preventDefault(); zone.classList.add('dragover'); }));
    ['dragleave', 'drop'].forEach((ev) => zone.addEventListener(ev, (e) => { e.preventDefault(); zone.classList.remove('dragover'); }));
    zone.addEventListener('drop', (e) => { const fs = Array.from(e.dataTransfer?.files || []); if (fs.length) onFiles(fs); });
  }
  const toFileTab = () => document.querySelector('#seg2 [data-tab="file"]').click();
  wireDrop($('dropzoneShare'), $('shareFileInput'), enqueue);
  wireDrop($('quickDrop'), $('quickFile'), (fs) => { window.rodriosShowView('compartir'); toFileTab(); enqueue(fs); });
  window.addEventListener('dragover', (e) => e.preventDefault());
  window.addEventListener('drop', (e) => {
    if (e.target.closest && e.target.closest('#dropzoneShare, #quickDrop')) return;
    if (e.target.closest && e.target.closest('#view-agentes')) { e.preventDefault(); return; }
    e.preventDefault();
    const fs = Array.from(e.dataTransfer?.files || []);
    if (fs.length) { window.rodriosShowView('compartir'); toFileTab(); enqueue(fs); }
  });
  window.addEventListener('paste', (e) => {
    if (e.target === ta || e.target === quickText || e.target.closest?.('#view-agentes')) return;
    const fs = Array.from(e.clipboardData?.files || []);
    if (fs.length) { window.rodriosShowView('compartir'); toFileTab(); enqueue(fs); }
  });

  // ---------- Badge "nuevo" en Compartir ----------
  document.addEventListener('rodrios:view', (e) => {
    state.view = e.detail;
    if (state.view === 'compartir') { state.unseen = 0; updateShareBadge(); }
  });
  function updateShareBadge() { const b = $('navShareBadge'); b.hidden = !state.unseen; b.textContent = state.unseen; }

  // ---------- Tiempo real (SSE) ----------
  function scheduleReload() { clearTimeout(reloadT); reloadT = setTimeout(loadTransfers, 120); }
  function schedulePeers() { clearTimeout(peersT); peersT = setTimeout(loadPeers, 150); }

  function connect() {
    if (stopped) return;
    if (es) es.close();
    setLive('connecting');
    es = new EventSource('/api/events');
    es.onopen = () => setLive('on');
    es.onmessage = (m) => {
      let ev; try { ev = JSON.parse(m.data); } catch { return; }
      if (ev.type === 'hello' || ev.type === 'resync') { setLive('on'); loadInfo().then(() => { scheduleReload(); schedulePeers(); }); }
      else if (ev.type === 'transfer_created') {
        scheduleReload();
        if (ev.from !== ME) {
          toast(`${ev.from} envió “${ev.name}”`, '', ev.kind === 'file' ? 'file' : ev.kind);
          if (state.view !== 'compartir') { state.unseen++; updateShareBadge(); }
        }
      } else if (ev.type === 'transfer_deleted') {
        state.items = state.items.filter((x) => x.id !== ev.id);
        if (state.openId === ev.id) closeViewer();
        renderFeed(); renderHome();
      } else if (ev.type === 'peers_changed') schedulePeers();
      else if (ev.type === 'shutdown') markShutdown();
    };
    es.onerror = () => {
      if (stopped) return;
      if (!es || es.readyState === EventSource.CLOSED) { setLive('off'); setTimeout(connect, 3000); }
      else setLive('connecting');
    };
  }

  // Refrescar los tiempos relativos y respaldo por si se corta SSE.
  setInterval(() => { renderHome(); if (!state.openId) renderFeed(); renderPeers(); }, 60000);
  pollT = setInterval(() => { loadTransfers(); loadPeers(); }, 60000);
  document.addEventListener('visibilitychange', () => { if (!document.hidden) { loadTransfers(); loadPeers(); } });

  async function shutdownServer() {
    const btn = $('btnShutdown');
    if (!btn || btn.disabled) return;
    const sure = await window.rodriosConfirm({
      title: '¿Apagar RodriOS Center?',
      text: 'Se cerrará el servidor y se liberará el puerto. Todos los dispositivos se desconectarán. Para volver a usarlo tendrás que ejecutarlo de nuevo.',
      ok: 'Apagar', danger: true,
    });
    if (!sure || btn.disabled) return;
    btn.disabled = true;
    const label = btn.querySelector('span');
    if (label) label.textContent = 'Apagando...';
    stopped = true;
    try { clearInterval(pollT); } catch {}
    try {
      await api('/api/shutdown', { method: 'POST' });
      toast('Servidor apagado. Puerto liberado.', 'ok');
    } catch (e) {
      // Si la conexión se cortó justo al apagar, también cuenta como apagado.
      toast('Servidor apagado. Puerto liberado.', 'ok');
    }
    markShutdown();
  }

  function markShutdown() {
    stopped = true;
    try { clearInterval(pollT); } catch {}
    const btn = $('btnShutdown');
    if (btn) { btn.disabled = true; const l = btn.querySelector('span'); if (l) l.textContent = 'Servidor apagado'; }
    try { if (es) es.close(); } catch {}
    setLive('off', 'Apagado');
    const txt = $('coreStatusText');
    if (txt) txt.textContent = 'Servidor apagado (puerto liberado)';
    const pillTxt = document.querySelector('#coreConnPill .txt');
    if (pillTxt) pillTxt.textContent = 'Apagado';
  }

  onTextChange();
  $('btnShutdown')?.addEventListener('click', (e) => { e.preventDefault(); shutdownServer(); });
  loadInfo().then(() => { loadTransfers(); loadPeers(); connect(); });
})();
