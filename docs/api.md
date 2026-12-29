# Rutas del servidor

Generado a partir de `apps/center/core/src/main.rs`. Las peticiones que no son de lectura necesitan la cabecera `X-RodriOS`.

| Ruta | Métodos |
| --- | --- |
| `/` | GET |
| `/share` | GET |
| `/api/health` | GET |
| `/api/info` | GET |
| `/api/qr` | GET |
| `/api/session` | GET |
| `/api/pair` | POST |
| `/api/logout` | POST |
| `/api/transfers` | GET |
| `/api/transfers/text` | POST |
| `/api/transfers/file` | POST |
| `/api/events` | GET |
| `/api/transfers/:id` | DELETE |
| `/api/transfers/:id/download` | GET |
| `/api/transfers/:id/view` | GET |
| `/api/peers` | GET |
| `/api/peers/:id` | DELETE |
| `/api/shutdown` | POST |
| `/api/term` | GET |
| `/api/term/models` | GET |
| `/api/term/handoff` | POST |
| `/api/term/projects/:id/reference` | POST |
| `/api/files/:id` | GET |
| `/api/files/:id/image` | GET |
| `/api/files/:id/status` | GET |
| `/api/library` | GET |
| `/api/skills` | GET |
| `/api/skills/update` | POST |
| `/api/skills/preview` | GET |
| `/api/skills/install` | POST |
| `/api/skills/remove` | POST |
| `/api/skills/create` | POST |
| `/api/skills/import` | POST |
| `/api/skills/ai/free-models` | GET |
| `/api/translator` | GET, POST |
| `/api/translator/files/:name` | GET |
| `/api/skills/ai/questions` | POST |
| `/api/skills/ai/draft` | POST |
| `/api/term/projects` | POST |
| `/api/term/projects/:id` | DELETE |
| `/api/term/agents` | POST |
| `/api/term/agents/:id` | DELETE |
| `/api/term/sessions` | POST |
| `/api/term/team` | GET, POST, DELETE |
| `/api/term/team/:id` | DELETE |
| `/api/term/saved` | DELETE |
| `/api/term/team/:id/integrate` | POST |
| `/api/term/team/:id/reviewed` | POST |
| `/api/term/runs/:id/worktrees` | DELETE |
| `/api/term/templates` | GET, POST |
| `/api/term/templates/:name` | DELETE |
| `/api/term/usage` | GET |
| `/api/review/:id` | GET, POST |
| `/api/review/:id/diff` | GET |
| `/api/review/:id/version` | GET |
| `/api/review/:id/commit` | POST |
| `/api/term/sessions/:id` | DELETE |
| `/api/term/sessions/:id/ws` | GET |
