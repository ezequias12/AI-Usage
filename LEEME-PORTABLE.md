# AI Usage para Windows x64

Este ZIP incluye el código fuente. Para pasarle la app a alguien que solo la va a usar, compartí **AI-Usage-Portable.zip**.

## Llevarlo a otra PC

1. Copiá **AI-Usage-Windows-x64.zip**. Para comprobar la copia, ejecutá `Get-FileHash .\AI-Usage-Windows-x64.zip -Algorithm SHA256` y compará el resultado con el hash que obtuviste en la PC de origen.
2. Extraé el ZIP completo en una carpeta local de tu usuario donde tengas permiso de escritura. El ejecutable está sin firmar. Respetá las políticas de tu equipo de trabajo.
3. Abrí **ai-usage.exe**. Funciona sin conexión y sin instalar herramientas. Si hay internet, consulta en GitHub si salió una versión nueva y ofrece el botón **Actualizar**. Lee los registros de Claude Code y Antigravity del usuario de esa PC. Si todavía no hay actividad, el panel se verá vacío.
4. Opcionalmente, ejecutá **instalar.bat** para crear accesos directos locales y en el menú Inicio. El inicio con Windows se activa solo la primera vez que abrís la app. Podés desactivarlo desde **Ajustes** o el menú de la bandeja.

## Uso

- **AI Usage Tray** inicia el monitor en la bandeja. Pasá el mouse por el ícono para ver un resumen y hacé clic para abrir el panel. La X cierra el panel y mantiene el monitor activo. Elegí **Salir** para salir.
- **Vista compacta** muestra el gasto de hoy. **Abrir panel completo** recupera tus filtros. El control **Auto** permite actualizar cada 5, 15 o 30 segundos, o manualmente. La bandeja se actualiza cada cinco segundos.
- Los cambios de **Ajustes** se guardan solos. Ahí podés cambiar los límites, mostrar un solo proveedor, elegir el idioma, silenciar **Notificaciones de Windows**, elegir **Tema oscuro** y activar o desactivar **Iniciar con Windows**. Los importes son estimaciones en USD.
- Tus preferencias se guardan en `config.json` junto al programa. Si vas a actualizarlo, primero elegí **Salir** y conservá ese archivo. Si cambiás de carpeta, abrí la app una vez desde la nueva ubicación para corregir el inicio automático y volvé a crear los accesos directos.

## Modificar y recompilar

La misma carpeta es el proyecto completo. Abrila en tu editor donde está `Cargo.toml`. La lógica está en `src/`, el diseño en `ui/` y las tarifas en `rates.json`. El ejecutable incorpora esos archivos durante la compilación.

Para recompilar necesitás Rust estable para Windows x64 y las herramientas MSVC con el SDK de Windows o MinGW-w64 para GNU. La primera compilación descarga las dependencias fijadas en `Cargo.lock` si todavía no están en caché. El ZIP incluye los fuentes de la app y las pruebas. El compilador y las dependencias se instalan por separado.

Cerrá la app con **Salir** y ejecutá **empaquetar.bat** o `.\build.ps1 -Test -Package` desde PowerShell. El ejecutable se actualiza en la carpeta principal. Los ZIP nuevos y sus archivos de verificación `.sha256` quedan en `dist/`. El README detalla la estructura y las pruebas.

## Privacidad

Para compartir el programa usá el ZIP generado. La carpeta después del primer uso puede contener tus ajustes y tus informes. El paquete no incluye el historial de Git, configuraciones personales ni registros de actividad.

`ai-usage.exe --build-html` guarda un informe local de 30 días con importes, modelos y etiquetas cortas de sesión. `--once` incluye identificadores completos en su salida JSON. Tratá ambos reportes como información privada.

Para retirar la app, desactivá **Iniciar con Windows**, elegí **Salir** y quitá los accesos directos y la carpeta después de guardar tus ajustes.
