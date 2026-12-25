/**
 * RodriOS Center — Traduce un Markdown dejando intactos el código, las rutas y la estructura.
 * `translate` recibe fragmentos HTML en inglés y devuelve los mismos en español.
 */
(() => {
  const FENCE = /^\s*(`{3,}|~{3,})/;
  const PREFIX = /^(\s*(?:(?:#{1,6}|[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?|>\s*)+)(.*)$/;
  // Código en línea, destino de enlaces, direcciones, etiquetas y rutas: no se traducen.
  const KEEP = /(`+)[\s\S]*?\1|\]\([^)\s]*\)|https?:\/\/[^\s)>\]]+|<\/?[a-zA-Z][^>]*>|(?:[\w.~-]*[\/\\])+[\w.*-]+\.\w+/g;

  const escape = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const unescape = (s) => s.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, '&');

  /** Parte el documento en trozos fijos (texto) y trozos a traducir (objetos). */
  function split(markdown) {
    const lines = String(markdown).replace(/\r\n?/g, '\n').split('\n');
    const out = [];
    let fence = null, front = lines[0] === '---', open = null;
    const fixed = (s) => { out.push(s); open = null; };
    const text = (prefix, body, extra) => { const b = { prefix, body, ...extra }; out.push(b); return b; };

    lines.forEach((line, i) => {
      if (front) {
        if (i > 0 && line === '---') { front = false; return fixed(line); }
        const m = line.match(/^(description:\s*)(["']?)(.*?)\2\s*$/);
        return m && m[3] && !/^[|>]/.test(m[3]) ? (text(m[1] + m[2], m[3], { suffix: m[2] }), (open = null)) : fixed(line);
      }
      if (fence) { if (line.trim().startsWith(fence)) fence = null; return fixed(line); }
      const f = line.match(FENCE);
      if (f) { fence = f[1]; return fixed(line); }
      if (!line.trim() || /^[\s|:=_*-]+$/.test(line)) return fixed(line);
      if (line.trim().startsWith('|')) {
        const cells = line.trim().replace(/^\||\|$/g, '').split(/(?<!\\)\|/);
        fixed('');
        out.pop();
        return out.push({ cells: cells.map((c) => ({ prefix: '', body: c.trim() })) });
      }
      const p = line.match(PREFIX);
      if (p) { const b = text(p[1], p[2]); open = /#/.test(p[1]) ? null : b; return; }
      // Un párrafo cortado en varias líneas se traduce entero.
      if (open) { open.body += ` ${line.trim()}`; return; }
      if (/^( {4}|\t)/.test(line)) return fixed(line);
      open = text(line.match(/^\s*/)[0], line.trim());
    });
    return out;
  }

  const protect = (body) => {
    const kept = [];
    let html = '', last = 0;
    for (const m of body.matchAll(KEEP)) {
      html += `${escape(body.slice(last, m.index))}<b id="${kept.length}">${escape(m[0])}</b>`;
      kept.push(m[0]);
      last = m.index + m[0].length;
    }
    html += escape(body.slice(last));
    return { html: html.replace(/\*\*(?=\S)(.+?)(?<=\S)\*\*/g, '<strong>$1</strong>'), kept };
  };

  const count = (s, c) => s.split(c).length - 1;

  /** Devuelve el texto con lo protegido en su sitio, o null si el motor movió o alteró algo. */
  const restore = (html, kept, source) => {
    const seen = new Set();
    let intact = true;
    let text = html.replace(/<b id="?(\d+)"?>([\s\S]*?)<\/b>/g, (_, n, inner) => {
      if (seen.has(n) || unescape(inner).trim() !== kept[n]?.trim()) intact = false;
      seen.add(n);
      return `\u0000${n}\u0000`;
    });
    if (!intact || seen.size !== kept.length || /<\/?b\b[^>]*>/.test(text)) return null;
    text = unescape(text.replace(/<\/?strong>/g, '**'));
    text = text.replace(/\u0000(\d+)\u0000/g, (_, n) => kept[n]).replace(/\] \(/g, '](');
    // Mismos acentos graves y corchetes que el original, y ningún enlace sin su apertura.
    if (['`', '[', ']'].some((c) => count(text, c) !== count(source, c))) return null;
    let depth = 0;
    for (const c of text.replace(/`[^`]*`/g, '')) {
      depth += c === '[' ? 1 : c === ']' ? -1 : 0;
      if (depth < 0) return null;
    }
    return text;
  };

  /** Respaldo: traducir solo los tramos de texto que hay entre lo protegido y los corchetes. */
  async function byParts(body, translate) {
    const parts = [];
    let last = 0;
    for (const m of body.matchAll(new RegExp(`${KEEP.source}|\\*\\*|[\\[\\]]`, 'g'))) {
      parts.push(body.slice(last, m.index), m[0]);
      last = m.index + m[0].length;
    }
    parts.push(body.slice(last));
    const words = parts.map((s, j) => (j % 2 === 0 && /[a-zA-Z]{2}/.test(s) ? j : -1)).filter((j) => j >= 0);
    const translated = await translate(words.map((j) => escape(parts[j].trim())));
    words.forEach((j, k) => { parts[j] = parts[j].replace(parts[j].trim(), () => unescape(translated[k])); });
    return parts.join('');
  }

  async function translateMarkdown(markdown, translate) {
    const blocks = split(markdown);
    const units = blocks.flatMap((b) => (typeof b === 'string' ? [] : b.cells || [b]))
      .filter((u) => /[a-zA-Z]{2}/.test(u.body.replace(KEEP, '')));
    const prepared = units.map((u) => protect(u.body));
    const results = units.length ? await translate(prepared.map((p) => p.html)) : [];
    for (let i = 0; i < units.length; i++) {
      units[i].done = restore(results[i], prepared[i].kept, units[i].body) ?? await byParts(units[i].body, translate);
    }
    const join = (u) => u.done ?? u.body;
    return blocks.map((b) => {
      if (typeof b === 'string') return b;
      return b.cells ? `| ${b.cells.map(join).join(' | ')} |` : b.prefix + join(b) + (b.suffix || '');
    }).join('\n');
  }

  if (typeof module !== 'undefined') module.exports = { translateMarkdown };
  else window.rodriosTranslateMarkdown = translateMarkdown;
})();
