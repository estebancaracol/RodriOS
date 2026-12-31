# RodriOS Center

Centro personal que corre en tu PC. Permite compartir texto y archivos con tus móviles por Wi-Fi y abrir agentes de programación en terminales desde una sola ventana.

> Proyecto personal en desarrollo. Probado solo en Windows 11. Lee [SEGURIDAD.md](SEGURIDAD.md) antes de usarlo.

![Terminales: proyectos, agentes y una terminal de OpenCode](docs/img/terminales.jpg)

## Qué hace

### Compartir por Wi-Fi
- Envía texto, enlaces y archivos (hasta 2 GB) entre el PC y varios móviles desde el navegador del móvil.
- Emparejamiento con código QR y PIN de 6 dígitos.
- Actualización en tiempo real y opción para desvincular dispositivos.

### Agentes
- Matriz de proyectos y agentes: cada combinación abre una terminal real.
- Incluye PowerShell, Claude Code, Codex y OpenCode, y permite añadir otros comandos.
- Al escribir `claude`, `codex` u `opencode` en la terminal de PowerShell para abrir un chat (también con `-c`, `resume` o `--model`), se abre en la pestaña de ese agente. Los demás comandos se ejecutan en PowerShell.
- La lista de modelos muestra nombre y versión (la de Claude es fija dentro del programa; la de Codex se lee de tu instalación).
- Imágenes de referencia: copia al proyecto (`.rodrios/referencias/`) una imagen recibida, o pégala con Ctrl+V sobre la terminal; se escribe su ruta para que el agente la lea.
- Modo "Equipo" (ver abajo).
- El estado "espera tu respuesta" se infiere del texto de la terminal y puede no ser exacto.

### Equipo
- Un objetivo común y hasta 8 agentes con rol y tarea propios (de una misma IA o de varias).
- Un worktree de Git por agente (opcional, `.rodrios/worktrees/`, ramas `rodrios/...`) para que no se pisen. Requiere un repositorio con al menos un commit y sin cambios pendientes; las copias no incluyen lo que Git ignora (dependencias, `.env`).
- Agente Líder (opcional, con worktrees): arranca solo cuando todos entregan su informe, integra los cambios en el directorio principal sin hacer commit y marca "Requiere revisión" lo que no deba decidir solo.
- Pizarra compartida en `.rodrios/equipo/notas.md` y plantillas de equipo reutilizables.
- "Quitar copias de trabajo" borra las carpetas y conserva las ramas.
- El resultado depende de que cada agente siga sus instrucciones. El flujo completo se probó con agentes simulados, todavía no con Claude Code, Codex u OpenCode.

![Equipo: una tarjeta por agente con su rol y tarea](docs/img/equipo.jpg)

### Revisión
- Archivos cambiados en el directorio principal o en la copia de cada agente, con quién los tocó; la carpeta se vigila y la lista se actualiza sola.
- Diferencias línea por línea contra el último commit o entre copias.
- Aceptar o descartar por archivo, y commit con un mensaje sugerido (sin IA) que puedes editar. Lo descartado se guarda antes en `.rodrios/descartados/`.
- Traer un archivo de la copia de un agente no pisa tus cambios: si chocan, avisa y no escribe nada.

![Revisión: diferencias de la copia de un agente](docs/img/revision.jpg)

### Consumo por agente
- Tokens de contexto y archivos leídos, estimados a partir de los registros locales de Claude Code y Codex. No se muestra para OpenCode ni cuando no se puede saber de qué terminal es un registro.
- La cuota solo aparece si la herramienta la anota (Claude Code no lo hace). La lectura de registros de Codex no se ha probado con datos reales. Son formatos internos de cada herramienta y pueden cambiar.

### Panel y atajos por proyecto
- Las tareas se separan en pestañas por carpeta, con porcentaje de avance, tres pasos por agente (recibió la tarea, anotó su avance, entregó el informe) e informes con formato.
- "Guardar terminadas en el historial" las aparta sin borrarlas.
- Las rutas usadas se recuerdan: desde el Panel o desde "Guardados" se reabre un proyecto cerrado con PowerShell ya situado en su carpeta.

![Panel: avance de cada tarea, separado por proyecto](docs/img/panel.jpg)

### Archivos
- Visor de solo lectura al estilo de un editor: árbol desplegable, pestañas y hasta tres columnas.
- Colores por lenguaje (coloreado propio y sencillo), salto a funciones o títulos y cambios respecto al último commit.

![Archivos: dos archivos en columnas](docs/img/archivos.jpg)

### Biblioteca
- Lista tus skills (creadas, importadas, del catálogo y otras) y los servidores MCP configurados (solo nombre y programa o dominio).
- Cada skill muestra cómo llamarla: `/nombre` en Claude Code, `$nombre` en Codex y `@nombre` en OpenCode.
- Importa skills desde un archivo `.md` o una carpeta de tu PC, con revisión previa y sin sobrescribir.

