# Privacidad del perfil

SENTRI no tiene servidor ni cuenta: todo lo que respondes en el onboarding se
queda en tu equipo.

## Qué se guarda y dónde

| Dato | Dónde | Notas |
|---|---|---|
| Usuario de GitHub, código de país, país, ciudad, región, zona horaria | `config.toml` (`[github]`, `[profile]`) | Texto plano, editable a mano o en Settings. Los campos opcionales pueden quedar vacíos. |
| Ámbitos (local, nacional, internacional), modalidades e intereses | `config.toml` (`[discovery]`, `profile.preferred_modalities`) | |
| Progreso del onboarding | `config.toml` (`[onboarding]`) | `completed`, `step` y `startup_animation`. |
| Copias de seguridad | `config.toml.bak-AAAAMMDD-HHMMSS`, junto al original | Una antes del primer cambio de cada sesión del asistente y una por cada guardado en Settings. Bórralas cuando quieras. |
| Perfil público de GitHub | `~/.cache/sentri/github-<usuario>.json` | Respuesta pública de `GET /users/<usuario>`, 24 h. |
| Lenguajes, *topics* y tecnologías de GitHub | `~/.cache/sentri/github-<usuario>-signals.json` y la tabla `github_match_profile` | Solo nombres, niveles y nombres de tus repositorios, para el ranking; se calcula en local. Para buscar issues y proyectos parecidos (GitHub › Contributions y Explore) se envían a la búsqueda de GitHub algunos lenguajes, tecnologías y *topics* de tus repositorios; Explore usa solo los de repositorios públicos y nunca envía sus nombres. |
| Tus repositorios (GitHub › My Projects) | Base de datos, tablas `github_*` | Metadatos públicos (o privados, si lo autorizas), análisis, fotos diarias de estrellas/forks/issues, estado de sincronización y ETags. Ningún token. |
| Proyectos con estrella, su actividad e issues para contribuir | Base de datos, tablas `github_*` (0010) | Datos públicos de GitHub y tus decisiones locales (seguir, ignorar, guardar, descartar, notas). Nada de esto se envía a GitHub. |
| Token de GitHub (opcional) | Llavero del sistema (`sentri github auth set`) o la variable de entorno que nombra `token_env` | SENTRI no lo copia a ningún fichero, base de datos ni log, y no lo muestra. `sentri github auth remove` lo borra del llavero. |
| Avatar | `~/.cache/sentri/images/` | |
| Eventos de Google Calendar (si lo conectas) | Base de datos, `calendar_entries` y tablas de 0011 | Título, descripción, lugar, horas, zona, enlace y `etag` de los eventos del calendario configurado dentro de la ventana de sincronización, y el `syncToken`. Ningún token de acceso. |
| Refresh token de Google | Llavero del sistema (servicio `google-calendar`) | Nunca en ficheros, base de datos ni logs. `sentri calendar auth disconnect` lo revoca y lo borra. |

Salvo los repositorios, nada de esto se escribe en la base de datos, y nada
en `sentri.log`. Los registros
no incluyen tu ubicación, tu usuario ni las URLs de tu perfil; los errores de
GitHub se registran sin detalle.

## Qué se envía a terceros

Solo a **GitHub**, y solo si escribes un usuario:

- `GET https://api.github.com/users/<usuario>`: al comprobarlo en el
  onboarding y, como mucho, una vez al día para la card de perfil.
- El listado de tus repositorios (`/users/<usuario>/repos`, o `/user/repos`
  con privados) como mucho una vez al día al arrancar, y al sincronizar
  My Projects.
- Al sincronizar My Projects, por cada repositorio que cambió: árbol de
  ficheros, lenguajes, releases, pull requests abiertos, actividad semanal y
  hasta 8 manifiestos (`raw.githubusercontent.com`). Las listas de tendencias
  se descargan de ahí mismo y tampoco llevan datos tuyos. Detalle en
  [github.md](github.md).
