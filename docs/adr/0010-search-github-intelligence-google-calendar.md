# ADR-0010: Búsqueda, GitHub Intelligence y Google Calendar

- Estado: aceptada (fases 1–3 hechas, la 3 detallada en [ADR-0011](0011-open-source-and-contributions.md); fase 4 pendiente)
- Fecha: 2026-12-11

## Contexto (auditoría)

Lo que ya existe y se reutiliza:

| Área | Estado actual | Se amplía en |
|---|---|---|
| Búsqueda | `/` en cualquier sección; se aplica al pulsar Enter. `LIKE '%palabra%'` sobre título, resumen, ubicación y etiquetas: recorre la tabla entera en cada consulta. | Fase 1 |
| Filtros | `FeedQuery`: categorías, fuentes (tipo), modalidades, ciudad, países, regiones, precio, certificado, viaje, próximos/pasados, abiertos a mi país. Teclas rápidas que ciclan un valor. | Fase 1 |
| Orden | Relevancia (Rust), más recientes y deadline (SQL). | Fase 1 |
| Scoring | `sentri_core::scoring`: reglas con motivos (`Reason`), afinidad aprendida, intereses del onboarding y un interés sintético con los lenguajes y topics de GitHub. | Fase 2 |
| GitHub | Perfil público y señales (lenguajes/topics de 30 repos) cacheadas 24 h en ficheros; conector de búsqueda (`kind = "github"`) para repos e issues; token opcional por variable de entorno. | Fases 2–3 |
| Calendario | Calendario local completo (`calendar_entries`, vistas mes/semana/día/agenda, `a` agenda una oportunidad, tipos evento/deadline/curso). `google_event_id` reservado; `sentri calendar-doctor` revisa el cliente OAuth pero no conecta. | Fase 4 |
| Estados | `interactions` (like, guardado, descartado, interesante, postulado, inscrito, completado, visto). | Fase 1 (filtro) |
| Rendimiento | Cargas coalescidas, resultados obsoletos descartados, puntuación en streaming con un montículo de 500. | Todas |

## Decisiones

### Navegación

No se añaden secciones por cada idea. El sidebar actual ya cubre *Discover*,
*Saved* y *Calendar*.

- **Search** no es una sección: es una capa (`/`) disponible en todas, con un
  panel de filtros contextual (`f`) que aparece solo cuando se abre.
- **Calendar** sigue siendo una sola sección; Google es un origen más de sus
  entradas (marcado `G`), no un calendario paralelo.
- **GitHub** será **una** entrada nueva del sidebar con tres pestañas: *My
  Projects*, *Open Source* (starred) y *Contributions*. La vista *Open Source*
  existente (oportunidades recolectadas) se mantiene.

### Fase 1 — Search & Filters

