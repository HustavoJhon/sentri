# Instalación

`install.sh` instala SENTRI para tu usuario, sin `sudo`, y deja listo el
comando `sentri`. Es un script POSIX `sh` sin dependencias propias: funciona
en bash, zsh, fish o cualquier otro shell interactivo.

- [Instalación rápida](#instalación-rápida)
- [Cómo decide qué instalar](#cómo-decide-qué-instalar)
- [Sistemas compatibles y requisitos](#sistemas-compatibles-y-requisitos)
- [PATH](#path)
- [Primer inicio](#primer-inicio)
- [Actualizar](#actualizar)
- [Desinstalar](#desinstalar)
- [Diagnóstico: `sentri doctor`](#diagnóstico-sentri-doctor)
- [Animación, color y modo silencioso](#animación-color-y-modo-silencioso)
- [Sin conexión](#sin-conexión)
- [Solución de problemas](#solución-de-problemas)
- [Publicar una versión (mantenedores)](#publicar-una-versión-mantenedores)

## Instalación rápida

```sh
curl -fsSL https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.sh | sh
```

Si prefieres leerlo antes de ejecutarlo:

```sh
curl -fsSLO https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.sh
less install.sh
sh install.sh
```

Desde un clon del repositorio:

```sh
git clone https://github.com/HustavoJhon/sentri.git
cd sentri
./install.sh
```

Para pasar opciones por la tubería, usa `sh -s --`:

```sh
curl -fsSL https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.sh | sh -s -- --no-animation
```

El instalador avanza en seis etapas y en cada una muestra qué hace y cómo
terminó:

| Etapa | Qué hace |
|---|---|
| 1. Welcome | Presentación (animación breve si la terminal lo permite). |
| 2. System check | Sistema, arquitectura, libc, shell, `curl`/`wget`, herramienta SHA-256, Rust. |
| 3. Installation | Descarga y verifica un binario publicado, o compila desde el código. |
| 4. PATH setup | Comprueba el PATH y, si hace falta, lo configura para tu shell. |
| 5. Verification | Ejecuta `sentri --version` y `sentri --help`; avisa si otra copia tiene prioridad. |
| 6. First launch | Versión, ubicación, estado de tu configuración y el comando para empezar. |

Nunca da una etapa por buena si falló: termina con el error, cómo
resolverlo y si llegó a cambiar algo.

### Opciones

| Opción | Efecto |
|---|---|
| `--method auto\|release\|source` | `auto` (por defecto): ver [cómo decide](#cómo-decide-qué-instalar). |
| `--tag v0.2.0` | Versión publicada concreta (por defecto, la última). |
| `--bin-dir <dir>` | Dónde dejar `sentri` (por defecto `~/.local/bin`). |
| `--source-dir <dir>` | Compilar este clon en vez de clonar el repositorio. |
| `--update` | Reinstalar con el método y el directorio de la vez anterior. |
| `--no-modify-path` | No tocar ningún archivo del shell; solo explica qué añadir. |
| `--no-animation`, `--no-color`, `-q`/`--quiet` | Ver [animación y color](#animación-color-y-modo-silencioso). |
| `--uninstall [--purge-config] [--purge-data] [--purge-cache] [--purge]` | Ver [desinstalar](#desinstalar). |

## Cómo decide qué instalar

| Situación | Con `--method auto` |
|---|---|
| Ejecutado desde un clon y con Rust ≥ 1.89 | Compila ese clon (`cargo build --release --locked`). |
| Hay un binario publicado para tu sistema | Lo descarga de GitHub Releases y verifica su SHA-256. |
| No hay binario publicado | Compila desde el código (clona el repositorio si hace falta). |

Los binarios publicados son la vía para quien no tiene Rust. **Todavía no hay
ninguna versión publicada**, así que hoy `auto` compila desde el código y
necesita Rust. En cuanto se publique una versión, el mismo comando pasará a
descargarla sin cambiar nada.

Sobre los binarios publicados:

- Solo se descargan archivos de una versión existente (`sentri-<target>.tar.gz`
  y `SHA256SUMS`). Si no hay versión, el instalador lo dice y no inventa nada.
- La suma SHA-256 debe coincidir con `SHA256SUMS`. Si no coincide, o el archivo
  no figura en la lista, **no se instala nada** y `auto` tampoco recurre a
  compilar: un archivo alterado es un error, no un motivo para buscar otra vía.
- El binario nuevo se copia junto al destino, se ejecuta (`--version`) y solo
  entonces reemplaza al anterior. Si falla, la versión que tenías sigue intacta.

`cargo install` sigue siendo válido para quien lo prefiera:

```sh
cargo install --locked --path crates/sentri-cli     # desde un clon
cargo install --locked --git https://github.com/HustavoJhon/sentri sentri-cli
```

Usa siempre `--locked`: sin él, Cargo ignora `Cargo.lock` y puede elegir
versiones nuevas de las dependencias que no compilan (pasó con `feed-rs`
3.1.0, ya fijada en 3.0.0). `cargo install` deja el binario en `~/.cargo/bin`,
que muchas distribuciones no ponen en el PATH (ver [PATH](#path)).

## Sistemas compatibles y requisitos

| Sistema | Binario publicado | Desde el código |
|---|---|---|
| Linux x86_64 (glibc): Arch, Omarchy, Debian, Ubuntu, Fedora… | sí (`x86_64-unknown-linux-gnu`) | sí |
| Linux aarch64 (glibc) | sí (`aarch64-unknown-linux-gnu`) | sí |
| macOS Apple silicon / Intel | sí (`aarch64-apple-darwin` / `x86_64-apple-darwin`) | sí |
| Linux con musl (Alpine), otras arquitecturas, BSD | no | sí, si Rust compila allí |
| Windows | no | no probado (usa WSL) |

SENTRI se desarrolla y prueba en Arch Linux (Omarchy). En macOS, el
instalador usa el binario nativo de Apple silicon aunque el shell corra bajo
Rosetta.

Requisitos:

| Para | Necesitas |
|---|---|
| Siempre | `uname`, `tar`, `mktemp` (vienen con el sistema). |
| Binario publicado | `curl` o `wget`, y `sha256sum`, `shasum` u `openssl`. |
| Compilar | Rust ≥ 1.89 ([rustup](https://rustup.rs)), un compilador de C (SQLite va dentro del binario) y `git` si no ejecutas desde un clon. |

Si falta algo, el instalador indica cómo instalarlo según tu distribución
(`pacman`, `apt`, `dnf`, `zypper`, `apk` o `brew`).

## PATH

SENTRI se instala en `~/.local/bin/sentri`. Que exista el archivo no basta:
el directorio tiene que estar en el `PATH` para que `sentri` funcione en
cualquier terminal. El instalador:

1. Si `~/.local/bin` ya está en tu `PATH` (Omarchy, Fedora, Ubuntu y muchas
   otras lo incluyen), **no toca ningún archivo**.
2. Si no, detecta tu shell a partir de `$SHELL` y escribe en su archivo de
   inicio:

   | Shell | Archivo |
   |---|---|
   | zsh | `${ZDOTDIR:-~}/.zshrc` |
   | bash | `~/.bashrc` (shells interactivos) y el archivo de login que bash lee de verdad: `~/.bash_profile` si existe, si no `~/.bash_login`, si no `~/.profile` (`~/.bash_profile` en macOS). |
   | fish | `~/.config/fish/conf.d/sentri.fish` (fish lo carga solo; no toca `config.fish`) |
   | otros | No escribe nada: muestra la línea exacta que debes añadir. |

3. Antes de modificar un archivo existente guarda una copia
   (`~/.bashrc.sentri-backup-AAAAMMDDhhmmss`). Si el archivo ya añade ese
   directorio, sea con el bloque del instalador o con una línea tuya, no lo
   toca. Ejecutarlo varias veces no duplica nada.
4. Abre tu shell como lo haría una terminal nueva y comprueba que encuentra el
   directorio. Si no puede comprobarlo, lo dice.

El bloque añadido está delimitado y se puede borrar a mano:

```sh
# >>> sentri PATH >>>
# Added by the SENTRI installer; delete this block to undo.
case ":${PATH}:" in
    *":$HOME/.local/bin:"*) ;;
    *) export PATH="$HOME/.local/bin:$PATH" ;;
esac
# <<< sentri PATH <<<
```

**La terminal donde ejecutaste el instalador no cambia.** Abre una terminal
nueva o, solo en esa terminal, ejecuta lo que el instalador te muestra:

```sh
export PATH="$HOME/.local/bin:$PATH"      # bash, zsh
fish_add_path -g "$HOME/.local/bin"        # fish
```

`source ~/.bashrc` no es la solución universal: no sirve en zsh ni en fish,
y en bash puede volver a ejecutar cosas de tu configuración.

Con `--no-modify-path` el instalador no escribe nada y muestra el bloque para
que lo pongas tú.

## Primer inicio

Al terminar, el instalador muestra la versión, la ubicación del binario y el
estado de tu configuración. No abre SENTRI por su cuenta.

```text
  ✓ SENTRI 0.9.0 is ready.

  Start SENTRI:

     sentri              open the radar; the first run walks you through setup
     sentri doctor       check this installation
     sentri --help       all commands
```

- Sin configuración previa, `sentri` abre el asistente inicial
  ([onboarding](onboarding.md)).
- Si ya tenías configuración o base de datos, se conservan tal cual y el
  instalador solo indica dónde están. Para volver a ver el asistente:
  `sentri onboarding`.

## Actualizar

```sh
sentri update             # actualiza con el mismo método de instalación
sentri update --check     # solo muestra los comandos que ejecutaría
sentri update --no-pull   # recompila el clon tal como está, sin git pull
```

`sentri update` lee el registro del instalador y repite la instalación de la
misma forma: si compilaste desde un clon, hace `git pull --ff-only` y
`./install.sh --update` en ese clon; si instalaste una versión publicada,
vuelve a ejecutar el instalador; si usaste `cargo install`, lo repite. Se
detiene en el primer paso que falle y nunca toca configuración ni datos. Un
binario ejecutado desde `target/` o sin registro de instalación no se
reemplaza: el comando explica qué hacer.

También puedes ejecutar el instalador con `--update` tú mismo: usa el mismo
método y el mismo directorio que la vez anterior.

```sh
curl -fsSL https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.sh | sh -s -- --update
# o, desde un clon:
git pull && ./install.sh --update
```

Si instalaste con `cargo install`:
`cargo install --locked --force --git https://github.com/HustavoJhon/sentri sentri-cli`.
`sentri doctor` muestra el comando correcto para tu caso.

## Desinstalar

```sh
./install.sh --uninstall
# o
curl -fsSL https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.sh | sh -s -- --uninstall
```

Elimina el binario, los bloques de PATH que añadió el instalador (con copia de
seguridad de cada archivo) y su registro de instalación. **Tus datos
personales se conservan** salvo que lo pidas expresamente:

| Opción | Borra | Linux | macOS |
|---|---|---|---|
| `--purge-config` | Configuración | `~/.config/sentri` | `~/Library/Application Support/sentri/config.toml` |
| `--purge-data` | Base de datos y logs | `~/.local/share/sentri` | resto de `~/Library/Application Support/sentri` |
| `--purge-cache` | Caché de imágenes | `~/.cache/sentri` | `~/Library/Caches/sentri` |
| `--purge` | Las tres | | |

Se respetan `XDG_CONFIG_HOME`, `XDG_DATA_HOME` y `XDG_CACHE_HOME`. Una base de
datos movida con `database = ...` en `config.toml` nunca se borra.

Si instalaste con `cargo install`, el instalador no la toca y te indica
`cargo uninstall sentri-cli`.

## Diagnóstico: `sentri doctor`

```sh
sentri doctor
```

Muestra el binario que se ejecuta, cómo se instaló (instalador, `cargo
install` o un directorio de compilación), si su directorio está en el PATH,
otras copias de `sentri` que tengan prioridad, el estado de la configuración,
la base de datos y la caché, y los comandos para actualizar y desinstalar
según el método original. No modifica nada. Si encuentra un problema, sale
con código 1.

El instalador guarda cómo instaló SENTRI en
`~/.local/share/sentri/install.receipt` (texto `clave=valor`); `doctor` y
`--update` lo leen.

## Animación, color y modo silencioso

La presentación es una animación ASCII propia: un radar barre el cielo
alrededor de un Observer Ward, las señales se encienden al paso del haz y se
escribe el nombre SENTRI, en colores Gruvbox Dark. Dura alrededor de un
segundo y medio y **se ejecuta antes de empezar el trabajo**. No representa
progreso: el progreso es el de las etapas reales, y al compilar se ve la
salida de Cargo tal cual.

Solo aparece si se cumplen todas estas condiciones:

- La salida es una terminal (no una tubería ni un archivo).
- Hay color: `NO_COLOR` no está definida y `TERM` no es `dumb`.
- No es CI (`CI` vacía o `false`).
- La terminal tiene al menos 72 columnas.
- No se pidió `--no-animation`, `--quiet` ni `SENTRI_NO_ANIMATION=1`.

| Quiero… | Usa |
|---|---|
| Sin animación | `--no-animation` o `SENTRI_NO_ANIMATION=1` |
| Sin color ni secuencias ANSI | `--no-color` o `NO_COLOR=1` (fuera de una terminal ya no hay ANSI) |
| Solo errores y el resultado | `-q` / `--quiet` |
| Animación más lenta o más rápida | `SENTRI_INSTALL_FRAME_MS=80` (ms por cuadro, máx. 200; `0` dibuja solo el último) |

El color usa truecolor si `COLORTERM` es `truecolor`/`24bit`, 256 colores si
`TERM` lo indica y, si no, los 16 básicos. Sin locale UTF-8 se usan símbolos
ASCII.

Ctrl+C se respeta en cualquier momento: el instalador restaura el cursor,
borra los temporales y la copia a medio instalar, deja intacto el binario
anterior y sale con código 130.

## Sin conexión

- **Desde un clon con las dependencias ya descargadas** (por ejemplo, porque
  ya compilaste antes):

  ```sh
  CARGO_NET_OFFLINE=true ./install.sh --method source
  ```

- **Con un binario publicado descargado en otro equipo**: copia
  `sentri-<target>.tar.gz` y `SHA256SUMS` a un directorio con esta
  estructura y apunta el instalador a él:

  ```sh
  mkdir -p releases/latest/download
  cp sentri-x86_64-unknown-linux-gnu.tar.gz SHA256SUMS releases/latest/download/
  SENTRI_INSTALL_RELEASES_URL="file://$PWD/releases" ./install.sh --method release
  ```

  La verificación SHA-256 se hace igual.

## Solución de problemas

| Síntoma | Causa y solución |
|---|---|
| `command not found: sentri` | El directorio del binario no está en el PATH de *esa* terminal. Abre una nueva o ejecuta la línea `export PATH=...` que mostró el instalador. `~/.local/bin/sentri doctor` lo confirma. |
| Funcionaba con `cargo install` y ahora no | `cargo install` deja el binario en `~/.cargo/bin`, que puede no estar en el PATH. Instala con `./install.sh` o añade ese directorio a tu shell. |
| `sentri` ejecuta una versión vieja | Hay otra copia antes en el PATH (a menudo `~/.cargo/bin/sentri`). `sentri doctor` la muestra; bórrala con `cargo uninstall sentri-cli`. |
| `error[E0308]: mismatched types … jiff` al compilar | Se compiló sin `--locked`. Usa `./install.sh` o `cargo install --locked …`. |
| `Building from source needs Rust` | No hay binario publicado para tu sistema. Instala Rust con rustup y repite. |
| `Rust 1.xx is too old` | `rustup update stable`. |
| `needs a C compiler` | Arch/Omarchy: `sudo pacman -S --needed base-devel`; Debian/Ubuntu: `sudo apt install build-essential`; macOS: `xcode-select --install`. |
| `Checksum mismatch` | El archivo descargado no es el publicado. No se instaló nada; repite más tarde y, si persiste, abre un issue. |
| `No published build for …` | Tu plataforma no tiene binario: `./install.sh --method source`. |
| `… is not writable` | Elige un directorio tuyo: `--bin-dir ~/bin`. El instalador nunca usa `sudo`. |

### Códigos de salida

| Código | Significado |
|---|---|
| 0 | Instalado (o desinstalado) correctamente. |
| 1 | Error general (permisos, directorios). |
| 2 | Opción no válida. |
| 3 | Plataforma sin binario publicado con `--method release`. |
| 4 | Error de descarga o de clonado. |
| 5 | Verificación SHA-256 fallida. |
| 6 | Falló la compilación o faltan Rust o el compilador de C. |
| 7 | El binario nuevo no se ejecuta. |
| 130 | Interrumpido (Ctrl+C). |

## Publicar una versión (mantenedores)

1. Sube `version` en `Cargo.toml` y haz commit.
2. Crea y sube la etiqueta: `git tag v0.2.0 && git push origin v0.2.0`.
3. `.github/workflows/release.yml` compila y prueba los cuatro targets,
   empaqueta cada uno con `scripts/package-release.sh` y crea un **borrador**
   de release con los `.tar.gz` y `SHA256SUMS`.
4. Revisa el borrador en GitHub y publícalo a mano. Desde ese momento,
   `install.sh` lo descarga.

Para empaquetar en local sin publicar nada:
`scripts/package-release.sh --out dist`.

Las pruebas del instalador (`crates/sentri-cli/tests/installer.rs`) ejecutan
`install.sh` con un HOME, un TMPDIR y un PATH temporales, y releases falsas
servidas por `file://`. No usan red ni tocan tu HOME.