### Skills
- Catálogo basado en [anthropics/skills](https://github.com/anthropics/skills) y [openai/plugins](https://github.com/openai/plugins). La descarga es manual.
- Permite revisar, leer en español (traducción automática hecha en tu PC con el motor y el modelo de Mozilla; se descargan una vez, 41,6 MB), instalar y quitar skills.
- Interruptores para ver las skills de Claude Code, Codex u OpenCode (OpenCode usa los dos formatos).
- Búsqueda local en el catálogo, con palabras en español, filtros por necesidad y resultados ordenados.
- Creador de skills propias, con cuatro caminos y un borrador que revisas antes de guardar:
  - Plantilla sin IA (no gasta nada).
  - IA en la web: copias la instrucción, la pegas en Claude, ChatGPT o Gemini y traes la respuesta. Aplican los límites de tu cuenta.
  - OpenCode con modelos gratuitos. Tienen un límite de uso y la lista cambia con el tiempo.
  - Claude Code o Codex (consume tu cuota).

![Crear skill: cuatro formas de armarla](docs/img/crear-skill.jpg)

![Skills: búsqueda, filtros por IA y catálogo](docs/img/skills.jpg)

### IA en la web
- Tres botones abren Claude, ChatGPT y Gemini en su versión web, en ventanas pequeñas siempre visibles. Usas tu cuenta en cada sitio y se aplican sus límites. Algunos inicios de sesión pueden no permitirse dentro de una ventana incrustada.

### Chats
- En la aplicación de escritorio, WhatsApp Web y Telegram Web se muestran dentro de la ventana.
- Son las webs oficiales: RodriOS no lee ni automatiza tus mensajes.
- En el navegador se abren por separado.

## Requisitos

- Windows 10 u 11.
- [Rust](https://rustup.rs) (probado con Rust 1.100).
- WebView2 (para la ventana de escritorio).
- Git (para los worktrees, la pestaña Revisión y el catálogo de skills).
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

## Versión empaquetada

Crea una carpeta pequeña que funciona sin el código ni Rust:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\empaquetar-rodrios.ps1
```

Por defecto queda en `C:\RodriOS-app` y se abre con doble clic en `RodriOS.exe`. La interfaz va dentro del servidor, y la ventana lo enciende sin consola si no está en marcha.

- Cerrar la ventana no apaga el servidor: sigue disponible en la red local hasta que pulses "Apagar servidor".
- `-Destino <carpeta>`: crear el paquete en otro sitio.
- `-AccesoDirecto`: crear o reemplazar `RodriOS.lnk` en el escritorio.
- `-Limpiar`: borrar después las carpetas de compilación (`target`).
- Para actualizar el paquete, ciérralo y vuelve a ejecutar el script. Sus datos se conservan.
- La carpeta incluye tus datos en `.rodrios-data`: no la compartas tal cual.

Solo se ha probado en el PC donde se compiló. En otro PC harán falta WebView2 y, posiblemente, el componente Microsoft Visual C++.

## Pruebas

```powershell
cd apps/center/core
cargo test
```

Las pruebas automáticas cubren partes del núcleo, no la interfaz completa.

## Estructura del proyecto

```text
apps/center/core/     Servidor en Rust (API, terminales, equipo, revisión, skills)
apps/center/design/   Interfaz web de escritorio
apps/center/desktop/  Ventana de escritorio (WebView2)
scripts/              Arranque y empaquetado en Windows
docs/api.md           Rutas del servidor
```

Al ejecutar desde el código, los datos locales se guardan en `apps/center/core/.rodrios-data/` (ignorado por Git).

## Seguridad

Este proyecto abre terminales y expone un servidor local en tu red. Revisa [SEGURIDAD.md](SEGURIDAD.md) para conocer las protecciones incluidas y sus limitaciones importantes (por ejemplo, tráfico HTTP sin cifrar en la red local).

## Créditos y licencia

- Licencia: MIT (ver [LICENSE](LICENSE)).
- Incluye [xterm.js](https://xtermjs.org) (MIT) en `apps/center/design/vendor/`.
- Usa trazados de [@lobehub/icons](https://github.com/lobehub/lobe-icons) (MIT) y [Simple Icons](https://simpleicons.org) (CC0).

Las marcas y logotipos pertenecen a sus respectivos dueños. Este proyecto no está afiliado ni respaldado por Anthropic, OpenAI, OpenCode, WhatsApp ni Telegram. Las skills descargadas desde repositorios externos conservan sus propias licencias. El motor de traducción y el modelo (Mozilla, MPL 2.0) no se incluyen en este repositorio: la aplicación los descarga cuando lo pides.
