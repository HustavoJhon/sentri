# Configuración

Fichero: `~/.config/sentri/config.toml` (o la ruta en `SENTRI_CONFIG`).
Si no existe, SENTRI usa la plantilla por defecto
([`crates/sentri-app/config/default.toml`](../crates/sentri-app/config/default.toml)).

```sh
sentri config init    # escribe la plantilla comentada (no sobrescribe)
sentri config path    # muestra la ruta en uso
sentri config check   # valida el fichero
```

Las claves desconocidas son un error (para detectar erratas).

## `[onboarding]`

| Clave | Descripción |
|---|---|
| `completed` | `false` abre el asistente de configuración al iniciar la TUI. La plantilla nueva trae `false`; un fichero **sin** esta sección (usuarios anteriores) cuenta como `true`. |
| `startup_animation` | `true` (por defecto) muestra el despertar del Observer al iniciar. |
| `startup_style` | `cinematic` (por defecto): despertar pausado de unos 7 s; `brief`: unos 2 s. Cualquier tecla lo salta y el trabajo real nunca espera a la animación. Los ficheros sin esta clave usan `cinematic`. |
| `step` | Página en la que continuar un onboarding interrumpido (0–5). Se borra al terminar. |

`sentri onboarding` (o `O` en Settings) vuelve a poner `completed = false`
sin tocar tus respuestas. Detalle en [onboarding.md](onboarding.md).

## `[profile]`

| Clave | Descripción |
|---|---|
| `home_city` | Ciudad donde asistir en persona es fácil (Cusco). |
| `country` | País de participación (elegibilidad). El onboarding lo rellena a partir de `country_code`. |
| `country_code` | Código ISO 3166-1 alfa-2 (`PE`, `MX`, `ES`…). Añade el nombre en inglés y el local del país a la comparación de lugares. |
| `region` | Región o estado (opcional); cuenta como tu país. |
| `level` | Tu nivel como desarrollador: `any` (por defecto), `trainee`, `junior`, `mid`, `senior` o `lead`. Los empleos de tu nivel suben, los de un nivel contiguo no cambian y los más lejanos bajan. También con `sentri level junior`. |
| `language` | Idioma que quieres leer: `any` (por defecto), `spanish` o `english`. Las listas y sus contadores dejan fuera lo escrito claramente en el otro idioma. Lo que no se puede determinar (un nombre propio, un número de versión) y todo lo que guardaste se muestra siempre, igual que la sección Open Source, donde casi todo se describe en inglés. También con `sentri language spanish`. |
| `timezone` | Zona IANA (`America/Lima`). Vacío: la del sistema. Hoy se guarda y se muestra; las fechas siguen la hora local del sistema. |
| `location_aliases` | Otros nombres que cuentan como "tu país/región". |
| `preferred_modalities` | `online`, `in_person`, `hybrid`. |
| `avoid_keywords` | Términos que restan relevancia (nunca ocultan). |

### `[[profile.interests]]`

| Clave | Descripción |
|---|---|
| `name` | Nombre visible del interés. |
| `keywords` | Palabras o frases completas buscadas en título, resumen, etiquetas y ubicación. |
| `categories` | Categorías relevantes: `event`, `conference`, `workshop`, `meetup`, `course`, `training`, `hackathon`, `competition`, `scholarship`, `exchange`, `fellowship`, `volunteering`, `call`, `job`, `internship`, `open_source`, `other`. |
| `priority` | `low` (×1), `medium` (×2), `high` (×3). |

Añadir un interés nuevo no requiere tocar código: basta un bloque más.

## `[discovery]`

| Clave | Descripción |
|---|---|
| `local` | Suma `scoring.home_city` a lo que ocurre en tu ciudad. |
| `national` | Suma `scoring.home_country` a lo que ocurre en tu país (o región). |
| `regional` | Suma `scoring.home_region` a lo que ocurre en otro país de tu región (Latinoamérica para Perú). |
| `remote` | Suma `scoring.remote_open` al trabajo remoto cuyos lugares publicados (`work_from`) te incluyen. |
| `international` | Suma `scoring.international` a lo que ocurre en otro país y no te excluye. |
| `countries` | Otros países a seguir (códigos ISO: `["MX", "ES"]`). Suma `scoring.preferred_country`. |
| `regions` | Otras regiones a seguir: `latam`, `north_america`, `europe`, `asia`, `africa`, `oceania`. Suma `scoring.preferred_region`. |
| `topics` | Intereses elegidos: `events`, `courses`, `hackathons`, `scholarships`, `competitions`, `communities`, `open_source`, `cfps`, `news`, `jobs`. Cada uno agrupa categorías existentes y suma `scoring.topic`. |

