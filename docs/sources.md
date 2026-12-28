# Investigación de fuentes

Fecha de la revisión: **2026-11-17**. Las políticas de las plataformas cambian
con frecuencia; cada conector debe revalidarse al implementarse. Las entradas
marcadas con *(verificar)* se basan en conocimiento previo y no se han
contrastado en esta revisión.

Leyenda de viabilidad: ✅ integrar · 🟡 integrar con condiciones · ❌ no integrar
automáticamente (usar `sentri add`).

## Fuentes principales

### Reddit — ❌ (cambio reciente)

| Aspecto | Situación |
|---|---|
| API oficial | Data API con OAuth2. Desde nov-2025 requiere aprobación manual (*Responsible Builder Policy*). Reddit dejó de aceptar nuevas solicitudes de acceso tras el 31-oct-2026; el acceso público restante termina en marzo de 2027. |
| RSS | **Retirado el 13-nov-2026.** Reddit indica que no hay reemplazo para uso fuera de comunidades que moderas. |
| JSON sin autenticar | Bloqueado/limitado en 2026; además no es una vía permitida. |
| Uso comercial | Requiere contrato. Uso académico: *Reddit for Researchers*. |

**Decisión:** no se implementa conector de Reddit. Las publicaciones de Reddit
se incorporan con `sentri add URL` (la extracción de metadatos funciona sobre
la página pública). Si en el futuro se obtiene acceso aprobado, el conector
encaja en el trait `Connector` sin cambios en el resto del sistema.

