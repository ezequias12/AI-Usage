# Conclusiones: Neon vs Hydrogen vs 3.8 Flash por nivel de razonamiento

Fecha de corrida: `2026-12-10` — Fuentes locales:
- [`bench_runs/bench_20261210_101333.json`](bench_runs/bench_20261210_101333.json) (`gemini-4-hydrogen`, `gemini-4-neon`)
- [`bench_runs/bench_20261210_102640.json`](bench_runs/bench_20261210_102640.json) (`gemini-3.8-flash`)

## 1. Disponibilidad real en Antigravity (`agy`)

Al testear `xhigh` en ambos modelos, `agy` devolvió:
- `gemini-4-hydrogen`: esfuerzos disponibles **`low`, `medium`, `high`** (`xhigh` no soportado).
- `gemini-4-neon`: esfuerzos disponibles **`low`, `medium`, `high`** (`xhigh` no soportado).

## 2. Resultados del benchmark personal (3 tareas, 100 pts máx)

Tareas evaluadas automáticamente:
1. `code_edge_cases` (40 pts): función Python con deduplicación por `request_id`, valores `None` y cruce de medianoche UTC → UTC-3.
2. `yaml_drift_diag` (30 pts): detección de 3 bugs en `values-uat.yaml` (callback URL, boolean vs string, indentación de `chatMenu`).
3. `reasoning_trap` (30 pts): cálculo exacto de tokens uncached en una corrida multi-turn con subagentes y cache hit variable.

| Modelo / Esfuerzo | Score | Tiempo total | Thinking tokens | Output tokens | Costo ref. AA (USD) |
| :--- | :---: | :---: | :---: | :---: | :---: |
| `gemini-4-hydrogen (low)` | **100/100** | **26.0s** | 1,984 | 2,871 | **~$0.08** |
| `gemini-4-hydrogen (medium)` | **100/100** | **48.0s** | 5,132 | 6,074 | **~$0.11** |
| `gemini-4-hydrogen (high)` | **100/100** | **78.5s** | 9,564 | 10,566 | **~$0.17** |
| `gemini-4-neon (low)` | **100/100** | **53.0s** | 3,183 | 4,060 | **~$0.18** |
| `gemini-4-neon (medium)` | **100/100** | **72.6s** | 6,070 | 7,008 | **~$0.25** |
| `gemini-4-neon (high)` | **100/100** | **119.8s** | 11,605 | 12,540 | **~$0.36** |
| `gemini-3.8-flash (medium)` | **100/100** | **55.6s** | 7,234 | 8,163 | **~$0.07** |
| `gemini-3.8-flash (high)` | **100/100** | **59.8s** | 7,648 | 8,637 | **~$0.06*** |

*(Precios reales de Artificial Analysis por 1M tokens: `3.8 Flash` `$0.75` in / `$0.075` cache / `$3.75` out; `Hydrogen` `$1.50` / `$0.075` / `$7.50`; `Neon` `$3.00` / `$0.15` / `$15.00`. \*En `3.8-flash (high)` una de las 3 tareas pegó cache de input).*

## 3. Cruce con Artificial Analysis (Intelligence Index)

- **Gemini 4 Neon**: `Xhigh` **62** | `High` **60** | `Medium` **55** | `Low` **44**
- **Gemini 4 Hydrogen**: `Xhigh` **54** | `High` **51** | `Medium` **41** | `Low` **27**
- **Gemini 3.8 Flash**: `High` **31** | `Medium` **30** | `Low` **22**

### Hallazgos clave

1. **Por qué en V1 Hydrogen parecía 6x más barato (y qué cambia con tarifas reales)**:
   - Con tarifas reales de Artificial Analysis, Hydrogen (`$1.50/$7.50`) es solo **2x** más barato por token que Neon (`$3.00/$15.00`), no 6x.
   - Cuando `Hydrogen High` genera más thinking tokens (`9,564` vs `6,070` de `Neon Medium`) o necesita 1–2 turns extra en tareas complejas, la diferencia real en USD se achica muchísimo (`~$0.17` vs `~$0.25`).
2. **Dónde queda `Gemini 3.8 Flash` (`Medium` / `High`)**:
   - En tareas claras de 1 turn sacó **100/100** a **~$0.06–$0.07** (el más barato en USD por su tarifa `$0.75 / $3.75`).
   - Pero ojo: fue **más verboso en thinking** (`7,234–7,648` tokens) que `Hydrogen Medium` (`5,132`) y que `Neon Medium` (`6,070`), y en Artificial Analysis su Intelligence Index es **30–31** (muy por debajo de `Hydrogen High` 51 y `Neon Medium` 55).
   - Para tareas mecánicas o bien especificadas sirve para ahorrar USD; para debugging complejo o multi-archivo se queda corto y termina costando más turns.
2. **Para el trabajo diario acotado, `Hydrogen (Low / Medium)` rinde muchísimo**:
   - En tareas bien especificadas de 1–3 archivos, `Hydrogen Low` y `Hydrogen Medium` sacaron **100/100** en **26s–48s** a una fracción mínima del costo (`$0.020–$0.028`).
   - Recién cuando la tarea es ambigua, multi-repo o requiere planificación fina (donde Artificial Analysis muestra la caída de Hydrogen `Medium` 41 / `Low` 27), conviene pasar a `Neon Medium`.
3. **`Neon High` no conviene por defecto**:
   - Tardó **119.8s** (4.6x más que `Hydrogen Low`) y generó **11,605 thinking tokens** (~13x más caro que `Hydrogen Low`), para el mismo 100/100 en tareas estándar. Reservarlo solo para debugging bloqueado o arquitectura crítica.
4. **El multiplicador silencioso sigue siendo el largo del chat**:
   - En las 3 tareas de 1 turn, el input fue ~19K tokens. En tus días pico (`2026-11-30`), conversaciones de 30–60 turns acumularon millones de tokens de input/caché. Usar `/compact` o abrir chat nuevo por frente ahorra más que bajar de `High` a `Low`.

## 4. Regla práctica recomendada

- **Edits puntuales, scripts chicos, dudas rápidas**: `Gemini 4 Hydrogen (Low)` o `(Medium)`.
- **Trabajo estándar de ingeniería / multi-archivo / diagnóstico**: **`Gemini 4 Neon (Medium)`** (mejor balance inteligencia/velocidad) o `Hydrogen (High)` si querés priorizar cuota económica.
- **Arquitectura crítica o bug trabado**: `Gemini 4 Neon (High)`.
