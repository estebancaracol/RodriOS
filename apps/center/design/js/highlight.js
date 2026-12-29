/**
 * RodriOS Center — Coloreado de código sencillo y esquema de cada archivo, sin librerías.
 * Orienta la lectura; no es un analizador completo del lenguaje.
 */
(() => {
  const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

  // [nombre, etiqueta corta, color, para qué sirve, familia]
  const TYPES = {
    rs: ['Rust', 'RS', '#f08c5a', 'Código de un programa en Rust', 'rust'],
    js: ['JavaScript', 'JS', '#f2d45c', 'Lógica de una web o programa', 'js'],
    mjs: ['JavaScript', 'JS', '#f2d45c', 'Lógica de una web o programa', 'js'],
    cjs: ['JavaScript', 'JS', '#f2d45c', 'Lógica de una web o programa', 'js'],
    jsx: ['React (JavaScript)', 'JSX', '#61dafb', 'Componentes de interfaz', 'js'],
    ts: ['TypeScript', 'TS', '#5b9dff', 'JavaScript con tipos', 'js'],
    tsx: ['React (TypeScript)', 'TSX', '#61dafb', 'Componentes de interfaz', 'js'],
    py: ['Python', 'PY', '#6fb3e8', 'Programa o script en Python', 'py'],
    ps1: ['PowerShell', 'PS', '#5391fe', 'Script de Windows', 'shell'],
    sh: ['Shell', 'SH', '#8ae28a', 'Script de terminal', 'shell'],
    bat: ['Batch', 'BAT', '#c1c1c1', 'Script de Windows', 'shell'],
    html: ['HTML', '<>', '#ef7a54', 'Estructura de una página web', 'markup'],
    htm: ['HTML', '<>', '#ef7a54', 'Estructura de una página web', 'markup'],
    xml: ['XML', '<>', '#ef7a54', 'Datos con etiquetas', 'markup'],
    svg: ['SVG', 'SVG', '#ffb13b', 'Imagen descrita con código', 'markup'],
    css: ['CSS', '#', '#8f7bff', 'Aspecto visual de una web', 'css'],
    json: ['JSON', '{}', '#8bd48b', 'Datos o configuración', 'data'],
    toml: ['TOML', 'TM', '#c99a7a', 'Configuración', 'data'],
    yml: ['YAML', 'YM', '#e58fb0', 'Configuración', 'data'],
    yaml: ['YAML', 'YM', '#e58fb0', 'Configuración', 'data'],
    md: ['Markdown', 'MD', '#7fd0c8', 'Documento de texto con formato', 'md'],
    markdown: ['Markdown', 'MD', '#7fd0c8', 'Documento de texto con formato', 'md'],
    go: ['Go', 'GO', '#5fd3e0', 'Programa en Go', 'c'],
    java: ['Java', 'JV', '#e8965a', 'Programa en Java', 'c'],
    kt: ['Kotlin', 'KT', '#b07cff', 'Programa en Kotlin', 'c'],
    cs: ['C#', 'C#', '#a77be0', 'Programa en C#', 'c'],
    c: ['C', 'C', '#8fa8c8', 'Programa en C', 'c'],
    h: ['Cabecera C', 'H', '#8fa8c8', 'Declaraciones en C o C++', 'c'],
    cpp: ['C++', 'C++', '#f34b7d', 'Programa en C++', 'c'],
    php: ['PHP', 'PHP', '#8993be', 'Programa web en PHP', 'c'],
    sql: ['SQL', 'SQL', '#e6b566', 'Consultas de base de datos', 'sql'],
    lock: ['Versiones fijadas', 'LK', '#8b98a8', 'Lo genera la herramienta; no se edita a mano', 'data'],
  };
  const info = (path) => {
    const name = path.split('/').pop();
    const ext = name.includes('.') ? name.split('.').pop().toLowerCase() : '';
    const [label, badge, color, about, family] = TYPES[ext] || (/^\.(git|env|npm|editor)/.test(name)
      ? ['Ajustes', 'CFG', '#8b98a8', 'Configuración de una herramienta', 'data']
      : ['Texto', 'TXT', '#8b98a8', 'Texto sin formato', '']);
    return { label, badge, color, about, family };
  };

  const words = (s) => `\\b(?:${s.split(' ').join('|')})\\b`;
  const STR = `"(?:\\\\.|[^"\\\\\\n])*"|'(?:\\\\.|[^'\\\\\\n])*'`;
  const NUM = '\\b\\d[\\d_]*(?:\\.\\d+)?\\b|#[0-9a-fA-F]{3,8}\\b';
  const CALL = '\\b[A-Za-z_][\\w-]*(?=!?\\()';
  const TYPE = '\\b[A-Z][A-Za-z0-9_]*[a-z][A-Za-z0-9_]*\\b';
  const SLASH = '\\/\\/[^\\n]*|\\/\\*[\\s\\S]*?\\*\\/';
  const rules = {
    rust: [['com', SLASH], ['str', `"(?:\\\\[\\s\\S]|[^"\\\\])*"|'(?:\\\\.|[^'\\\\\\n])'`], ['key', words('as async await break const continue crate else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while dyn')], ['num', NUM], ['fn', CALL], ['typ', TYPE]],
    js: [['com', SLASH], ['str', `${STR}|\`(?:\\\\[\\s\\S]|[^\`\\\\])*\``], ['key', words('async await break case catch class const continue default delete do else export extends false finally for from function if import in instanceof interface let new null of return static super switch this throw true try type typeof undefined var void while yield')], ['num', NUM], ['fn', CALL], ['typ', TYPE]],
    c: [['com', SLASH], ['str', STR], ['key', words('abstract auto bool break case catch char class const continue default defer do double else enum extends false final float for func fun go if implements import int interface long namespace new nil null override package private protected public return short static struct switch this throw true try using val var void while')], ['num', NUM], ['fn', CALL], ['typ', TYPE]],
    py: [['com', '#[^\\n]*'], ['str', `"""[\\s\\S]*?"""|'''[\\s\\S]*?'''|${STR}`], ['key', words('and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise return True try while with yield self')], ['num', NUM], ['fn', CALL], ['typ', TYPE]],
    shell: [['com', '<#[\\s\\S]*?#>|(?<![\\w$])#[^\\n]*'], ['str', STR], ['var', '\\$[\\w:{}]+'], ['key', words('if elseif elif else fi then for foreach while do done function param return switch case esac try catch finally exit echo set')], ['num', NUM], ['fn', '\\b[A-Z][a-z]+-[A-Z]\\w+\\b']],
    markup: [['com', '<!--[\\s\\S]*?-->'], ['key', '<\\/?[\\w:-]+|\\/?>|<!DOCTYPE[^>]*>'], ['str', `"[^"]*"|'[^'\\n]*'`], ['typ', '\\b[\\w:-]+(?==)']],
    css: [['com', '\\/\\*[\\s\\S]*?\\*\\/'], ['str', STR], ['typ', '[\\w-]+(?=\\s*:[^{};]*[;}])'], ['num', `${NUM}(?:px|rem|em|%|s|ms|vh|vw|fr|deg)?`], ['key', '@[\\w-]+'], ['fn', '[.#][A-Za-z_][\\w-]*']],
    data: [['com', '(?<![\\w"])#[^\\n]*'], ['typ', `^\\s*\\[[^\\]\\n]*\\]|"(?:\\\\.|[^"\\\\\\n])*"(?=\\s*:)|^\\s*-?\\s*[\\w.-]+(?=\\s*[:=])`], ['str', STR], ['key', words('true false null')], ['num', NUM]],
    sql: [['com', '--[^\\n]*|\\/\\*[\\s\\S]*?\\*\\/'], ['str', STR], ['key', words('select from where insert into values update set delete create table drop alter join left right inner outer on group by order having limit and or not null primary key as distinct')], ['num', NUM], ['fn', CALL]],
  };

  /** Devuelve el HTML de cada línea, con los colores puestos. */
  function lines(text, family) {
    const out = [''];
    const push = (chunk, cls) => chunk.split('\n').forEach((part, i) => {
      if (i) out.push('');
      if (part) out[out.length - 1] += cls ? `<i class="t-${cls}">${esc(part)}</i>` : esc(part);
    });
    const set = rules[family];
    if (!set || text.length > 200000) { push(text); return out; }
    const re = new RegExp(set.map((r) => `(${r[1]})`).join('|'), family === 'sql' ? 'gmi' : 'gm');
    let at = 0;
    for (const m of text.matchAll(re)) {
      push(text.slice(at, m.index));
      push(m[0], set[m.slice(1).findIndex((g) => g !== undefined)][0]);
      at = m.index + m[0].length;
    }
    push(text.slice(at));
    return out;
  }

  const DEFS = {
    rust: /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(fn|struct|enum|trait|impl|mod)\s+([A-Za-z_][\w:<>]*)/,
    js: /^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?(?:(function|class)\s+([\w$]+)|(const|let)\s+([\w$]+)\s*=\s*(?:async\s*)?(?:\([^)]*\)|[\w$]+)\s*=>)/,
    py: /^\s*(?:async\s+)?(def|class)\s+(\w+)/,
    shell: /^\s*(function)\s+([\w:-]+)/i,
    c: /^\s*(?:(?:public|private|protected|static|final|export)\s+)*(func|fun|class|struct|interface|enum|function)\s+(\w+)/,
    md: /^(#{1,3})\s+(.+)/,
    css: /^\/\*\s*(---)?\s*(.+?)\s*-*\s*\*\/\s*$/,
    markup: /<(section|main|header|footer|nav|form|aside)\b[^>]*\bid="([^"]+)"/,
  };
  const KIND = { fn: 'función', func: 'función', fun: 'función', function: 'función', def: 'función', const: 'función', let: 'función', struct: 'datos', enum: 'opciones', trait: 'contrato', interface: 'contrato', impl: 'métodos', mod: 'módulo', class: 'clase' };

  /** Partes principales del archivo: `{ line, kind, name }`. */
  function outline(text, family) {
    const re = DEFS[family];
    if (!re) return [];
    const found = [];
    let fence = false;
    text.split('\n').forEach((l, i) => {
      if (family === 'md' && l.trimStart().startsWith('```')) fence = !fence;
      const m = !fence && l.replace(/\r$/, '').match(re);
      if (!m) return;
      const [, k, name] = m[1] === undefined && m[3] ? [0, m[3], m[4]] : m;
      found.push({ line: i + 1, kind: family === 'md' ? 'título' : family === 'css' ? 'sección' : family === 'markup' ? 'bloque' : KIND[k] || k, name });
    });
    return found;
  }

  window.rodriosCode = { info, lines, outline };
})();