- Al sincronizar Open Source: tu lista pública de estrellas
  (`/users/<usuario>/starred`) y, por proyecto, releases, actividad semanal e
  issues/PRs recientes.
- Al sincronizar Contributions: hasta 8 búsquedas de issues con tus
  lenguajes y nombres de repositorios públicos (`/search/issues`); nunca tu
  ubicación ni tus intereses.
- Al sincronizar Explore: hasta 8 búsquedas de proyectos con *topics*,
  tecnologías y lenguajes de tus repositorios públicos
  (`/search/repositories`); nunca sus nombres, los privados ni tus intereses.
- La descarga del avatar desde el dominio de imágenes de GitHub.

Sin token son peticiones anónimas a datos públicos: **sin token, sin
login, sin cookies**. Con token, GitHub sabe además qué cuenta pregunta; el
token solo se envía a `api.github.com` (y a `raw.githubusercontent.com` para
repos privados). SENTRI nunca escribe en GitHub. GitHub ve tu dirección IP y el usuario consultado, como en
cualquier visita a un perfil público.

**Tu país, ciudad, región, zona horaria, ámbitos e intereses no se envían a
ningún sitio**: solo se usan en tu equipo para ordenar el feed. Las fuentes
que consulta SENTRI son las de `config.toml`, con las mismas peticiones que
sin perfil.

Y a **Google Calendar**, solo si lo conectas
([calendar.md](calendar.md)):

- Lectura de los eventos del calendario configurado (`primary`), al
  sincronizar (a mano o cada `auto_sync_minutes` con la TUI abierta).
- Escritura solo cuando confirmas: el evento que publicas (título,
  descripción, lugar, horas y zona) o la orden de borrarlo. Sin invitados ni
  notificaciones.
- Ni tu perfil, ni tus intereses, ni el resto de tus oportunidades salen hacia
  Google.

SENTRI no usa IA al ejecutarse ni envía datos a servicios de IA
([AI_USAGE.md](../AI_USAGE.md)).

## Cambiar o borrar

- **Settings › Profile / Discovery** edita cada campo; vaciar un campo de
  texto lo elimina del fichero.
- `O` en Settings o `sentri onboarding` repite el asistente.
- Para borrar todo: quita esas claves de `config.toml`, borra las copias
  `config.toml.bak-*` y los ficheros `github-*.json` de `~/.cache/sentri/`.
- Para borrar los repositorios guardados: vacía las tablas `github_*` de la
  base (se vuelven a llenar al sincronizar).
- Google Calendar: `sentri calendar auth disconnect` revoca el acceso y borra
  el token; los eventos importados siguen en la base hasta que los borres
  (`x` › `l` en la TUI quita uno solo de SENTRI).

## Ubicación

SENTRI no averigua dónde estás por su cuenta. Solo si ejecutas `sentri locate`
o pulsas Ctrl-L en el asistente consulta, sin enviar ningún dato,
`get.geojs.io`, que ve tu dirección IP como cualquier web. SENTRI no lee ni
guarda la IP ni las coordenadas: solo muestra ciudad, región, país y zona
horaria, y no escribe nada hasta que confirmas. También usa la ubicación que
escribiste en tu perfil público de GitHub y la zona horaria del sistema.

La ciudad estimada por IP suele ser la de tu proveedor de Internet (en Perú,
casi siempre Lima), así que nunca reemplaza una ciudad que ya escribiste.

## Búsquedas de empleo

Las fuentes de Himalayas envían en la búsqueda el país, el nivel y, con
`query = "@github"`, los nombres de hasta cuatro de tus tecnologías (por
ejemplo `Rust`). Nunca tu usuario ni los nombres de tus proyectos.

## Actualizaciones

Con `[updates] auto = true` (desactivado por defecto), abrir SENTRI ejecuta
`git fetch` contra el repositorio del que lo instalaste. No envía datos tuyos;
GitHub ve tu IP, como en cualquier `git pull`.
