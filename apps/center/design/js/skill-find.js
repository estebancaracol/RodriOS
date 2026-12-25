/**
 * RodriOS Center — Búsqueda de skills dentro del catálogo ya descargado.
 * Todo ocurre en el navegador: sin servicios externos, sin límites ni cobros.
 */
(() => {
  // Las skills están en inglés: cada palabra en español busca también sus equivalentes.
  const ES = {
    documento: 'document docx', documentos: 'document docx', word: 'docx', texto: 'text writing', textos: 'text writing',
    redactar: 'writing write', escribir: 'writing write', correo: 'email', correos: 'email', informe: 'report', informes: 'report',
    hoja: 'spreadsheet xlsx', hojas: 'spreadsheet xlsx', excel: 'spreadsheet xlsx', tabla: 'table spreadsheet',
    presentacion: 'presentation slides pptx', presentaciones: 'presentation slides pptx', diapositivas: 'slides pptx',
    diseno: 'design', disenar: 'design', interfaz: 'interface frontend ui', colores: 'color theme', marca: 'brand',
    imagen: 'image', imagenes: 'image', foto: 'photo image', video: 'video', audio: 'audio', musica: 'music',
    pagina: 'page web site', sitio: 'site web', aplicacion: 'app application', movil: 'mobile android ios', juego: 'game',
    programar: 'code coding', codigo: 'code', revisar: 'review', revision: 'review', errores: 'bug debug error', depurar: 'debug',
    pruebas: 'test testing', probar: 'test testing', seguridad: 'security', publicar: 'deploy publish', desplegar: 'deploy',
    datos: 'data analytics', analisis: 'analysis analytics', grafica: 'chart visualization', graficas: 'chart visualization',
    base: 'database sql', investigar: 'research', buscar: 'search', traducir: 'translate localization', resumir: 'summary summarize',
    reunion: 'meeting', reuniones: 'meeting', tareas: 'task project', proyecto: 'project', clientes: 'customer sales crm',
    ventas: 'sales', pagos: 'payment billing', dinero: 'finance', documentacion: 'documentation docs', automatizar: 'automation workflow',
  };
  const NEEDS = [
    { id: 'docs', name: 'Documentos', words: 'document docx pdf spreadsheet xlsx pptx slides presentation' },
    { id: 'design', name: 'Diseño', words: 'design frontend figma theme brand visual animation' },
    { id: 'code', name: 'Programación', words: 'code coding developer sdk api framework app' },
    { id: 'test', name: 'Pruebas y errores', words: 'test testing debug bug review security' },
    { id: 'data', name: 'Datos', words: 'data analytics database sql chart dashboard report' },
    { id: 'deploy', name: 'Publicar', words: 'deploy deployment hosting release cloud' },
    { id: 'write', name: 'Escritura', words: 'writing write copy documentation email content' },
  ];
  const SKIP = new Set('a al con de del el en la las lo los mi mis para por que quiero necesito una un unas unos y o como hacer crear algo me ayude'.split(' '));

  const plain = (s) => String(s ?? '').toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '');
  const escape = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  // Coincide al principio de una palabra: "test" no encuentra "latest".
  const at = (w) => new RegExp(`(^|[^a-z0-9])${escape(w)}`);

  // Puntos de una palabra: pesa más en el nombre que en la descripción.
  const points = (skill, word) => {
    const r = at(word);
    return (r.test(skill.name) ? 5 : 0) + (r.test(skill.key) ? 2 : 0) + (r.test(skill.text) ? 1 : 0);
  };

  function find(catalog, query, need) {
    const words = plain(query).split(/[^a-z0-9+#.]+/).filter((w) => w && !SKIP.has(w));
    const terms = words.map((w) => [w, ...(Object.hasOwn(ES, w) ? ES[w].split(' ') : [])]);
    const filter = NEEDS.find((n) => n.id === need)?.words.split(' ');
    const found = [];
    for (const entry of catalog) {
      const skill = { name: plain(entry.name), key: plain(entry.key), text: plain(entry.description) };
      const area = filter ? filter.reduce((sum, w) => sum + points(skill, w), 0) : 0;
      if (filter && area < 2) continue;
      const scores = terms.map((alternatives) => Math.max(...alternatives.map((w) => points(skill, w))));
      const hits = scores.filter(Boolean).length;
      if (terms.length && !hits) continue;
      // Primero las que cubren más palabras; después, las de mayor puntuación.
      found.push({ entry, rank: hits * 100 + scores.reduce((a, b) => a + b, 0) * 3 + area });
    }
    if (terms.length || filter) found.sort((a, b) => b.rank - a.rank);
    return found.map((f) => f.entry);
  }

  const api = { find, NEEDS };
  if (typeof module !== 'undefined') module.exports = api;
  else window.rodriosFinder = api;
})();
