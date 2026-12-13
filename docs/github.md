# GitHub › My Projects

La sección **GitHub** de la TUI (y `sentri github …` en la CLI) muestra tus
repositorios, las tecnologías que se detectan en ellos, tu perfil técnico y
recomendaciones con su evidencia. Todo es **de solo lectura**: SENTRI nunca
crea, modifica, comenta ni publica nada en GitHub; los enlaces abren el
repositorio original.

Subsecciones: **My Projects** (Repos · Stack · Insights) está implementada;
**Open Source** y **Contributions** están preparadas en la navegación y llegan
en la fase siguiente. La búsqueda global (`/`) sigue funcionando desde
cualquier pantalla; dentro de la sección, `/` filtra tus repositorios y `Tab`
lleva el texto a la búsqueda global.

Decisiones y alternativas descartadas: [ADR-0010](adr/0010-search-github-intelligence-google-calendar.md).

## Configuración

```toml
[github]
username = "tu-usuario"
# token_env = "SENTRI_GITHUB_TOKEN"   # nombre de la variable, nunca el token
# include_private = false
# auto_sync = true
```

| Clave | Efecto |
|---|---|
| `username` | Sin él no se pide nada a GitHub. |
| `token_env` | Nombre de una variable de entorno con un token de **solo lectura**. Sube la cuota de 60 a 5000 peticiones/hora. El valor del token no se guarda en `config.toml`, ni en SQLite, ni en los logs, ni se muestra; la TUI solo dice si la variable existe. Si pegas un token en esta clave por error, `sentri config check` lo rechaza sin repetirlo. |
| `include_private` | Lista también tus repositorios privados. Exige `token_env`; sin token encontrado se listan solo los públicos y la cabecera lo avisa. |
| `auto_sync` | Sincroniza al abrir la sección si los datos tienen más de 6 h (una vez por sesión). |

**Token recomendado:** *fine-grained*, limitado a tu cuenta, con permisos de
repositorio **Metadata: read** y **Contents: read** (Contents solo hace falta
para privados). No hace falta ningún permiso de escritura. Ejemplo:

```sh
export SENTRI_GITHUB_TOKEN=github_pat_…   # en tu shell o gestor de secretos
```

Sin token todo funciona con datos públicos; la sincronización completa de
muchos repositorios simplemente se reparte en varias horas por la cuota.

## Qué se pide a GitHub y cuándo

Nada se pide al dibujar: la TUI lee SQLite y las sincronizaciones corren en
segundo plano. El arranque no depende de GitHub.

| Cuándo | Qué |
|---|---|
| Al arrancar, como mucho cada 24 h | Solo el listado (para las señales de ranking del feed). |
| Al abrir la sección, si `auto_sync` y > 6 h | Sincronización completa. |
| `r` en la sección, `sentri github sync` | Sincronización completa (`--list-only` solo el listado). |

Una sincronización:

1. **Lista** `GET /users/{u}/repos` (públicos) o `GET /user/repos` con
   `affiliation=owner` (con privados), 100 por página, con `If-None-Match`.
   Un 304 confirma que nada cambió; con token no gasta cuota. Se descartan
   repositorios de otros dueños.
2. **Analiza** solo lo que cambió: un repositorio se vuelve a analizar si su
   `pushed_at` cambió, si el análisis tiene más de 7 días o si GitHub aún
   calculaba sus estadísticas (reintento tras 1 h). Cada análisis hace 5
   peticiones a la API (árbol de ficheros, lenguajes, releases, pull requests
   abiertos, participación semanal) y descarga hasta 8 manifiestos desde
   `raw.githubusercontent.com` (no consume cuota de la API; 512 KB máximo
   cada uno).
3. **Respeta la cuota:** las peticiones son en serie (GitHub desaconseja
   concurrencia). Antes de cada análisis se comprueba que queden al menos 5
   peticiones más una **reserva de 10** para el resto de SENTRI y tus
   herramientas; si no, se detiene y lo pendiente sigue en la siguiente.
4. **Límite de tasa:** un 403/429 con `x-ratelimit-remaining: 0` o
   `retry-after` detiene la sincronización hasta la hora que indica GitHub,
   incluso para `r`. Otros errores aplican el *backoff* exponencial de las
   fuentes. El último error y la próxima hora de reintento se ven en la
   cabecera de la sección.

Un repositorio que deja de aparecer en el listado no se borra: queda marcado
«not listed anymore» con la fecha. Solo se marca tras un listado completo y
fresco (sin páginas 304).

## Estados de actividad

Criterios fijos, visibles en el detalle de cada repositorio:

| Estado | Criterio |
|---|---|
| active | último push en los últimos 30 días |
| occasional | último push hace 31–180 días |
| no recent activity | sin push desde hace más de 180 días |
| archived | archivado en GitHub |

Además: **new** si se creó hace 90 días o menos. SENTRI no dice que un
proyecto esté «terminado» ni «abandonado», ni muestra porcentajes de avance.

**Commits:** la serie semanal de GitHub (`/stats/participation`, todos los
autores, sin merges), últimas 26 semanas y total de 12. Si GitHub aún la
calcula, se indica «not available yet».

