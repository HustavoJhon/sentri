# Rendimiento

Cómo gasta SENTRI tiempo y memoria, cómo medirlo y qué se cambió. Todas las
cifras de este documento se midieron; cuando algo no se pudo medir con
fiabilidad, se dice.

## Arquitectura relevante para el rendimiento

- **Arranque** (`sentri` sin subcomando): lee argumentos y `config.toml`,
  abre SQLite (WAL, 4 conexiones) y aplica migraciones pendientes, entra en
  la pantalla alternativa, pregunta al terminal por gráficos
  (`graphics::Graphics::detect`) y dibuja. El feed y el panel se cargan en
  tareas de fondo después del primer frame; nada toca la red antes de que
  la interfaz esté en pantalla.
- **Bucle de eventos** (`sentri-tui/src/runtime.rs`): un hilo dedicado lee
  eventos del terminal; los efectos corren como tareas tokio y responden por
  un canal. Solo se dibuja tras una entrada, un mensaje o un temporizador, y
  el temporizador solo existe mientras anima la intro (o la página de
  bienvenida del onboarding). Una interfaz inactiva no se despierta.
- **Cargas coalescidas**: hay como mucho una carga de feed y una de panel en
  curso. Las peticiones que llegan mientras tanto se reducen a una sola
  repetición al terminar, y un resultado del feed que llega obsoleto se
  descarta. Cambiar de sección, filtrar, ordenar o buscar recarga solo el
  feed (`Effect::LoadFeed`); el panel se recarga cuando cambian los datos.
- **Feed** (`Sentri::feed`): SQLite devuelve los candidatos en streaming y
  Rust los puntúa al leerlos (`sentri_core::scoring::Prepared`), guardando
  solo los 500 mejores en un montículo (`ranking::Ranker`). La relevancia se
  calcula en Rust, así que una vista ordenada por relevancia lee todas las
  filas candidatas, pero ya no las retiene en memoria.
- **Puntuación**: lo que es fijo por consulta (palabras clave en minúsculas,
  términos de ubicación, país y región del usuario) se prepara una vez; las
  palabras clave se buscan en una sola pasada (Aho-Corasick) y el análisis
  de lugares se memoiza (hasta 4 096 entradas).
- **Panel** (`runtime::overview`): estadísticas, insights de 30 días,
  últimas noticias, últimas ejecuciones, salud de fuentes y un contador por
  sección. Los 19 contadores salen de una sola consulta `SUM(CASE …)`.
- **Recolección**: en segundo plano, cuatro fuentes a la vez, con
  validadores ETag/Last-Modified y back-off por fuente guardados en SQLite.

## Herramientas

Ninguna es dependencia de SENTRI.

| Herramienta | Uso |
|-------------|-----|
| `scripts/bench/bench.py` | Tiempos de CLI (al estilo hyperfine) y de la TUI en un pseudo-terminal: primer frame, cargas, CPU y redibujados en reposo, latencia de teclas, memoria. Solo biblioteca estándar de Python. |
| `cargo run --release -p sentri-storage --example perf_seed -- <db> <n>` | Base sintética con `n` ítems por el camino real de inserción; muestra el rendimiento de inserción. |
| `cargo run --release -p sentri-app --example perf_rank -- <config>` | Mide la carga y la puntuación de todos los ítems y partes del scorer, también con el perfil de GitHub (el guardado o uno sintético de 40 tecnologías). |
| `SENTRI_LOG=sentri::perf=debug` | En el log de la TUI (`sentri.log` junto a la base): primer frame, tiempos de carga del feed y del panel. Con `=trace`, además el coste de cada frame. |
| `perf`, `samply`, `heaptrack`, `hyperfine` | Recomendados si están disponibles; no lo estaban en la máquina de las cifras de abajo (`perf_event_paranoid = 2`, sin root), así que se usaron temporizadores por fase y el arnés. |

### Ejecutar los benchmarks

```sh
cargo build --release -p sentri-cli
for n in 100 1000 10000 50000; do
  cargo run --release -p sentri-storage --example perf_seed -- /tmp/db$n.db $n
done
scripts/bench/bench.py --bin target/release/sentri \
  --db /tmp/db100.db --db /tmp/db1000.db --db /tmp/db10000.db --db /tmp/db50000.db \
  --json results.json
```