Todo vale `true` (y las listas vacías) por defecto. Desactivar un ámbito solo
retira su bonificación: **nada se oculta**; SENTRI muestra el mundo entero y
la ubicación solo ordena. Solo se aplica el ámbito más cercano: ciudad (15) >
país (8) > región (6) > remoto abierto a ti (5) > extranjero (4).

**Dónde se puede postular.** Una oferta distingue el lugar del puesto
(`location`/`country`), los lugares desde donde se puede trabajar
(`work_from`, tal como lo publica la fuente: "LATAM", "USA", "Worldwide") y la
empresa. Un remoto que exige residir en EE. UU. **no** es global: si tu país
no está en `work_from` (directamente, por su región o por "Worldwide"), la
oferta resta `not_eligible` ("Only open to USA") y queda abajo, sin ocultarse.
Las menciones de husos horarios ("USA timezones") no cuentan como requisito
de residencia. Sin lugares publicados, la elegibilidad queda desconocida: una
oferta sin ubicación no se asume remota ni abierta. Remoto, híbrido y presencial son
`profile.preferred_modalities` (`online`, `hybrid`, `in_person`).

## `[scoring]`

Pesos de cada regla (valores por defecto entre paréntesis):
`interest_keyword` (6, por coincidencia, máx. 3, × prioridad),
`interest_category` (4 × prioridad), `home_city` (45), `home_country` (8),
`preferred_modality` (5), `eligible` (8), `not_eligible` (-30), `free` (4),
`certificate` (4), `prizes` (5), `travel` (12), `deadline_soon` (10),
`deadline_passed` (-40), `event_passed` (-100, eventos ya celebrados),
`in_person_far` (-20, presencial fuera de tu región del mundo y sin viaje
cubierto), `level_match` (30) y `level_far` (-80, a dos niveles o más del
tuyo; solo empleos), `avoid_keyword` (-20), `affinity_unit` (3),
`affinity_cap` (24), `deadline_soon_days` (14), `topic` (8, interés elegido
en `[discovery]`), `international` (4), `home_region` (6), `remote_open`
(5), `preferred_country` (6), `preferred_region` (4).

