# Base de datos

SQLite embebido, un único fichero (`~/.local/share/sentri/sentri.db` por
defecto) en modo WAL.

## Migraciones

- Ficheros versionados en `crates/sentri-storage/migrations/NNNN_descripcion.sql`.
- Se embeben en el binario (`sqlx::migrate!`) y se aplican al abrir la base.
- SQLx guarda un checksum de cada migración aplicada: **nunca** se edita una
  migración publicada; los cambios van en una nueva.
- Cada migración queda verificada por los tests de `sentri-storage`, que crean
  bases nuevas desde cero.
- Las migraciones solo avanzan: una base migrada por una versión nueva no la
  abre un binario anterior («migration N was previously applied but is
  missing»). Para volver atrás hace falta la copia de seguridad previa.
- 0006 y 0007 solo añaden índices (deduplicación por `starts_at` y por
  `(source_name, external_id)`, y orden de Noticias por fecha de
  publicación); ver [performance.md](performance.md).
- 0008 crea el índice de búsqueda `opportunity_search` (FTS5) y lo rellena
  una vez con lo que ya hay; no modifica datos.
- 0009 crea las tablas de GitHub › My Projects; no toca las existentes.
- 0010 crea las tablas de Open Source y Contributions; no toca las
  existentes (un test migra una base en versión 9 con datos y comprueba que
  se conservan).

## Modelo

| Tabla | Contenido |
|---|---|
| `opportunities` | Oportunidad normalizada. `fingerprint` (SHA-256 de la URL canónica) es único. |
| `opportunity_tags` | Etiquetas normalizadas (N:M simple). |
| `opportunity_sightings` | Cada fuente donde se vio la oportunidad, con su `external_id` y URL original. |
| `interactions` | Estado actual: like, guardado, descartado, interesante, postulado, inscrito, completado. |
| `interaction_events` | Historial append-only de acciones. |
| `collection_runs` | Ejecuciones de cada conector: estado, contadores, error. |
| `sources` | Registro de fuentes configuradas. |
| `opportunity_search` | Índice FTS5 sin contenido (solo tokens) de título, descripción, organización, lugar, categoría, etiquetas y fuente; `rowid` = id de la oportunidad. Lo mantienen triggers (cambios de columnas, borrados) y el repositorio (ítems nuevos y etiquetas). |

Tablas que llegarán con sus fases (en migraciones nuevas): `calendar_links`
(ID de evento de Google por oportunidad y tipo de fecha), `applications`
(postulaciones con estado), `learning_items` (progreso de cursos),
`profile_documents` (metadatos del CV, nunca el contenido en claro en logs).

### GitHub (0009)

| Tabla | Contenido |
|---|---|
| `github_repos` | Un repositorio por fila (`id` de GitHub), con su cuenta, el objeto saneado en JSON, `pushed_at`, el último análisis en JSON y `missing_since` si dejó de aparecer en el listado (nunca se borra solo). |
| `github_repo_snapshots` | Estrellas, forks e issues por repo y día; una fila por día (se reemplaza), 400 días. |
| `github_sync` | Por cuenta: última sincronización y análisis, cuota vista, último error y *back-off*. |
| `github_http_cache` | ETag y Last-Modified por URL de la API. |

### GitHub Open Source y Contributions (0010)

| Tabla | Contenido |
|---|---|
| `github_oss_repos` | Repositorios de otros (con estrella, seguidos o vistos en la búsqueda de issues): objeto saneado en JSON, `pushed_at` y la última actividad (releases, commits, issues/PRs recientes) en JSON. |
| `github_stars` | Qué repos tiene una cuenta con estrella, `starred_at` y `missing_since` si se quitó la estrella (no se borra). |
| `github_tracking` | Tus decisiones por repo: `following` / `ignored` y nota. Una fila sin estado ni nota se elimina. |
| `github_issues` | Caché de issues encontrados: issue saneado en JSON, lenguaje de la búsqueda, primera y última vez visto. Los no marcados se borran a los 30 días sin verse. |
| `github_issue_marks` | Tus decisiones por issue: `saved` / `dismissed` y nota. Nunca se borran por una sincronización. |
| `github_sync_resources` | Por cuenta y recurso (`stars`, `activity`, `issues`): última sincronización, error, *back-off* y la cuota propia del recurso (búsqueda). La cuota *core* sigue en `github_sync`. |

Ninguna guarda tokens. Detalle en [github.md](github.md).

## Deduplicación

1. Por `fingerprint` de la URL canónica (sin `utm_*`, `fbclid`, `www.`,
   fragmento, barra final; query ordenada).
2. Por `(source_name, external_id)` vía `opportunity_sightings`, para ítems
   cuyo enlace cambia dentro de la misma fuente.

Al fusionar, solo se completan campos desconocidos: un dato conocido (o una
corrección manual) nunca se sobrescribe con el de otra fuente.

## Fechas

Enteros con segundos Unix UTC: comparaciones y ordenación exactas.

## Backups

```sh
sentri backup ~/backups/sentri-$(date +%F).db
```

Usa `VACUUM INTO`, que produce una copia consistente aunque el daemon esté
escribiendo. El fichero de destino se crea con permisos `0600` y nunca se
sobrescribe. Para el VPS se recomienda un timer de systemd diario y cifrar la
copia si sale de la máquina (p. ej. `age`).

## Permisos

El directorio de datos se crea con `0700` y la base (incluidos `-wal`/`-shm`)
con `0600` desde el primer momento, porque contiene datos personales.
