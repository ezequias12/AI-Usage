# AI Usage Telemetry — adaptación en otra PC (guía para la IA local)

Leé esto primero. Objetivo: dejar funcionando esta carpeta tal cual en esta PC,
sin convertirla en un `.exe` ni instalar servicios. La app es portable: solo
necesita Python 3.10+ y lee (sin modificar) los logs locales de dos proveedores.

## Qué hace la app

- `usage_server.py`: servidor HTTP local en `127.0.0.1:8765` (solo stdlib).
  Lee transcripts JSONL de Antigravity y Claude Code y estima el costo en USD.
- `dashboard.html`: dashboard en el navegador (o ventana WebView2 con `app.py`).
- `app.py` / `tray.py`: ventana + icono en bandeja (requieren `pywebview`, `pystray`, `pillow`).
- `pricing.py`: tarifas y configuración (`config.json`). Es la única fuente de tarifas.

## Restricciones (respetalas)

1. **No modifiques** los logs originales del usuario:
   - `%USERPROFILE%\.gemini\antigravity\brain\*\ .system_generated\logs\transcript.jsonl`
   - `%USERPROFILE%\.claude\projects\**\*.jsonl`
2. No pidas permisos de administrador. Todo lo de esta app es por usuario.
3. No commitees ni subas nada; `config.json`, `.scan_cache.json`,
   `usage_snapshot.js`, `logs/` y `*.lnk` son datos personales (ver `.gitignore`).
4. Si `pip install` está bloqueado por política corporativa, **no insistas**:
   la app funciona igual solo con stdlib (paso 4B).

## Pasos de adaptación

### 1. Verificar Python

```bat
python --version
```

Si falla, probar el launcher: `py --version`. Si no hay ninguno, avisar al
usuario: hay que instalar Python 3.10+ marcando "Add to PATH" (o usar el
`python.exe` que ya venga con la IA de esta PC). Ojo con el stub de Microsoft
Store: si `python` abre la tienda, ese `python` no sirve.

### 2. Adaptar automáticamente

```bat
adaptar.bat
```

Valida Python, crea `config.json` desde `config.example.json` si falta, intenta
`pip install pywebview pystray pillow` (sin romper si falla), corre los tests y
una prueba `--once`, y reporta qué carpetas de logs encontró.

### 3. Si adaptar.bat falla en algo, hacerlo a mano

- Config: `copy config.example.json config.json` (solo si no existe).
- Tests: `python -m unittest discover -s tests` (deben pasar todos).
- Prueba rápida: `python usage_server.py --once` debe imprimir JSON con
  `target_sources`, `budgets`, `monthly_budgets`, `alert_thresholds` y `months`.

### 4A. Modo completo (ventana + tray), si pip funcionó

```bat
instalar.bat
```

Crea los accesos `AI Usage` y `AI Usage Tray` en la carpeta y en el menú Inicio.
Arranque con Windows: menú contextual del tray → "Start with Windows"
(registra `HKCU\...\Run`, sin admin).

### 4B. Modo solo-stdlib (fallback sin pip)

```bat
python usage_server.py
```

Abre el dashboard en el navegador. Sin tray ni ventana nativa, pero con todas
las consultas (`/api/usage`, `/api/settings`, `/api/session`).

### 5. Verificaciones finales

- `python usage_server.py --once` sin errores y con datos si hay logs recientes.
- Abrir el dashboard: cambiar de día en el gráfico y abrir un detalle de sesión
  haciendo clic en una fila de "Top sessions" (muestra llamadas por hora/modelo).
- Ajustes: botón **Settings** → presupuestos diarios/mensuales y umbrales
  (ej. `80, 100` = avisar al 80% y 100% del presupuesto diario).
- Si aparece el cartel "Models with no known rate table": hay modelos sin tarifa
  en `pricing.py`; el costo usa la tarifa por defecto del proveedor. Avisarle al
  usuario en vez de inventar tarifas.

## Problemas frecuentes

| Síntoma | Causa probable | Solución |
|---|---|---|
| `python` no se reconoce | Python no instalado o sin PATH | Paso 1 |
| Se abre Microsoft Store | Stub sin Python real | Instalar Python real y desmarcar el alias de Store |
| Falla `pip install` | Política corporativa / sin red | Modo 4B (stdlib) |
| Dashboard vacío | No hay logs en las rutas de arriba | Revisar que existan esas carpetas |
| Puerto 8765 ocupado | Ya hay una instancia corriendo | Normal: `app.py` reutiliza la instancia; el server abre el dashboard existente |
| SmartScreen / AV bloquea un `.bat` | Política de la PC | No forzar: correr los comandos a mano (paso 3) |

## Empaquetar de nuevo (en la PC de origen)

```bat
python pack_portable.py
```

Crea `AI-Usage-Telemetry.zip` **solo con código fuente**: excluye `config.json`,
`.scan_cache.json`, `usage_snapshot.js`, `logs/`, `bench_runs/`, `*.lnk`, `.git/`
y `__pycache__/`.

## Notas para el usuario

- **Presupuesto mensual**: `monthly_budgets` en `config.json`; `0` = sin límite.
  El dashboard proyecta el gasto a fin de mes (gasto / días transcurridos × días del mes).
- **Umbrales**: porcentajes del presupuesto diario a los que el tray avisa una
  vez por día por proveedor. Default `[0.8, 1.0]` (80% y 100%).
- **Caché**: `.scan_cache.json` guarda solo tokens/modelo; el USD se calcula
  siempre con las tarifas actuales de `pricing.py`.
- **Proveedores**: el registro vive en `pricing.py:PROVIDER_REGISTRY`; cada
  proveedor necesita además su escáner en `usage_server.py:SCANNERS`.
