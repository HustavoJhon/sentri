# Releases

Cómo se versiona y publica SENTRI. Publicar es una decisión explícita del
mantenedor: ningún commit ni fase crea etiquetas por sí solo.

## Versionado

[Semantic Versioning](https://semver.org/lang/es/), con etiquetas `vX.Y.Z`:

| Parte | Sube cuando… | Ejemplo |
|---|---|---|
| MAJOR | Un cambio obliga al usuario a hacer algo: opciones o comandos eliminados, formato de configuración incompatible. | `v1.4.2` → `v2.0.0` |
| MINOR | Hay funcionalidades nuevas compatibles (o, antes de 1.0, cambios de configuración y esquema siempre con migraciones). | `v1.4.2` → `v1.5.0` |
| PATCH | Solo correcciones. | `v1.4.2` → `v1.4.3` |

La base de datos cambia siempre mediante migraciones que conservan los datos,
en cualquier tipo de versión.

## Qué se publica

| Archivo | Para |
|---|---|
| `sentri-x86_64-unknown-linux-gnu.tar.gz` | Linux x86_64 (glibc ≥ 2.35) |
| `sentri-aarch64-unknown-linux-gnu.tar.gz` | Linux aarch64 |
| `sentri-x86_64-apple-darwin.tar.gz` | macOS Intel |
| `sentri-aarch64-apple-darwin.tar.gz` | macOS Apple silicon |
| `sentri-x86_64-pc-windows-msvc.zip` | Windows x86_64 (y ARM64 emulado) |
| `sentri-aarch64-linux-android.tar.gz` | Termux en teléfonos y tabletas |
| `sentri-x86_64-linux-android.tar.gz` | Termux en emuladores y Chromebooks |
| `SHA256SUMS` | Suma SHA-256 de cada archivo; los instaladores la comprueban |

Cada archivo contiene `sentri-<target>/` con el binario, `README.md`,
`README.es.md`, `CHANGELOG.md`, `LICENSE-MIT` y `LICENSE-APACHE`, nada más.
Los `.tar.gz` se generan de forma reproducible (orden, dueño y fechas fijos):
el mismo binario da los mismos bytes.

## Pasos

1. En `dev`, con todo validado: sube `version` en `Cargo.toml`, mueve las
   notas de `## [Unreleased]` a `## [X.Y.Z] - AAAA-MM-DD` en `CHANGELOG.md`
   y fusiona en `main`.
2. **Ensayo sin publicar nada**: ejecuta a mano el workflow *release* sin
   etiqueta (Actions → release → Run workflow, o
   `gh workflow run release.yml --ref main`). Compila, prueba y verifica los
   siete archivos y los deja como artefacto `release-dry-run`, sin crear
   ninguna release.
3. Comprueba en local lo que quieras del ensayo
   (`gh run download <id> -n release-dry-run`, `scripts/verify-dist.sh`).
4. Crea y sube la etiqueta:
   `git tag -a vX.Y.Z -m "SENTRI X.Y.Z" && git push origin vX.Y.Z`.
5. El workflow crea un **borrador** de release con las notas de esa versión
   del changelog y los archivos verificados. Revísalo en GitHub y publícalo
   a mano. Desde ese momento los instaladores lo descargan.

### Reconstruir el borrador de una etiqueta

Si hay que rehacer los archivos de un borrador (por ejemplo, porque una
comprobación nueva encontró un problema), sin crear otra versión ni mover la
etiqueta:

```sh
gh workflow run release.yml --ref main -f tag=vX.Y.Z
```

El código se compila **desde la etiqueta**; las comprobaciones
(`verify-dist.sh`, las pruebas de humo) y las notas (`release-notes.sh
--source`) salen del commit del workflow (`.release-tools`), así que se
pueden mejorar sin tocar la versión. El borrador existente recibe los
archivos nuevos y las notas; al final se comprueba que contiene exactamente
los archivos verificados y que sus sumas coinciden. Una release ya
publicada nunca se modifica: el workflow falla.

## Qué comprueba el workflow

Antes de compilar (`verify`):

- la etiqueta tiene la forma `vMAJOR.MINOR.PATCH` y coincide con
  `Cargo.toml` (`scripts/release-notes.sh`);
- `CHANGELOG.md` tiene una sección no vacía para esa versión;
- la puerta de calidad completa (`scripts/check.sh`).

En cada máquina (`build`):

- tests del workspace donde el binario puede ejecutarse;
- `scripts/package-release.sh` y `scripts/verify-dist.sh`: checksum,
  contenido exacto del archivo, binario ejecutable, `--version` igual a la
  versión, que `sentri.exe` no necesite el Visual C++ Redistributable y que
  los binarios de Linux no pidan una glibc posterior a la 2.35;
- pruebas de humo del binario empaquetado (CLI con SQLite y HTTPS, e
  interfaz en un pseudo-terminal en Linux y macOS); el binario de Android
  x86_64 se prueba dentro de Termux (`termux/termux-docker`).

Al final (`draft`): `SHA256SUMS` de todo, y `scripts/verify-dist.sh` otra vez
con los siete targets exigidos (ni uno de más ni de menos). Si cualquier paso
falla no se crea nada: no se adjunta ningún archivo que no haya pasado sus
validaciones.

## Scripts

| Script | Qué hace |
|---|---|
| `scripts/release-notes.sh vX.Y.Z` | Comprueba la etiqueta y escribe las notas de la versión. |
| `scripts/package-release.sh [--target T] [--bin B] [--out D]` | Empaqueta un binario y reescribe `SHA256SUMS`. |
| `scripts/verify-dist.sh [--version V] [--expect T]... D` | Verifica un directorio de archivos antes de publicarlo. |
| `scripts/android-env.sh <target>` | Entorno del NDK para compilar para Termux. |
| `scripts/smoke-cli.sh [--network] <sentri>` | Prueba de humo de la CLI. |
| `scripts/smoke-tui.py <sentri>` | Prueba de humo de la interfaz. |
