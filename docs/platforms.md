# Plataformas

Qué sistemas soporta SENTRI, cómo se ha comprobado cada uno y qué cambia de
uno a otro. Una plataforma no se declara compatible solo porque compile.

- [Niveles de soporte](#niveles-de-soporte)
- [Matriz](#matriz)
- [Linux](#linux)
- [macOS](#macos)
- [Windows](#windows)
- [Android (Termux)](#android-termux)
- [Dónde guarda SENTRI cada cosa](#dónde-guarda-sentri-cada-cosa)
- [Credenciales](#credenciales)
- [Abrir enlaces](#abrir-enlaces)
- [Terminal](#terminal)
- [Servicio en segundo plano](#servicio-en-segundo-plano)
- [Cómo se prueba](#cómo-se-prueba)

## Niveles de soporte

Cada plataforma se describe con lo que de verdad se ha comprobado:

| Nivel | Significa |
|---|---|
| **Compilado en CI** | GitHub Actions compila el binario y pasa Clippy (`-D warnings`). |
| **Probado en CI** | Además, en una máquina de CI con ese sistema: tests, pruebas de humo del binario empaquetado (CLI con SQLite y HTTPS real y, donde hay pseudo-terminal, la interfaz) y el instalador de principio a fin. |
| **Probado en entorno simulado** | Ejecutado en un contenedor (Termux real con `termux-docker`) o con una capa de compatibilidad (Wine), no en el sistema nativo. |
| **Probado en SO real** | Usado en una máquina física con ese sistema. |
| **Probado en Android real** | Usado en un teléfono o tableta con Termux. |

## Matriz

Estado a 2026-12-20, versión 0.10.0.

| Sistema | Arquitectura | Archivo | Compilado en CI | Probado en CI | Simulado | SO o dispositivo real | Limitaciones |
|---|---|---|---|---|---|---|---|
| Linux (Arch/Omarchy) | x86_64 | `sentri-x86_64-unknown-linux-gnu.tar.gz` | sí | sí (Ubuntu): tests, CLI, interfaz, instalador con bash, zsh y fish | — | **sí** (equipo del mantenedor) | glibc ≥ 2.35. |
| Linux (Ubuntu, Debian, Fedora) | x86_64 | el mismo | sí | Ubuntu sí | Debian 13 (contenedor): CLI e interfaz sin red | no | Fedora sin ejecución propia. |
| Linux | aarch64 | `sentri-aarch64-unknown-linux-gnu.tar.gz` | sí | sí (Ubuntu arm64): tests, CLI, interfaz | — | no | glibc ≥ 2.35. |
| macOS (Apple silicon) | aarch64 | `sentri-aarch64-apple-darwin.tar.gz` | sí | sí (macOS 15): tests, CLI, interfaz, instalador con zsh | — | no | macOS 11+; Keychain puede pedir permiso tras actualizar; binario sin firmar. |
| macOS (Intel) | x86_64 | `sentri-x86_64-apple-darwin.tar.gz` | sí | sí (macOS 15 Intel): tests, CLI, interfaz | — | no | Igual que arriba. |
| Windows 10 / 11 | x86_64 | `sentri-x86_64-pc-windows-msvc.zip` | sí | sí (Windows Server 2025): tests, CLI, instalador en PowerShell 5.1 y 7 | Wine: tests, CLI | no | Interfaz sin prueba automática (no hay pseudo-terminal en CI); `daemon` sin servicio integrado. |
| Windows en ARM | aarch64 | el de x86_64, emulado | — | — | — | no | Sin binario nativo. |
| Android (Termux) | aarch64 | `sentri-aarch64-linux-android.tar.gz` | sí (NDK, API 24) | no (no hay runners Android) | no | no | **Experimental.** Sin llavero: Google Calendar no disponible; GitHub con `token_env`. |
| Android (Termux) | x86_64 | `sentri-x86_64-linux-android.tar.gz` | sí (NDK) | prueba de humo dentro de Termux en el CI de releases | Termux real en contenedor: tests, CLI con HTTPS, interfaz, instalador | no | Las mismas que aarch64. Útil en emuladores y Chromebooks. |

Ninguna plataforma salvo Linux x86_64 se ha probado aún en un sistema real;
compilar o pasar en un contenedor no lo sustituye.

Las arquitecturas de 32 bits no se publican.

## Linux

- Binarios enlazados contra la glibc de Ubuntu 22.04 (2.35): funcionan en
  Arch, Debian 12+, Ubuntu 22.04+, Fedora 36+ y derivadas.
- Instalación sin `sudo` en `~/.local/bin`; PATH para bash, zsh y fish (ver
  [instalación](installation.md#path)).
- Rutas XDG (`XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`). Son las
  mismas que en todas las versiones anteriores: actualizar no mueve nada.
- Credenciales en el Secret Service (GNOME Keyring, KWallet) por D-Bus.
- Enlaces con `xdg-open` cuando hay sesión gráfica (`DISPLAY` o
  `WAYLAND_DISPLAY`); por SSH o en una consola de texto SENTRI muestra el
  enlace en lugar de abrirlo.

## macOS

- Binarios nativos para Apple silicon e Intel. El instalador elige el nativo
  aunque el shell corra bajo Rosetta.
- Configuración y datos en `~/Library/Application Support/sentri`, caché en
  `~/Library/Caches/sentri`.
- Credenciales en el llavero de inicio de sesión (Keychain). macOS asocia
  cada elemento al binario que lo creó: después de actualizar SENTRI puede
  preguntar una vez si la nueva versión puede leerlo. Elige *Permitir
  siempre*.
- Enlaces con `open`; por SSH se muestra el enlace.
- Los binarios no están firmados ni notarizados. El instalador los descarga
  con `curl`, que no les pone el atributo de cuarentena, así que Gatekeeper
  no los bloquea. Si los descargas con un navegador:
  `xattr -d com.apple.quarantine ./sentri`.

## Windows

- Binario `sentri.exe` para x86_64 (MSVC). El runtime de C va enlazado dentro
  (`+crt-static`): no necesita el Visual C++ Redistributable, y
  `scripts/verify-dist.sh` rechaza cualquier build que dependa de
  `vcruntime140.dll`. Windows
  on ARM lo ejecuta emulado.
- Instalador PowerShell (`install.ps1`): sin permisos de administrador, en
  `%LOCALAPPDATA%\Programs\sentri\bin`, añade la carpeta al PATH de usuario
  **solo si lo autorizas** (pregunta, o `-AddToPath`). Ver
  [instalación en Windows](installation.md#windows).
- Configuración en `%APPDATA%\sentri\config` (perfil itinerante); base de
  datos y log en `%LOCALAPPDATA%\sentri\data` y caché en
  `%LOCALAPPDATA%\sentri\cache` (locales: una base SQLite no debe viajar
  con el perfil).
- Credenciales en el Administrador de credenciales de Windows, como
  credenciales genéricas `sentri:github-token` y `sentri:google-calendar`,
  con persistencia local (no itinerante).
- Enlaces con `rundll32 url.dll,FileProtocolHandler` (navegador
  predeterminado, sin pasar por `cmd`).
- Terminal: la interfaz usa la API de consola de Windows 10/11 a través de
  crossterm, igual en Windows Terminal que en la consola clásica. Todavía no
  se ha probado en un equipo real: si al arrancar aparecen caracteres
  extraños (respuestas a la detección de gráficos), usa
  `[ui] images = "halfblock"`. Para los símbolos, una fuente con buena
  cobertura Unicode (Cascadia Mono, la de Windows Terminal).
- `sentri update` vuelve a ejecutar `install.ps1`. Un `sentri.exe` en uso no
  se puede sobrescribir, pero sí renombrar: el instalador lo aparta como
  `sentri.old.exe` y lo borra en la siguiente ejecución.
- `sentri daemon` funciona en primer plano; no hay servicio de Windows
  integrado (puedes lanzarlo con el Programador de tareas).
- La zona horaria no se detecta (Windows no usa nombres IANA): el asistente
  la pregunta.

## Android (Termux)

SENTRI funciona dentro de [Termux](https://termux.dev) (instalado desde
F-Droid o GitHub; la versión de Google Play está desactualizada). No es una
app de Android: es un programa de terminal.

- Binarios compilados con el NDK contra la libc de Android (bionic), API 24
  (Android 7), como los paquetes de Termux. Un binario de Linux con glibc
  **no** funciona en Termux; el instalador lo sabe porque `uname -o` dice
  `Android`.
- El instalador deja `sentri` en `$PREFIX/bin`, que Termux ya tiene en el
  PATH: no modifica ningún archivo del shell.
- Rutas: las de Linux dentro del HOME de Termux
  (`~/.config/sentri`, `~/.local/share/sentri`, `~/.cache/sentri`), en el
  almacenamiento privado de la app. Desinstalar Termux las borra.
- **Certificados**: en Android el verificador TLS del sistema necesita la
  máquina virtual de Java, que un programa de terminal no tiene. SENTRI
  confía en las autoridades de `SSL_CERT_FILE`, de
  `$PREFIX/etc/tls/cert.pem` (paquete `ca-certificates`) o, si no, del
  almacén de Android (`/system/etc/security/cacerts`).
- **Credenciales**: Android no ofrece a Termux un llavero utilizable. SENTRI
  no guarda secretos en texto plano, así que:
  - GitHub funciona con un token en una variable de entorno
    (`[github] token_env`, ver [GitHub](github.md)).
  - **Google Calendar no está disponible**: `sentri calendar auth connect`
    lo dice antes de abrir el navegador y no pide autorización en vano. El
    calendario propio de SENTRI funciona igual.
- **Navegador**: los enlaces se abren con `termux-open-url` (paquete
  `termux-tools`, incluido por defecto).
- **Zona horaria**: se lee de `persist.sys.timezone` (la de los ajustes de
  Android).
- **Compilar en el propio teléfono** también funciona:
  `pkg upgrade && pkg install rust git`, luego `./install.sh` en un clon
  (unos minutos). Haz `pkg upgrade` antes: con paquetes a
  medio actualizar `cargo` puede fallar con
  `library "libssl.so.4" not found`.
- El demonio con systemd no existe en Android; `sentri daemon` funciona en
  primer plano (con `termux-wake-lock` para que Android no lo suspenda).

## Dónde guarda SENTRI cada cosa

| | Linux, Termux | macOS | Windows |
|---|---|---|---|
| Configuración | `~/.config/sentri/config.toml` | `~/Library/Application Support/sentri/config.toml` | `%APPDATA%\sentri\config\config.toml` |
| Base de datos y log | `~/.local/share/sentri/` | `~/Library/Application Support/sentri/` | `%LOCALAPPDATA%\sentri\data\` |
| Caché (imágenes, GitHub) | `~/.cache/sentri/` | `~/Library/Caches/sentri/` | `%LOCALAPPDATA%\sentri\cache\` |
| Registro del instalador | `~/.local/share/sentri/install.receipt` | `~/Library/Application Support/sentri/install.receipt` | `%LOCALAPPDATA%\sentri\data\install.receipt` |
| Binario (instalador) | `~/.local/bin/sentri` (Termux: `$PREFIX/bin/sentri`) | `~/.local/bin/sentri` | `%LOCALAPPDATA%\Programs\sentri\bin\sentri.exe` |

`SENTRI_CONFIG` o `--config` eligen otro archivo de configuración, y
`[storage] database` otra base de datos. Nada se guarda junto al binario:
reinstalar o borrar la carpeta del programa no toca tus datos.

En Linux, macOS y Termux la base de datos se crea con permisos `0600` en un
directorio `0700`. En Windows, `%LOCALAPPDATA%` ya es privado de tu usuario.

## Credenciales

| Sistema | Almacén | `token_env` |
|---|---|---|
| Linux | Secret Service (D-Bus) | sí |
| macOS | Keychain (inicio de sesión) | sí |
| Windows | Administrador de credenciales | sí |
| Android (Termux) | ninguno | sí (única opción para GitHub) |

Nunca hay un respaldo en texto plano. Detalles en [seguridad](security.md).

## Abrir enlaces

| Sistema | Programa | Cuándo no abre nada |
|---|---|---|
| Linux, BSD | `xdg-open` | sin `DISPLAY` ni `WAYLAND_DISPLAY` (SSH, consola) |
| macOS | `open` | sesión SSH |
| Windows | `rundll32 url.dll,FileProtocolHandler` | — |
| Termux | `termux-open-url` | si falta `termux-tools` |

El enlace es un argumento, nunca pasa por un shell, y solo se abren enlaces
`http` y `https`. Cuando no hay navegador, SENTRI muestra el enlace.

La autorización de Google usa un servidor local en `127.0.0.1`; por SSH, abre
el enlace en tu equipo con un túnel (`ssh -L <puerto>:127.0.0.1:<puerto>`)
al puerto que muestra SENTRI.

## Terminal

- La interfaz necesita una terminal interactiva; en tuberías o scripts usa
  los comandos (`sentri feed`, `sentri collect`…), que no emiten secuencias
  de control.
- Colores: truecolor cuando la terminal lo anuncia (`COLORTERM`), 256 o 16
  colores si no. `NO_COLOR` se respeta en los instaladores.
- Animaciones: no se muestran con `SENTRI_NO_ANIMATION`, en CI, en tuberías
  ni en terminales estrechas; sin UTF-8 se usan símbolos ASCII.
- Al salir (`q`) la interfaz restaura la pantalla y el cursor; las pruebas de
  humo lo comprueban. `sentri daemon` termina limpio con Ctrl+C en todos los
  sistemas y con SIGTERM en Unix.
- Imágenes: ver [`sentri terminal`](../README.md#terminal-images).

## Servicio en segundo plano

`sentri daemon` recoge oportunidades periódicamente en cualquier sistema.
Solo Linux trae un servicio listo (`contrib/systemd`, ver
[daemon](daemon.md)). En macOS puede usarse un LaunchAgent, en Windows el
Programador de tareas y en Termux `termux-services` o Termux:Boot; no se
incluyen plantillas porque no están probadas.

## Cómo se prueba

| Qué | Dónde |
|---|---|
| Formato, Clippy y tests | `scripts/check.sh` (Linux) y `.github/workflows/ci.yml` en Linux arm64, macOS (arm64 e Intel) y Windows |
| Android | Clippy para `aarch64` y `x86_64-linux-android` con el NDK; prueba de humo del binario x86_64 dentro de `termux/termux-docker` |
| CLI y SQLite | `scripts/smoke-cli.sh`: añadir, guardar, leer desde otro proceso, copia de seguridad, `doctor` y una descarga HTTPS |
| Interfaz | `scripts/smoke-tui.py`: la abre en un pseudo-terminal, navega, abre la ayuda y sale; comprueba que restaura la terminal |
| Instaladores | `install.sh` en bash, zsh y fish (Ubuntu) y zsh (macOS); `install.ps1` en PowerShell 5.1 y 7: instalar, reinstalar, actualizar conservando datos, desinstalar y rechazar un checksum alterado |
| Releases | `release.yml`: los siete targets, `scripts/verify-dist.sh` en cada máquina y de nuevo con todos juntos |
