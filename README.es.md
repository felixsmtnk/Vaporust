<p align="center"><img src="assets/logo.png" width="110" alt="Vaporust"></p>

<h1 align="center">Vaporust</h1>

<p align="center">
  Tu biblioteca, tienda, amigos y chat de Steam en una ventana ligera que usa 30-80 MB de RAM, hecha para PC poco potentes.<br>
  Los juegos siguen iniciándose a través del Steam real, así que los logros y las partidas en la nube funcionan como siempre.
</p>

<p align="center">
  <a href="../../releases/tag/v0.13.0-alpha"><b>Descargar para Windows</b></a> ·
  <a href="#contraseña-y-seguridad">Contraseña y seguridad</a> ·
  <a href="#funciones">Funciones</a> ·
  <a href="#preguntas-frecuentes">Preguntas frecuentes</a> ·
  <a href="ROADMAP.md">Hoja de ruta</a> ·
  <a href="README.md">English</a> ·
  <a href="README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg" alt="GPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2B-0078d6.svg" alt="Windows 10+">
  <img src="https://img.shields.io/badge/built%20with-Rust-orange.svg" alt="Rust">
  <img src="https://img.shields.io/badge/status-alpha-red.svg" alt="alpha">
</p>

<p align="center"><img src="assets/screenshots/en/library.jpg" width="860" alt="Biblioteca de Vaporust"></p>

<table>
  <tr>
    <td width="33%"><img src="assets/screenshots/en/game.jpg" alt="Página del juego"></td>
    <td width="33%"><img src="assets/screenshots/en/table.jpg" alt="Vista compacta en tabla"></td>
    <td width="33%"><img src="assets/screenshots/en/settings.jpg" alt="Ajustes de rendimiento"></td>
  </tr>
  <tr>
    <td align="center">Página del juego</td>
    <td align="center">Vista compacta en tabla</td>
    <td align="center">Ajustes para PC poco potentes</td>
  </tr>
</table>

