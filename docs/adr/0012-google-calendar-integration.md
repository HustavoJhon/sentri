# ADR-0012: Integración con Google Calendar

- Estado: aceptada
- Fecha: 2026-12-13
- Amplía: [ADR-0010](0010-search-github-intelligence-google-calendar.md), fase 4

## Contexto (auditoría al empezar)

- Ramas: `dev` y `main` publicadas y al día con `origin` (fase 3 incluida).
- Calendario local completo: `calendar_entries` (migración 0002) con tipo,
  título, inicio/fin en UTC, `all_day`, `notes` y un `google_event_id`
  único reservado; índice único `(opportunity_id, kind)` contra duplicados.
  Vistas mes/semana/día/agenda, `+` entrada rápida, `e` editar, `x` borrar
  con confirmación, `a` agendar todas las fechas de una oportunidad.
- Las fechas sin hora se guardan como medianoche UTC y se muestran en su
  propio día (`sentri_core::dates`). No había zona horaria por entrada ni
  base de datos de zonas (solo `chrono::Local`).
- `sentri_app::google` solo diagnostica un fichero de cliente OAuth
  *Desktop app* (`google-oauth.json`); `sentri sync` y `g` decían «no
  conectado». La documentación preveía un calendario propio
  `SENTRI Opportunities`.
- Almacén de secretos de la fase 3 (`sentri_app::secrets`, Secret Service),
  escrito para el token de GitHub.
- `SafeClient` solo hace `GET`.

## Decisiones

### OAuth 2.0 para aplicaciones instaladas

- Flujo de código de autorización con **redirección loopback**
  (`http://127.0.0.1:<puerto aleatorio>`), **PKCE S256** y **`state`**
  aleatorio comprobado en tiempo constante. Google ya no admite los esquemas
  propios ni el copiar/pegar (OOB).
- El servidor loopback acepta una sola respuesta válida, ignora peticiones
  ajenas (favicon), caduca a los 5 minutos y se cierra al terminar o al
  cancelar (Ctrl-C).
- Credenciales del cliente: `SENTRI_GOOGLE_CLIENT_ID` y
  `SENTRI_GOOGLE_CLIENT_SECRET`, o el JSON *Desktop app* que ya diagnostica
  `calendar-doctor`. Google indica que el secreto de un cliente instalado no
  es confidencial; aun así nunca se imprime.
- **Scope único: `https://www.googleapis.com/auth/calendar.events`** («ver y
  editar eventos de todos tus calendarios»). Evaluadas:
  `calendar.app.created` solo da acceso a calendarios creados por la app (no
  permitiría leer tus eventos); `calendar.events.owned` se limita a
  calendarios propios y dejaría fuera los compartidos que la arquitectura
  prevé; `calendar` completo y `calendar.readonly` dan más de lo necesario
  (gestionar calendarios, compartir). Sin `openid`/`email`/`profile`.
- Tokens: el **refresh token** va al Secret Service (misma infraestructura
  que GitHub, servicio `google-calendar`); el **access token** solo vive en
  memoria del proceso. Nada en SQLite, TOML ni logs.
- `disconnect` revoca en Google (`POST /revoke`) tras confirmación y borra
  el llavero; `--local-only` solo borra el llavero.

### Modelo: extender `calendar_entries`

Una entrada sigue siendo una fila de `calendar_entries`; la migración 0011
añade columnas (no destructiva):

- `location`, `time_zone` (IANA original), `origin` (`local` / `google`),
  `google_calendar_id`, `google_etag`, `google_updated`, `html_link`,
  `status`, `recurring_event_id`, `sync_state`, `date_source`
  (`confirmed` / `user`) y `hidden`.
- `notes` es la descripción.
- Para eventos de día completo, `ends_at` es la medianoche del día
  **exclusivo** final, como en Google.
- Tres orígenes visibles: **local**, **importado de Google** y **creado en
  SENTRI y publicado** (`origin = local` con `google_event_id`).
