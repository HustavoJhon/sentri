# ADR-0011: Open Source, Contributions y token en el llavero

- Estado: aceptada (implementada)
- Fecha: 2026-12-13
- Amplía: [ADR-0010](0010-search-github-intelligence-google-calendar.md), fase 3

## Contexto (auditoría al empezar)

- Fase 2 (My Projects) completa en local; `dev` publicado, `main` con el merge
  de la fase 2 aún sin publicar (fallo de SSH en el equipo de desarrollo).
- Cliente GitHub (`sentri_sources::github_api`): solo lectura sobre
  `SafeClient`, ETag/Last-Modified por URL (`github_http_cache`), detección de
  límite por `x-ratelimit-*` y `retry-after`, *backoff* compartido con las
  fuentes. Sin endpoints de estrellas, búsqueda ni issues; la cuota se
  guardaba por cuenta sin distinguir la de búsqueda.
- Token: solo por variable de entorno (`token_env`).
- TUI: pestañas Open Source y Contributions reservadas con un texto.
- Filtros: sintaxis de la búsqueda global reutilizable (`term_matches`).

## Decisiones

### Token

- **Secret Service** (GNOME Keyring, KWallet) con el crate `secret-service`
  5.2 (Rust puro sobre zbus, cifrado DH, sin libdbus), solo en Linux; en otros
  sistemas el almacén se declara no disponible. Se usa directamente en vez
  del crate genérico `keyring` porque da acceso al estado de la colección:
  SENTRI puede saber que está bloqueada y no pedir el desbloqueo en
  segundo plano.
- Entrada: `application=sentri, service=github-token, account=<usuario>`.
- Prioridad: variable de `token_env` (si existe y no está vacía) → llavero.
  Sin respaldo en texto plano. Las lecturas de fondo nunca piden desbloqueo.
- `Token` es un tipo propio con `Debug` redactado y sin `Display`.
- `sentri github auth set` lee sin eco (modo raw de crossterm) o una línea de
  stdin; nunca por argumentos. Verifica con `GET /rate_limit` (gratis) y
  `GET /user`.
- Permisos: ninguno más allá de lectura pública. Las estrellas se leen de
  `GET /users/{u}/starred` (público) en vez de `GET /user/starred`, que exige
  token y cuyo permiso *fine-grained* no está documentado.

### Datos

- Migración 0010 sin tocar las de la fase 2: proyectos de otros en
  `github_oss_repos` (tus repos siguen en `github_repos`), estrellas,
  seguimiento, caché de issues, marcas y estado por recurso.
- Las decisiones del usuario (seguir, ignorar, guardar, descartar, notas) van
  en tablas separadas de las cachés: ninguna sincronización las borra.
- La cuota *core* sigue en `github_sync` (compartida con My Projects); la de
  búsqueda en `github_sync_resources`.

### Actividad y releases

- Clases por último *push* (no `updated_at`): muy activo (≤ 7 días y 12+
  commits en 4 semanas), activo (≤ 30), ocasional (31–180), sin actividad
  reciente (> 180, «puede ser estable»), archivado.
- 3 peticiones por proyecto: releases (10), participación semanal e issues/PRs
  de 90 días en una página (cifras como mínimos si se llena). Se descartó
  pedir contribuidores y PRs por separado: el triple de cuota para poco más.
- Cadencia = mediana entre ≥ 3 releases estables. Sin releases no es abandono.

### Búsqueda de issues

- API oficial de búsqueda, en lotes: `repo:` agrupados (≤ 6 por consulta) y
  `language:` de tus 3 lenguajes principales, × 2 etiquetas; máximo 8
  consultas, 50 resultados, bajo los límites de longitud y operadores.
- Base `is:issue is:open no:assignee archived:false`; además se descartan PRs,
  issues de tus repos y etiquetas *duplicate/invalid/wontfix/spam/not planned*.
- Sin validadores HTTP en la búsqueda (los resultados cambian con cada
  actualización); la protege el intervalo de 6 h.

### Puntuación y sugerencias

- Puntos fijos por motivo, visibles (ver [github.md](../github.md#contributions)).
  No es porcentaje, dificultad ni probabilidad de aceptación; coincidencia
  tecnológica no es experiencia.
- Sugerencias por reglas (new release, contribute, follow, gone quiet,
  explore). Las estrellas se muestran, nunca son un motivo.

### Sincronización

- Dos alcances con su intervalo, *backoff* y cuota: proyectos (12 h; actividad
  diaria para seguidos, semanal o tras push para el resto, ≤ 20 por
  sincronización) y contribuciones (6 h; guardados diarios ≤ 20; metadatos de
  repos ≤ 15 cada 7 días). En serie, reserva de 10 peticiones *core* y 1 de
  búsqueda.
- Un límite agotado bloquea también `r` hasta el reinicio indicado por GitHub.

## Alternativas descartadas

- Guardar el token cifrado en un fichero propio: reimplementar un llavero, y
  la clave tendría que vivir en algún sitio.
- Una petición de búsqueda por repositorio: agota la cuota de búsqueda (10/min
  sin token).
- Scraping de la web de GitHub, endpoints no documentados, clonar
  repositorios o IA externa: fuera de las reglas del proyecto.
- Escribir en GitHub (estrellas, comentarios, asignaciones): fuera de alcance.

## Consecuencias

- Una dependencia nueva (`secret-service`, solo Linux).
- Sin sesión D-Bus (servidores, contenedores) el token sigue disponible por
  `token_env`.
- Las estrellas privadas no se ven (perfiles con estrellas ocultas).
