# ADR-0013: Perfil técnico por niveles y matching de oportunidades

- Estado: aceptada
- Fecha: 2026-12-14
- Amplía: [ADR-0003](0003-rule-based-relevance.md),
  [ADR-0010](0010-search-github-intelligence-google-calendar.md) y
  [ADR-0011](0011-open-source-and-contributions.md)

## Contexto (auditoría al empezar)

- `dev` y `main` publicadas y al día con `origin` (fase 4 incluida).
- My Projects ya tenía repositorios con todos sus campos, detección de
  tecnologías con evidencia (detectada / inferida), perfil técnico
  (recurrentes, nuevas, en desuso), Insights, ETags, reserva de cuota,
  *back-off* y lectura sin conexión.
- Open Source y Contributions ya puntuaban contra un `MatchProfile` derivado
  de tus repositorios.
- El feed solo usaba GitHub como **un interés sintético** (lenguajes y
  *topics* del perfil público en caché), sin distinguir una tecnología usada
  una vez de una presente en todos tus proyectos.
- La explicación del detalle puntuaba **sin** ese interés, así que podía no
  coincidir con el orden del feed.
- No había forma de corregir una detección equivocada ni de dejar fuera un
  repositorio que no te representa.

## Decisiones

1. **Perfil por niveles** (`sentri_core::github::matching::TechProfile`),
   calculado en local a partir de lo ya guardado: *predominant*,
   *recurrent*, *in one project*, *mentioned*, *topic*, más «activa» (push
   en 30 días). Las reglas son umbrales fijos sobre repositorios y bytes;
   nunca experiencia ni dominio.
2. **La descripción del repositorio es una fuente más**, siempre inferida,
   por palabra completa y sin nombres ambiguos en prosa.
3. **Exclusiones** de repositorios y tecnologías, por cuenta, en
   `github_exclusions` (migración 0012). Se aplican en un solo punto
   (`analysis_input`) antes de Stack, Insights, el perfil, Open Source y
   Contributions; la lista de repositorios sigue completa.
4. **Una regla de puntuación más** en el `Scorer` de siempre: puntos por
   nivel, las 3 mejores coincidencias, con un máximo configurable. El motivo
   nombra el nivel y los repositorios; `Relevance::summary()` da la línea
   `Match: …`. El perfil reemplaza al interés sintético en cuanto existe.
5. **El feed y la explicación usan el mismo `Scorer`** con el mismo perfil.
6. **Recommended** es una vista del feed: oportunidades futuras con al menos
   una coincidencia *personal* (perfil, interés o *topic*). La proximidad o
   el trabajo remoto solos no bastan; la prioridad geográfica solo suma, no
   excluye.
7. **Solo se guarda el perfil** (`github_match_profile`), no las
   puntuaciones por ítem: puntuar es determinista y barato, y así un cambio
   de perfil, configuración o exclusión se refleja al instante sin migrar
   ni invalidar nada.

## Alternativas descartadas

- **Porcentaje de compatibilidad.** Presentaría una heurística como una
  evaluación objetiva de capacidades.
- **Embeddings o un modelo de lenguaje** para comparar textos. Exigiría
  enviar datos fuera o un modelo local pesado, y el resultado no se puede
  explicar regla a regla.
- **Guardar la puntuación de cada ítem.** Habría que invalidarla con cada
  cambio de perfil, intereses o pesos, y no ahorra tiempo medible.
- **Añadir las tecnologías detectadas a tus intereses.** Mezclaría lo que
  SENTRI deduce con lo que tú declaras; los intereses siguen siendo tuyos.
- **Ocultar lo que está lejos.** Contradice la regla de no limitar las
  recomendaciones a tu ciudad o país.

## Consecuencias

- El orden del feed cambia para quien tiene repositorios analizados; sin
  GitHub configurado, nada cambia.
- Una tecnología mal detectada se corrige con una exclusión, sin tocar el
  detector.
- Nada sale del equipo: el matching usa SQLite y el texto de los ítems ya
  guardados; GitHub solo se consulta al sincronizar.