El arnés copia cada base (con sus ficheros `-wal`/`-shm`) a un `HOME`
temporal, escribe una configuración con la recolección, GitHub y la
animación de inicio desactivadas (sin red, y midiendo SENTRI y no la intro)
y responde a las consultas gráficas del terminal como lo haría kitty. Cada
comando CLI se ejecuta dos veces para calentar y luego `--runs` veces.
`--no-tui` mide solo la CLI.

Para comparar dos versiones, compila cada una, pásale a cada binario **su
propia copia** de la base (ver «Compatibilidad» más abajo) y alterna las
ejecuciones; las diferencias de menos de ~10 % en una sola ejecución suelen
ser ruido.

**El arranque en frío no se pudo medir**: vaciar la caché de páginas
requiere root. Todas las cifras de arranque son en caliente.

## Línea base (antes de optimizar)

Máquina: 12 CPU lógicas, Linux 7.3, build release (`lto = "thin"`,
`strip = true`). Los datos sintéticos son ~75 % noticias, ~25 %
oportunidades y 3 % con alguna interacción. «Real» es una copia de una
instalación real (695 ítems, con imágenes).

### Dónde se iba el tiempo (50 000 ítems)

Temporizadores por fase en `store.list` y `Sentri::feed`, y el ejemplo
`perf_rank`:

| Fase | Vista `news` | `feed` (Descubrir) |
|------|-------------:|-------------------:|
| Lectura SQLite | 508 ms (37 000 filas) | 153 ms (12 000 filas) |
| Fila → `FeedItem` | 132 ms | 55 ms |
| Afinidad aprendida (lee completo cada ítem con interacción) | 66 ms | 66 ms |
| Puntuación + orden | 578 ms | 483 ms |

Puntuar 49 000 ítems tardaba 1,16 s con el perfil configurado y 0,40 s con
uno vacío. Dentro, `geo::located` (comparar nombres de lugar contra todos
los países) costaba 271 ms, los términos de ubicación del perfil se
reconstruían por ítem (65 ms por pasada, hasta dos pasadas por ítem) y cada
palabra clave se pasaba a minúsculas otra vez para cada ítem.

Con el perfil de GitHub (fase E5, 2026-12-14): puntuar 19 600 ítems
sintéticos pasó de 75 ms a 86 ms con un perfil de 40 tecnologías
(≈ 0,6 µs por ítem). Los nombres del perfil entran en el mismo autómata de
búsqueda que los intereses, así que el texto de cada ítem se recorre una
sola vez.

### Problemas encontrados

1. **Los contadores de sección leían tablas completas.** El panel contaba
   cada una de las 19 secciones cargando todas las filas y llamando a
   `len()`. A 50 000 ítems era la mayor parte de los 1,9 s del panel y del
   pico de memoria.
2. **El panel se recargaba en cada cambio de vista.** `Effect::Load`
   cargaba siempre también el panel, aunque cambiar de vista, filtrar o
   buscar no cambia ninguno de sus números.
3. **Cargas solapadas.** Cambiar rápido de vista lanzaba una carga completa
   por tecla, todas a la vez (el pico de memoria), y los resultados podían
   llegar desordenados.
4. **La puntuación repetía por ítem lo que es fijo por consulta**: palabras
   clave en minúsculas, términos de ubicación, ciudad y país del usuario,
   análisis de lugares.
5. **La afinidad aprendida cargaba filas completas** de cada ítem con
   interacción en cada carga del feed.
6. **La sonda gráfica costaba ~150 ms antes del primer frame** aunque el
   terminal respondiera al instante: una espera de 100 ms y vaciar stdin,
   ambas necesarias solo tras una sonda sin respuesta.
7. **La deduplicación de eventos recorría la tabla**: `starts_at` no tenía
   índice, así que cada inserción de una oportunidad con fecha leía todas
   las filas. Lo mismo con `(source_name, external_id)` en los avistamientos.
8. **La salud de fuentes era N+1 consultas** (una por fuente).
9. **Todo el feed vivía en memoria**: `store.list` materializaba todas las
   filas candidatas (37 000 en Noticias) antes de puntuar y ordenar.

