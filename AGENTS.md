# AI Usage: reglas del proyecto

## Releases

**Toda release nueva incluye la versión portable.** Sin excepciones: los usuarios la bajan sin instalar nada.

1. Subir la versión en `Cargo.toml` y `Cargo.lock`.
2. Correr `.\build.ps1 -Test -Package`. Deja en `dist/` todo lo que lleva la release.
3. Con el visto bueno del usuario, publicar los cuatro archivos:
   `gh release create vX.Y.Z dist/ai-usage.exe dist/AI-Usage-Portable.zip dist/AI-Usage-Portable.zip.sha256 dist/LICENCIAS.txt --target main`
4. Bajar lo publicado y comparar los hashes.

Los nombres no cambian. El link que usan los usuarios es `releases/latest/download/AI-Usage-Portable.zip`, y el botón
**Actualizar** busca `ai-usage.exe` en la última release con un tag `vX.Y.Z` mayor al instalado: sin ese archivo, nadie recibe la versión.
Subir el `.exe` de `dist/`, no el de la raíz, que queda viejo si la app está abierta. `dist/` está en `.gitignore`, así que
subir código a `main` no publica nada.

## Convenciones

- La interfaz va en español (predeterminado) e inglés, con los dos textos juntos: `t(es, en)` en Rust y `Lang.t(es, en)` en Slint.
- Código y comentarios en inglés. `LEEME*` y este archivo, en español.
- Los colores salen de `Theme` en `ui/common.slint`, con un valor para cada tema. El claro es el predeterminado.
- Un archivo nuevo en `src/` o `ui/` se agrega a la lista de `build.ps1`.