- Índice **SQLite FTS5** (`opportunity_search`, migración 0008) con título,
  resumen, organización, lugar, categoría, etiquetas y fuente; tokenizador
  `unicode61 remove_diacritics 2` (Perú = peru) con `+` y `#` como parte de las
  palabras (C++, C#). Los *triggers* reindexan cualquier cambio de columna
  (recolección, edición manual, reclasificación) solo si cambió algo
  indexado; el repositorio indexa una vez cada ítem nuevo y los cambios de
  etiquetas (un trigger por etiqueta costaba demasiado al insertar). La
  migración rellena el índice una vez para bases existentes.
- Sintaxis: palabras con prefijo (`rus` encuentra Rust), frases y calificadores
  `title:`, `org:`, `place:`, `tag:`, `source:`, `category:`. El texto se
  convierte en una expresión MATCH con todos los valores entre comillas: el
  usuario no puede inyectar operadores FTS.
- Filtros nuevos en `FeedQuery`: estado (nuevo, guardado, favorito,
  descartado, postulado, agendado), rango de fechas (hoy, semana, mes,
  próximamente, personalizado) y fuente por nombre de conector.
- Órdenes nuevos: fecha próxima, coincidencia con intereses y ubicación,
  calculados con las mismas reglas del scorer (`Prepared`), sin duplicarlas.
  La popularidad no se ofrece: ninguna fuente de oportunidades la publica de
  forma fiable.
- TUI: búsqueda en vivo con *debounce*, contador de resultados, una línea
  discreta con los filtros activos, panel contextual, limpiar todo y la
  selección conservada por identificador al recargar.

### Fase 2 — GitHub Intelligence (My Projects)

**Auditoría previa (2026-12-12).** Lo que ya existía:

- `sentri_app::profile`: `GET /users/{u}` (perfil y avatar) y
  `GET /users/{u}/repos?type=owner&sort=pushed&per_page=30` para
  `GitHubSignals` (lenguajes y topics de 30 repos, sin forks), ambos cacheados
  24 h en ficheros JSON. Las señales generan un interés sintético para el
  ranking de Open Source.
- `sentri_sources::github`: conector de búsqueda (repos e issues) que convierte
  resultados en oportunidades; token opcional por `token_env`.
- `SafeClient`: validadores `ETag`/`Last-Modified` y `304`, pero sin cabeceras
  de cuota ni distinción de rate limit (un 403 era un error más).
- `source_state`: salud y *back-off* exponencial por fuente.
- No había almacén seguro de secretos: el único mecanismo es `token_env` (el
  token vive en el entorno, nunca en ficheros ni en SQLite).

**Documentación de la API verificada** (docs.github.com): 60 peticiones/h sin
token y 5000/h con token; un `304` solo no consume cuota si la petición lleva
`Authorization`; rate limit = 403/429 con `x-ratelimit-remaining: 0` (esperar a
`x-ratelimit-reset`) o con `retry-after`; peticiones **en serie**, no
concurrentes; `/users/{u}/repos` devuelve solo repos públicos e incluye
`topics`; `/repos/{r}/languages` da bytes por lenguaje;
`/stats/participation` da 52 semanas de commits (`all`/`owner`, sin merges) y
puede responder `202` mientras GitHub lo calcula; `/git/trees/{rama}?recursive=1`
acepta el nombre de la rama y se trunca a 100 000 entradas.

**Decisiones:**

- Una sola entrada **GitHub** en el sidebar con pestañas *Repos*, *Stack* e
  *Insights* (My Projects) y *Open Source* / *Contributions* reservadas para la
  fase 3. La búsqueda global sigue en todas partes: en GitHub, `/` filtra los
  repos y `Tab` dentro de la barra lleva el texto a la búsqueda global.
- Capas: `sentri_core::github` (modelo, detector de tecnologías, actividad,
  perfil y recomendaciones; puro y testeable), `sentri_sources::github_api`
  (cliente REST de solo lectura sobre `SafeClient`), `sentri_storage::github`
  (migración 0009) y `sentri_app::github` (sincronización).
- Persistencia en SQLite: `github_repos` (metadatos y análisis por repo),
  `github_repo_snapshots` (stars/forks/issues por día, para hablar de
  crecimiento solo cuando hay historial), `github_sync` (última sincronización,
  cuota, último error y *back-off*) y `github_http_cache` (ETag y
  Last-Modified por URL). La caché de ficheros del perfil y el
  avatar se mantiene; las señales de ranking se calculan desde la tabla cuando
  existe, así no se descarga dos veces la lista de repos.
- Sincronización incremental: el listado se pide con ETag; el análisis
  profundo (árbol, lenguajes, releases, PRs abiertos, participación) solo para
  repos cuyo `pushed_at` cambió o cuyo análisis tiene más de 7 días, en serie y
  con un presupuesto que deja margen en la cuota. Los manifiestos se leen de
  `raw.githubusercontent.com` (no consumen cuota de la API). Lo que no cabe en
  la cuota queda «pendiente» para la siguiente sincronización.
- Automática: al arrancar, como mucho una vez al día, solo el listado (como
  hacían las señales). Al abrir GitHub, sincronización completa si la última
  tiene más de 6 h. Manual con `r`. Nunca durante el render ni bloqueando la
  interfaz; sin red se muestran los últimos datos con su fecha.
- Detección: *detectada* = evidencia directa (manifiesto, dependencia
  declarada, fichero característico, imagen de un servicio de compose, bytes de
  lenguaje ≥ 1 %); *inferida* = señal indirecta (topic, driver de base de
  datos). Una tecnología detectada describe un repo, no una
  habilidad del usuario.
- Estados con criterios fijos: archivado (flag de GitHub), activo (push ≤ 30
  días), ocasional (31–180), sin actividad reciente (> 180). Nunca «terminado»
  ni «abandonado», ni porcentajes de progreso.
- Recomendaciones por reglas, cada una con qué, por qué, evidencia y acción.
  Dependencias desactualizadas **no** se recomiendan: verificarlo exige
  consultar registros externos (crates.io, npm), fuera del alcance.
- Repos privados: solo con `include_private = true` **y** un token en
  `token_env` (fine-grained, «Metadata: read» y «Contents: read»). Sin eso solo
  se consulta lo público. Ninguna escritura en GitHub.

**Implementado (2026-12-12).** Como se decidió, más:

- Presupuesto de cuota: 5 peticiones por análisis más una reserva de 10 que
  nunca se gasta; con 60/h sin token, unos 9 repos por hora.
- Un rate limit detiene también la sincronización manual hasta la hora de
  GitHub; otros errores usan el *back-off* de las fuentes.
- Los repos que desaparecen del listado se marcan, no se borran, y solo tras
  un listado completo sin páginas 304.
- Fotos diarias 400 días; la lectura carga solo la ventana de crecimiento (30
  días): abrir la sección con 300 repos tarda ~32 ms ([performance.md](../performance.md)).
- CLI `sentri github sync|repos|stack|insights`. Detalle de uso en
  [github.md](../github.md).

### Fase 3 — Open Source (starred) y contribuciones

- `GET /users/{u}/starred` (público). Por repo: release más reciente,
  `good first issue` / `help wanted` sin asignar (Search API, una consulta por
  lote de repos), actividad por `pushed_at`. Estados derivados de fechas
  reales (activo, poca actividad, archivado); nunca un «progreso».
- Peticiones condicionales con ETag (un 304 autenticado no consume cuota), frecuencia
  configurable, concurrencia limitada, respeto de `X-RateLimit-*` y
  `Retry-After`. Solo lectura: ningún permiso de escritura, ningún POST.
- Token opcional: *fine-grained* sin permisos (acceso de solo lectura a repos
  públicos), guardado en el almacén de secretos, o el `token_env` actual.

### Fase 4 — Google Calendar

- OAuth 2.0 para apps instaladas: navegador del sistema, *loopback*
  `127.0.0.1` con puerto aleatorio, PKCE (S256) y `state`. Ámbitos mínimos:
  `calendar.calendarlist.readonly` y `calendar.events` (crear/editar los
  eventos propios); nunca `calendar` completo.
- Tokens en el Secret Service (Linux) mediante el crate `keyring`; nunca en
  SQLite ni en `config.toml`. Sin almacén seguro, SENTRI no guarda el refresh
  token: pide autorizar en cada sesión (documentado).
- Sincronización incremental con `syncToken`; los eventos remotos se guardan
  en `calendar_entries` con su `google_event_id` y un origen. Editar o
  cancelar en Google exige confirmación; cambios locales pendientes no se
  sobrescriben (marca `dirty`).
- «Add to Google Calendar» desde Details reutiliza `schedulable_dates`:
  diferencia evento con hora, evento de día completo y fecha límite; si falta
  fecha u hora, la pide.

## Consecuencias

- Una dependencia nueva solo cuando la fase la necesita (`keyring` en la 4;
  posiblemente `sha2`/`base64` ya presentes para PKCE).
- Todo lo de red sigue en tareas de fondo; el render solo lee estado.
- Las nuevas tablas llegan en migraciones nuevas; ninguna modifica datos
  existentes.