Fuentes: [TechRepublic](https://www.techrepublic.com/article/news-reddit-rss-public-api-shutdown/),
[The Next Web](https://thenextweb.com/news/reddit-rss-feeds-shut-down-old-reddit-ai-scraping),
[ppc.land](https://ppc.land/reddit-to-halt-public-data-api-access-in-march-2027-as-14-000-apps-register/).

### LinkedIn — ❌

| Aspecto | Situación |
|---|---|
| API oficial | Las APIs de empleos, búsqueda y feed están restringidas a partners aprobados *(verificar)*. La API abierta (*Sign In with LinkedIn*, *Share*) no permite leer ofertas ni eventos. |
| RSS | No disponible. |
| Scraping | Prohibido por el User Agreement; riesgo real de bloqueo de cuenta. |

**Decisión:** sin conector; pendiente de una vía oficial autorizada (revisado
el 2026-11-29: la *Job Posting API* solo publica ofertas y no acepta nuevos
partners). Alternativas: `sentri add` con el enlace de la oferta (solo
metadatos públicos `og:*`), y fuentes de empleo autorizadas (ver *Empleo
global*).
Nunca se usan cookies de sesión ni credenciales de la cuenta personal.

### X / Twitter — 🟡 (de pago, desactivado por defecto)

| Aspecto | Situación |
|---|---|
| API oficial | API v2. Desde feb-2026 el modelo por defecto es *pay-per-use* y no hay nivel gratuito para nuevos desarrolladores. Se cobra por recurso devuelto (~0,005 USD por post leído según fuentes secundarias). |
| RSS | No disponible. |
| Scraping | Prohibido por los términos. |

**Decisión:** conector opcional futuro que requiera un *bearer token* del usuario
y un tope de gasto configurable (`max_reads_per_day`). Desactivado por defecto.
Mientras tanto: `sentri add`.

Fuentes: [postproxy.dev](https://www.postproxy.dev/blog/x-api-pricing-2026/),
[opentweet.io](https://opentweet.io/answers/is-the-x-api-free-in-2026).

### Google Search / Web — 🟡

| Aspecto | Situación |
|---|---|
| Custom Search JSON API | Cerrada a nuevos clientes; se apaga el **1-ene-2027**. No se usará. |
| Sucesor | Vertex AI Search (de pago, limitado a dominios configurados). |
| Alternativas | Brave Search API (clave, de pago *(verificar)*), SearXNG autoalojado (JSON propio). |

**Decisión:** conector de búsqueda web genérico contra **SearXNG** (instancia
propia en el PC o VPS) como opción recomendada, y Brave Search como opción con
clave. Ninguno es obligatorio.

Fuentes: [Firecrawl](https://www.firecrawl.dev/blog/google-search-json-api-alternative),
[Brave](https://brave.com/learn/google-api-shutdown/).

## Otras fuentes

| Fuente | API / feed | Auth | Viabilidad | Notas |
|---|---|---|---|---|
| **RSS/Atom genérico** | RSS 2.0, Atom, JSON Feed | No | ✅ | Base para blogs, portales de becas (muchos son WordPress: `/feed`), universidades, comunidades. |
| **GitHub** | REST v3 / GraphQL v4 | Opcional (token) | ✅ | Búsqueda de repos e issues `good first issue`. Sin token: 10 req/min en *search*; con token: 30 req/min. Guardar solo metadatos. |
| **GitHub Trending** | Sin API; su `robots.txt` cierra `?since=` (semana y mes) | No | ✅ vía JSON publicado | Revisado el 2026-12-27. Se lee [isboyjc/github-trending-api](https://github.com/isboyjc/github-trending-api) (MIT, diario): conector `github` con `target = "trending"` y `query = "weekly"`/`"monthly"`, con un lenguaje opcional (`"weekly rust"`); `"weekly"` incluye también tus lenguajes principales. OSSInsight cerró su API el 2026-12-04. |
| **Hacker News** | API oficial Firebase + Algolia HN Search | No | ✅ | Hilos *Who is hiring?*, *Show HN*. Sin límites publicados; ser conservador. |
| **Devpost** | Sin API pública documentada *(verificar)* | — | ✅ | Endpoint JSON no documentado, permitido por `robots.txt`; ver *Eventos, hackathons y competiciones*. |
| **Luma** | iCal por calendario; API oficial solo para organizadores con plan de pago *(verificar)* | No (iCal) | ✅ | Suscribirse a los `.ics` de calendarios públicos de comunidades. Requiere conector **iCalendar**. |
| **GDG / Google Developer Groups** | Plataforma Bevy (gdg.community.dev); feeds/iCal por capítulo *(verificar)* | No | 🟡 | GDG Cusco: si el capítulo expone iCal, usar conector iCalendar; si no, `sentri add`. |
| **Eventbrite** | API oficial con token; la búsqueda pública de eventos fue retirada (2020) | Sí | 🟡 | Solo eventos por organizador/venue conocido. |
| **Meetup** | API GraphQL; requiere suscripción Meetup Pro *(verificar)* | Sí | 🟡 | Alternativa: iCal de cada grupo, si está disponible. |
| **HackerEarth** | API pública de challenges retirada *(verificar)* | — | ❌ | `sentri add`. |
| **Kaggle** | API oficial (token de usuario) | Sí | ✅ | Listado de competiciones. |
| **Coursera** | API de catálogo restringida a partners/afiliados *(verificar)* | Sí | 🟡 | `sentri add` o feeds de blog. |
| **edX** | Discovery API para partners *(verificar)* | Sí | 🟡 | Igual que Coursera. |
| **freeCodeCamp** | RSS de noticias (`/news/rss`) | No | ✅ | Vía conector RSS. |
| **Microsoft Learn** | Catalog API pública (`learn.microsoft.com/api/catalog`) | No | ✅ | Cursos, rutas y certificaciones con metadatos ricos. |
| **AWS Training / Skill Builder** | Sin API pública *(verificar)* | — | ❌ | Blogs RSS de AWS para anuncios. |
| **Google Cloud Skills Boost** | Sin API pública *(verificar)* | — | ❌ | Blog RSS de Google Cloud. |
| **Portales de becas** | RSS (WordPress) en muchos casos | No | ✅ | Configurables como fuentes RSS. PRONABEC/CONCYTEC: revisar si publican feeds; si no, `sentri add`. |
| **Voluntariados** | Variable (UN Volunteers, Idealist…) *(verificar)* | — | 🟡 | Evaluar caso por caso. |
| **Empleo remoto** | Remotive API (✅ integrada), Arbeitnow API (🟡 en evaluación), RemoteOK API, We Work Remotely RSS *(verificar ToS)* | No | ✅ | Ver *Empleo global*. |
| **Empleo por empresa** | Greenhouse / Lever / Ashby job board APIs públicas | No | ✅ | Seguir empresas concretas. |
| **Empleo Perú** (Computrabajo, Bumeran) | Sin API pública *(verificar)* | — | ❌ | `sentri add`. |

## Ecosistema tech peruano (revisión 2026-11-17)

| Fuente | Acceso usado | Auth | Estado | Notas |
|---|---|---|---|---|
| **Peruanos.dev** | API JSON pública `https://www.peruanos.dev/api/{events,communities,projects,cfs}` | No | ✅ probado contra la API real | Directorio abierto; eventos, comunidades, proyectos open source y Call for Speakers. Solo lectura. |
| **GDG Community** | Página de capítulo + JSON-LD `Event` de cada evento | No | ✅ conector existente | `gdg.community.dev/api/` está prohibido por `robots.txt`; se leen las páginas públicas de los capítulos configurados. |
| **hack0.dev** | Listado `/eventos` + JSON-LD `Event` de cada evento | No | ✅ probado con páginas públicas | No hay API, RSS ni iCal públicos; `/api/` está prohibido por `robots.txt`. Filtra eventos de Perú y limita las páginas por ejecución. |
| **dev.events** | Listado `/meetups/SA/PE` con un JSON-LD `Event` por evento | No | ✅ probado 2026-11-18 (16 eventos: PyDay Lima, DevFest Tacna, AWS Student Community Day…) | `robots.txt` permite todo a agentes normales. Una sola petición por ejecución; no se visitan páginas de detalle. |
| **Get on Board** | API JSON pública `https://www.getonbrd.com/api/v0/categories/{categoría}/jobs?country_code=PE` | No | ✅ probado 2026-11-18 (32 empleos de programación abiertos a Perú) | API documentada en `api-doc.getonbrd.com` para datos ya públicos. Solo lectura: SENTRI nunca postula por ti. |

### Peruanos.dev

La API es pública, sin autenticación, y devuelve **arrays JSON sin envoltorio**.
El conector `kind = "peruanos"` elige el endpoint con `target` y admite una `url`
base o una URL `/api/...` completa (útil para filtros y pruebas):

```toml
[[sources]]
name = "peruanos-events"
kind = "peruanos"
target = "events"   # events | communities | projects | cfs
category = "event"
max_items = 50
```

| Endpoint | Campos observados (2026-11-17) | Observaciones |
|---|---|---|
| `GET /api/events` | `title, description, date, time, location, city, type, image_url, registration_url, tags, organizer` | 11 elementos. `date` es `YYYY-MM-DD`, `time` `HH:MM`. No hay fin, zona horaria, precio ni moneda. |
| `GET /api/communities` | `name, description, logo_url, city, topics, contact{email,website,socialMedia{...}}` | 32 elementos. `website` y los enlaces sociales pueden faltar o estar vacíos. |
| `GET /api/projects` | Objetos de repositorio de GitHub REST | 3 elementos. Identidad canónica: `html_url` (deduplica con el conector GitHub). |
| `GET /api/cfs` | `id, title, community, description, event_date, deadline, cfs_url, website_url, image_url, location, city, type, topics, status` | 3 elementos. `deadline` y `event_date` son fechas separadas. |

- **Filtros del servidor:** `?city=lima` y `?type=presencial` funcionan
  (`presencial`, `virtual`, `hibrido`); en la revisión solo había eventos
  `Presencial`, por lo que `virtual`/`hibrido` devolvieron 0. SENTRI importa
  todos y filtra por ciudad/modalidad en la TUI para no depender de los valores
  actuales del servidor.
- **Zona horaria:** las horas de Peruanos.dev no incluyen offset. Se interpretan
  como hora estándar del Perú (UTC-5, sin horario de verano). Un plazo sin hora
  se mantiene abierto hasta el final del día peruano.
- **Datos opcionales:** un campo ausente o vacío nunca descarta el elemento; las
  fechas inválidas se dejan desconocidas en vez de inventarlas.
- **Proyectos:** se reutiliza el parser de GitHub, así que el mismo repositorio
  importado por el conector GitHub y por Peruanos.dev es un solo elemento con dos
  *sightings*.
- **Actualización:** sin `ETag`/`Last-Modified` en eventos, comunidades y CFS;
  se hace una petición por ejecución (por defecto cada 120 minutos) y el
  `projects` sí aprovecha validadores condicionales cuando el servidor los envía.
- **Límites:** no se documenta paginación; la API devolvió el conjunto completo.
  La integración es estrictamente de lectura: SENTRI nunca envía datos al sitio.
- **Evidencia de pruebas:** unitarias con respuestas reales recortadas
  (`crates/sentri-sources/src/peruanos.rs`) y de integración con un servidor mock
  (`crates/sentri-app/tests/peru.rs`). La API real se comprobó manualmente el
  2026-11-17; las pruebas automáticas no dependen de la red.

**Limitaciones conocidas:** los eventos no publican fecha de fin ni precio; los
CFS pueden estar vencidos (se conservan y se ordenan por plazo, no se ocultan);
los tipos `virtual`/`hibrido` aún no aparecen en los datos del servidor.

### GDG Community

Se reutiliza el conector `kind = "gdg"` ya existente. Cada instancia apunta a la
página pública de un capítulo (`https://gdg.community.dev/<capítulo>/`), lee los
enlaces de eventos y extrae el JSON-LD `Event` de cada página. El conector omite
eventos pasados y limita las páginas por ejecución. La configuración por defecto
incluye `gdg-cusco`, `gdg-lima` y `gdg-cloud-lima`.

### hack0.dev

`hack0.dev` es un directorio de eventos de Latinoamérica sin API pública. Su
`robots.txt` permite `/eventos` y `/ciudad/...`, pero prohíbe `/api/`. El
conector `kind = "hack0"` lee el listado público y hasta 10 páginas de evento por
ejecución, extrae el JSON-LD `Event` y conserva solo eventos de Perú: exige
`addressCountry` peruano o una ciudad peruana conocida cuando el país falta.
Prefiere la URL de la oferta (`offers.url`, p. ej. Luma) como identidad para
deduplicar con otros conectores. Si el sitio cambia su marcado, no se adivina:
se deja de importar y se usa `sentri add`.

### dev.events

`dev.events` publica por país listados de meetups (`/meetups/SA/PE`) y
conferencias (`/conferences/SA/PE`). Cada listado incluye un bloque JSON-LD por
evento (`EducationEvent`, con fecha, URL, imagen y lugar), así que el conector
`kind = "devevents"` hace **una sola petición** y no abre páginas de detalle. Solo
acepta URLs de `dev.events`. El país viene en `addressRegion`; los eventos en
línea quedan sin país. Algunos eventos en línea del listado de Perú no son
peruanos (p. ej. meetups globales); se conservan porque dev.events los muestra
para Perú.

### Get on Board

Bolsa de empleo tech de Latinoamérica con API pública sin clave. Su
`robots.txt` declara `Content-Signal: search=yes, ai-train=no, use=reference`:
SENTRI solo guarda referencias (título, empresa, enlace, resumen) para uso
personal y nunca entrena modelos con ellas. El conector `kind = "getonboard"`
pide una categoría (`target`, p. ej. `programming`, `machine-learning-ai`,
`data-science-analytics`, `sysadmin-devops-qa`) filtrada por país (`query`, p.
ej. `PE`), de modo que solo llegan trabajos remotos o presenciales abiertos a
ese país. Mapea empresa (nombre, web y logo), modalidad (remoto, híbrido,
presencial), salario publicado (USD/mes) y prácticas (`Internship`).

La fuente `hack0-cusco` lee el listado por ciudad (`/ciudad/cusco`), porque los
eventos de Cusco son pocos y pueden no aparecer en el general.

### Deduplicación entre fuentes

El mismo evento puede llegar de Peruanos.dev, GDG, hack0.dev y dev.events. La
deduplicación usa, en orden: URL canónica (incluida la URL de registro/oferta),
huella de la noticia, **título normalizado del evento con inicio a ±36 h** (cubre
un listado que solo da la fecha y otro que da la hora; un meetup mensual con el
mismo título conserva una entrada por fecha) y `(source_name, external_id)`. Al fusionar se conservan todas las
referencias en `opportunity_sightings` (fuente, URL original, identificador y
fechas de primera/última vez), y la vista de detalles muestra cada fuente. Las
correcciones manuales viven en `opportunity_overrides` y ninguna recolección las
sobrescribe.

## Empleo global (revisión 2026-11-29)

SENTRI busca empleo, prácticas y remoto en todo el mundo. Perú y Cusco suben
en el ranking pero no son filtros obligatorios (ver `[discovery]` en
`docs/configuration.md`). Solo se integran fuentes cuyo acceso y condiciones
permiten el uso de SENTRI: una app personal, no comercial, que guarda
referencias en SQLite y enlaza siempre a la oferta original. **Nunca** se usan
endpoints privados, navegadores simulados, cookies, proxies ni evasión de
bloqueos o límites.

| Fuente | Cobertura | Acceso | Condiciones verificadas | Atribución | Limitaciones | Estado |
|---|---|---|---|---|---|---|
| **Get on Board** | Latinoamérica; remoto o presencial abierto a un país (`country_code`) | API JSON pública sin clave | Ver sección Get on Board; `robots.txt`: `use=reference`, `ai-train=no` | Enlace a la oferta | Una categoría por fuente | ✅ Activa (`kind = "getonboard"`) |
| **Remotive** | Remoto mundial; cada oferta publica dónde se puede residir | API JSON pública sin clave (`remotive.com/api/remote-jobs`) | README oficial y aviso legal en cada respuesta: el acceso existe "so that developers can share our jobs further"; máx. ~4 peticiones/día; no reenviar a otros portales (Jooble, Google Jobs, LinkedIn…); no usar las ofertas para captar registros | **Enlazar a la URL de Remotive y mencionar Remotive** (SENTRI abre esa URL y muestra la plataforma) | Retraso de 24 h; la API gratuita devolvió 16 ofertas e ignoró `limit` y `category` (2026-11-29); sin ubicación de oficina | ✅ Activa (`kind = "remotive"`), 1 petición cada 6 h como mínimo |
| **Himalayas** | Remoto mundial, filtrable por país y nivel | API JSON pública sin clave (`himalayas.app/jobs/api/search`) | Documentación y términos leídos el 2026-12-26: mostrar las ofertas solo en apps propias, no reenviarlas a otros portales, no mostrar ofertas vencidas | **Enlazar a la oferta en Himalayas y nombrarla como fuente** (SENTRI abre `applicationLink` sin cambios y muestra la plataforma) | 20 ofertas por página; SENTRI lee 3 como máximo | ✅ Activa (`kind = "himalayas"`) |
| **Arbeitnow** | Europa (sobre todo Alemania) | API JSON pública sin clave | Pide enlazar a Arbeitnow; uso comercial con tarifa. Sus términos generales licencian solo "transitory viewing" y prohíben copiar o espejar el contenido | Enlace a Arbeitnow | Ambigüedad sobre guardar ofertas localmente | 🟡 En evaluación: pendiente de confirmación escrita; no implementado |
| **Jooble** | Por país (`pe.jooble.org`, …) | REST `POST jooble.org/api/{clave}`, clave por país, 100 peticiones/día gratis | Los *API Terms of Use* no están publicados donde se pudo leer; los términos del sitio prohíben bots y copiar para republicar | No documentada | Cobertura real de Perú sin confirmar | ⏸ Pendiente de autorización escrita (uso personal, almacenamiento local y visualización) |
| **LinkedIn** | Mundial | Solo *Job Posting API* (para **publicar**, partners aprobados) | "We are currently not accepting new partnerships"; el User Agreement §8.2 prohíbe scraping y bots; `robots.txt` prohíbe el acceso automatizado sin permiso expreso | — | Sin API de lectura | ⏸ Pendiente de una vía oficial autorizada |
| **Indeed** | Mundial (incl. `pe.indeed.com`) | Sin API pública de búsqueda conocida; la documentación de desarrolladores respondió 403 | Términos (2026-09-29): uso personal de búsqueda de empleo; `apis.indeed.com/robots.txt` = `Disallow: /`; `/viewjob` y `/jobs/PE/` prohibidos | — | — | ⏸ Pendiente de una vía oficial autorizada |
| **Glassdoor** | Mundial | Página de desarrolladores respondió 403; no se encontró API abierta | `robots.txt` prohíbe `/api/`, `/graph`, `/search/` | — | Términos no verificados | ⏸ Pendiente de una vía oficial autorizada |
| **Wellfound** | Startups, mundial | Sin API pública (`/api` → 404); solo integraciones ATS para reclutadores | Términos: prohíben copiar contenido "including through… scraping" sin permiso escrito | — | — | ⏸ Pendiente de autorización |
| **JobSpy** | — | Biblioteca Python de scraping | Ver abajo | — | — | ❌ Descartado |
| **Careerjet** | Por país | API v4 para *publishers* web | Prohíbe "Build or maintain an independent job database"; exige IP fija declarada y enviar IP/user-agent del usuario | — | — | ❌ Descartado |

Las plataformas pendientes aparecen como `SourceKind` (`linkedin`, `indeed`,
`glassdoor`, `wellfound`, `jooble`): `sentri add URL` reconoce sus enlaces y,
si se configuran como `[[sources]]`, la recolección informa "pending
authorization" sin hacer ninguna petición. Cuando exista una vía autorizada se
añade un módulo en `sentri-sources` y una rama en `Connector::from_spec`, y se
quita la plataforma de `SourceKind::pending_authorization`; el modelo,
almacenamiento, ranking y TUI no cambian.

### Remotive

```toml
[[sources]]
name = "remotive"
kind = "remotive"
max_items = 50
# target = "software-development"   # categoría (opcional)
# query = "rust"                    # búsqueda (opcional)
```

- **Límite:** SENTRI no pide más de una vez cada 6 h, aunque pulses `u` o
  ejecutes `sentri collect --source remotive`; un fallo también cuenta, para
  que los errores no se conviertan en ráfagas. Mientras tanto se muestran las
  ofertas ya guardadas (la base de datos es la caché).
- **Mapeo:** título, empresa y logo, descripción (HTML → texto), URL original,
  fecha de publicación (sin zona horaria en la fuente: se asume UTC), tipo
  (`full-time`, `contract`… como etiqueta; `internship` → prácticas), etiquetas
  y categoría, modalidad remota y `candidate_required_location` →
  `work_from`. El salario se normaliza (`$57K - $67K` → USD 57 000–67 000): la
  moneda se toma de la documentación de Remotive ("in USD"), el periodo solo si
  está escrito.
- **Elegibilidad:** "Americas, LATAM" está abierta a Perú; "USA" no (resta
  relevancia: "Only open to USA"); "Worldwide" está abierta a todos; una lista
  vacía queda desconocida.

### Himalayas

```toml
[[sources]]
name = "himalayas-github"
kind = "himalayas"
url = "https://himalayas.app/jobs/api/search?country=PE"
query = "@github"               # o "software developer", o "rust|react" (opcional)
# target = "Entry-level"        # fija el nivel; varios separados por comas (opcional)
max_items = 60
```

- **Tu nivel:** sin `target`, la búsqueda sigue `profile.level` (`junior` →
  `Entry-level`, `mid` → `Mid-level`, `senior` → `Mid-level,Senior`…). Con
  `any` llegan todos los niveles.
- **Tus tecnologías:** `query = "@github"` busca, una por una, hasta cuatro
  tecnologías predominantes o recurrentes de tus proyectos (lenguajes,
  runtimes, frameworks y librerías; ver [github.md](github.md)). Hasta que haya
  proyectos analizados no hace ninguna petición.
- **Filtros:** `url` admite cualquier filtro documentado (`employment_type=Intern`,
  `exclude_worldwide`, `timezone`, `sort`…). `country` incluye también las
  ofertas abiertas a todo el mundo. Sin `url` se usa `country=PE`.
- **Niveles:** `Entry-level`, `Mid-level`, `Senior`, `Manager`, `Director`,
  `Executive`.
- **Entrenamiento de IA:** las tareas de etiquetar o evaluar datos se excluyen
  (`ai_training=hide`) salvo que la `url` fije otro valor.
- **Mapeo:** `locationRestrictions` → `work_from` (lista vacía = todo el mundo),
  salario y periodo publicados, `Intern` → prácticas, `Volunteer` →
  voluntariado y `expiryDate` → fecha límite, para que las ofertas vencidas
  bajen en el ranking.

### JobSpy — descartado

[JobSpy](https://github.com/speedyapply/JobSpy) (MIT) se evaluó el
2026-11-29 (versión 1.5.0) y se descartó. Su recolector de Indeed llama a la
API GraphQL privada `apis.indeed.com/graphql` haciéndose pasar por la app de
iOS (clave de API embebida y cabecera `indeed-app-info`); el de LinkedIn usa el
endpoint de invitado `/jobs-guest/...` con user-agent de navegador, rotación de
sesiones y borrado de cookies, y el README recomienda proxies "to bypass
blocking". Eso contradice los términos de ambas plataformas y las reglas de
SENTRI. **La licencia MIT cubre el código de JobSpy, no la autorización para
recopilar contenido de plataformas externas.** Tampoco hacía falta un puente
Python: las fuentes autorizadas son APIs JSON que encajan en el trait
`Connector` en Rust.

### Careerjet — descartado

La API de Careerjet es para *partners* que integran la búsqueda en su sitio web.
Sus condiciones prohíben construir una base de datos o índice propio con sus
datos (lo que hace SENTRI al guardar en SQLite), exigen declarar IPs fijas
("Dynamic IP addresses… are not supported") y enviar la IP y el user-agent del
usuario final en cada llamada. No se implementa.

### Jooble — pendiente de autorización escrita

Técnicamente encaja (una petición JSON por búsqueda, campos `title`,
`location`, `snippet`, `salary`, `source`, `type`, `link`, `company`,
`updated`), pero la clave es por país y no se encontraron condiciones propias
de la API. No se implementará hasta recibir confirmación escrita de Jooble
(formulario en `pe.jooble.org/api/about` o `compliance@jooble.com`) de que una
app personal puede guardar y mostrar los resultados localmente.

## Orden de implementación propuesto

1. **RSS/Atom genérico** — cubre el mayor número de fuentes con un solo conector.
2. **GitHub** — repos y *good first issues*.
3. **Hacker News** — empleos (*Who is hiring?*) y proyectos.
4. **iCalendar** — Luma, GDG, Meetup cuando expongan `.ics`.
5. **Microsoft Learn Catalog** — cursos.
6. **Empleo remoto** (Remotive / RemoteOK / Arbeitnow).
7. **Búsqueda web** (SearXNG/Brave), **Kaggle**, **X** (opcional, de pago).

## Reglas para todos los conectores

- Identificarse con un `User-Agent` genérico (`sentri/<versión>`), sin datos personales.
- Respetar límites de uso y `Retry-After`; límite por fuente configurable.
- Guardar solo metadatos necesarios y siempre la URL original.
- Un conector que falla registra el error en `collection_runs` y no detiene al resto.

## Redes sociales (revisión 2026-11-13)

| Plataforma | API oficial y acceso | Coste / límites | Automatización en SENTRI |
|---|---|---|---|
| **Instagram** | Graph API solo para cuentas profesionales propias; búsqueda de hashtags requiere app revisada y cuenta business. Basic Display API retirada (dic-2024) *(verificar)*. oEmbed requiere token de app. | Gratis con revisión de Meta | ❌ Solo `sentri add` (se guarda la URL; título, autor e imagen se completan a mano si Instagram bloquea la página). |
| **Threads** | Threads API para publicaciones propias; búsqueda por palabra clave requiere permiso revisado *(verificar)*. | Gratis con revisión | ❌ `sentri add`. |
| **Facebook** | Contenido público de páginas requiere revisión (PPCA) *(verificar)*. | — | ❌ `sentri add`. |
| **TikTok** | Research API solo para investigación académica; Display API solo contenido propio *(verificar)*. | — | ❌ `sentri add`. |
| **X** | API v2 de pago por uso (ver arriba). | ~0,005 USD/post leído | 🟡 Futuro conector opcional con tope de gasto; hoy `sentri add`. |
| **LinkedIn / Reddit** | Ver secciones anteriores. | — | ❌ `sentri add`. |
| **YouTube** | Data API v3 con clave (10 000 unidades/día gratis) y **feeds RSS por canal sin clave**. | Gratis | ✅ `kind = "youtube"` con `url = …/feeds/videos.xml?channel_id=…` (probado). |
| **Bluesky** | AT Protocol abierto; AppView pública sin autenticación; **RSS por perfil**. | Gratis | ✅ `kind = "bluesky"` con `url = https://bsky.app/profile/<handle>/rss` (probado; redirige a la URL con DID). |
| **Mastodon** | API pública por instancia y **RSS por cuenta y hashtag** (`/@user.rss`, `/tags/<tag>.rss`). | Gratis; respetar normas de cada instancia | ✅ `kind = "mastodon"` (probado con `mastodon.social/tags/rust.rss`). |

Captura manual universal: `sentri add URL` detecta la plataforma por dominio
(incluidas instancias Mastodon por la forma `/@usuario/123`), intenta leer
Open Graph/JSON-LD (título, descripción, imagen, autor) y, si la plataforma
bloquea la página, **guarda igualmente la URL** con avisos. Después se puede
completar todo desde la TUI (`E` en Details) o con
`sentri edit ID --set source=instagram --set author_handle=@cuenta`.
Nunca se usan cookies ni credenciales de cuentas personales.

## Noticias tecnológicas (probadas el 2026-11-13)

| Fuente | Mecanismo | Resultado |
|---|---|---|
| Hacker News | API pública de Algolia (`hn.algolia.com/api/v1`), sin clave | ✅ portada, búsquedas y empleos |
| Google News | RSS de búsqueda (`news.google.com/rss/search?q=…`) | ✅ 100 ítems por consulta. Solo lectura personal no comercial; los enlaces pasan por `news.google.com`. El medio aparece al final del titular. |
| Ars Technica, The Verge, TechCrunch, Phoronix, LWN, BleepingComputer | RSS | ✅ |
| Blogs oficiales: Rust, Go, GitHub, OpenAI | RSS/Atom | ✅ (`stance = "official"`) |
| Blog de NVIDIA | RSS | ✅ desde 2026-11-16: el feed trae `<media:description>` vacíos que `feed-rs` rechazaba; SENTRI reintenta sin esos elementos vacíos. |
| Xataka, Genbeta, Hipertextual | RSS en español | ✅ probado 2026-11-18. Xataka mezcla temas generales con tecnología. |
| El Comercio — Tecnología | RSS (`/arc/outboundfeeds/rss/category/tecnologia/`) | ✅ probado 2026-11-18; noticias tech desde Perú. |
| Google News Perú | RSS de búsqueda en español (`hl=es-419&gl=PE`) | ✅ probado 2026-11-18; startups y tecnología en Perú. |
| RPP, La República, Platzi | — | ❌ sin feed de tecnología público (404) a 2026-11-18. |
| PRONABEC (gob.pe) | — | ❌ gob.pe no publica RSS de noticias institucionales (400); las becas se agregan con `sentri add`. |
| Reddit | — | ❌ RSS retirado el 13-nov-2026 (ver arriba). |

### Naturaleza de las noticias

SENTRI **no verifica hechos** y por eso no existe la etiqueta "verificada":

| Etiqueta | Cuándo |
|---|---|
| Reported | Por defecto: lo publica un medio; se atribuye a la fuente. |
| Official | La fuente es el blog oficial de la empresa/proyecto (configurado). |
| Unconfirmed | El titular o el resumen usa "reportedly", "rumor", "leak", "allegedly", "sources say", "según fuentes"… Tiene prioridad sobre las demás. |
| Opinion | El titular indica opinión, editorial o columna. |
| Discussion | Hilos comunitarios (Ask/Show HN, fuentes sociales configuradas así). |

## Eventos, hackathons y competiciones (probado el 2026-11-16)

| Fuente | Método | Autenticación | Estado en SENTRI |
|---|---|---|---|
| **Luma** | iCal por calendario (`webcal://api.lu.ma/ics/get?entity=calendar&id=cal-…`, botón *Add iCal Subscription*). Endpoint no documentado oficialmente pero ofrecido por Luma para suscribirse. La API pública (`public-api.luma.com`) es solo para calendarios propios con Luma Plus. | No | ✅ `kind = "luma"` (probado: 190 eventos, 2 futuros). Páginas de evento con JSON-LD → `sentri add` funciona. |
| **Meetup** | iCal por grupo `https://www.meetup.com/<grupo>/events/ical/`. La API GraphQL requiere OAuth y Meetup Pro. | No (iCal) | ✅ `kind = "meetup"` (probado con Rust NYC; zonas horarias con horario de verano resueltas). |
| **GDG / Bevy** (`gdg.community.dev`) | Sin API pública ni feed; `robots.txt` prohíbe `/api/`. La página del capítulo enlaza eventos y cada página de evento publica JSON-LD `Event`. | No | ✅ `kind = "gdg"`: 1 página de capítulo + máx. 10 páginas de evento por ejecución. GDG Cusco probado (hoy solo tiene eventos pasados; se descartan). |
| **Devpost** | `devpost.com/api/hackathons` (JSON usado por la propia web, **no documentado**). `robots.txt` lo permite y los Términos no prohíben el acceso automatizado (solo la automatización de votos). Los feeds `.atom`/`.rss` devuelven 406. | No | 🟡 `kind = "devpost"`, **activo por defecto** desde 2026-12-26; probado (40 hackathons con plazo, premios, temas y organizador; 40 es el máximo por petición, los más recientes primero). Páginas de hackathon con JSON-LD `Hackathon` → `sentri add`. |
| **HackerRank** | `robots.txt` prohíbe `/rest/` y `/contests/` a bots. Sin API pública de concursos. | — | ❌ Solo `sentri add` (se guarda la URL; completar con `E`). |
| **Kaggle** | API oficial `GET /api/v1/competitions/list` (401 sin credenciales). | Sí: `username:key` de `kaggle.json` o token de API | 🟡 `kind = "kaggle"` con `token_env`; probado con servidor simulado, **no contra la API real** (sin credenciales). |
| **Eventbrite** | La búsqueda pública de la API se retiró (`/v3/events/search/` → 404, comprobado). `robots.txt` bloquea `/rss/` y `/atom/`. La API solo lista eventos de organizadores con token privado. | Sí | ❌ Sin conector; `sentri add` con la URL del evento. |

### Hackathons ambientales y presenciales en Cusco (probado el 2026-12-27)

| Fuente | Qué aporta | Límites |
|---|---|---|
| Devpost, `query = "sustainability"` y `"climate"` | Hackathons abiertos o próximos, casi todos en línea | Busca también en la descripción, así que incluye algunos generales. |
| Google News: hackathon + Cusco (60 días) y Perú + convocatoria (30 días) | Convocatorias presenciales que solo salen en prensa | Son artículos: la fecha es la de la nota, puede tratarse de un evento ya pasado y el plazo hay que leerlo en el enlace. |
| UNSAAC y Universidad Continental, RSS de búsqueda (`/?s=hackaton&feed=rss2`) | Notas propias que mencionan un hackathon (90 días) | Su RSS general mezcla todas las noticias; por eso se usa el de búsqueda. |
| Google News dentro de Universidad Andina del Cusco, UNSAAC, SENATI y Tecsup | Sus páginas no tienen RSS; así apareció «Hackaton Cusco 2026 - SUNAT» | Solo lo que Google indexa. `robots.txt` de la Andina no permite usar su buscador. |
| Google News: hackathon + bancos, cajas y fintech; y + universidades e institutos | Convocatorias de todo Perú | También trae notas de resultados y alguna de otro país. |
| Calendarios de Luma: Impact Startup Competition, Spin Out y FLIT | Talleres, retos y hackathons del sur del Perú con fecha y lugar reales | Vacíos entre ediciones. |
| Caja Cusco, BCP, Interbank, BBVA, BCRP | — | Sin RSS ni resultados propios recientes en Google News; los cubre la búsqueda de bancos. |

Agregadores de terceros en GitHub (`open-hackathons-api`, `hackradar-api`):
descartados. Reúnen Devpost, que SENTRI ya lee directamente, y no se encontró
que cubran Perú; HackRadar no recibe cambios desde julio de 2025.

### Plataformas de cursos: semanas gratis y eventos (probado el 2026-12-27)

| Plataforma | Qué se usa | Límites |
|---|---|---|
| **Platzi**, agenda (`kind = "platzi"`) | `platzi.com/eventos`: clases en vivo, charlas y conferencias con hora y modalidad. Con `target = "free"` solo las gratuitas; sin él, también las que piden suscripción. `robots.txt` permite la página. | No hay API ni feed: se leen los datos que la página incluye para su propia interfaz. Si cambian de formato, la fuente falla con un aviso. |
| Platzi, EDteam, Código Facilito, Coderhouse, Alura Latam y DataCamp, canal de YouTube | RSS oficial de cada canal, filtrado con `title_keywords` | El RSS trae solo los últimos 15 videos: con pocas recopilaciones se puede perder un anuncio. Algún video con «gratis» no es una promoción. |
| Google News dentro de `platzi.com/blog`, `codigofacilito.com` y `ed.team` | Anuncios en sus sitios (Platzi Day, bootcamps gratuitos) | Solo lo que Google indexa; la fecha puede ser la de una edición de la página. |
| Google News: «cursos gratis» + Perú | Prensa: universidades (UNI), institutos, empresas y Estado | Alguna nota habla de otro país. |
| Crehana, Netzun, Domestika, Udemy | — | Sin feed propio ni canal con anuncios recientes que se pudiera leer; añade sus enlaces con `sentri add`. |
| Calendario de Luma de Platzi | — | Sin eventos desde junio de 2025; se usa su agenda. |

Un título como «gratis hasta el 27 de diciembre» fija el plazo, de modo que la
oferta sube mientras está abierta y baja al terminar. Para seguir otra
plataforma, copia uno de los bloques `kind = "youtube"` con el `channel_id` de su
canal.

### iCal genérico

`kind = "ical"` acepta cualquier `.ics` o `webcal://` (universidades, comunidades,
calendarios públicos de Google). Soporta líneas plegadas, escapes, fechas UTC,
`TZID` con `VTIMEZONE` (reglas anuales de horario de verano), zonas sin DST
conocidas (America/Lima, Bogotá…) y fechas de día completo. Descarta eventos
cancelados, pasados y sin URL pública (nunca inventa enlaces).

## Fuentes propias, actualización incremental y salud

- **Desde la TUI (Sources):** `+` añade un feed RSS/Atom, iCal (`.ics` /
  `webcal://`), Luma, Meetup, Mastodon, Bluesky, YouTube o Google News; `e`
  edita, espacio activa/desactiva, `x` borra (los ítems ya guardados se
  conservan), `u` refresca ahora. Al guardar, SENTRI **prueba** la fuente
  (descarga y parsea, sin guardar ítems) y escribe `config.toml` conservando
  comentarios, con backup. Las fuentes que necesitan consultas o credenciales
  (GitHub, Hacker News, Devpost, Kaggle, GDG) se editan en el fichero.
- **Peticiones condicionales:** RSS/Atom e iCal envían `If-None-Match` /
  `If-Modified-Since`; un `304` no descarga ni procesa nada.
- **Backoff:** tras un fallo, la recopilación programada omite la fuente
  15 min, luego 30, 60… hasta 24 h. `sentri collect --source X` y `u` lo
  ignoran. Último éxito, último error y fallos seguidos se ven en Sources.
- **Deduplicación de noticias:** además de URL canónica e ID externo, la misma
  historia publicada en menos de 48 h con el mismo titular normalizado se
  fusiona (Google News añade " - Medio" y usa enlaces de redirección).

## Reclasificar noticias antiguas

```sh
sentri reclassify-news            # simulación: muestra qué cambiaría
sentri reclassify-news --apply    # aplica e imprime el lote para deshacer
sentri reclassify-news --undo 20261116-031500
```

Solo cambia la naturaleza **detectada**; correcciones manuales, likes,
guardados, descartes y notas no se tocan. Desde 2026-11-16 "Unconfirmed" exige
un término fuerte en el titular o dos señales distintas en el cuerpo.
