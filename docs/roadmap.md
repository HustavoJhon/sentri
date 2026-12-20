# Roadmap

Las fases son incrementales; cada una termina con funcionalidad probada.

| Fase | Contenido | Estado |
|---|---|---|
| 0 | Auditoría, rama `dev`, workspace, calidad, docs | ✅ |
| 1 | Modelos, SQLite, migraciones, repositorios, configuración | ✅ |
| 2 | Normalización, deduplicación, búsqueda, filtros | ✅ |
| 3 | Likes, guardados, descartes, historial, `sentri add`, `sentri edit` | ✅ (formulario de edición en la TUI pendiente) |
| 4 | TUI: Gruvbox, dashboard, feed, detalles, atajos, command palette | ✅ |
| 5 | Conectores: RSS/Atom ✅, GitHub ✅, Peruanos.dev, hack0.dev y dev.events ✅, Get on Board ✅, Remotive ✅ (empleo global, 2026-11-29), GDG ✅, Hacker News, iCalendar (Reddit descartado, ver sources.md) | 🚧 |
| 6 | Intereses, scoring, explicaciones, personalización | 🚧 (base hecha en fase 1) |
| 7 | Eventos y Google Calendar (OAuth2) | ✅ (2026-12-13, ver E4) |
| 8 | Cursos, certificados, proyectos open source, aprendizaje | ⏳ |
| 9 | Empleos, perfil profesional, compatibilidad | ⏳ |
| 10 | Asistencia a inscripciones con confirmación explícita | ⏳ |
| 11 | Daemon, systemd, reintentos, supervisión | ✅ base (reintentos con backoff por fuente pendientes) |
| 12 | Acceso remoto (SSH + Tailscale), preparación VPS | ⏳ |
| 13 | API Axum, PWA | ⏳ |
| D | Multiplataforma y distribución: Linux, macOS, Windows, Termux, instaladores, CI y releases | ✅ (2026-12-19; primera release pendiente de autorización) |

Reordenación respecto al plan original: el motor de scoring (fase 6) se
introduce en su forma básica junto al núcleo (fase 1), porque el feed necesita
un orden desde el primer día; la fase 6 lo amplía con personalización.

## Próximos pasos

1. Primera release (`v0.9.x` o `v0.10.0`): ensayo del workflow sin etiqueta,
   prueba en equipos reales (Windows, macOS, teléfono con Termux) y, con
   autorización, la etiqueta.
2. Formulario de edición y de alta completo en la TUI (hoy: alta por URL y `sentri edit`).
3. Conectores Hacker News (*Who is hiring?*), iCalendar (Luma/GDG/Meetup) y Microsoft Learn.
4. Reintentos con backoff por fuente en el daemon y límite de frecuencia por fuente.
5. Afinidad: excluir la propia oportunidad al explicar "similar a lo que guardaste".

## Fase D: multiplataforma y distribución (2026-12-19)

Objetivo: instalar y usar SENTRI en Linux, macOS, Windows y Android (Termux)
sin perder nada de lo que ya funcionaba en Linux. Detalle por sistema en
[plataformas](platforms.md).

- **Auditoría.** El código ya era portable en lo básico (rutas con
  `directories`, SQLite y TLS dentro del binario, crossterm). Faltaban: abrir
  enlaces fuera de Linux, credenciales fuera del Secret Service, la base de
  datos de Windows en el perfil itinerante, el TLS de Android (el verificador
  del sistema necesita la JVM y entraba en pánico), la zona horaria en
  Android, un instalador de Windows, Termux en `install.sh`, y CI y releases
  más allá de Linux.
- **Portabilidad.** `browser` elige el lanzador de cada sistema
  (`xdg-open`, `open`, `rundll32`, `termux-open-url`) y no abre nada sin
  sesión gráfica. `paths` reúne todas las rutas; en Windows la base de datos
  va a `%LOCALAPPDATA%`. Credenciales en Keychain (macOS) y en el
  Administrador de credenciales (Windows); Termux usa `token_env`. TLS en
  Android con las autoridades de Termux o del sistema. Las rutas de Linux no
  cambian.