**Crecimiento:** cada sincronización guarda una foto diaria de estrellas,
forks e issues (400 días). El crecimiento compara con la foto más antigua de
los últimos 30 días y solo se muestra con al menos 7 días de historia; antes
dice «not enough history yet». Nunca se estima.

## Detección de tecnologías

Cada tecnología lleva su **evidencia** y una de dos confianzas:

- **Detected** (evidencia directa): un manifiesto (`Cargo.toml`,
  `package.json`, `pyproject.toml`, `go.mod`, `composer.json`, `Gemfile`,
  `requirements.txt`), una dependencia declarada en él, un fichero
  característico (`Dockerfile`, `.github/workflows/*.yml`, `vite.config.ts`,
  `prisma/schema.prisma`…), la imagen de un servicio de `docker-compose`, o
  bytes de un lenguaje (≥ 1 % del repositorio, según la API de lenguajes).
- **Inferred** (señal indirecta): un *topic* del repositorio o un *driver* de
  base de datos (`psycopg` sugiere PostgreSQL, pero no prueba que el proyecto
  lo use).

El árbol se recorre hasta 4 niveles, ignorando `node_modules`, `vendor`,
`target`, `dist` y similares. Si GitHub trunca el árbol, se avisa. La
detección es una tabla de reglas en `sentri-core::github::tech` (catálogo,
reglas de ficheros, de dependencias por ecosistema y de imágenes): añadir una
tecnología es añadir filas, con su test.

Una tecnología detectada **no es una habilidad**: la sección lo dice y nunca
la añade a tus intereses sin que tú lo hagas.

## Perfil técnico (Stack)

Solo repositorios propios (sin forks) analizados:

- **Lenguajes:** porcentaje = bytes de ese lenguaje ÷ bytes de todos los
  lenguajes, sumados en los repositorios analizados (lo que cuenta la API de
  lenguajes de GitHub). Aparte, en cuántos repositorios es el principal.
- **Recurrentes:** detectadas en 2 o más repositorios.
- **Nuevas:** todos los repositorios que la usan se crearon en los últimos
  180 días y tienes repositorios más antiguos.
- **En desuso:** ningún repositorio que la usa tuvo push en 365 días, mientras
  otros sí.

Los números son **repositorios, no experiencia**.

## Recomendaciones (Insights)

Reglas deterministas; cada recomendación dice qué, por qué, con qué datos y
qué hacer. Como mucho 3 por regla y 12 en total.

| Regla | Se activa cuando |
|---|---|
| pull requests | hay pull requests abiertos en un repositorio propio |
| release | ya publicó releases, la última tiene más de 90 días y hubo 10+ commits en 12 semanas |
| learning | cursos y eventos, o ítems open source y hackathons, ya guardados en SENTRI mencionan una tecnología recurrente o nueva (búsqueda local, sin red) |
| recurrent | una tecnología recurrente no está entre tus intereses |
| new technology | apareció una tecnología nueva |
| integration | un repositorio frontend y uno backend, ambos con push en 180 días, comparten raíz de nombre o *topic* |
| license | un repositorio público, no archivado, con estrellas o forks no tiene licencia |
| review | sin push desde hace más de 180 días pero con issues abiertos o estrellas |

Los forks y los repositorios que ya no aparecen en el listado no cuentan.
`Enter` sobre una recomendación abre la búsqueda en Discover (p. ej.
`tech:"Rust"` en cursos y eventos) o el repositorio en GitHub. No se
recomiendan actualizaciones de dependencias: requeriría consultar registros
externos y versiones reales, fuera de alcance.

## TUI

| Tecla | Acción |
|---|---|
| `t` / `T` | Pestaña siguiente / anterior |
| `j` `k`, `g` `G`, `PgUp` `PgDn` | Moverse |
| `J` / `K` | Desplazar el detalle |
| `/` | Filtrar repositorios (`Enter` mantiene, `Esc` limpia, `Tab` → búsqueda global) |
| `f` | Ciclar estado: active, occasional, no recent activity, archived |
| `S` | Ordenar: actividad, push, estrellas, actualización, creación, nombre |
| `r` | Sincronizar |
| `o` | Abrir el repositorio en GitHub |
| `Enter` | En Insights: seguir la recomendación |
| `Esc` | Quitar filtros |

El filtro usa la sintaxis de la búsqueda global: palabras (prefijo),
`"frase exacta"`, `tech:docker`, `lang:rust`, `tag:cli`, `title:`, `desc:`, y
`is:active|occasional|inactive|archived|fork|private|new|pending`.

## CLI

```sh
sentri github sync [--list-only]
sentri github repos [--sort activity|pushed|stars|updated|created|name] [consulta…]
sentri github stack
sentri github insights
```

Solo `sync` usa la red.

## Datos guardados

Migración 0009 ([database.md](database.md)): `github_repos` (repositorio y
análisis en JSON), `github_repo_snapshots` (fotos diarias),
`github_sync` (estado, cuota, errores, *backoff*) y `github_http_cache`
(ETag / Last-Modified por URL). Ningún token. Borrar estas tablas solo obliga
a sincronizar de nuevo.
