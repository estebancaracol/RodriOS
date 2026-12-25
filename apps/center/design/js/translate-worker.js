/**
 * RodriOS Center — Motor de traducción en segundo plano (Bergamot, el de Firefox).
 * Todo se ejecuta en este PC: el texto no se envía a ningún sitio.
 * Los ajustes del modelo siguen los de Firefox (translations-engine.worker.js, MPL-2.0).
 */
/* global loadBergamot */
const BASE = '/api/translator/files/';
const CONFIG = {
  'beam-size': 1, normalize: '1.0', 'word-penalty': 0, 'max-length-break': 128, 'mini-batch-words': 1024,
  workspace: 128, 'max-length-factor': '2.0', 'skip-cost': true, 'cpu-threads': 0, quiet: true,
  'quiet-translation': true, 'gemm-precision': 'int8shiftAlphaAll', alignment: 'soft',
};
let engine;

async function bytes(name) {
  const res = await fetch(BASE + name, { cache: 'no-store' });
  if (!res.ok) throw new Error(`No se pudo leer ${name}`);
  return res.arrayBuffer();
}

async function load() {
  importScripts(`${BASE}bergamot-translator.js`);
  const wasmBinary = await bytes('bergamot-translator.wasm');
  const bergamot = await new Promise((resolve, reject) => {
    const module = loadBergamot({
      INITIAL_MEMORY: 41943040,
      print: () => {},
      wasmBinary,
      onAbort: () => reject(new Error('No se pudo iniciar el motor de traducción')),
      onRuntimeInitialized: () => Promise.resolve().then(() => resolve(module)),
    });
  });
  const aligned = async (name, alignment) => {
    const data = new Uint8Array(await bytes(name));
    const memory = new bergamot.AlignedMemory(data.byteLength, alignment);
    memory.getByteArrayView().set(data);
    return memory;
  };
  const vocabs = new bergamot.AlignedMemoryList();
  vocabs.push_back(await aligned('vocab.enes.spm', 64));
  const config = Object.entries(CONFIG).map(([k, v]) => `\n            ${k}: ${v}`).join('') + '\n            ';
  const model = new bergamot.TranslationModel('en', 'es', config,
    await aligned('model.enes.intgemm.alphas.bin', 256), await aligned('lex.50.50.enes.s2t.bin', 64), vocabs, null);
  return { bergamot, model, service: new bergamot.BlockingService({ cacheSize: 0 }) };
}

function translate({ bergamot, model, service }, texts) {
  const messages = new bergamot.VectorString();
  const options = new bergamot.VectorResponseOptions();
  let responses;
  try {
    for (const text of texts) {
      messages.push_back(text);
      options.push_back({ qualityScores: false, alignment: true, html: true });
    }
    responses = service.translate(model, messages, options);
    return texts.map((_, i) => responses.get(i).getTranslatedText());
  } finally {
    messages.delete();
    options.delete();
    responses?.delete();
  }
}

self.onmessage = async ({ data: { id, texts } }) => {
  try {
    engine ??= load();
    const ready = await engine;
    const results = [];
    for (let i = 0; i < texts.length; i += 8) {
      results.push(...translate(ready, texts.slice(i, i + 8)));
      self.postMessage({ id, progress: results.length / texts.length });
    }
    self.postMessage({ id, results });
  } catch (e) {
    engine = undefined;
    self.postMessage({ id, error: String(e?.message || e) });
  }
};
