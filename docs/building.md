# Compilar desde el código

Para desarrollar SENTRI o instalarlo donde no hay binario publicado. Para
instalar sin más, usa el [instalador](installation.md).

## Requisitos

- Rust ≥ 1.89 ([rustup](https://rustup.rs)). El proyecto usa la edición 2024.
- Un compilador de C: SQLite y la criptografía de TLS se compilan dentro del
  binario.
- `git`.

| Sistema | Compilador de C |
|---|---|
| Arch / Omarchy | `sudo pacman -S --needed base-devel` |
| Debian / Ubuntu | `sudo apt install build-essential` |
| Fedora | `sudo dnf install gcc` |
| macOS | `xcode-select --install` |
| Windows | Build Tools de Visual Studio con la carga de trabajo «Desarrollo de escritorio con C++» (`winget install Microsoft.VisualStudio.2022.BuildTools`), y el toolchain MSVC de Rust (el predeterminado de rustup). |
| Termux | `pkg upgrade && pkg install rust git` (trae `clang`). |

## Compilar y probar

```sh
git clone https://github.com/HustavoJhon/sentri.git
cd sentri
cargo build --release --locked -p sentri-cli   # target/release/sentri
./scripts/check.sh                             # formato, Clippy (-D warnings) y tests
```

Usa siempre `--locked` (ver [instalación](installation.md#cómo-decide-qué-instalar)).
El perfil `release` usa LTO completo: tarda un par de minutos más y el
binario es un 19 % más pequeño.

Para ejecutar sin instalar:

```sh
cargo run -p sentri-cli --            # la interfaz
cargo run -p sentri-cli -- --help     # los comandos
```

Para instalar lo compilado como lo haría un usuario: `./install.sh` (Linux,
macOS, Termux) o `.\install.ps1 -Method source` (Windows).

## Pruebas de humo

Prueban un binario ya compilado con una configuración desechable:

```sh
scripts/smoke-cli.sh --network target/debug/sentri   # CLI, SQLite, backup, doctor, HTTPS
python3 scripts/smoke-tui.py target/debug/sentri      # interfaz en un pseudo-terminal (Linux, macOS)
```

## Compilación cruzada

### Android (Termux) con el NDK

```sh
rustup target add aarch64-linux-android
export ANDROID_NDK_HOME=/ruta/al/android-ndk
eval "$(scripts/android-env.sh aarch64-linux-android | sed 's/^/export /')"
cargo build --release --locked -p sentri-cli --target aarch64-linux-android
```

`scripts/android-env.sh` apunta Cargo y los compiladores de C al `clang` del
NDK para la API 24 (Android 7, la mínima de Termux). El resultado
(`target/aarch64-linux-android/release/sentri`) se copia al teléfono y se
ejecuta dentro de Termux.

Para probar sin teléfono, la imagen `termux/termux-docker:x86_64` da un
Termux real (bionic, `pkg`) en un contenedor:

```sh
rustup target add x86_64-linux-android
eval "$(scripts/android-env.sh x86_64-linux-android | sed 's/^/export /')"
cargo build --locked -p sentri-cli --target x86_64-linux-android
docker run --rm -v "$PWD:/src:ro" termux/termux-docker:x86_64 \
  bash /src/scripts/smoke-cli.sh --network /src/target/x86_64-linux-android/debug/sentri
```

### Windows desde Linux

El binario oficial se compila con MSVC en Windows. Para comprobar en Linux
que el código compila para Windows, `x86_64-pc-windows-gnu` con MinGW-w64 es
suficiente:

```sh
rustup target add x86_64-pc-windows-gnu      # y el paquete mingw-w64-gcc
cargo clippy --target x86_64-pc-windows-gnu --workspace --all-targets -- -D warnings
```

Los tests pueden ejecutarse con Wine ≥ 9 (las versiones anteriores no tienen
`bcryptprimitives.dll`, que la biblioteca estándar de Rust necesita):
`CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine cargo test --target x86_64-pc-windows-gnu`.

## Dónde se comprueba cada plataforma

Ver [plataformas](platforms.md#cómo-se-prueba). El CI
(`.github/workflows/ci.yml`) ejecuta lo mismo en cada push a `main` y `dev`.