La animación de inicio es otra cosa: `startup_style = "cinematic"` mantiene
la intro al menos 7 s (`brief`: 1,5 s) por diseño, y cualquier tecla la
salta. Es una decisión de producto, no un coste, y no se tocó.

## Optimizaciones realizadas

Cada una se midió antes de quedarse; las que no mejoraban se revirtieron
(ver «Descartadas»).

| # | Cambio | Problema | Commit |
|---|--------|----------|--------|
| 1 | Contadores con SQL (`count_matching`) | 1 | `d08d28d` |
| 2 | Puntuación preparada por consulta + búsqueda de palabras clave en una pasada (Aho-Corasick) + caché de lugares | 4 | `660652a` |
| 3 | Cambiar de vista recarga solo el feed; cargas coalescidas, sin resultados obsoletos | 2, 3 | `8c44a6d` |
| 4 | Vaciado de la sonda gráfica solo si no hubo respuesta | 6 | `e1b727a` |
| 5 | Índices parciales para deduplicar (`0006_dedup_indexes.sql`) | 7 | `39458eb` |
| 6 | Afinidad desde una consulta estrecha (`affinity_signals`) | 5 | `2ff03f8`, `e9f99f3` |
| 7 | Todos los contadores en una sola consulta `SUM(CASE …)` | 1 | `9a80b30` |
| 8 | Índice para el orden de Noticias (`0007_news_order_index.sql`) | — | `4d4d210` |
| 9 | Lectura en streaming y ranking top-K al leer | 9 | `7ed2248`, `b77a64e` |
| 10 | Salud de todas las fuentes en una consulta | 8 | `6adb98e` |
| 11 | Quitar dependencias de workspace sin uso (`async-trait`, `tui-input`) | — | `e62aed5` |
| 12 | `lto = "fat"` + `codegen-units = 1` en release | tamaño | `c6354e3` |

El orden del ranking no cambió: la salida completa de la CLI (todas las
vistas, filtros, límites, orden por fecha y `--min-score`) es idéntica entre
la versión anterior y la nueva en la base real y en la de 10 000 ítems, y un
test comprueba que el top-K conserva el orden de un ordenamiento estable
ante empates.

### Descartadas (medidas, sin mejora)

- **Omitir escrituras al volver a ver un ítem conocido** durante la
  recolección (no reescribir el snapshot ni la fila si nada cambia): 10 000
  re-inserciones tardaron lo mismo (3,5–3,9 s frente a 3,7–4,1 s).
- **Semáforo para decodificar imágenes**: sin efecto medible en memoria ni
  latencia.
- **Menos workers de tokio** (`TOKIO_WORKER_THREADS` 2 o 4 frente a 12): solo
  ahorra hilos ociosos, sin mejora clara de tiempos ni de memoria.
- **Cargar el feed de la TUI en un hilo bloqueante** (como la CLI): misma
  mediana (765 frente a 775 ms en Noticias a 50 000 ítems).
- **ring en lugar de aws-lc-rs para TLS**: aws-lc ocupa ~1,9 MB de 23 MB
  (sin strip). Cambiar el proveedor criptográfico afecta a la seguridad de
  todas las conexiones por un ahorro pequeño; no se hizo.

## Resultados: antes y después

Misma máquina, mismos datos, mismo arnés. «Antes» es `4085f82` (el código
de `092b71f` más las trazas de rendimiento, `lto = "thin"`); «después»,
`c6354e3`.

### CLI (media de 8 ejecuciones en caliente, ms)

| Ítems | `status` | `feed` | `news` | `search rust` |
|------:|---------:|-------:|-------:|--------------:|
| 100 | 8,3 → 8,7 | 9,9 → 9,3 | 11,0 → 11,4 | 9,7 → 10,1 |
| 1 000 | 8,2 → 9,0 | 25,5 → **16,5** | 38,0 → **27,8** | 21,2 → **14,5** |
| 10 000 | 8,8 → 10,2 | 164 → **63** | 288 → **146** | 131 → **65** |
| 50 000 | 11,4 → 14,5 | 758 → **235** | 1 348 → **592** | 601 → **307** |
| real (695) | 8,4 → 9,5 | 26,3 → **14,7** | 39,6 → **23,3** | 15,2 → 13,6 |