- **Instaladores.** `install.sh` detecta Termux e instala el binario de
  Android en `$PREFIX/bin`. Nuevo `install.ps1` (PowerShell 5.1 y 7): SHA-256,
  progreso, PATH de usuario solo con permiso, actualización con el binario en
  uso, desinstalación que conserva los datos, animación de Observer Ward con
  los colores Gruvbox donde la terminal la soporta. `sentri doctor` y
  `sentri update` conocen los dos.
- **CI.** Linux x86_64 y arm64, macOS arm64 e Intel, Windows y Android
  (aarch64 y x86_64 con el NDK, x86_64 ejecutado dentro de Termux): Clippy,
  tests, pruebas de humo de CLI e interfaz, y los instaladores en bash, zsh,
  fish, PowerShell 5.1 y 7.
- **Releases.** Siete targets, archivos reproducibles, `SHA256SUMS`,
  verificación de contenido y versión antes de adjuntar nada, borrador de
  release con las notas del changelog, ensayo sin etiqueta. Ver
  [releases](releasing.md).
- **Validación.** Linux x86_64 en equipo real; Termux x86_64 en un contenedor
  con Termux real (compilación nativa, tests, CLI con HTTPS, interfaz,
  instalador); Windows también con Wine; el resto en CI. Sin probar todavía
  en equipos reales: Windows, macOS y Termux en aarch64.

## Evolución: búsqueda, GitHub Intelligence y Google Calendar (2026-12-11)

Plan y arquitectura en [ADR-0010](adr/0010-search-github-intelligence-google-calendar.md).

| Fase | Contenido | Estado |
|---|---|---|
| E1 | Search & Filters: índice FTS5, sintaxis por campos, filtros de tipo/estado/fecha/fuente/ciudad, órdenes por fecha próxima/intereses/ubicación, búsqueda en vivo, panel de filtros, contador | ✅ |
| E2 | GitHub Intelligence: My Projects, tecnologías detectadas y recurrentes, matching explicable | ✅ |
| E3 | Open Source y Contributions: repos con estrella, actividad, releases, seguimiento, issues para contribuir puntuados, token en el llavero | ✅ |
| E4 | Google Calendar: OAuth (PKCE + Secret Service), consulta, creación, sincronización incremental | ✅ |
| E5 | GitHub Intelligence y matching: perfil por niveles, exclusiones, matching explicable con tu stack, vista Recommended | ✅ |
| E6 | Search & Filters II: filtro por tecnologías, global, leídas, órdenes por tecnología/categoría/fuente, resaltado, filtros recordados, CLI completa | ✅ |

