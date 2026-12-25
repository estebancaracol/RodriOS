/**
 * RodriOS Center — Las IA en su versión web, en ventanas pequeñas flotantes.
 * Usas tu propia cuenta en cada web; RodriOS no ve ni guarda lo que escribes allí.
 */
(() => {
  const host = document.getElementById('aiWeb');
  if (!host) return;
  // Gemini: estrella de cuatro puntas dibujada aquí.
  window.RODRI_LOGOS.gemini = '<path d="M12 1c.7 6.2 4.8 10.3 11 11-6.2.7-10.3 4.8-11 11-.7-6.2-4.8-10.3-11-11 6.2-.7 10.3-4.8 11-11z"/>';
  const AIS = [
    { id: 'claude', logo: 'claude', name: 'Claude', url: 'https://claude.ai/' },
    { id: 'chatgpt', logo: 'codex', name: 'ChatGPT', url: 'https://chatgpt.com/' },
    { id: 'gemini', logo: 'gemini', name: 'Gemini', url: 'https://gemini.google.com/' },
  ];
  host.innerHTML = AIS.map((a) => `<button type="button" data-web="${a.id}" title="${a.name} en la web" aria-label="Abrir ${a.name} en una ventana">${window.rodriosLogo(a.logo, a.name, 20)}</button>`).join('');
  host.addEventListener('click', (e) => {
    const b = e.target.closest('[data-web]');
    if (!b) return;
    const ai = AIS.find((a) => a.id === b.dataset.web);
    if (window.ipc) window.ipc.postMessage(JSON.stringify({ popup: ai.id }));
    else window.open(ai.url, `rodrios-${ai.id}`, 'popup,noopener,width=440,height=680');
  });
})();