Las diferencias en `status` y a 100 ítems son ruido: con 30 ejecuciones y
medianas, `status` a 50 000 ítems da 12,7 ms antes y 12,9 ms después.

### TUI

| Ítems | Primer frame | Lista¹ | Panel | Cambio de vista² | Búsqueda | RSS pico | CPU, 7 cambios de vista |
|------:|-------------:|-------:|------:|-----------------:|---------:|---------:|------------------------:|
| 100 | 162 → **13** ms | 180 → **17** ms | 12 → 4 ms | 2 → 1 ms | 2 → 2 ms | 24 → **18** MiB | 0,14 → 0,06 s |
| 1 000 | 163 → **13** ms | 240 → **23** ms | 50 → 11 ms | 8 → 4 ms | 17 → 7 ms | 39 → **22** MiB | 0,61 → 0,13 s |
| 10 000 | 164 → **12** ms | 782 → **97** ms | 420 → 68 ms | 85 → 33 ms | 181 → 77 ms | 204 → **29** MiB | 4,85 → 0,80 s |
| 50 000 | 164 → **16** ms | 2 899 → **496** ms | 1 919 → 349 ms | 759 → 294 ms | 1 945 → 577 ms | 963 → **44** MiB | 13,4 → 4,8 s |
| real (695) | 162 → **12** ms | 220 → **24** ms | 38 → 11 ms | 19 → 5 ms | 8 → 6 ms | 159 → 147 MiB³ | 0,81 → 0,45 s |

¹ Primer frame dibujado con el feed y el panel ya cargados.
² Mediana del tiempo de carga del feed al cambiar de sección.
³ Los datos reales tienen imágenes y avatares; ver «Limitaciones».

Sin cambios, en todos los tamaños: **CPU en reposo 0 %, ningún redibujado
ni escritura a disco en reposo**, latencia de navegación 1,3–3,5 ms
(mediana) y coste por frame 1,3–3,4 ms (mediana).

### Otros

| Métrica | Antes | Después |
|---------|------:|--------:|
| Puntuar 49 000 ítems (`perf_rank`, perfil configurado) | 1,16 s | 0,21 s |
| Insertar 10 000 ítems (`perf_seed`, base vacía) | 6,0 s | 3,3 s |
| Insertar 50 000 ítems (`perf_seed`, base vacía) | 78,8 s | 31,2 s |
| Binario release (x86_64 Linux, con strip) | 22,3 MB | 18,2 MB |
| Build release limpio | 111 s | 168 s |

## Búsqueda y filtros (FTS5, 2026-12-11)

La búsqueda usaba `LIKE '%palabra%'` en título, resumen, ubicación y
etiquetas: recorría toda la tabla en cada consulta. Desde la migración 0008
usa un índice **FTS5** sin contenido (solo tokens) y la TUI espera 120 ms
tras la última tecla antes de consultar. Medido con
`cargo run --release -p sentri-storage --example perf_search -- <db>`
(mediana de 21 ejecuciones, misma máquina, bases de `perf_seed`):

| 50 000 ítems | Antes (`LIKE`) | FTS5 |
|---|---:|---:|
| Contar «rust» | 124 ms | 26 ms |
| Contar «rust cloud» | 50 ms | 29 ms |
| Contar «ru» (prefijo, mientras se escribe) | 65 ms ¹ | 34 ms |
| Listar los 500 primeros de «rust» (como la TUI) | — | 33 ms |
| «rust» + tipo + próximos 30 días | — | 33 ms |
| Orden por fecha próxima, todo lo que tiene fecha | — | 67 ms |

¹ `LIKE` encuentra «ru» dentro de cualquier palabra (*true*, *group*): 20 366
coincidencias frente a 10 271 que empiezan por «ru».

Con 10 000 ítems todas las consultas tardan menos de 30 ms.

Coste: el índice añade ~8 % al tamaño de la base (111 → 120 MB a 50 000
ítems) y ~170 µs por ítem **nuevo** (insertar 50 000: 34,5 s → 43,1 s en esta
máquina; la línea base se volvió a medir porque las cifras de la tabla
anterior son de otra sesión). Volver a ver un ítem igual en una recolección
no cuesta nada: el trigger solo reindexa si cambió una columna indexada, y
las etiquetas solo se reescriben si cambiaron. Dos decisiones salieron de
medir:

- **Sin índices de prefijo** (`prefix='2 3'`): triplicaban los tokens
  escritos (inserción 52 s → 47 s sin ellos) y las búsquedas por prefijo no
  eran más rápidas.
- **Un solo reindexado por ítem nuevo**, después de escribir sus etiquetas,
  en lugar de un trigger por etiqueta (47 s → 43 s).

### Filtros de E6 (2026-12-14)

Misma máquina y método, 50 000 ítems de `perf_seed`, listar los 500
primeros:

| Consulta | Coincidencias | ms |
|---|---:|---:|
| Sin búsqueda (recientes) | 49 000 | 9,5 |
| Tecnologías rust **o** go **o** python | 18 706 | 60 |
| Tecnología rust + «cloud» + leídas | 0 | 6,7 |
| Global (abierta a cualquier país) | 0 ¹ | ~100 |
| Orden por categoría, todo | 49 000 | 86 |
| Orden por fuente, todo | 49 000 | 89 |

¹ La base sintética no tiene ofertas «worldwide»: es el coste de descartar.

- **Global** tardaba 336 ms: el filtro SQL dejaba pasar todo lo que tenía
  lugar y Rust leía el lugar de 49 000 ítems. Ahora SQL ya exige una de las
  palabras de «cualquier lugar» (`LIKE`) y Rust solo confirma que es una
  palabra completa.
- **Sin índice para categoría/fuente.** Un índice
  `(content_kind, category, discovered_at)` bajaba la consulta SQL aislada
  de ~20 ms a ~1 ms, pero no cambiaba los 86 ms reales (la vista «todo» no
  filtra por `content_kind`, así que SQLite no lo usa) y añadía ~3,4 MB. No
  se añadió.
- FTS5 frente a `LIKE` ya se midió en E1 (tabla de arriba); el filtro de
  tecnologías reutiliza el mismo índice.
- Recordar los filtros es una lectura al arrancar y, tras cada carga del
  feed, un `INSERT … ON CONFLICT DO UPDATE … WHERE` que no escribe si no
  cambiaron, en segundo plano.

## GitHub › My Projects (2026-12-12)

La sección nunca hace HTTP al dibujar: lee SQLite en una tarea de fondo y la
TUI recibe la vista ya calculada (perfil técnico y recomendaciones incluidos).
Filtrar y ordenar ocurre en memoria en cada tecla. El arranque no espera a
GitHub. Medido con
`cargo run --release -p sentri-app --example perf_github -- <repos> 90`
(datos sintéticos con análisis completo y 90 días de fotos diarias):

| | 300 repos | 1000 repos |
|---|---:|---:|
| Abrir la sección (`github_projects`) | 32 ms | 131 ms |
| Lectura de SQLite, todas las fotos | 47 ms | 156 ms |
| Lectura de SQLite, ventana de 30 días (la usada) | 15 ms | 51 ms |
| `StackProfile::build` | 0,15 ms | 0,44 ms |
| Filtrar y ordenar (`tech:docker`) | 0,34 ms | 1,1 ms |
| Filtrar y ordenar (palabra libre) | 0,46 ms | 1,8 ms |

Una optimización salió de medir: las fotos diarias se guardan 400 días, pero
el crecimiento solo compara dentro de 30; leer solo esa ventana bajó la
apertura de 72 a 32 ms con 300 repos (218 → 131 ms con 1000). El resto del
tiempo es deserializar los análisis (JSON) y los conteos locales de la regla
*learning* (FTS5).

Red: la sincronización es en serie, como pide GitHub. Contra la API real con
la cuenta de demostración `octocat` (8 repos, sin token): primera
sincronización 12,5 s (se detuvo con 11 peticiones restantes para respetar la
reserva y dejó 1 repo pendiente); la segunda, con el listado sin cambios
(304), 3,0 s y solo analizó el pendiente.

## GitHub › Open Source y Contributions (2026-12-13)

