# Calendario

SENTRI tiene **un solo calendario**, local (tabla `calendar_entries`), que
puede conectarse a tu **Google Calendar**. Funciona sin conexión: Google es
una fuente y un destino opcionales, nunca un requisito para abrir SENTRI.

Añadir algo al calendario **no equivale a inscribirse**: solo registra
fechas. Las decisiones están en
[ADR-0012](adr/0012-google-calendar-integration.md).

## Entradas

| Tipo | Origen |
|---|---|
| Event | Inicio de un evento, conferencia, meetup, hackathon… |
| Deadline | Fecha límite de postulación o inscripción |
| Course starts / Course ends | Inicio / fin de cursos y formaciones |
| Reminder | Creado a mano (`remind …`) |
| Personal | Creado a mano o importado de Google |

Cada entrada guarda título, descripción, lugar, inicio y fin (en UTC),
«todo el día», **zona IANA** opcional, su **origen** y su **estado de
sincronización**:

| Marca | Origen |
|---|---|
| `▪` | Solo en SENTRI |
| `↑` | Creada en SENTRI y publicada en Google |
| `G` | Importada de Google Calendar |
| `·` | Sugerencia: fecha de una oportunidad aún no añadida |
| `!` | Requiere atención (cambiada aquí, en conflicto o borrada en Google) |

| Estado | Significado |
|---|---|
| `local` | Solo en SENTRI |
| `synced` | Igual que en Google |
| `modified` | Cambiada aquí; `p` envía los cambios |
| `conflict` | Cambiada aquí y en Google; elige campo por campo |
| `remote_deleted` | Borrada en Google; se conserva aquí |

## Fechas y zonas horarias

- Los instantes se guardan en **UTC** y se muestran en **tu zona**
  (`[profile] timezone` o la del sistema). Si la entrada tiene otra zona, el
  detalle muestra también la hora allí («10:00 (17:00 in Europe/Madrid)»).
- Las horas que escribes se interpretan en la zona del campo *Zone* (o la
  tuya): SENTRI **nunca supone UTC**. Una hora que no existe por el cambio de
  horario (DST) es un error; una ambigua usa la primera.
- **Todo el día** nunca se convierte en horas: se guarda la fecha (medianoche
  UTC, mostrada en ese mismo día) con fin **exclusivo**, como Google
  (`2026-12-24` → `2026-12-27` son tres días: 24, 25 y 26).
- Eventos que cruzan la medianoche o duran varios días: indica *End date*.
- Eventos recurrentes de Google: se importan como instancias
  (`singleEvents=true`), cada una con su `recurring_event_id`. Editar la serie
  se hace en Google.

## TUI (sección Calendar)

| Tecla | Acción |
|---|---|
| `←` `→` `h` `l` | Día anterior / siguiente |
| `↑` `↓` `k` `j` | Semana (vista mes) o día |
| `<` `>` | Periodo anterior / siguiente |
| `t` | Hoy |
| `v` | Vista: mes → semana → día → agenda |
| `J` `K` | Elegir entrada del día |
| `Enter` | Detalle de la entrada (o de la oportunidad, en una sugerencia) |
| `n` | Nuevo evento (formulario completo) |
| `+` | Entrada rápida: `18:00-20:00 Rust meetup`, `remind Enviar CV`, `Estudiar` |
| `e` | Editar en el formulario (conserva lugar, descripción y zona) |
| `a` | Revisar y añadir el evento de una oportunidad |
| `p` | Publicar en Google (pide `y`) |
| `x` | Borrar (pide confirmación; ver abajo) |
| `o` | Abrir el evento en Google Calendar en el navegador |
| `g` | Sincronizar ahora (lee de Google; no escribe) |

En el detalle (`Enter`): `e` editar, `p` publicar, `x` borrar, `o` abrir,
`r` resolver un conflicto, `u` dejarla solo en SENTRI, `i` ver la
oportunidad.

El pie del calendario muestra la conexión, la última y la próxima
sincronización, el error y el reintento si falló, y las entradas pendientes.
Todo sale de la base local: dibujar nunca consulta a Google.

### Formulario

Campos: *Title*, *Date* (`YYYY-MM-DD`), *Start* y *End* (`HH:MM`; sin
*Start* es de todo el día), *End date*, *Zone*, *Location* y
*Description*. `Tab`/`↑↓` cambia de campo, `Enter` guarda, `Esc` cancela.

