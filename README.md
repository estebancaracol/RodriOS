# RodriOS Center

Centro personal que corre en tu PC. Permite compartir texto y archivos con tus móviles por Wi-Fi y abrir agentes de programación en terminales desde una sola ventana.

> Proyecto personal en desarrollo. Probado solo en Windows 11. Lee [SEGURIDAD.md](SEGURIDAD.md) antes de usarlo.

## Qué hace

### Compartir por Wi-Fi
- Envía texto, enlaces y archivos (hasta 2 GB) entre el PC y varios móviles desde el navegador del móvil.
- Emparejamiento con código QR y PIN de 6 dígitos.
- Actualización en tiempo real y opción para desvincular dispositivos.

### Agentes
- Matriz de proyectos y agentes: cada combinación abre una terminal real.
- Incluye PowerShell, Claude Code, Codex y OpenCode, y permite añadir otros comandos.
- Modo "Equipo": define un objetivo común y coordina hasta 8 agentes con rol y tarea propios (de una misma IA o de varias).
- Panel con estado de cada tarea e informes. El estado "espera tu respuesta" se infiere del texto de la terminal y puede no ser exacto.

### Skills
- Catálogo basado en [anthropics/skills](https://github.com/anthropics/skills) y [openai/plugins](https://github.com/openai/plugins). La descarga es manual.
- Permite revisar, leer en español (traducción automática con Claude), instalar y quitar skills.
- Creador de skills propias: describes la idea, la IA (Claude o Codex) hace preguntas, genera un borrador y puedes corregirlo antes de guardarlo.

### Chats
- En la aplicación de escritorio, WhatsApp Web y Telegram Web se muestran dentro de la ventana.
- Son las webs oficiales: RodriOS no lee ni automatiza tus mensajes.
- En el navegador se abren por separado.

## Requisitos

- Windows 10 u 11.
- [Rust](https://rustup.rs) (probado con Rust 1.100).
- WebView2 (para la ventana de escritorio).
- Git (para descargar el catálogo de skills).
- Para usar agentes y funciones de IA: tener instalados y con sesión iniciada `claude`, `codex` u `opencode` según corresponda. Estas herramientas usan tu cuenta y consumen tu cuota.

## Ejecución

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\iniciar-rodrios.ps1
```

La primera vez compila el proyecto y puede tardar varios minutos.

Opciones útiles:
- `-Browser`: abrir en el navegador en lugar de la ventana de escritorio.
- `-Port 8790`: cambiar el puerto (8790 por defecto).
- `-Release`: compilar en modo optimizado.

Para usarlo desde el móvil, el teléfono debe estar en la misma red Wi-Fi:
1. Escanea el QR que aparece en la pantalla.
2. Ingresa el PIN de 6 dígitos.
3. Si Windows solicita permiso de firewall, permite el acceso solo en redes privadas.

## Pruebas

```powershell
cd apps/center/core
cargo test
```

Las pruebas automáticas cubren partes del núcleo, no la interfaz completa.

## Estructura del proyecto

```text
apps/center/core/     Servidor en Rust (API, terminales, equipo, skills)
apps/center/design/   Interfaz web de escritorio
apps/center/desktop/  Ventana de escritorio (WebView2)
scripts/              Script de arranque en Windows
docs/api.md           Rutas del servidor
```

Los datos locales se guardan en `apps/center/core/.rodrios-data/` (ignorado por Git).

## Seguridad

Este proyecto abre terminales y expone un servidor local en tu red. Revisa [SEGURIDAD.md](SEGURIDAD.md) para conocer las protecciones incluidas y sus limitaciones importantes (por ejemplo, tráfico HTTP sin cifrar en la red local).

## Créditos y licencia

- Licencia: MIT (ver [LICENSE](LICENSE)).
- Incluye [xterm.js](https://xtermjs.org) (MIT) en `apps/center/design/vendor/`.
- Usa trazados de [@lobehub/icons](https://github.com/lobehub/lobe-icons) (MIT) y [Simple Icons](https://simpleicons.org) (CC0).

Las marcas y logotipos pertenecen a sus respectivos dueños. Este proyecto no está afiliado ni respaldado por Anthropic, OpenAI, OpenCode, WhatsApp ni Telegram. Las skills descargadas desde repositorios externos conservan sus propias licencias.