E6 hecho ([tui.md](tui.md#búsqueda-y-filtros), [performance.md](performance.md)):

- Filtro de tecnologías (cualquiera de ellas, palabra completa, por FTS5),
  «global» (abierta a cualquier país), estado «leído», también combinados
  con Recommended.
- Órdenes por coincidencia con tu stack, por categoría y por fuente; el de
  tecnología solo se ofrece con un perfil de GitHub analizado.
- Grupo *Tech* en el panel (tu perfil, comunes y «Other…»), «Global» en
  *Modality*, etiquetas en la cabecera, términos subrayados en los títulos.
- Filtros y orden recordados entre sesiones (`ui.remember_filters`), sin
  migración nueva (`app_meta`); el texto de búsqueda no se recuerda.
- CLI: `--search`, `--technology`, `--global`, `--from/--to` como días,
  `--source` con nombres, `--status read|upcoming`, mensajes con los
  valores válidos. `--from <fuente>` sigue funcionando.

Pendiente de E6: varios conjuntos de filtros guardados con nombre; buscar
por subcadena dentro de palabras (hoy, por prefijo).

E5 hecho ([ADR-0013](adr/0013-github-opportunity-matching.md),
[github.md](github.md#matching-de-oportunidades)):

- Tecnologías nombradas en la descripción de un repositorio (inferidas,
  palabras completas, sin nombres ambiguos).
- Perfil por niveles (predominant, recurrent, in one project, mentioned,
  topic, activo) calculado en local y guardado.
- Exclusiones de repositorios y tecnologías (`x` en la TUI,
  `sentri github exclude|include`) aplicadas a Stack, Insights, Open Source,
  Contributions y el feed.
- Regla de puntuación con tu stack, con motivos que nombran los
  repositorios y una línea `Match:`; la explicación del detalle usa el mismo
  perfil que el feed.
- Vista Recommended (TUI y `feed --view recommended`).
- Migración 0012, no destructiva.

Pendiente de E5: relacionar la oportunidad con un proyecto concreto
(«encaja con sentri») más allá de nombrarlo en el motivo.

E4 hecho ([ADR-0012](adr/0012-google-calendar-integration.md),
[calendar.md](calendar.md)):

- OAuth loopback con PKCE y `state`, scope `calendar.events`, refresh token
  en el llavero; `sentri calendar auth status|connect|disconnect`.
- Migración 0011 (no destructiva): origen, estado de sincronización, zona
  IANA, lugar, enlace y `etag` por entrada; estado por calendario; conflictos.
- Sincronización incremental con `syncToken` (410 → completa), paginada, con
  backoff y automática en segundo plano; nunca borra entradas locales.
- Publicar, enviar cambios y borrar en Google solo con confirmación;
  publicación idempotente e `If-Match` contra sobrescrituras; conflictos
  resueltos campo por campo.
- Zonas horarias (DST, todo el día, varios días); formulario completo en la
  TUI; «Agregar al calendario» sin inventar fechas.

Pendiente: elegir otro calendario desde la TUI, editar series recurrentes,
recordatorios.

E1 hecho:

- Migración 0008: índice FTS5 sin contenido; búsquedas 2–5× más rápidas a
  50 000 ítems y más precisas (palabras, no subcadenas); ~170 µs más por ítem
  nuevo ([performance.md](performance.md)).
- `title:`, `desc:`, `org:`, `place:`, `tag:`, `tech:`, `category:`,
  `source:`, frases y prefijos; sin tildes ni mayúsculas.
- Filtros combinables en `FeedQuery` (tipo con noticias, estado, rango de
  fechas en días locales, ciudad, fuente por nombre) en TUI y CLI.
- TUI: búsqueda en la barra de estado mientras escribes, panel `f`, `X`
  limpia todo, «3/500 of 1234», selección conservada al recargar.

Pendiente de E1: los filtros no se guardaban entre sesiones (resuelto en
E6).

E3 hecho ([ADR-0011](adr/0011-open-source-and-contributions.md)):

- Token de GitHub en el llavero del sistema (Secret Service) con
  `sentri github auth`; `token_env` sigue como alternativa prioritaria; sin
  respaldo en texto plano.
- Migración 0010: estrellas, actividad, seguimiento, caché de issues, marcas
  y estado por recurso; ninguna decisión del usuario se borra al sincronizar.
- Clases de actividad por push y commits, releases con cadencia, sugerencias
  por reglas con evidencia.
- Búsqueda de issues por lotes (≤ 8 consultas) con cuota de búsqueda propia,
  puntuación por puntos fijos explicada.
- Pestañas Open Source y Contributions en la TUI; comandos en la CLI.

Pendiente de E3: notificaciones de nuevas releases fuera de la TUI; estrellas
privadas (exigiría `GET /user/starred` con token).

E2 hecho ([github.md](github.md)):

- Sección GitHub (Repos · Stack · Insights; Open Source y Contributions
  reservadas) y `sentri github sync|repos|stack|insights`.
- Migración 0009: repos, análisis, fotos diarias, estado de sincronización y
  ETags. Sincronización incremental, en serie, con reserva de cuota y
  *back-off*; offline con la fecha de la última.
- Detector de tecnologías extensible con evidencia (detectada / inferida),
  perfil técnico (recurrentes, nuevas, en desuso), estados con criterios
  visibles y 8 reglas de recomendación.
- Token opcional por variable de entorno; privados solo con
  `include_private` y token.

Pendiente de E2: dependencias desactualizadas (exige consultar registros de
paquetes), historial de crecimiento anterior a la primera sincronización (no
existe) y un almacén de secretos del sistema (llega con Google Calendar).

## Fase 13: Observer 3D e identidad visual (2026-11-25)

Hecho:

- Modelo 3D original del ward (cabeza con ojo-lente en ambas caras, alas con
  plumas barridas hacia atrás, cresta, bastón con núcleo de energía y base)
  muestreado en puntos con normales y renderizado con rotación, perspectiva,
  búfer de profundidad y sombreado por densidad de caracteres; determinista.
- Despertar: aceleración suave hasta una vuelta cada ~5 s, luz que se aviva
  según el progreso, ojo que se abre por etapas sin adelantarse a los pasos
  reales, anillos de energía, radar y partículas que se suman con el ojo.
- Pantalla de arranque con marca SENTRI, lema, panel INITIALIZATION (pasos,
  ubicación, ámbitos, progreso) y tres distribuciones según el tamaño; el ward
  plano de la fase 12 queda para terminales pequeñas. ASCII completo.
- Corregido: la pantalla podía quedarse congelada si caducaba entre un
  dibujado y el siguiente temporizador.
- `cargo run -p sentri-tui --example observer_frames` para revisar fotogramas.

Segunda parte (consola de observación):

- Pantalla de arranque como consola: pasos reales a la izquierda (se añadió
  «Loading configuration»), registro de eventos con tiempos y estado de las
  fuentes a la derecha, barra de progreso/ubicación/ámbitos abajo y cabecera
  con el estado del Observer. Ventanas altas y estrechas: dos columnas con el
  registro bajo los pasos.
- Ritmo `[onboarding] startup_style` (`cinematic` ~7 s por defecto, `brief`
  ~1,5 s), con fila en Settings. Un paso en segundo plano puede pasar a hecho si
  termina mientras la pantalla sigue visible.
- Welcome del asistente con el Observer girando, marca, saludo y explicación;
  barra de pasos con nombres y cabecera de sección en todas las páginas.

Validado: tmux 3.8 en Alacritty (130×40, 150×44, 120×46, 80×24, `LANG=C`,
`SENTRI_NO_ANIMATION=1`, `allow-passthrough` on/off), ventanas reales de
kitty (protocolo kitty), foot (Sixel) y Alacritty (medios bloques); primera
ejecución, interrupción y reanudación del asistente, guardado y arranque
directo al dashboard, salto con una tecla, Ctrl-C durante la pantalla (la
terminal vuelve a modo canónico con eco). Duración medida: 7,0 s cinematic,
1,6 s brief; ~2 % de CPU en release.

Pendiente: en tmux la detección de gráficos retrasa ~1 s el primer fotograma;
no se probó kitty dentro de tmux con passthrough real.

## Fase 12: despertar del Observer y onboarding personalizado (2026-11-25)

Hecho:

- Pantalla de arranque con un ward Observer original en Unicode y ASCII: el
  ojo se abre según pasos reales de inicialización, nunca bloquea más de 4 s,
  se salta con cualquier tecla, es estática con `SENTRI_NO_ANIMATION`/`CI` y se
  desactiva con `[onboarding] startup_animation = false`.
- Asistente de primera ejecución (GitHub, ubicación ISO, zona horaria, ámbitos,
  modalidades e intereses) que guarda cada página y retoma tras una
  interrupción. Los usuarios existentes no pasan por él; se repite con `O` en
  Settings o `sentri onboarding`.
- Scoring: intereses elegidos (`scoring.topic`), ámbito local/nacional/
  internacional (`scoring.international`) sin ocultar nada, nombres del país
  desde su código ISO y lenguajes de los repositorios públicos de GitHub para
  open source.
- `config.toml` se escribe de forma atómica; `docs/privacy.md` y
  `docs/onboarding.md`.
- `sentri` sin terminal interactiva ya no intenta abrir la interfaz.

Validado en Alacritty 0.17 dentro de tmux 3.8: primera ejecución, interrupción
y reanudación, final del asistente, arranque directo al dashboard, `O` en
Settings y la pantalla ASCII estática.

Pendiente: usar `profile.timezone` para mostrar fechas (hoy se guarda y las
fechas siguen la zona del sistema).

## Fase 11: comentarios de la comunidad, transparencia sobre IA y documentación (2026-11-21)

Hecho:

- Imágenes en terminales reales: Sixel en foot 1.28, respaldo en Alacritty
  0.17 y tmux 3.8 con y sin `allow-passthrough`. Dentro de tmux, `auto` ya no
  usa Sixel (las imágenes quedaban fuera de lugar) y se respeta el
  `allow-passthrough` global.
- Corregido: con la detección gráfica de la fase 10, la TUI no se dibujaba en
  terminales que responden a la consulta (foot) hasta pulsar una tecla.
- `sentri terminal` y la cabecera de Settings explican la terminal, el
  protocolo, el respaldo y el motivo; la terminal se identifica por su proceso.
- `AI_USAGE.md`, README en inglés (`README.md`) y español (`README.es.md`).
- La card de perfil oculta direcciones IP de los campos públicos de GitHub.

Validación posterior: protocolo de Kitty probado en kitty 0.49 directamente y
dentro de tmux (imágenes, visor, navegación, cambio de tamaño, salida limpia).
Las imágenes que se veían pixeladas en kitty venían de `images = "halfblock"`
en una configuración antigua; ahora SENTRI lo avisa.

Pendiente: cambiar el tamaño con imágenes Sixel en pantalla.

## Fase 10 de UX: dashboard, Details e identidad visual (2026-11-20)

Hecho:

- Dashboard configurable (`[dashboard]`): widgets visibles y su orden,
  métricas, número de recomendaciones, diseño `detailed`/`compact`, y un
  widget nuevo de empleos.
- Cards con un orden de datos propio para cada tipo (empleos, eventos, cursos,
  concursos, comunidades, open source, CFP, noticias) y preferencias en
  `[cards]` (datos visibles, orden, fechas, selección, tipo, plataforma,
  medidor), aplicadas al guardar.
- Descripciones con estructura: el HTML de las fuentes conserva párrafos y
  listas; las descripciones aplanadas se actualizan al recolectar de nuevo sin
  tocar las ediciones manuales.
- Visor de imágenes (`z`), barra estrecha en terminales de 60–79 columnas,
  perfil de GitHub con seguidores y ubicación/empresa/bio, fechas relativas por
  día de calendario y la primera tecla ya no se pierde tras la consulta
  gráfica.

Pendiente: probar Kitty e iTerm2 en terminales reales; las descripciones
guardadas antes de esta fase recuperan su estructura solo cuando su fuente
vuelve a publicarlas igual.

## Fase de evolución visual (2026-11-15)

Hecho: dashboard con gráficos, Tech News (HN, Google News RSS, medios y blogs
oficiales), cards con densidades, Details enriquecido con imágenes, editor
completo con capas detectado/manual, registro de redes sociales, calendario
mes/semana/día/agenda, heatmap de actividad, perfil y avatar de GitHub,
Settings editables.

Pendiente de esta fase:

- Personalizar atajos de teclado (hoy solo consultables).
- Preferencias de calendario (inicio de semana, colores) y Google Calendar.
- Iconos ASCII completos cuando `ascii_icons = true` (la opción ya existe y se
  guarda; falta sustituir todos los glifos).
- Reclasificar noticias antiguas tras mejorar la heurística (las ya guardadas
  conservan su naturaleza detectada).

## Fase de primer arranque y diseño (2026-11-18)

- Nuevas fuentes probadas en vivo: dev.events (meetups y conferencias de Perú,
  una petición por ejecución), Get on Board (API pública de empleos abiertos a
  Perú: programación y datos/IA) y noticias en español (Xataka, Genbeta,
  Hipertextual, El Comercio Tecnología, Google News Perú).
- Primer arranque sin pantallas vacías: la TUI recolecta en paralelo al abrir
  (`ui.collect_on_start`) y llena cada sección a medida que responden las
  fuentes, con progreso en cabecera, barra de estado y pantalla de bienvenida.
- Escrituras concurrentes seguras (`BEGIN IMMEDIATE`) y registros en
  `sentri.log` en lugar de la terminal mientras la TUI está abierta.
- Diseño: contadores por sección, atajos contextuales que respetan los atajos
  personalizados, cards con empresa, salario y día del evento, recomendaciones
  que mezclan plataformas, columna de fechas corregida, y bordes que ya no se
  rompen por iconos o emoji de ancho ambiguo.
- Eventos publicados por varios directorios se fusionan por título normalizado
  y fecha de inicio.

Pendiente: RPP, La República y PRONABEC no tienen feeds públicos.

## Fase del ecosistema tech peruano (2026-11-17)

Hecho:

- Conector Peruanos.dev (`kind = "peruanos"`) con cuatro objetivos independientes:
  eventos, comunidades, proyectos open source y Call for Speakers. La API real se
  comprobó el 2026-11-17 (endpoints, campos y filtros de ciudad/tipo).
- Conector hack0.dev (`kind = "hack0"`): listado público e JSON-LD de eventos,
  solo Perú, sin usar `/api/` (prohibido por `robots.txt`).
- Capítulos GDG de Lima y Cloud Lima añadidos por configuración, reutilizando el
  conector GDG existente.
- Categorías nuevas `Community` y `CallForSpeakers`, y vistas dedicadas
  *Communities* y *Call for Speakers* en la TUI. Los eventos y proyectos de Perú
  se muestran en las vistas *Events* y *Open Source* existentes.
- Filtros rápidos de modalidad (`M`), ciudad (`L`, empezando por la ciudad del
  perfil) y pasados (`H`), además de los existentes de precio, viaje,
  próximos y elegibles. Los plazos de los CFS se ordenan por fecha límite.
- Deduplicación entre fuentes con `opportunity_sightings`: un mismo evento de
  Peruanos.dev, GDG o hack0.dev es un solo elemento con varias referencias; los
  detalles muestran cada fuente. Las correcciones manuales nunca se sobrescriben.
- Pruebas unitarias con respuestas reales recortadas y pruebas de integración
  contra un servidor mock (deduplicación, recolección repetida, ediciones
  manuales, `429` y JSON inválido sin afectar a las demás fuentes).

Pendiente:

- No hay una API de comunidades de GDG ni de hack0.dev; esas fuentes aportan
  eventos. Las comunidades se descubren por Peruanos.dev o con `sentri add`.
- Los CFS de Peruanos.dev no siempre publican elegibilidad ni requisitos.
- Seguir la evolución del esquema de Peruanos.dev y de hack0.dev (sin versión
  pública); si cambian, el conector deja de importar y se usa `sentri add`.

## Fase de fuentes y fiabilidad (2026-11-16)

Hecho: conector iCal (Luma, Meetup, `.ics`), GDG (schema.org), Devpost
(opcional), Kaggle (con credenciales), parser de NVIDIA, deduplicación de
noticias entre feeds, heurística "Unconfirmed" más estricta y reclasificación
reversible, peticiones condicionales y backoff por fuente, gestor de fuentes
en la TUI, preferencias de calendario y `calendar-doctor`, atajos editables con
detección de conflictos, modo ASCII real.

Pendiente:

- Probar Kaggle contra la API real cuando haya credenciales.
- Eventbrite (solo con token y por organizador) y HackerRank: sin conector.
- Conectores de empleo remoto (Remotive, RemoteOK, Arbeitnow) y Microsoft Learn.