Si Google está conectado aparece **«also in Google Calendar»** (`Space`).
Aun marcado, al guardar se pregunta otra vez: `y` aquí y en Google, `n` solo
aquí. Si la publicación falla, la entrada queda guardada aquí como pendiente.

### Añadir una oportunidad («Agregar al calendario»)

`a` (en el feed, el detalle o una sugerencia) abre el formulario con lo que
publicó la fuente: título, tipo, lugar, una descripción con el resumen y el
**enlace original**, y la fecha:

- Evento o curso: su inicio (y fin si es un evento).
- Si no, su fecha límite.
- **Sin fecha publicada, el campo queda vacío**: SENTRI no inventa fechas ni
  horas; debes escribirla.

Si guardas sin tocar la fecha, queda como **confirmada** (publicada por la
fuente, se guarda el instante exacto). Si la cambias o la escribes tú, queda
como **introducida por ti** y el detalle lo indica. Repetirlo actualiza la
misma entrada (una por oportunidad y tipo), no la duplica.

`sentri schedule ID` sigue añadiendo de golpe todas las fechas publicadas.

## CLI

```sh
sentri calendar                      # próximas entradas (30 días; --days N)
sentri calendar list                 # con id, origen y estado
sentri calendar auth status          # cliente, keyring, conexión, última sync
sentri calendar auth connect         # abre el navegador (Ctrl-C cancela)
sentri calendar auth disconnect      # revoca en Google y lo olvida aquí (pregunta)
sentri calendar auth disconnect --local-only
sentri calendar sync                 # lee cambios de Google; nunca escribe
sentri sync                          # igual (fuentes aparte: sentri fetch)
sentri calendar create "Rust meetup" --date 2026-12-20 --start 18:00 --end 20:00 \
  --zone America/Lima --location "Lima" [--google]
sentri calendar add 42 [--date …]    # revisa el evento de la oportunidad 42
sentri calendar publish 7            # crea o actualiza en Google (pregunta)
sentri calendar delete 7 [--google]  # aquí; con --google también en Google (pregunta)
sentri calendar open 7               # abre el evento en el navegador
sentri calendar pending              # cambiadas aquí, en conflicto, borradas en Google
sentri calendar resolve 7            # muestra ambas versiones
sentri calendar resolve 7 --take-google title,start
sentri calendar unlink 7             # solo en SENTRI; nada cambia en Google
sentri calendar-doctor               # diagnóstico de la configuración
```

Lo que escribe en Google pide confirmación en la terminal; sin terminal se
niega salvo `--yes`.

## Conectar Google Calendar

### 1. Proyecto en Google Cloud (una vez)

1. En <https://console.cloud.google.com/> crea un proyecto (p. ej.
   `sentri-personal`).
2. *APIs & Services → Library*: habilita **Google Calendar API**.
3. *Google Auth Platform → Branding / Audience*: tipo **External**, estado
   **Testing**, y añade tu cuenta en *Test users*.
4. *Data Access*: añade el scope
   `https://www.googleapis.com/auth/calendar.events`.
5. *Clients → Create client*: tipo **Desktop app**. Descarga el JSON.

> En estado *Testing*, Google **caduca la autorización a los 7 días**:
> tendrás que volver a ejecutar `auth connect`. Publicar la app (o
> verificarla) quita ese límite; para un uso personal basta con reconectar.

### 2. Credenciales del cliente

Una de dos (las variables tienen prioridad):

```sh
export SENTRI_GOOGLE_CLIENT_ID="…apps.googleusercontent.com"
export SENTRI_GOOGLE_CLIENT_SECRET="…"
```

o el JSON descargado en `~/.config/sentri/google-oauth.json` con
`chmod 600`. `sentri calendar-doctor` comprueba que exista, sea legible solo
por ti y sea un cliente *Desktop app*, sin mostrar el secreto.

El *client secret* de una app de escritorio **no es un secreto de backend**
(Google lo trata como público, porque viaja con la app); la seguridad del
flujo la dan PKCE y `state`. Aun así no se imprime, y **ninguna credencial
real va en el repositorio**.

### 3. Autorizar

```sh
sentri calendar auth connect
```

SENTRI abre el navegador en la pantalla de consentimiento de Google y espera
la respuesta en `http://127.0.0.1:<puerto aleatorio>` (loopback). Usa
**PKCE (S256)** y un **`state`** aleatorio; una respuesta con otro `state` se
rechaza. El servidor local se cierra al terminar, al cancelar (Ctrl-C) o a
los 5 minutos.

