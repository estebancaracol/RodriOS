# Seguridad

RodriOS puede abrir terminales en tu PC. Trátalo como un programa con acceso completo a tu usuario.

## Lo que hace para protegerte
- Terminales, equipo, revisión, consumo y skills solo responden a peticiones del propio PC; los móviles emparejados reciben "prohibido".
- El canal de las terminales exige además que la petición venga de la propia página de RodriOS.
- Las peticiones que cambian algo exigen una cabecera propia, para que otra web no pueda enviarlas.
- El PIN cambia en cada arranque y los intentos fallidos se limitan.
- Los archivos recibidos que podrían ejecutar código en el navegador se abren aislados.
- Skills: fuentes fijas, nada se ejecuta al descargar ni al instalar, no se sobrescriben las tuyas y las creadas aquí no pueden llevar comandos de ejecución automática.
- Las consultas de IA se hacen en una carpeta vacía: Claude sin herramientas; Codex en modo de solo lectura; OpenCode con todos los permisos denegados y solo con modelos gratuitos.
- Importar una skill primero la revisa sin escribir nada; al confirmar no sobrescribe otra, rechaza rutas que salgan de su carpeta y limita el tamaño (200 archivos, 5 MB).
- El visor de archivos es de solo lectura y no sale de la carpeta del proyecto. La lista de MCP nunca muestra argumentos, variables ni cabeceras.
- Revisión: las rutas no pueden salir del proyecto ni entrar en `.git`; la copia de un agente se elige por su tarea, no por una ruta enviada; lo que se descarta o sustituye se copia antes en `.rodrios/descartados/`.
- El consumo se calcula leyendo los registros de Claude Code y Codex de tu usuario; solo salen números y el nombre del modelo, no las conversaciones.
- Las ventanas de IA en la web abren direcciones fijas y no reciben ningún puente hacia RodriOS.
- El paso de un comando de PowerShell a la pestaña de un agente exige una clave propia de esa terminal y solo admite formas conocidas de abrir un chat.
- La traducción se hace en el propio PC y el texto no se envía a ningún sitio. El motor y el modelo se descargan de direcciones fijas de Mozilla y solo se instalan si su huella SHA-256 coincide.

## Lo que NO hace
- **No cifra el tráfico.** Usa HTTP en tu red local: alguien en la misma red podría leer lo que compartes, incluido el PIN. No lo uses en Wi‑Fi públicas ni lo expongas a internet.
- **No te protege de otros programas o usuarios de tu mismo PC:** las peticiones locales se consideran tuyas.
- **No garantiza que una skill sea segura**, aunque sea oficial. Los avisos son una revisión básica por palabras. Léela antes de instalarla.
- No limita lo que un agente hace dentro de su terminal: depende de los permisos de cada herramienta.
- El Agente Líder arranca **sin que pulses nada** cuando los demás terminan, y consume tu cuota.
- A los agentes de Claude Code y Codex que trabajan en un worktree se les da acceso (`--add-dir`) a las carpetas de tareas y pizarra del proyecto principal. Un worktree no es un aislamiento de seguridad: solo evita que se pisen archivos.
- El commit desde Revisión ejecuta los *hooks* de tu repositorio, igual que en la terminal.
- Codex en solo lectura todavía puede leer archivos de tu PC.

## Datos que salen de tu PC
- Al usar las funciones de IA, tu idea, tus respuestas o el texto de la skill se envían a Anthropic u OpenAI con tu cuenta.
- Con OpenCode se envían a OpenCode y al proveedor del modelo gratuito elegido. Algunos modelos gratuitos guardan esos datos o los usan para entrenar ([detalle](https://opencode.ai/docs/zen/)): no escribas datos personales ni claves.
- Al descargar el catálogo se contacta con GitHub.
- Los chats cargan las webs de WhatsApp y Telegram.
- Los botones de IA en la web cargan las páginas de Anthropic, OpenAI y Google.

## Informar de un problema
Abre un *issue* sin incluir datos personales, PIN ni claves.
