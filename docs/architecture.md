# Arquitectura

SENTRI es un **monolito modular** en un workspace Cargo. No hay microservicios:
la TUI, la CLI, el daemon y la futura API son *adaptadores* que llaman a los
mismos casos de uso.

```
            ┌──────────┐  ┌──────────┐  ┌──────────┐  ┌──────────┐
 adapters   │   tui    │  │   cli    │  │  daemon  │  │ api (fut)│
            └────┬─────┘  └────┬─────┘  └────┬─────┘  └────┬─────┘
                 └─────────────┴──────┬──────┴─────────────┘
                               ┌──────▼──────┐
 use cases                     │ sentri-app  │  config, casos de uso
                               └──┬───────┬──┘
                    ┌─────────────┘       └────────────┐
             ┌──────▼────────┐                  ┌──────▼─────────┐
 infra       │sentri-storage │                  │ sentri-sources │
             │ SQLite + SQLx │                  │ conectores,HTTP│
             └──────┬────────┘                  └──────┬─────────┘
                    └───────────┐       ┌──────────────┘
                              ┌─▼───────▼─┐
 domain                       │sentri-core│  modelos, reglas, scoring
                              └───────────┘
```

## Crates

| Crate | Responsabilidad | Depende de |
|---|---|---|
| `sentri-core` | Modelos de dominio, normalización/deduplicación de URLs, intereses, motor de relevancia basado en reglas. **Sin I/O.** | — |
| `sentri-storage` | SQLite, migraciones versionadas, repositorios. | core |
| `sentri-sources` | Trait `Connector`, conectores (RSS/Atom, Reddit, GitHub…), cliente HTTP seguro (anti-SSRF, límites), extracción de metadatos. | core |
| `sentri-app` | Configuración (TOML) y casos de uso: recopilar, añadir enlace, interactuar, consultar feed. | core, storage, sources |
| `sentri-tui` | Interfaz Ratatui. Solo habla con `sentri-app`. | app, core |
| `sentri-cli` | Binario `sentri` (Clap). Despacha subcomandos y abre la TUI. | app, tui |

GitHub atraviesa las capas sin crate propio:
`sentri_core::github` (modelo, detector de tecnologías, actividad, perfil y
recomendaciones; `matching` para el perfil por niveles y las exclusiones;
`oss` y `contrib` para Open Source y Contributions; puro),
`sentri_sources::github_api` (cliente REST de solo lectura sobre
`SafeClient`), `sentri_storage::github` y `github_oss` (tablas `github_*`),
`sentri_app::github` y `opensource` (sincronización incremental, cuotas) y
`sentri_app::secrets` (token en el llavero del sistema). La TUI solo lee las
vistas ya calculadas ([github.md](github.md)).

La búsqueda y los filtros del feed viven en `sentri_core::FeedQuery`: storage
traduce lo que SQL puede expresar (FTS5 para texto y tecnologías, columnas
para el resto, siempre con valores enlazados) y `FeedQuery::geo_matches`
confirma en Rust lo geográfico (países, regiones, «global»). Los órdenes por
puntuación (relevancia, intereses, tecnología, ubicación) se calculan en
`sentri_app::ranking` con un montículo acotado; los demás, en SQL. Los
filtros se recuerdan en `app_meta` y la TUI los guarda tras cada carga del
feed, en segundo plano.

El matching con oportunidades no consulta GitHub: `sentri_app` guarda el
perfil por niveles al sincronizar y el feed lo pasa al `Scorer` de
`sentri_core::scoring`, que lo cruza en local con el texto de cada ítem. Las
puntuaciones no se guardan; se calculan igual al listar y al explicar
([ADR-0013](adr/0013-github-opportunity-matching.md)).

Google Calendar también atraviesa las capas, con cada pieza separada
([calendar.md](calendar.md), [ADR-0012](adr/0012-google-calendar-integration.md)):

| Pieza | Dónde |
|---|---|
| Modelo, zonas IANA, borrador de evento de una oportunidad | `sentri_core::calendar`, `zone` (puros) |
| Reconciliación y conflictos (qué hacer con cada evento remoto) | `sentri_core::calendar_sync` (puro) |
| Cliente OAuth (PKCE, `state`, tokens, revocación) y servidor loopback | `sentri_sources::google::oauth`, `loopback` |
| Cliente de la Calendar API y adaptador JSON ↔ evento | `sentri_sources::google::calendar`, `event` |
| Credenciales del cliente y refresh token | `sentri_app::google`, `secrets` (keyring) |
| Persistencia (entradas, estado de sincronización, conflictos) | `sentri_storage::calendar`, `google_calendar` (migración 0011) |
| Servicio de sincronización, publicación y conflictos | `sentri_app::gcal` |
| TUI y CLI | `sentri-tui` (sección Calendar, formulario), `sentri calendar …` |

Módulos previstos (`applications`, `daemon`, `api`) se crearán como
crates **cuando se implementen**, no antes (ver ADR-0001). Mientras tanto la
recomendación vive en `sentri-core::scoring`, porque es lógica pura.

## Reglas

1. `sentri-core` no hace I/O ni depende de Tokio, SQLx o Reqwest.
2. Los adaptadores (TUI/CLI/daemon/API) no ejecutan SQL ni HTTP directamente.
3. Todo contenido externo se trata como no confiable: se valida, se trunca y
   nunca se ejecuta.
4. Cada conector es independiente; los errores se registran por fuente y no
   abortan una recopilación.
5. Errores: `thiserror` en librerías, `anyhow` solo en el binario.

## Flujo de datos

```
Connector::fetch ─► RawItem ─► normalize ─► Opportunity (fingerprint)
     ─► storage.upsert (dedup por URL canónica) ─► scoring ─► feed
```

## Despliegue por etapas

1. PC Linux local: TUI + daemon locales, SQLite en `~/.local/share/sentri`.
2. Móvil: SSH vía Tailscale a la misma máquina; la TUI funciona sin Nerd Fonts
   ni protocolos gráficos.
3. VPS: se mueven daemon + base de datos; las rutas son configurables.
4. API Axum + PWA reutilizando `sentri-app`.