El **refresh token** se guarda en el keyring del sistema (servicio
`google-calendar`: Secret Service en Linux, Keychain en macOS, Administrador
de credenciales en Windows; Termux no tiene keyring, así que allí Google
Calendar no está disponible). El token de acceso solo vive en memoria. Ninguno
se guarda en SQLite, en ficheros de configuración, en ficheros temporales ni
en logs. Sin keyring disponible no se conecta (no hay alternativa en texto
plano).

### Permisos

Se pide un único scope, **`calendar.events`** («ver y editar eventos de
todos tus calendarios»): es el mínimo que permite leer tu calendario
principal y crear/editar tus eventos. SENTRI **no** pide acceso a la lista ni
a la configuración de tus calendarios, ni a Gmail, ni a contactos. Lo que hace
con ese permiso:

- **Leer** eventos del calendario configurado (`[calendar] google_calendar`,
  `primary` por defecto).
- **Escribir** solo cuando tú lo confirmas (publicar, enviar cambios, borrar
  en Google), con `sendUpdates=none`: los invitados no reciben correos.

### Desconectar

```sh
sentri calendar auth disconnect             # revoca en Google y borra el token local
sentri calendar auth disconnect --local-only
```

También puedes retirar el acceso en <https://myaccount.google.com/permissions>.
Los eventos ya importados se quedan en SENTRI.

## Sincronización

- **Lectura (Google → SENTRI).** La primera vez lee una ventana
  (`sync_past_days` hacia atrás y `sync_future_days` hacia delante). Después
  es **incremental** con el `syncToken` de Google: solo trae cambios. Si
  Google responde `410 Gone` (token caducado), hace una sincronización
  completa. Pagina los resultados y guarda el `etag` de cada evento.
- **Escritura (SENTRI → Google)** solo con una acción tuya y confirmada. Es
  **idempotente**: el id del evento en Google se deriva de la instalación y
  de la entrada, así que reintentar no crea duplicados. Las actualizaciones
  usan `If-Match` con el `etag`: si el evento cambió en Google entretanto, no
  se sobrescribe y se registra un conflicto.
- **Automática** cada `auto_sync_minutes` (30 por defecto; `0` la desactiva)
  mientras la TUI está abierta: en segundo plano, solo lectura, nunca al
  dibujar y nunca antes de mostrar la primera pantalla.
- **Errores**: sin red, 401/403, límites de cuota (`403 rateLimitExceeded`,
  `429`) se registran con un reintento exponencial (hasta 6 h, o el
  `Retry-After` de Google). Un fallo **nunca borra entradas locales**.

### Conflictos

Si una entrada cambió aquí y en Google desde la última sincronización, SENTRI
**conserva las dos versiones** y la marca en conflicto. En el detalle, `r`
muestra los campos que difieren y eliges cuál conservar en cada uno (`Space`
alterna, `g` todo de Google, `m` todo tuyo). El resultado se aplica **solo
aquí**; si tu versión debe ganar en Google, publícala después con `p`.

Si un evento se borra en Google:

- Importado y sin cambios aquí: se quita de SENTRI.
- Creado en SENTRI: se desvincula y se queda aquí como local.
- Con cambios locales: se conserva marcado como «borrado en Google».

### Borrar

Borrar aquí **no autoriza** a borrar en Google. Para una entrada que está en
Google, `x` pregunta:

- `l`: quitarla solo de SENTRI (se oculta; Google no cambia y no vuelve a
  importarse).
- `G`: borrarla **también en Google Calendar**.

Los eventos que organiza otra persona (invitaciones) son de solo lectura:
SENTRI nunca los edita ni los borra en Google.

## Configuración

```toml
[calendar]
week_start = "monday"         # o "sunday"
default_view = "month"        # month | week | day | agenda
google_calendar = "primary"   # id del calendario de Google
sync_past_days = 30           # ventana de la primera sincronización
sync_future_days = 365
auto_sync_minutes = 30        # 0 = solo manual; mínimo 5
```

## Limitaciones

- Un calendario de Google a la vez (`primary` por defecto).
- Los eventos recurrentes se ven como instancias; la serie se edita en Google.
- Sin invitados ni recordatorios: SENTRI no envía invitaciones.
- En estado *Testing* hay que reconectar cada 7 días.
- La política `sync_policy` (presencial en tu ciudad, virtual, viajes) sigue
  sugiriendo qué publicar, pero publicar es siempre manual.
