# ADR-0010: Búsqueda, GitHub Intelligence y Google Calendar

- Estado: aceptada (fase 1 hecha; fases 2–4 pendientes)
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

### Fase 2 — GitHub Intelligence (My Projects y matching)

- El cliente HTTP existente (`SafeClient`) se reutiliza y la caché de GitHub pasa a SQLite
  (`github_repos`, `github_cache` con ETag por URL), sin borrar la caché de
  ficheros actual hasta migrarla.
- Análisis local y determinista: lenguajes (bytes por repo), topics y
  tecnologías detectadas por manifiestos (`Cargo.toml`, `package.json`,
  `Dockerfile`…). Una tecnología vista en un solo repo es *detectada*; en
  varios repos con actividad, *recurrente*. Solo las recurrentes pesan en el
  scoring, con motivos legibles (`Rust + Open Source + Remote`).
- Repos archivados, forks y los que el usuario excluya no cuentan.

### Fase 3 — Open Source (starred) y contribuciones

- `GET /users/{u}/starred` (público). Por repo: release más reciente,
  `good first issue` / `help wanted` sin asignar (Search API, una consulta por
  lote de repos), actividad por `pushed_at`. Estados derivados de fechas
  reales (activo, poca actividad, archivado); nunca un «progreso».
- Peticiones condicionales con ETag (un 304 no consume cuota), frecuencia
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
