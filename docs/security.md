# Seguridad

Todo contenido externo es **no confiable**: se descarga con límites, se
sanea antes de guardarse y nunca se ejecuta.

## Peticiones salientes (anti-SSRF)

`sentri-sources::SafeClient` es el cliente HTTP de las fuentes. La única
excepción es el cliente de Google Calendar (`sentri_sources::google`), que
solo habla con las URLs fijas de Google por HTTPS, no sigue redirecciones,
tiene timeouts cortos y limita las respuestas a 8 MB:

| Protección | Detalle |
|---|---|
| Esquemas | Solo `http` y `https`. Sin credenciales en la URL. |
| Direcciones | Solo IPs públicas. IPv4: se bloquean loopback, privadas, link-local (incl. `169.254.169.254` de metadatos cloud), CGNAT `100.64.0.0/10` (Tailscale), multicast, reservadas, documentación, relay 6to4. IPv6: **lista blanca** de `2000::/3` menos `2001::/23`, `2001:db8::/32`, `2002::/16` y `3fff::/20`; las IPv4-mapped se validan como IPv4. |
| DNS rebinding | Un resolver propio filtra las direcciones; la conexión usa solo las IPs ya validadas. |
| Literales IP | Se validan antes de conectar (incluye formas como `0x7f000001`). |
| Redirecciones | Máximo configurable; cada salto se valida igual que la URL inicial; nunca de https a http. Las peticiones con cabeceras de autenticación no siguen redirecciones, para no reenviar credenciales a otro origen. |
| Proxies | Se ignoran los proxies del sistema para que no eludan las comprobaciones. |
| Tamaño | `max_body_bytes` por respuesta, comprobado en streaming. |
| Tipo | Lista blanca de `Content-Type` (HTML, XML, feeds, JSON, iCal, texto). |
| Tiempo | Timeout total y de conexión. |
| Identidad | `User-Agent: sentri/<versión>`, sin datos personales. |

## Texto externo

`sentri_core::text::clean` elimina caracteres de control (incluido `ESC`, que
permitiría inyectar secuencias ANSI en la terminal), caracteres bidi/zero-width
y limita longitudes. Las URLs de imagen solo se aceptan con `https://`.

## Secretos

- Nunca en el repositorio ni en `config.toml`: la configuración solo guarda el
  **nombre** de la variable de entorno (`token_env`).
- El token de GitHub puede guardarse en el almacén de secretos del sistema
  (Linux: Secret Service, es decir GNOME Keyring o KWallet; macOS: Keychain;
  Windows: Administrador de credenciales) con `sentri github auth set`. En
  Android (Termux) no hay almacén: solo `token_env`. Se
  lee sin eco o por stdin, nunca como argumento; no hay respaldo en texto
  plano si el llavero no está disponible.
- El refresh token de Google Calendar vive en el mismo almacén de secretos
  (servicio `google-calendar`); el token de acceso solo en memoria. Ninguno
  va a SQLite, `config.toml`, ficheros temporales ni logs, y su `Debug`
  imprime `<redacted>`. Sin keyring no se conecta (no hay respaldo en texto
  plano).
- `.gitignore` excluye `*.db`, `.env`, `*.secret` y `secrets/`.
- Los logs nunca incluyen tokens ni cabeceras de autorización.

## Datos personales

- Base de datos y backups con permisos `0600` desde su creación; directorio `0700`.
- El perfil reutilizable para inscripciones (fase 10) es opcional campo a campo.
- Las respuestas del onboarding (GitHub, ubicación, ámbitos, intereses) viven
  solo en `config.toml`; únicamente el usuario de GitHub sale del equipo, hacia
  la API pública de GitHub y sin token. Detalle en [privacy.md](privacy.md).
- `config.toml` se escribe en un fichero temporal que luego se renombra, tras
  validar el documento completo: una interrupción nunca lo deja a medias.
- Ninguna acción externa (inscribirse, postular, aceptar términos, pagar,
  adjuntar documentos, publicar) se ejecuta sin confirmación explícita.

## Plataformas

Sin scraping de LinkedIn ni X, sin cookies de sesión de cuentas personales
(ver [ADR-0004](adr/0004-no-scraping-of-restricted-platforms.md)).

## GitHub

- Solo lectura: ningún POST, PATCH ni DELETE; ningún permiso de escritura.
- El token vive en el llavero del sistema o en la variable de entorno que
  nombra `token_env` (que tiene prioridad). No se guarda en `config.toml`,
  SQLite, logs ni ficheros temporales, no se muestra (su `Debug` imprime
  `<redacted>`), y la configuración rechaza valores con forma de token. Se envía solo a `api.github.com` y, para
  repos privados, a `raw.githubusercontent.com`; las peticiones a la API no
  siguen redirecciones.
- Los privados exigen `include_private = true` y token; los repos de otros
  dueños se descartan del listado.
- Open Source y Contributions tampoco escriben: seguir, ignorar, guardar,
  descartar y las notas son locales; las estrellas solo se leen; nunca se
  comenta, asigna, cierra ni abre un issue o PR.
- Todo dato de GitHub se trata como no confiable: URLs solo `https`, textos
  saneados, manifiestos de 512 KB como máximo y nunca ejecutados.

## Google Calendar

- OAuth 2.0 para apps instaladas: redirección **loopback**
  (`127.0.0.1`, puerto aleatorio), **PKCE S256** y **`state`** aleatorio
  comparado en tiempo constante; una respuesta con otro `state` se rechaza.
  El servidor local acepta una sola respuesta, caduca a los 5 minutos y se
  cierra al terminar o cancelar.
- El *client secret* de una app de escritorio no es confidencial (Google lo
  asume público); aun así no se imprime y ninguna credencial real está en el
  repositorio. Se lee de `SENTRI_GOOGLE_CLIENT_ID`/`SECRET` o del JSON con
  permisos `0600`.
- Un único scope, `calendar.events`. Solo se escribe en Google tras una
  confirmación explícita (publicar, enviar cambios, borrar en Google), con
  `sendUpdates=none`. Borrar aquí nunca borra en Google; las invitaciones de
  otros no se editan ni se borran.
- Las actualizaciones usan `If-Match`: un cambio hecho en Google entretanto
  no se sobrescribe, se convierte en conflicto. Un fallo de sincronización no
  borra entradas locales.
- Lo que llega de Google se trata como no confiable: textos sin caracteres de
  control ni bidi, enlaces solo `https`, zonas validadas contra la base IANA.
- Los tests usan servidores simulados (wiremock): ninguno escribe en un
  calendario real.
- Desconectar (`sentri calendar auth disconnect`) revoca el token en Google y
  lo borra del keyring.

## Perfil de GitHub e IA

- La card de perfil nunca muestra direcciones IP: si la ubicación, la empresa
  o la bio públicas de GitHub contienen una, ese campo no se muestra.
- SENTRI no usa IA al ejecutarse y no envía datos a servicios de IA
  ([AI_USAGE.md](../AI_USAGE.md)).