> [!WARNING]
> **Un proyecto no oficial**, no afiliado con Valve ni con Steam. Vaporust modifica archivos de Steam y
> se comunica con la red de Steam sin el cliente oficial; se ofrece "tal cual", sin ninguna garantía.
> Úsalo bajo tu propio riesgo. Detalles en el [aviso legal](#aviso-legal).

La interfaz está disponible en **español, inglés, ruso y ucraniano** (Ajustes -> Ventana -> Idioma de la
interfaz; por defecto sigue el idioma de Windows). Las capturas de esta página están en inglés.
Tu propia traducción: un archivo como [`lang/template.tsv`](lang/template.tsv).

---

## Por qué

El cliente oficial de Steam está hecho sobre un navegador integrado: solo steamwebhelper ocupa
fácilmente cientos de megabytes, y un portátil antiguo se ralentiza antes incluso de que empiece el
juego. Vaporust dibuja él mismo la misma interfaz conocida, sin navegador, e inicia Steam sin que se
note y solo mientras juegas.

|   | Steam normal | **Vaporust** |
|---|---|---|
| Memoria en reposo* | cientos de MB | **30-80 MB** para el propio Vaporust en los PC del autor (más con muchas imágenes abiertas); Steam no está en marcha |
| Mientras juegas | cliente + steamwebhelper | Steam en segundo plano: steamwebhelper congelado y pasado al archivo de paginación, el resto 10-20 MB |
| Instalar y actualizar juegos | a través del cliente | **sin iniciar Steam** |
| Cambiar idioma y beta | a través del cliente | **sin iniciar Steam** |
| Iniciar juegos | Steam | a través de un Steam oculto; los juegos sin DRM, sin Steam en absoluto |
| Inicio de sesión | contraseña o código QR | contraseña o código QR; el modo **"Sin iniciar sesión"** inicia los juegos instalados sin iniciar sesión en Vaporust |
| Código abierto | no | sí, GPL-3.0 |

\* Según la columna "Memoria" del Administrador de tareas de Windows (conjunto de trabajo privado). Otros
contadores (por ejemplo, "Memoria confirmada") muestran más; consulta "¿Cuánta memoria usa?" más abajo.

Otros clientes ligeros de Steam parecidos ([Aurelia](https://github.com/Drackrath/Aurelia),
[SteamFlow](https://github.com/weter11/SteamFlow)) están hechos para Linux; Vaporust es para Windows.
El nombre viene de *vapor* + *Rust*.

## Funciones

**Juegos**
- Juegos de Steam tuyos, instalados y **compartidos por la familia**, en cuadrícula de portadas o en
  tabla; colecciones (también inteligentes), búsqueda, géneros, estantes editables como en Steam ("Juegos recientes",
  "Para jugar después", colecciones y más) y "Novedades".
- "JUGAR": Steam se inicia oculto y se cierra después del juego. Los juegos sin DRM pueden iniciarse directamente.
- Propiedades como en Steam: opciones de inicio, idioma, betas, **reversión y fijación de versiones**,
  verificación de archivos, mover, DLC, nube, Workshop. Juegos que no son de Steam, accesos directos,
  scripts antes y después de iniciar.

**Descargas**
- Instalar y actualizar sin Steam: una cola con pausa, límite de velocidad, horario ("descargar de
  noche"), región de descarga y reanudación tras perder la conexión.

**Amigos y chat**
- Estados y juegos de amigos, solicitudes, perfiles. Chat con pestañas, historial, búsqueda,
  emoticonos, pegatinas animadas, imágenes (también con Ctrl+V), reacciones y efectos de sala.
- Notificaciones emergentes ligeras propias: un mensaje, un amigo empezó a jugar, un descuento en la
  lista de deseados.

**Tienda y comunidad**
- Una página de inicio con estantes, ofertas especiales, listas, mentores, lista de deseados, reseñas,
  requisitos del sistema, carro y regalos con comprobación de región. Los tráileres se ven en el propio programa.
- Un perfil como el de Steam, discusiones y guías, Workshop con mods y colecciones, capturas,
  insignias y cromos, Tienda de puntos, Familia Steam.
- Inventario y Mercado de la comunidad: precios y gráfico; la venta rápida e instantánea y los
  intercambios están entre las funciones experimentales.

**A tu gusto**
- Temas y colores de acento, portadas propias, **Big Picture** para mando.
- **Plugins** en el lenguaje Rhai: cada uno pide los permisos que necesita.

**Para PC poco potentes**
- **Modo ligero**: menos trabajo en segundo plano: menos redibujados, consultas de red más
  espaciadas, sin cargas opcionales.
- "Ajustes -> Rendimiento": sin animaciones ni portadas, ahorro de memoria, devolver memoria al
  sistema en la bandeja y durante las partidas. Probado en un ThinkPad E330 con gráficos Intel: unos 30 MB.

**Comodidad y seguridad**
- **Modo sin iniciar sesión**: solo juegos instalados, iniciados a través de Steam, sin contraseña.
- Varias cuentas, bandeja, inicio automático, escala del 75 al 200%, asistente de primer inicio,
  interfaz en español, inglés, ruso y ucraniano.
- El inicio de sesión guardado se cifra con una clave de Windows (si el almacén de claves no está
  disponible, Vaporust te avisa); las actualizaciones de Vaporust se instalan con un botón y se
  comprueban con una suma de comprobación.
- Los precios del mercado siguen las reglas de tu moneda, como en el sitio web de Steam (precio
  mínimo, paso de precio, comisiones).

## Instalación

1. Necesitas **Windows 10 u 11** y **Steam** instalado, en el que hayas iniciado sesión al menos una
   vez con "Recordar contraseña" marcado.
2. Descarga `Vaporust-0.13.0-alpha-windows-x64.zip` de la página del [último lanzamiento](../../releases/tag/v0.13.0-alpha)
   (para Windows de 32 bits, `windows-x86`).
3. Descomprímelo en cualquier carpeta y ejecuta `vaporust.exe`. No hace falta instalarlo.
4. Inicia sesión en tu cuenta de Steam: contraseña y código de Steam Guard, o un código QR desde la
   app de Steam. O pulsa "Sin iniciar sesión": entonces solo se muestran los juegos instalados, y se
   inician a través de Steam como siempre.

Después, Vaporust se actualiza solo: arriba aparece "Vaporust X está disponible".

## Contraseña y seguridad

- **La contraseña no se guarda.** Solo va a los servidores de Steam al iniciar sesión, como en el
  cliente normal. Puedes no escribirla nunca: inicia sesión con un código QR desde la app de Steam o
  usa "Sin iniciar sesión".
- **El inicio de sesión guardado** (una clave de sesión, no la contraseña) está cifrado; la clave se
  guarda en el Administrador de credenciales de Windows. Su estado se muestra en "Ajustes -> Cuenta".
  Si más tarde el almacén de claves no está disponible, el inicio de sesión no se vuelve a guardar en
  lugar de guardarse sin cifrar.
- **Sin telemetría.** Por sí mismo, Vaporust solo habla con los servidores de Steam y con GitHub
  (comprobación de actualizaciones, se puede desactivar en los ajustes). Con otras direcciones, solo cuando
  usas la función que las necesita: una imagen de otro sitio en el chat (tras pulsar "Mostrar"), el historial
  de precios de IsThereAnyDeal (solo con tu propia clave), los tipos de cambio de `open.er-api.com` o `allratestoday.com` (al
  comprobar si un regalo sirve para la región de un amigo), el propio servidor de juego y los sitios que
  indica un complemento y que tú permites. Tu inicio de sesión nunca se envía allí.
- **Revocar el acceso:** "Cerrar sesión" en el menú "Vaporust" borra el inicio de sesión guardado;
  todos los inicios de sesión a la vez, en la [página de dispositivos de Steam](https://store.steampowered.com/account/authorizeddevices).
- **Desinstalar:** primero "Ajustes -> Acerca de -> Quitar los cambios de Vaporust en Steam" (los
  juegos sin terminar vuelven a ser visibles para Steam, las versiones fijadas se liberan y las
  carpetas temporales van a la Papelera de reciclaje); luego basta con borrar la carpeta de Vaporust.
- **Los archivos comprimidos** los compila GitHub Actions a partir de este código; cada uno tiene una
  suma de comprobación `.sha256` y una atestación de procedencia. Cómo verificarlos y cómo informar de
  una vulnerabilidad, en [SECURITY.md](SECURITY.md).

## Qué está probado

Vaporust es una **alfa**. Todo lo importante se probó a mano en dos PC con Windows 10, incluido un
portátil antiguo, pero es bastante probable que haya errores.

- **Poco probado:** la venta en el mercado y los intercambios, la reversión de versiones, la
  sincronización manual de la nube, el trabajo sin conexión y las acciones públicas en la comunidad
  (comentarios, valoraciones, unirse a grupos, bloqueos). La mayoría está desactivada por defecto:
  actívala en "Ajustes -> Cuenta -> Funciones experimentales". Si algo falla, [abre un issue](../../issues).
- **Todavía no:** betas privadas con contraseña (actívalas en el propio Steam).
- **Pruebas automáticas** (más de 180) en cada compilación: análisis de páginas de Steam, archivos de
  Steam dañados, restauración de partidas guardadas, precios del mercado. Además, una tarea semanal
  descarga páginas públicas recientes de Steam y comprueba que los analizadores las siguen
  entendiendo. Detalles en [TESTING.md](TESTING.md).
- **¿Encontraste un error?** "Ajustes -> Acerca de -> Copiar diagnóstico" y pega el texto en un
  [issue](../../issues) (no incluye el usuario ni las claves de inicio de sesión). Puedes escribir en español.

Lo que viene, en [ROADMAP.md](ROADMAP.md); lo que ya salió, en [CHANGELOG.md](CHANGELOG.md) (en inglés).

## Preguntas frecuentes

<details>
<summary><b>¿Hace falta el Steam oficial?</b></summary>

Para la mayoría de los juegos, sí. Vaporust inicia los juegos a propósito a través del Steam real
para que funcionen los logros, las partidas en la nube, la protección anticopia y el registro del
tiempo de juego. El cliente se abre sin que se note y solo mientras juegas. Los juegos sin DRM se
pueden iniciar directamente ("Iniciar este juego sin Steam" en las propiedades del juego); entonces
Steam no hace falta, pero no hay logros ni partidas en la nube.
</details>

<details>
<summary><b>¿Cuánta memoria usa?</b></summary>

El propio Vaporust ocupa unos 30-80 MB según la columna "Memoria" del Administrador de tareas
(conjunto de trabajo privado), según el PC y las secciones abiertas (en un PC con NVIDIA, unos 34 MB
de eso son del controlador gráfico). En la bandeja y durante las partidas devuelve memoria al
sistema. Mientras hay un juego en marcha, Steam también lo está. Su steamwebhelper (la parte más
pesada) lo suspende Vaporust y lo saca de la RAM: el Administrador de tareas muestra 0 MB. Los datos
no desaparecen, sino que van al archivo de paginación del disco y vuelven cuando se cierra el juego.
Las demás partes de Steam ocupan unos 10-20 MB en esa misma columna durante una partida. Son medidas
del autor en dos PC; otros contadores (memoria confirmada, conjunto de trabajo completo) dan otras cifras.
</details>

<details>
<summary><b>¿Me pueden banear la cuenta?</b></summary>

Vaporust no es oficial y modifica por sí mismo archivos de Steam. Cualquier programa de terceros que
trabaje con Steam conlleva ese riesgo. Los juegos los sigue iniciando el Steam real, y Vaporust no se
inyecta en los procesos de los juegos. Hay una sola excepción, desactivada por defecto: con el "steamclient
propio" experimental, un juego iniciado sin Steam carga nuestra biblioteca en lugar de la de Steam (nunca en
juegos con sistema antitrampas). La decisión es tuya; consulta el [aviso legal](#aviso-legal).
</details>

<details>
<summary><b>¿Funciona en Windows de 32 bits, Windows 7, Linux, macOS?</b></summary>

Windows de 32 bits: sí, hay un archivo `windows-x86`. Windows 7: todavía no; Vaporust está hecho para
Windows 10 y posteriores (la compatibilidad con Windows 7 está en la [hoja de ruta](ROADMAP.md)).
Linux y macOS: no; en Linux prueba [Aurelia](https://github.com/Drackrath/Aurelia).

Qué funciona y dónde. El propio Steam dejó de admitir Windows 7 en 2024 y Windows de 32 bits el 1 de
enero de 2026, así que iniciar juegos a través de Steam allí depende de un cliente antiguo de Steam
que Valve puede desactivar en cualquier momento.

| | Windows 10/11, 64 bits | Windows 10, 32 bits | Windows 7 |
|---|---|---|---|
| Biblioteca, tienda, amigos, chat | sí | sí | todavía no |
| Instalar y actualizar juegos | sí | sí | todavía no |
| Iniciar a través de Steam | sí | solo con un cliente antiguo de Steam | solo con un cliente antiguo de Steam |
| Iniciar sin Steam (juegos sin protección de Steam) | sí | sí | todavía no |
</details>

<details>
<summary><b>¿En qué es mejor que el modo compacto de Steam o Playnite?</b></summary>

| | Modo compacto de Steam | Playnite | **Vaporust** |
|---|---|---|---|
| Steam en segundo plano | entero, con steamwebhelper | entero, con steamwebhelper | solo mientras juegas, steamwebhelper congelado |
| Instalar y actualizar juegos de Steam | a través de Steam | a través de Steam | él mismo, sin iniciar Steam |
| Amigos y chat | ventana de Steam (navegador) | no | propios, ligeros |
| Tienda, perfil, mercado | ventanas de Steam (navegador) | no | propios |
| Juegos de otras tiendas | no | sí | solo como "juegos que no son de Steam" |

El modo compacto y Playnite solo cambian el aspecto de la lista de juegos: Steam, con su navegador
integrado, sigue funcionando en segundo plano. Vaporust inicia Steam solo mientras juegas.
</details>

<details>
<summary><b>¿Congelar steamwebhelper rompe la superposición o los mandos?</b></summary>

Mientras steamwebhelper está congelado, puede que no se abran la superposición de Steam (Shift+Tab),
la configuración del mando con Steam Input ni las ventanas de compra dentro del juego: funcionan con
ese mismo navegador de Steam. Si las necesitas en un juego, desactiva "Ajustes -> Inicio de juegos ->
Congelar steamwebhelper". Los propios juegos, los logros y las partidas en la nube no dependen de la
congelación.
</details>

<details>
<summary><b>¿En qué se diferencia de Aurelia?</b></summary>

[Aurelia](https://github.com/Drackrath/Aurelia) es un cliente de Steam de línea de comandos, sobre
todo para Linux. Vaporust es un cliente con ventana para Windows. Empezó sobre el código de Aurelia; ahora
su biblioteca de Steam es propia, escrita a partir de ella, igual que la interfaz y todo lo demás.
</details>

## Cómo funciona

- **Red de Steam** (inicio de sesión, descargas, amigos, chat, el sitio web): `crates/steam`, la biblioteca
  propia de Vaporust. Nació de [Aurelia](https://github.com/Drackrath/Aurelia) y se reescribió para Windows y
  para lo que Vaporust necesita: unas 10 mil líneas en lugar de 85.
- **Interfaz**: [egui](https://github.com/emilk/egui), sin navegador. El ruso y el inglés están juntos
  en el código (`tr!("Готово.", "Done.")`); los demás idiomas son archivos `lang/<código>.tsv` (el
  ucraniano y el español vienen incluidos), consulta `src/lang.rs`.
- **Inicio**: el Steam real, oculto (`-silent`). El Steam moderno ignora el parámetro `-no-browser`,
  así que no es eso lo que ahorra memoria: 20 segundos después de iniciar un juego, Vaporust suspende
  los procesos de steamwebhelper y los saca de la RAM, y los descongela antes de cerrar Steam.
  Vaporust vigila los procesos del juego y cierra Steam después del juego.
- **Actualización, idioma, beta**: Vaporust descarga los archivos y escribe solo las versiones nuevas
  en el archivo del juego (appmanifest); el resto queda como lo tenía Steam, así que Steam considera
  que el juego está actualizado.
- **Fijación de versiones**: en el archivo del juego se escriben las últimas versiones, y las reales
  las guarda Vaporust: Steam deja el juego en paz, y al liberarla todo vuelve a su sitio.
- **Las opciones de inicio** se guardan donde las guarda Steam (`localconfig.vdf`) y se ven en el cliente.
- **El código** se escribió con ayuda de IA (Claude, de Anthropic) según el diseño del autor y bajo su
  revisión: cada cambio se comprueba a mano en el programa y con pruebas automáticas.

## Compilar desde el código fuente

Necesitas [Rust](https://rustup.rs/) (la versión se fija en `rust-toolchain.toml`) y las Microsoft C++ Build Tools.

```bash
git clone https://github.com/felixsmtnk/Vaporust.git
cd Vaporust
cargo build --release
```

El programa aparece en `target\release\vaporust.exe`. La versión de 32 bits necesita además
[NASM](https://www.nasm.us/) en el `PATH` y el estándar C11:

```bash
rustup target add i686-pc-windows-msvc
set AWS_LC_SYS_C_STD=11
set CFLAGS_i686_pc_windows_msvc=/std:c11
cargo build --release --target i686-pc-windows-msvc
```

GitHub Actions ([`build.yml`](.github/workflows/build.yml)) compila ambas versiones y adjunta los
archivos comprimidos a un borrador de lanzamiento para las etiquetas `v*`.

## Créditos

Vaporust se inspira en **[Aurelia](https://github.com/Drackrath/Aurelia)**, de **Drackrath**, y creció sobre su
código: de ahí viene cómo funcionan el inicio de sesión en Steam, la descarga de juegos, los logros, los amigos
y el chat, aunque la biblioteca se ha reescrito desde entonces. Muchísimas gracias: sin Aurelia este proyecto
no existiría.

Aurelia nació de **[SteamFlow](https://github.com/weter11/SteamFlow)** y se apoya en
**[steam-vent](https://codeberg.org/steam-vent/steam-vent)**, que hizo un enorme trabajo de análisis
del protocolo de Steam. Gracias también a **[OpenSteamClient](https://github.com/OpenSteamClient/OpenSteamClient)**
(Rosentti y colaboradores): demostró que un cliente de Steam abierto es una tarea real.

Muchas funciones siguen a **[SteamInRust](https://github.com/madonchik123/SteamInRust)** (madonchik123 y
colaboradores, licencia MIT): sugerencias de búsqueda de la tienda, regalos con comprobación de
región, historial de precios de IsThereAnyDeal, páginas de lotes y mentores, ilustraciones propias,
enlaces de invitación rápida, búsqueda de personas, unirse a partidas e información del servidor,
colecciones dinámicas, la ventana Amigos y chat, temas, Big Picture, el instalador, compras en el
mercado, gemas y sobres de cromos, nuevas ofertas de intercambio, solicitudes al Soporte de Steam y
más. El reproductor de tráileres, los complementos Rhai y la DLL experimental de steamclient para
juegos sin Steam (`crates/video`, `crates/plugins`, `crates/steamclient`) también siguen a SteamInRust,
reescritos para Vaporust. Su aviso MIT está en [THIRD_PARTY.md](THIRD_PARTY.md).

<details>
<summary>Todos los proyectos usados</summary>

- [Aurelia](https://github.com/Drackrath/Aurelia): un cliente de Steam de línea de comandos en Rust, el proyecto del que nació Vaporust
- [SteamFlow](https://github.com/weter11/SteamFlow): el proyecto del que nació Aurelia
- [steam-vent](https://codeberg.org/steam-vent/steam-vent) y [steam-vent-chat](https://codeberg.org/steam-vent/chat) (Aurelia usa el fork [aurelia-steam-vent-chat](https://codeberg.org/Drackrath/aurelia-steam-vent-chat)): el protocolo de Steam y del chat
- [steam-cdn](https://github.com/OccamyLab/steam-cdn) (Aurelia usa el fork [aurelia-steam-cdn](https://github.com/Drackrath/aurelia-steam-cdn)): descarga de juegos
- [egui / eframe](https://github.com/emilk/egui), [ehttp](https://github.com/emilk/ehttp): la interfaz y la carga de imágenes
- [tokio](https://tokio.rs/), [sysinfo](https://github.com/GuillaumeGomez/sysinfo), [winreg](https://github.com/gentoo90/winreg-rs), [windows-sys](https://github.com/microsoft/windows-rs), [image](https://github.com/image-rs/image), [arboard](https://github.com/1Password/arboard), [rfd](https://github.com/PolyMeilex/rfd), [chrono](https://github.com/chronotope/chrono), [qrcode](https://github.com/kennytm/qrcode-rust), [zip](https://github.com/zip-rs/zip2)
- [SteamDatabase/Protobufs](https://github.com/SteamDatabase/Protobufs), [SteamKit2](https://github.com/SteamRE/SteamKit), [node-steamcommunity](https://github.com/DoctorMcKay/node-steamcommunity), [node-steam-user](https://github.com/DoctorMcKay/node-steam-user): descripciones de los protocolos y del sitio web de Steam
- [Steam Shadow Launcher](https://github.com/Shightrox/steam-shadow-launcher) y [TcNo Account Switcher](https://github.com/TCNOco/TcNo-Acc-Switcher): cómo cambiar la cuenta de Steam mediante loginusers.vdf
- Proyectos parecidos: [OpenSteamClient](https://github.com/OpenSteamClient/OpenSteamClient), [SteamCMD](https://developer.valvesoftware.com/wiki/SteamCMD)
</details>

## Aviso legal

- Vaporust es un **proyecto independiente y no oficial**. **No está afiliado con Valve Corporation
  ni con Steam**, y estos no lo respaldan, patrocinan ni apoyan.
- "Steam", "Valve", los logotipos de Steam y los nombres de los juegos son marcas comerciales y
  propiedad de Valve Corporation y de sus respectivos propietarios.
- El programa **modifica directamente archivos de Steam** (ajustes de inicio, archivos de juegos) y se
  comunica con la red de Steam sin el cliente oficial. Esto puede dañar la instalación de Steam o de
  los juegos, y Valve puede restringir una cuenta por usar programas no oficiales.
- El programa se ofrece **"tal cual", sin ninguna garantía**. Los autores **no se hacen responsables**
  de ninguna consecuencia de su uso: pérdida de datos, instalaciones dañadas, restricciones de cuenta, etc.

## Licencia

[GPL-3.0-or-later](LICENSE), la misma que Aurelia. La historia de la licencia de Aurelia está en
[`crates/steam/LICENSE`](crates/steam/LICENSE).
