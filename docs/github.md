# GitHub

La sección **GitHub** de la TUI (y `sentri github …` en la CLI) tiene seis
pestañas:

- **My Projects** — *Repos · Stack · Insights*: tus repositorios, las
  tecnologías detectadas, tu perfil técnico (lo que el feed usa para
  recomendarte oportunidades, ver [Matching](#matching-de-oportunidades)) y
  recomendaciones con evidencia.
- **Explore**: proyectos por descubrir — para ti, los que más estrellas
  ganaron esta semana o este mes, y los parecidos a tus repositorios
  ([más abajo](#explore)).
- **Open Source**: los proyectos que marcas con estrella o sigues en SENTRI,
  su actividad, sus releases y sugerencias ([más abajo](#open-source)).
- **Contributions**: issues abiertos a contribuciones (*good first issue*,
  *help wanted*) puntuados contra tu perfil ([más abajo](#contributions)).

Todo es **de solo lectura**: SENTRI nunca crea, modifica, comenta, asigna,
cierra ni publica nada en GitHub, y **nunca toca tus estrellas**; seguir,
ignorar, guardar y las notas viven solo en tu base de datos. Los enlaces
abren GitHub. La búsqueda global (`/`) sigue funcionando desde cualquier
pantalla; dentro de cada pestaña, `/` filtra su lista.

Decisiones y alternativas descartadas:
[ADR-0010](adr/0010-search-github-intelligence-google-calendar.md) (fase 2) y
[ADR-0011](adr/0011-open-source-and-contributions.md) (fase 3) y
[ADR-0013](adr/0013-github-opportunity-matching.md) (perfil y matching).

## Configuración

```toml
[github]
username = "tu-usuario"
# token_env = "SENTRI_GITHUB_TOKEN"   # opcional: nombre de la variable, nunca el token
# include_private = false
# auto_sync = true
```

| Clave | Efecto |
|---|---|
| `username` | Sin él no se pide nada a GitHub. |
| `token_env` | Alternativa al llavero: nombre de una variable de entorno con el token. Si la variable existe y no está vacía, **tiene prioridad** sobre el llavero. Si pegas un token en esta clave por error, `sentri config check` lo rechaza sin repetirlo. |
| `include_private` | Lista también tus repositorios privados. Necesita un token (llavero o variable); sin token encontrado se listan solo los públicos y la cabecera lo avisa. |
| `auto_sync` | Sincroniza al abrir la sección si los datos tienen más de 6 h (una vez por sesión). |
| `auto_sync_hours` | Horas de ese intervalo (6 por defecto, 1–168). Open Source y Contributions lo usan solo si es mayor que su mínimo. |

### Token (opcional)

Sin token todo funciona con datos públicos: 60 peticiones/hora y 10
búsquedas/minuto. Con token: 5000/hora y 30 búsquedas/minuto.

**Dónde se guarda.** En el almacén de secretos del sistema:

- Linux: Secret Service (GNOME Keyring, KWallet), mediante el crate
  `secret-service` sobre D-Bus, en una entrada
  `application=sentri, service=github-token, account=<usuario>`.
- macOS: el llavero de inicio de sesión (Keychain), servicio
  `sentri:github-token`.
- Windows: el Administrador de credenciales, credencial genérica
  `sentri:github-token`, solo en este equipo.
- Android (Termux) no tiene almacén: usa `token_env`.

```sh
sentri github auth set        # pide el token sin eco (o lo lee de stdin)
sentri github auth status     # de dónde sale el token; nunca lo muestra
sentri github auth status --check   # pregunta a GitHub de quién es y la cuota (no gasta cuota)
sentri github auth remove
```

`set` lee el token del terminal sin mostrar nada (ni asteriscos) o una línea
de la entrada estándar (`pass github | sentri github auth set`); **nunca** como
argumento, para que no aparezca en `ps` ni en el historial. Antes de guardarlo
lo verifica con `GET /rate_limit` y `GET /user` (`--no-verify` lo omite).

**Prioridad:** 1) la variable nombrada en `token_env`, si existe y no está
vacía; 2) el llavero. Si el llavero no está disponible (sin sesión gráfica,
sin D-Bus) o está bloqueado, SENTRI sigue sin token y lo dice; **no hay
respaldo en texto plano**. Las sincronizaciones en segundo plano nunca abren
un diálogo de desbloqueo.

El token nunca se escribe en `config.toml`, SQLite, logs, mensajes de error,
representaciones `Debug` ni ficheros temporales.

**Permisos mínimos:** un token *fine-grained* limitado a tu cuenta con
**Public repositories (read-only)** basta para todo menos tus privados. Las
estrellas se leen con `GET /users/{usuario}/starred` (público), así que no
hace falta ningún permiso de estrellas. Solo si activas `include_private`:
**Metadata: read** y **Contents: read** sobre tus repositorios. Ningún permiso
de escritura.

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
- **Inferred** (señal indirecta): un *topic* del repositorio, un *driver* de
  base de datos (`psycopg` sugiere PostgreSQL, pero no prueba que el proyecto
  lo use) o el **nombre en la descripción** del repositorio («API en Rust con
  PostgreSQL»). En la descripción solo cuentan palabras completas, y los
  nombres ambiguos en prosa (`go`, `c`, `r`, `next`, `express`, `rails`,
  `swift`, `node`…) se ignoran: ahí solo cuentan por fichero, dependencia o
  lenguaje.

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

### Niveles (lo que usa el matching)

Además, cada tecnología recibe un **nivel** según en cuántos repositorios
aparece y cómo (`sentri_core::github::matching`):

| Nivel | Regla |
|---|---|
| predominant | un lenguaje con al menos el 25 % de tu código, o una tecnología detectada en 3+ repositorios que sean al menos el 40 % de los analizados |
| recurrent | detectada en 2+ repositorios (un lenguaje: presente en 2+) |
| in one project | detectada en un solo repositorio: usarla una vez no es dominarla |
| mentioned | solo una señal indirecta (*topic*, descripción, *driver*) |
| topic | un *topic* que no es una tecnología conocida, en 2+ repositorios (los genéricos como `api`, `cli` o `hacktoberfest` no cuentan) |

Aparte, una tecnología está **activa** si alguno de sus repositorios tuvo
push en los últimos 30 días y no está archivado. Un lenguaje cuenta en un
repositorio desde el 1 % de su código o si es el principal.

El perfil se calcula en local con lo ya guardado, se recalcula tras cada
sincronización y al cambiar una exclusión, y se guarda en
`github_match_profile` para que el feed no lo reconstruya en cada consulta.

### Exclusiones

Si un repositorio no te representa (un experimento, un trabajo de clase) o
una tecnología está mal detectada, exclúyelos: `x` en *Repos* o en *Stack*,
o `sentri github exclude repo owner/name` / `exclude tech react`.

- Un repositorio excluido sigue en la lista (marcado *excluded*) pero no
  cuenta para Stack, Insights, el perfil, el matching del feed ni las
  puntuaciones de Open Source y Contributions.
- Una tecnología excluida desaparece de todo eso aunque se siga detectando;
  en *Stack* queda al final, marcada, para incluirla otra vez.
- Las exclusiones se guardan en `github_exclusions` y sobreviven a cualquier
  sincronización.

## Matching de oportunidades

El feed puntúa cada oportunidad con las reglas de siempre
([ADR-0003](adr/0003-rule-based-relevance.md)) más una regla nueva que
cruza **tu perfil** con el texto de la oportunidad (título, resumen,
requisitos, lugar y etiquetas): se buscan los nombres de cada tecnología del
perfil como palabras completas, en local, con la misma búsqueda que los
intereses.

| Nivel | Puntos |
|---|---|
| predominant | 12 |
| recurrent | 8 |
| in one project | 4 |
| topic | 3 |
| mentioned | 2 |
| activa | +2 |

Suman las 3 mejores coincidencias, con un máximo de 24 (pesos `stack_*` en
`[scoring]`, ver [configuration.md](configuration.md#scoring)). El motivo
dice qué coincidió, con qué nivel y en qué repositorios:

```text
+24 Matches your projects: Rust (predominant, active: sentri, api); PostgreSQL (recurrent: sentri, api)
```

Y el detalle muestra un resumen de lo que coincidió contigo:

```text
Match: Rust + PostgreSQL + Open Source + Remote
```

El resumen junta tecnologías del perfil, intereses, *topics* de
`[discovery]`, la categoría de un interés, el lugar (tu ciudad o país) y
«Remote» si el trabajo remoto está abierto para ti. Solo aparece cuando hay
una coincidencia **personal** (perfil, interés o *topic*): estar cerca o ser
remoto no basta.

La prioridad geográfica no cambia: tu ciudad, tu país y tu región suman
como antes, pero **nada se excluye por estar lejos**. Una práctica remota
en Berlín con Rust puede salir primero.

No hay porcentajes de compatibilidad: la puntuación ordena el feed y cada
punto tiene su motivo, pero no mide tu capacidad profesional.

Hasta que tus repositorios se analizan por primera vez, el feed usa lo que
dice tu perfil público (lenguajes y *topics* guardados en caché) como un
interés más; desde entonces, el perfil por niveles lo reemplaza.

### Recommended

La sección **Recommended** (justo después de *Travel* en la barra lateral;
`sentri feed --view recommended`) lista las oportunidades **futuras** con al
menos una coincidencia personal, de más a menos relevante. Tiene las teclas
de siempre: guardar, descartar, abrir la fuente, ver los motivos en el
detalle y recargar. Lo descartado no aparece. Discover sigue mostrando
todo.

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
| `x` | En Repos y Stack: excluir del análisis o incluir de nuevo |
| `Enter` | En Insights: seguir la recomendación |
| `Esc` | Quitar filtros |

El filtro usa la sintaxis de la búsqueda global: palabras (prefijo),
`"frase exacta"`, `tech:docker`, `lang:rust`, `tag:cli`, `title:`, `desc:`, y
`is:active|occasional|inactive|archived|fork|private|new|pending`.

En **Explore** las teclas están [más abajo](#explore). En **Open Source** y
**Contributions** cambian algunas teclas (configurables
como el resto, ver [tui.md](tui.md)):

| Tecla | Open Source | Contributions |
|---|---|---|
| `s` | Seguir / dejar de seguir | Guardar / quitar |
| `d` | Ignorar / restaurar | Descartar / restaurar |
| `E` | Nota del proyecto (`Enter` guarda, vacía borra, `Esc` cancela) | Nota del issue |
| `f` | Preset: all → following → recent releases → inactive or archived → suggestions → ignored | Preset: recommended → saved → dismissed → all open |
| `S` | Orden: actividad, release, estrella, estrellas, nombre | Orden: puntos, actualizado, creado, repositorio |
| `Enter` | Ver sus issues en Contributions (en sugerencias: seguirla) | Abrir en GitHub |
| `r` | Sincronizar estrellas y actividad | Buscar issues |
| `o` | Abrir en GitHub | Abrir en GitHub |
| `X` | Quitar búsqueda y preset | Quitar búsqueda y preset |

Filtros de **Open Source**: `owner:`, `lang:`, `tech:`, `tag:`, palabras e
`is:following|ignored|starred|released|pending|noted` o una clase
(`very-active`, `active`, `occasional`, `inactive`, `archived`).
Filtros de **Contributions**: `owner:`, `repo:`, `label:`, `lang:`, `tech:`,
`title:`, `updated:7d`, `created:30d` e
`is:unassigned|gfi|help-wanted|saved|dismissed|noted|match|following|starred`
o la clase de actividad del proyecto.

## Explore

Cuatro listas; `f` pasa de una a otra (en la CLI, `--list`):

| Lista | Qué muestra | Orden |
|---|---|---|
| **For you** | Lo que encaja con tus repositorios, tecnologías o intereses | Puntos, con sus motivos |
| **This week** | GitHub Trending semanal, general y de tus 3 lenguajes principales | Estrellas ganadas en la semana |
| **This month** | Igual, del mes | Estrellas ganadas en el mes |
| **Like yours** | Proyectos parecidos a uno de tus repositorios, diciendo a cuál y en qué | El más parecido a cada repositorio tuyo, por turnos |

`Enter` u `o` abren el proyecto, `s` lo sigue (pasa a Open Source, con su
actividad y releases), `d` lo oculta, `/` filtra y `r` actualiza.

**Parecidos.** De cada repositorio tuyo público, propio y con un push en el
último año se toman sus *topics* y los frameworks, librerías y bases de datos
detectados. Se descartan los genéricos (`open-source`, `learning`…) y pesan
menos los que valen para cualquiera (`cli`, `web`) o que ya usas en 3 o más
repositorios. Con ellos se hacen como mucho 8 búsquedas (`topic:tui
topic:ratatui`, con 10 estrellas y un push en 180 días como mínimo). Los
repositorios **privados o excluidos nunca se usan**: sus *topics* viajarían en
la búsqueda. Si un repositorio tuyo no recibe parecidos, ponle *topics* en
GitHub: es lo que más ayuda.

**Puntos de For you:**

| Motivo | Puntos |
|---|---|
| Parecido a un repositorio tuyo | según lo compartido, máx. 40 |
| Escrito en uno de tus 3 lenguajes principales / en otro tuyo | 25 / 15 |
| Usa una tecnología tuya (recurrente / nueva / otra) | 15 / 10 / 8, máx. 30 |
| Nombra uno de tus intereses (`[[profile.interests]]`) | 10, máx. 20 |
| Tiene *topics* que se repiten en 3 o más proyectos que marcaste con estrella o sigues | 5 cada uno, máx. 15 |
| 1000 estrellas o más | 5 |
| En tendencia esta semana / este mes | 10 / 5 |

La popularidad suma, pero sola no basta: sin nada en común contigo un proyecto
no sale en For you. Hay como mucho 3 proyectos por repositorio tuyo.

**En la vista Open Source del menú** aparece la misma lista de la semana, con
las estrellas ganadas en cada tarjeta y en el mismo orden; debajo siguen los
demás proyectos por relevancia. `S` cambia el orden. La llena la fuente
`github-trending`, y también cada actualización de Explore.

**De dónde salen las estrellas ganadas.** La API de GitHub solo da el total, y
su `robots.txt` cierra a los programas las páginas semanal y mensual de
Trending. SENTRI lee los ficheros JSON que publica a diario
[isboyjc/github-trending-api](https://github.com/isboyjc/github-trending-api)
(MIT) en `raw.githubusercontent.com`. Es un proyecto de un tercero: si deja de
actualizarse más de 7 días, SENTRI lo avisa en vez de mostrar datos viejos
como actuales, y conserva lo último que leyó.

## Open Source

Proyectos de otros que **marcas con estrella en GitHub** (lista pública) o que
**sigues en SENTRI**. Tus propios repositorios están en My Projects y no se
repiten; los privados no se listan.

**Clases de actividad** (se calculan con el último *push*, no con
`updated_at`, que cambia con cada estrella o issue):

| Clase | Criterio |
|---|---|
| Muy activo | push en los últimos 7 días **y** 12+ commits en 4 semanas (requiere estadísticas; sin ellas queda en «activo») |
| Activo | push en los últimos 30 días |
| Ocasional | último push hace 31–180 días |
| Sin actividad reciente | más de 180 días sin push (puede ser simplemente estable) |
| Archivado | archivado en GitHub |

No se muestran porcentajes de progreso ni se adivina nada que la API no dé.

**Actividad** de cada proyecto (3 peticiones): las 10 últimas releases
(`GET /repos/{r}/releases`), commits semanales del último año
(`/stats/participation`) e issues y PRs actualizados en 90 días
(`GET /repos/{r}/issues?state=all&since=…`, una página de 100: issues
abiertos/cerrados, PRs abiertos/fusionados y personas distintas; si la página
se llena, se indican como mínimos).

**Releases:** versión, fecha, nombre, resumen en texto plano, pre-release,
enlace, la última estable y el tiempo transcurrido. La **cadencia** es la
mediana entre releases estables (con 3 o más). No tener releases no significa
abandono: muchos proyectos publican por tags o ramas.

**Seguimiento personal**, independiente de las estrellas: seguir (`s`),
ignorar (`d`, desaparece de listas y sugerencias), nota (`E`). Si quitas la
estrella en GitHub, el proyecto desaparece de la lista salvo que lo sigas.

**Sugerencias** (preset *suggestions*, o `sentri github suggest`), con motivo,
evidencia, tecnologías tuyas que coinciden, actividad observada y una acción:

| Regla | Cuándo |
|---|---|
| new release | Un proyecto que sigues publicó una release en los últimos 14 días. |
| contribute | Un proyecto con estrella o seguido tiene issues abiertos para contribuir. |
| follow | Un proyecto con estrella, activo, que coincide con tu stack y no sigues. |
| gone quiet | Un proyecto que sigues lleva meses sin push o fue archivado. |
| explore | Un repositorio que no conoces (push en 30 días) con 2+ issues abiertos para contribuir y tecnologías tuyas. |

La popularidad (estrellas) se muestra pero nunca es un motivo. Los proyectos
ignorados nunca se sugieren; *explore* solo propone repositorios que aún no
tienes, y a los conocidos solo los traen hechos recientes (una release, issues
abiertos, un cambio de actividad).

## Contributions

Issues abiertos a contribuciones, buscados con la API oficial de búsqueda
(`GET /search/issues`) — sin scraping, sin endpoints no documentados.

**Búsquedas por sincronización** (como mucho 8, una página de 50 cada una,
ordenadas por actualización):

- base: `is:issue is:open no:assignee archived:false` (excluye PRs, cerrados,
  asignados y archivados);
- por etiqueta: `label:"good first issue"` y `label:"help wanted"`;
- primero tus proyectos: hasta 2 lotes de 6 `repo:` (seguidos, luego con
  estrella y activos en 90 días), en vez de una búsqueda por repositorio;
- luego tus 3 lenguajes principales (`language:`), sin HTML/CSS/Shell/Dockerfile/Makefile;
- cada consulta queda bajo los 256 caracteres y 5 operadores que admite GitHub.

Se descartan PRs que se cuelen, URLs que no sean de `github.com`, issues de tus
propios repositorios, etiquetas *duplicate*, *invalid*, *wontfix*, *spam* o *not planned* y
repositorios archivados.

**Puntuación** determinista: una suma de puntos fijos, cada uno con su motivo
visible. No es un porcentaje, ni una dificultad, ni una probabilidad de
aceptación. Coincidir con una tecnología no es experiencia demostrada; el
detalle lo dice.

| Motivo | Puntos |
|---|---|
| Lenguaje del repositorio = tu lenguaje principal / otro de tus lenguajes | 25 / 15 |
| Tecnología recurrente / emergente / presente en tu perfil (máx. 30) | 15 / 10 / 8 |
| Topic en común (máx. 10) | 5 |
| *good first issue* / *help wanted* | 15 / 10 |
| Sin asignar | 10 |
| Proyecto activo / ocasional | 10 / 4 |
| Proyecto que sigues / con estrella | 10 / 5 |
| Actualizado en los últimos 14 días | 5 |

**Acciones locales:** guardar (`s`), descartar (`d`), nota (`E`), abrir (`o`).
Los guardados se refrescan uno a uno cada día (estado y asignación); un issue
cerrado o borrado se conserva marcado como cerrado. Los issues que nunca
marcaste se borran a los 30 días sin volver a verse; tus marcas y notas no.

## Sincronización, cuota y caché

| Qué | Frecuencia automática | Coste |
|---|---|---|
| Explore: tendencias | cada 12 h (al abrir una de las tres pestañas) | hasta 8 ficheros de `raw.githubusercontent.com`; sin cuota |
| Explore: parecidos | cada 12 h | ≤ 8 búsquedas (cuota de búsqueda) |
| Estrellas | cada 12 h (al abrir una pestaña Open Source) | 1 petición por 100, con `If-None-Match` (304 sin cambios) |
| Actividad de proyectos seguidos | cada 24 h o tras un push | 3 peticiones (4 si no tiene estrella) |
| Actividad del resto con estrella | cada 7 días o tras un push | 3 peticiones; como mucho 20 proyectos por sincronización |
| Búsqueda de issues | cada 6 h | ≤ 8 búsquedas (cuota de búsqueda, aparte) |
| Issues guardados | cada 24 h | 1 petición cada uno, máx. 20 |
| Metadatos de repos de issues | cada 7 días | 1 petición cada uno (con ETag), máx. 15 |

- `r` sincroniza la pestaña actual en segundo plano; nada se pide al dibujar.
- Las peticiones van en serie (sin concurrencia), como pide GitHub.
- La cuota *core* es compartida con My Projects: se para con una reserva de
  10 peticiones y lo pendiente sigue en la siguiente sincronización. La cuota
  de búsqueda se registra aparte y se deja 1 de reserva. Se renueva cada
  minuto: si falta, Explore y Contributions esperan una vez a que lo haga.
- Ante un límite (403/429 con `x-ratelimit-remaining: 0`, o `retry-after`) se
  respeta el momento indicado: hasta entonces ni la sincronización automática
  ni `r` vuelven a pedir, y la cabecera dice a qué hora se puede reintentar.
  Otros errores usan el mismo *backoff* que las fuentes.
- Sin red todo se lee de SQLite; la cabecera muestra la última sincronización.
- La búsqueda no usa validadores HTTP: sus resultados cambian con cada
  actualización y el intervalo de 6 h protege la cuota.

## CLI

```sh
sentri github sync [--scope mine|explore|open-source|contributions|all] [--list-only]
sentri github auth status [--check] | set [--no-verify] | remove
sentri github repos [--sort activity|pushed|stars|updated|created|name] [consulta…]
sentri github stack                              # incluye los niveles del perfil
sentri github exclude|include repo <owner/name>
sentri github exclude|include tech <nombre>
sentri github exclusions
sentri github insights
sentri github explore [--list for-you|week|month|similar] [--limit N] [consulta…]
sentri github open-source [--sort activity|release|starred|stars|name] [consulta…]   # alias: oss
sentri github issues [--sort score|updated|created|repo] [consulta…]
sentri github suggest
sentri github follow|unfollow|ignore <owner/repo>
sentri github note <owner/repo> [texto…]          # sin texto la borra
sentri github save|dismiss|unmark <owner/repo#n | id>
sentri github issue-note <owner/repo#n | id> [texto…]
```

Solo `sync`, `auth status --check`, `auth set` (al verificar) y `follow` de
un repositorio aún no guardado usan la red, siempre con `GET`.

## Datos guardados

Migración 0009 ([database.md](database.md)): `github_repos` (repositorio y
análisis en JSON), `github_repo_snapshots` (fotos diarias),
`github_sync` (estado, cuota *core*, errores, *backoff*) y `github_http_cache`
(ETag / Last-Modified por URL).

Migración 0010: `github_oss_repos` (proyectos de otros y su actividad),
`github_stars`, `github_tracking` (seguir/ignorar/nota), `github_issues`
(caché de búsqueda), `github_issue_marks` (guardado/descartado/nota) y
`github_sync_resources` (estado por recurso y cuota de búsqueda).

Migración 0013: `github_explore` (últimas tendencias y parecidos, en JSON;
es una caché).

Migración 0012: `github_exclusions` (repositorios y tecnologías excluidos
por cuenta) y `github_match_profile` (el perfil por niveles en JSON).

Ningún token. Borrar las cachés solo obliga a sincronizar de nuevo; tus
decisiones están en `github_tracking`, `github_issue_marks` y
`github_exclusions`.

## Limitaciones

- Las estrellas son las **públicas**: si tu perfil oculta las estrellas,
  la lista llega vacía.
- La actividad reciente se cuenta en una página de 100 issues/PRs; en
  proyectos muy grandes las cifras son mínimos (se indica).
- Las estadísticas de commits pueden tardar (GitHub responde 202 mientras las
  calcula); hasta entonces un proyecto no puede ser «muy activo».
- La búsqueda devuelve como mucho 50 issues por consulta; `incomplete_results`
  se avisa en el resumen.