- Tablas nuevas: `google_calendars` (estado de sincronización por
  calendario: `syncToken`, ventana, errores, *backoff*), `calendar_conflicts`
  (las dos versiones de un evento en conflicto) y `app_meta` (identificador
  de instalación para ids idempotentes).

### Zonas horarias

- Dependencia `chrono-tz` (base IANA embebida) para convertir hora local de
  una zona ↔ instante, con horario de verano: hora inexistente = error,
  ambigua = la primera.
- Los instantes siguen en UTC; la zona original se conserva y se muestra.
  Los días completos nunca se convierten a una hora.

### Google → SENTRI (incremental)

- `events.list` del calendario principal con `singleEvents=true` (las
  recurrencias llegan como instancias con `recurringEventId`).
- Primera sincronización: ventana configurable (por defecto 30 días atrás y
  365 adelante) paginada de 250 en 250; se guarda `nextSyncToken` solo al
  terminar todas las páginas (una interrupción repite la completa, que es
  idempotente).
- Después: solo `syncToken` (Google prohíbe combinarlo con `timeMin` y
  `timeMax`).
- **410** → borra el token y hace una completa que barre los eventos
  importados que ya no existen. Las entradas con cambios locales nunca se
  borran: se marcan.
- Automática cada 30 minutos al abrir el calendario (configurable), en
  segundo plano. Errores con *backoff*; 403/429 de cuota respetan el
  reintento.

### SENTRI → Google (solo con confirmación)

- Ninguna escritura remota sin confirmación explícita (TUI: diálogo que
  nombra Google Calendar; CLI: `y` interactivo o `--yes`).
- Publicar usa un **id propio** (`sentri` + id de instalación + id de
  entrada, en base32hex): se guarda antes de enviar, y un reintento recibe
  409 y se vincula al existente. Sin duplicados.
- `sendUpdates=none`: SENTRI nunca envía invitaciones. Las invitaciones de
  otros (no organizador) no se editan ni borran desde SENTRI.
- Editar: los cambios se guardan en local (`modified`) y se envían con
  «publicar cambios». SENTRI lee el evento remoto y lo compara con el `etag`
  guardado; si cambió, hay conflicto. Si no, `PUT` con `If-Match` (412 =
  conflicto).
- Borrar en local no borra en Google. Una entrada vinculada borrada en
  local queda oculta para que la sincronización no la reimporte. Borrar en
  Google es otra acción, con su propia confirmación.

### Conflictos

- Si los dos lados cambiaron, se guardan ambas versiones en
  `calendar_conflicts`, se listan los campos distintos y el usuario elige
  por campo (local o Google). Si la combinación necesita escribir en Google,
  se pide confirmación.
- Eliminado en Google con cambios locales: la entrada se conserva como
  `remote_deleted`; se puede desvincular (quedarse en local) o volver a
  publicar.

### Oportunidades → eventos

- «Agregar al calendario» abre un formulario (título, descripción con el
  enlace original, ubicación, fecha, horas, zona, día completo, destino
  local o Google). Se rellena solo con fechas confirmadas de la oportunidad;
  sin fecha el usuario la escribe y queda como `date_source = user`. No se
  estima nada.

## Alternativas descartadas

- Un calendario propio `SENTRI Opportunities` con `calendar.app.created`:
  no permite ver tus eventos, que es parte del objetivo.
- Guardar el refresh token cifrado en un fichero: reimplementar un llavero.
- Sincronización bidireccional automática: podría borrar o sobrescribir sin
  que lo decidas.
- `PATCH`: Google desaconseja su coste (3 unidades) y su documentación de
  `If-Match` solo cubre `update`.
- Expandir recurrencias en local (RRULE): duplicaría la lógica de Google;
  las instancias ya llegan expandidas.

## Consecuencias

- Dependencias nuevas: `chrono-tz` y `getrandom` (PKCE y `state`).
- La integración es opcional: sin conectar, el calendario funciona como
  antes y sin conexión.
- Los calendarios distintos del principal quedan para una fase posterior
  (la tabla `google_calendars` ya los admite).
- El índice único sobre `google_event_id` impide, de momento, el mismo
  evento en dos calendarios.