Igual que My Projects: nada de HTTP al dibujar, la vista (proyectos,
issues puntuados y sugerencias) se calcula en una tarea de fondo y filtrar u
ordenar ocurre en memoria. Medido con
`cargo run --release -p sentri-app --example perf_open_source -- <estrellas> <issues>`
(datos sintéticos, cada proyecto con 10 releases, 52 semanas de commits y
actividad reciente):

| | 500 / 1000 | 2000 / 3000 |
|---|---:|---:|
| Abrir las pestañas (`open_source`) | 25 ms | 125 ms |
| SQLite: proyectos con actividad | 6,4 ms | 55 ms |
| SQLite: issues con marcas y metadatos | 8,2 ms | 51 ms |
| Filtrar proyectos (`is:active lang:rust`) | 0,02 ms | 0,18 ms |
| Filtrar proyectos (palabra libre) | 0,35 ms | 1,4 ms |
| Filtrar issues (`is:gfi`) | 0,26 ms | 0,82 ms |
| Filtrar issues (palabra libre) | 0,58 ms | 1,8 ms |

Una optimización salió de medir: el filtro de issues buscaba la relación con
el proyecto (seguido, con estrella) recorriendo todos los proyectos por cada
issue (3,9 ms por tecla con 2000/3000); un mapa construido con la vista lo
deja en 0,8 ms.

Red: todo en serie. Una sincronización de proyectos cuesta 1 petición por
100 estrellas (304 si no cambiaron) más 3 por proyecto cuya actividad toca,
como mucho 20; una de contribuciones, ≤ 8 búsquedas más ≤ 35 peticiones
*core*. Sin token, la reserva de cuota corta antes y lo pendiente sigue en la
siguiente.

## Calendario y Google Calendar (2026-12-13)

Dibujar nunca consulta a Google: la TUI pinta lo que hay en SQLite y el pie
de estado sale de la base y del keyring en una tarea aparte. La
sincronización automática empieza 20 s después de abrir, corre en segundo
plano (una a la vez) y solo refresca la vista si algo cambió. Medido con
`cargo run --release -p sentri-app --example perf_calendar -- <eventos>`
(eventos sintéticos de una hora repartidos en dos años):

| | 2000 eventos | 10 000 eventos |
|---|---:|---:|
| Primera sincronización: aplicar todos | 80 ms | 460 ms |
| Incremental: aplicar 50 cambios | 2,9 ms | 3,9 ms |
| La misma página otra vez (`etag` sin cambios) | 3,2 ms | 4,8 ms |
| Abrir un mes (entradas + sugerencias) | 1,6 ms | 2,0 ms |
| Abrir la agenda (un año) | 15 ms | 14 ms |
| Pendientes (pie de estado) | 0,13 ms | 0,12 ms |

Red: la primera sincronización pide la ventana configurada en páginas de
250 eventos; después, con el `syncToken`, una petición suele bastar (solo
trae cambios). Publicar cuesta una inserción; enviar cambios, un `GET` y un
`PUT` condicional (más barato en cuota que `PATCH`).

## Tamaño del binario (2026-12-20)

Medido en Linux x86_64 con `lto = "fat"`, `codegen-units = 1` y
`strip = true` como base, cambiando una sola opción cada vez. Tiempos con
`scripts/bench/bench.py` sobre una base de 50 000 ítems, dos rondas
alternadas por variante, sin otra carga en la máquina.

| Variante | Binario | gzip | `feed` | `feed --news` | `search` |
|---|---|---|---|---|---|
| base (`opt-level = 3`) | 26,1 MB | 10,6 MB | 236 ms | 626 ms | 256 ms |
| sin `strip` | 32,3 MB | 11,9 MB | — | — | — |
| ThinLTO | 27,4 MB | 10,9 MB | — | — | — |
| `panic = "abort"` | 23,7 MB | 9,4 MB | — | — | — |
| `opt-level = "s"` | 17,8 MB | 7,2 MB | 298 ms | 768 ms | 301 ms |
| `opt-level = "z"` | 17,0 MB | 6,8 MB | 291 ms | 833 ms | 270 ms |
| **elegida**: `"s"` salvo los crates calientes a `3` | **19,8 MB** | — | 240 ms | 609 ms | 258 ms |