Coincidencias con tu perfil de GitHub ([github.md](github.md#matching-de-oportunidades)):
`stack_predominant` (12), `stack_recurrent` (8), `stack_detected` (4, en un
solo proyecto), `stack_mentioned` (2), `stack_topic` (3), `stack_active`
(+2 si tiene push en 30 días), `stack_cap` (24, máximo de las 3 mejores), `stack_jobs` (2: en los empleos tu
stack cuenta el doble).

La afinidad aprendida suma señales de tus interacciones por categoría,
etiqueta y "ofrece viaje": like +2, guardado +3, interesante +1,
postulado/inscrito +3, descartado −3.

## `[http]`

`timeout_secs`, `max_body_bytes`, `max_redirects`: límites de toda petición saliente.

## `[[sources]]`

| Clave | Descripción |
|---|---|
| `name` | Identificador único (`a-z0-9-_.`). |
| `kind` | `rss`, `github`, … (ver `docs/sources.md`). |
| `enabled` | `true` por defecto. |
| `url` | URL del feed/endpoint (http/https). |
| `query` | Consulta, para fuentes con búsqueda. |
| `target` | Específico del conector. GitHub: `repositories` (por defecto) o `issues`. |
| `category` | Categoría por defecto de los ítems. |
| `tags` | Etiquetas añadidas a cada ítem. |
| `max_items` | 1–500 (50 por defecto). |
| `max_age_days` | Opcional: descarta lo publicado hace más de estos días. Útil en búsquedas que mezclan notas nuevas y antiguas. |
| `title_keywords` | Opcional: solo conserva los ítems cuyo título contiene alguna de estas palabras o frases (palabra completa, sin distinguir mayúsculas). Útil en canales que publican mucho más que anuncios. |
| `token_env` | **Nombre** de la variable de entorno con el token. Nunca el token. |

## `[ui]`

| Clave | Valores |
|---|---|
| `density` | `compact`, `comfortable`, `detailed` |
| `images` | `auto` (por defecto), `kitty`, `sixel`, `iterm2`, `halfblock`, `ascii`, `off` — ver [Imágenes](#imágenes) |
| `colors` | `auto`, `truecolor`, `indexed` |
| `ascii_icons` | `true`/`false` |
| `show_sidebar`, `show_details` | `true`/`false` |
| `feed_width` | 30–80 (% del área principal) |
| `collect_on_start` | `auto` (por defecto): recolecta al abrir la TUI si la base está vacía o ninguna fuente tuvo éxito dentro de `daemon.interval_minutes`; `always`; `never` |
| `cache_dir` | Caché de imágenes y avatar (`~/.cache/sentri/images`) |
| `remember_filters` | `true` (por defecto): los filtros y el orden del feed se conservan entre sesiones (en la base, `app_meta`), no el texto de búsqueda. `false` los olvida. |

## `[dashboard]`

| Clave | Valores |
|---|---|
| `layout` | `detailed` (por defecto) o `compact`: métricas en una línea de texto y gráficos más bajos. Las terminales de menos de 24 filas usan siempre `compact` |
| `widgets` | Widgets en el orden en que se dibujan: `metrics`, `activity`, `interactions`, `distribution`, `recommendations`, `upcoming`, `news`, `jobs`. Quitar uno lo oculta |
| `metrics` | Contadores, en orden: `found`, `new`, `news`, `events`, `courses`, `jobs`, `saved`, `liked`, `applied`, `calendar` |
| `recommendations` | Filas de recomendaciones (1–30, por defecto 10) |

Los gráficos consecutivos comparten fila, y también las listas consecutivas;
cada fila tiene tantos widgets como quepan (3 desde 110 columnas, 2 desde
70/60, 1 en terminales estrechas). Si las métricas no caben como recuadros en
una fila, se muestran como texto en una o dos líneas.

```toml
[dashboard]
layout = "compact"
widgets = ["recommendations", "upcoming", "jobs", "metrics"]
metrics = ["new", "jobs", "events", "saved"]
recommendations = 6
```

## `[cards]`

| Clave | Valores |
|---|---|
| `show_category` | Etiqueta de tipo (`JOB`, `MEETUP`, `OFFICIAL`…) |
| `show_source` | Badge y nombre de la plataforma |
| `show_meter` | Medidor `●●●○○` (en compact, la columna de puntuación) |
| `facts` | Datos bajo el título: `when`, `deadline`, `pay`, `organizer`, `place`, `modality`, `cost`, `perks`, `topic`, `skills`, `links`. Quitar uno lo oculta |
| `fact_order` | `kind` (por defecto: cada tipo de card usa su propio orden) o `custom` (el orden de `facts`) |
| `dates` | `both` (`Sat 28 Nov 08:30 · in 8d`), `relative` (`in 8d`) o `absolute` (`Sat 28 Nov 08:30`) |
| `selection` | `highlight` (barra y card sombreada) o `rail` (solo la barra) |

Todo `[dashboard]` y `[cards]` se edita en **Settings › Dashboard / Cards**
y se aplica al guardar, sin reiniciar. Las listas se escriben separadas por
comas; Settings muestra las opciones válidas y rechaza nombres desconocidos o
repetidos.

## `[github]`

| Clave | Valores |
|---|---|
| `username` | Tu usuario. Sin él no se pide nada a GitHub. |
| `token_env` | Opcional. **Nombre** de una variable de entorno con un token de solo lectura (p. ej. `SENTRI_GITHUB_TOKEN`); nunca el token. Si la variable existe, tiene prioridad sobre el llavero. |
| `include_private` | `false` por defecto. `true` lista también tus repos privados; necesita un token (llavero o variable). |
| `auto_sync` | `true` por defecto: sincroniza My Projects al abrir la sección si los datos tienen más de 6 h, las estrellas cada 12 h y la búsqueda de issues cada 6 h al abrir esas pestañas. |
| `auto_sync_hours` | `6` por defecto (1–168): horas antes de la sincronización automática de My Projects. Explore, Open Source y Contributions usan este valor si es mayor que su mínimo (12 h, 12 h y 6 h); nunca sincronizan más seguido que eso, para no gastar la cuota. |

El token se guarda preferentemente en el llavero del sistema:
`sentri github auth set` (entrada oculta), `sentri github auth status`,
`sentri github auth remove`. Con token la cuota sube de 60 a 5000
peticiones/hora (y de 10 a 30 búsquedas/minuto).

`sentri config check` rechaza un `token_env` que parezca un token pegado
(`ghp_…`, `github_pat_…`) sin mostrarlo. Permisos, cuota, qué se pide y
cuándo: [github.md](github.md).

`username` también alimenta la card de perfil: se leen `GET /users/<usuario>`
y, como mucho una vez al día, el listado de repositorios (para los lenguajes
y *topics*); el perfil se guarda en caché 24 h. Los lenguajes favorecen proyectos open source
de tu stack ([onboarding.md](onboarding.md#personalización)). Se muestran avatar, nombre,
usuario, repositorios, seguidores y, si caben, ubicación, empresa o bio
públicas. Si falla, se muestran tus iniciales.

## `[daemon]`

`interval_minutes` (≥ 15).

## `[updates]`

| Clave | Descripción |
|---|---|
| `auto` | Al abrir la interfaz busca commits nuevos y los instala en segundo plano (por defecto `false`; solo si compilaste desde un clon). También en Settings. |
| `max_build_gb` | `sentri clean` y las actualizaciones automáticas borran los archivos de compilación del clon (`target/`) cuando pasan de este tamaño (5). |

Detalle en [installation.md](installation.md#actualización-automática).

## Fuentes de noticias

En `[[sources]]`, `content = "news"` envía los ítems a **Tech News** y
`stance` fija la naturaleza por defecto (`official` para blogs de empresa,
`discussion` para redes). Tipos de feed: `rss`, `googlenews`, `mastodon`,
`bluesky`, `youtube`; `hackernews` usa la API de Algolia (`query` opcional,
`target = "jobs"`).

Todo lo anterior también se edita desde **Settings** en la TUI
(`Ctrl-s` guarda con backup; `D` restaura los valores por defecto).

## `[calendar]`

| Clave | Valores |
|---|---|
| `week_start` | `monday` (por defecto) o `sunday` |
| `default_view` | `month`, `week`, `day`, `agenda` |
| `google_credentials` | Fichero del cliente OAuth *Desktop app* (por defecto `~/.config/sentri/google-oauth.json`, `chmod 600`). `SENTRI_GOOGLE_CLIENT_ID` y `SENTRI_GOOGLE_CLIENT_SECRET` tienen prioridad. Ver `sentri calendar-doctor`. |
| `google_calendar` | Id del calendario de Google que se lee y donde se publica (`primary` por defecto). |
| `sync_past_days` | Días hacia atrás que lee la primera sincronización (30). |
| `sync_future_days` | Días hacia delante que lee la primera sincronización (365). |
| `auto_sync_minutes` | Sincronización automática (solo lectura) con la TUI abierta: `0` la desactiva; si no, mínimo 5 (30 por defecto). |

Los tokens de Google nunca van en este fichero: el refresh token vive en el
keyring del sistema. Ver [calendar.md](calendar.md).

## `[keys]`

Atajos remapeables: `acción = "tecla"`. Teclas: un carácter (`l`, `S`, `?`),
`ctrl-x`, `alt-x`, `enter`, `space`, `f1`…`f12`. Acciones: `like`, `save`,
`dismiss`, `interesting`, `applied`, `enrolled`, `completed`, `schedule`,
`edit`, `open`, `view_image`, `add_link`, `search`, `palette`, `density`, `sort`, `collect`,
`reload`, `help`, `quit`, `filter_free`, `filter_travel`, `filter_upcoming`,
`filter_past`, `filter_eligible`, `filter_certificate`, `filter_modality`,
`filter_city`, `filter_country`, `filter_region`, `filters`, `clear_filters`.
`filters` (`f`) y `clear_filters` (`X`) llegaron después: si ya usabas esas
teclas para otra acción, la tuya se respeta y estas quedan sin tecla
(siguen en la paleta).

```toml
[keys]
like = "f"
collect = "f5"
```

Se rechazan teclas duplicadas y las reservadas para navegar (`j` `k` `g` `G`
`[` `]` dígitos, Enter, Esc, Tab, espacio, Ctrl-c, Ctrl-s). Dentro de
Calendar, History, Sources, Settings y el editor, sus teclas propias tienen
prioridad. Editable en **Settings › Shortcuts** (vacío = valor por defecto).

## Imágenes

Con `images = "auto"` SENTRI pregunta a la terminal al abrir la TUI qué
protocolo gráfico entiende y el tamaño de cada celda en píxeles:

| Protocolo | Terminales | Calidad |
|---|---|---|
| Kitty | kitty, Ghostty | píxeles reales |
| Sixel | foot, Windows Terminal, xterm (`-ti vt340`) | píxeles reales |
| iTerm2 | iTerm2, WezTerm y Konsole (`ratatui-image` prefiere este protocolo en las dos últimas) | píxeles reales |
| Medios bloques | cualquier terminal truecolor o de 256 colores, SSH, consola | 2 píxeles por celda |

La tabla resume lo que cada terminal declara soportar; kitty no tiene Sixel y
Alacritty no tiene ninguno de los dos. Lo que se probó con SENTRI en
terminales reales está en el [README](../README.md#terminal-images).

Si la terminal no responde o no anuncia ninguno, se usan medios bloques (`▀`).
La consulta espera como máximo 0,8 s; después, SENTRI descarta las respuestas
tardías para que nunca se confundan con teclas.

**tmux.** Los gráficos solo llegan a la terminal exterior con
`set -g allow-passthrough on` (también se respeta si está en la ventana o el
panel). Sin él, SENTRI no pregunta y usa medios bloques. SENTRI nunca cambia
esa opción por ti. Con passthrough, `auto` usa Kitty (sus imágenes usan
marcadores Unicode que tmux mueve con el texto), pero **no Sixel ni iTerm2**:
tmux no sabe dónde quedan esas imágenes y aparecen en el lugar equivocado
(comprobado en foot + tmux 3.8). Para usarlas igualmente, fuérzalas con
`images = "sixel"` o `"iterm2"`.

`kitty`, `sixel` o `iterm2` fuerzan un protocolo aunque no se anuncie.
`halfblock` y `ascii` dibujan siempre con caracteres. Cambiar a un protocolo
desde Settings requiere reiniciar la TUI si se abrió con `halfblock`, `ascii` u
`off`.

### Diagnóstico

`sentri terminal` explica, en lenguaje normal, qué terminal se detectó (por
el proceso de la terminal y, si no se encuentra, por sus variables de
entorno), si hay tmux y su `allow-passthrough`, qué protocolo anunció la
terminal, con qué se dibuja ahora y, sin gráficos, por qué y cuál es el
respaldo. Settings muestra el resumen en su cabecera.

```text
Images in this terminal
  Terminal      Alacritty · TERM=xterm-256color
  tmux          no
  Configured    images = "auto"
  Detected      none
  Drawing with  half blocks
  Why           the terminal did not announce a graphics protocol; Alacritty
                supports neither the Kitty graphics protocol nor Sixel
  Fallback      half blocks (▀): two colored pixels per cell
```

Si `images` es `halfblock` o `ascii` (los archivos de configuración antiguos
traían `halfblock`) y la terminal es kitty o foot, SENTRI avisa al abrir, en
Settings y en `sentri terminal` de que puede mostrar imágenes reales con
`images = "auto"`.

Qué se probó en terminales reales y qué falta: ver la tabla de
[README.md](../README.md#terminal-images).

De cada imagen se descarga la mejor variante conocida (el original de
WordPress en vez del recorte `-500x500`, `highres_` de Meetup, el avatar de
GitHub a 460 px) y, si no existe, la URL publicada. Los bytes originales se
guardan en `cache_dir` una semana; cada tamaño que se dibuja se remuestrea una
sola vez desde ese original con un filtro Lanczos. Las transparencias se
mezclan con el fondo Gruvbox. Formatos: PNG, JPEG, WebP y GIF (SVG no).

`z` en un elemento con imagen abre el **visor**: la imagen ocupa toda la
pantalla y `Esc` vuelve exactamente a donde estabas. El pie indica la
resolución real de la imagen y cómo se dibuja; sin protocolo gráfico lo dice
(“half-block preview”), en vez de presentar una ampliación que no lo es.

## Modo ASCII

`[ui] ascii_icons = true` sustituye bordes, iconos, barras y marcas por ASCII
en todas las pantallas; el texto de las oportunidades no se modifica. Para una
terminal totalmente ASCII, combínalo con `images = "off"` o `"ascii"`.