Los crates que se quedan en `opt-level = 3` son los que recorren muchas
filas: `sentri-core` (puntuación), `sentri-storage`, `sentri-app`, SQLite
(`libsqlite3-sys`, `sqlx-core`, `sqlx-sqlite`) y la búsqueda de texto
(`aho-corasick`, `memchr`, `regex-automata`). Con ellos el feed, la búsqueda
y el panel quedan dentro del ruido de la base, y el binario es un 24 % más
pequeño. `panic = "abort"` se descartó: ahorra poco y cambia lo que ocurre
cuando una tarea falla. El arranque y el primer frame (16–20 ms) no cambian
en ninguna variante.

Para repetir la comparación, compila cada variante con
`cargo build --release --config 'profile.release.opt-level="s"' …` en un
`CARGO_TARGET_DIR` aparte y pasa cada binario al arnés.

## Limitaciones conocidas

- **Noticias ordenada por relevancia lee todas las candidatas.** A 50 000
  ítems son ~37 000 filas: ~0,6 s en la CLI y 0,6–0,8 s (con picos de
  1,5 s) al entrar a Noticias en la TUI. La memoria ya no crece con ello,
  pero el tiempo sí escala con el número de filas. Bajarlo de verdad exige
  precalcular la relevancia en SQLite o limitar las candidatas por fecha,
  lo que cambia qué se muestra; no se hizo.
- **Pico de memoria al decodificar imágenes.** Con imágenes reales, el RSS
  sube a ~110–150 MiB y puede tocar ~250–275 MiB al decodificar una imagen
  grande (buffer decodificado más el intermedio `f32` del escalado Lanczos;
  el decodificador admite hasta 192 MiB). La caché ya está acotada (16
  imágenes en memoria, 24 en la caché gráfica). Reducirlo requiere
  preescalar o cambiar el algoritmo de escalado, lo que afecta a la calidad
  de imagen; no se hizo.
- **El frame con imágenes** puede costar 25 ms (p95) o 40 ms (máx.) mientras
  se codifica una imagen para el terminal; sin imágenes, el p95 está por
  debajo de 5 ms.
- **Compatibilidad hacia atrás de la base.** Las migraciones 0006 y 0007
  solo crean índices (`CREATE INDEX IF NOT EXISTS`, sin tocar datos), pero
  una vez aplicadas, un binario anterior se niega a abrir la base («migration
  6 was previously applied but is missing»). Es la misma propiedad que
  tenían las migraciones anteriores: actualizar es seguro; volver a una
  versión anterior requiere la copia de seguridad previa.
- **La intro cinemática** dura al menos 7 s por diseño (ver arriba).
- **Arranque en frío** sin medir (requiere root).

## Detectar regresiones

1. **Antes de fusionar cambios que toquen almacenamiento, ranking o la
   TUI**, genera las bases sintéticas y ejecuta `scripts/bench/bench.py`
   contra la versión anterior y la nueva (cada una con su copia de la base).
   Referencias en esta máquina, a 50 000 ítems: `feed` ~235 ms, `news`
   ~590 ms, TUI lista en ~0,5 s, RSS pico ~44 MiB. Un RSS pico que crece con
   el número de ítems indica que algo vuelve a materializar el feed.
2. **Ranking**: `perf_rank` sobre una base de 50 000 ítems; puntuar todos
   debería rondar 0,2 s. Desglosa clonado, `haystack`, `geo::located` y
   términos de ubicación para localizar qué regla empeoró.
3. **En uso real**: `SENTRI_LOG=sentri::perf=debug sentri` y mira
   `sentri.log` (`first frame`, `feed loaded`, `overview loaded`); con
   `=trace`, el coste de cada frame.
4. **Señales de alarma**: CPU en reposo distinta de 0 %, frames en reposo
   (el arnés los cuenta), más de una carga del panel al cambiar de sección,
   o un `status` por encima de ~15 ms.
5. **Tests que protegen las optimizaciones**: equivalencia de la búsqueda
   en una pasada con `contains_term`, top-K frente a orden estable,
   contadores SQL frente a listar, señales de afinidad frente a filas
   completas, salud de fuentes en una consulta frente a una por fuente, y
   coalescencia de cargas en la TUI.
